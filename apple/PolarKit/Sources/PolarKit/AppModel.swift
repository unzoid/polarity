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
    /// Episode IDs marked as anime filler so playback Up Next / Next / Previous can skip them when enabled.
    public let fillerEpisodeIDs: Set<String>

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
        autoStart: Bool = false,
        fillerEpisodeIDs: Set<String> = []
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
        self.fillerEpisodeIDs = fillerEpisodeIDs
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
        runtimeSec: Double? = nil,
        fillerEpisodeIDs: Set<String> = []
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
            runtimeSec: runtimeSec,
            fillerEpisodeIDs: fillerEpisodeIDs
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

private final class AtomicGeneration: @unchecked Sendable {
    private let lock = NSLock()
    private var value: UInt64 = 0

    @discardableResult
    func next() -> UInt64 {
        lock.lock()
        value &+= 1
        let current = value
        lock.unlock()
        return current
    }

    func current() -> UInt64 {
        lock.lock()
        let current = value
        lock.unlock()
        return current
    }
}

/// Bounded thread-safe stash bridging immediate Undo handles returned synchronously on MainActor
/// with exact ground-truth `client.progressFor` snapshots captured off-main on `ffiQueue`.
/// Each batch is keyed by a unique `UUID` token carried in a synthetic marker `Resume`
/// (`videoId == "__polar_undo_batch__:<uuid>"`) so identical batches never collide, caller array
/// concatenation preserves every token, and no fake watched state is ever fabricated.
private final class UndoSnapshotStash: @unchecked Sendable {
    private static let markerPrefix = "__polar_undo_batch__:"

    private struct Entry {
        let token: UUID
        let optimisticFallback: [Resume]
        var resolved: [Resume]?
    }

    struct ConsumedBatch {
        let alreadyResolved: [Resume]
        let pendingFallback: [Resume]
        let pendingTokens: [UUID]
    }

    private let lock = NSLock()
    private var entries: [UUID: Entry] = [:]
    private var order: [UUID] = []

    static func isMarker(_ resume: Resume) -> Bool {
        resume.videoId.hasPrefix(markerPrefix)
    }

    static func token(from resume: Resume) -> UUID? {
        guard resume.videoId.hasPrefix(markerPrefix) else { return nil }
        return UUID(uuidString: String(resume.videoId.dropFirst(markerPrefix.count)))
    }

    private static func makeMarker(token: UUID) -> Resume {
        Resume(
            metaId: "",
            videoId: "\(markerPrefix)\(token.uuidString)",
            kind: "",
            name: "",
            poster: nil,
            background: nil,
            season: nil,
            episode: nil,
            episodeTitle: nil,
            position: 0,
            duration: 0,
            streamJson: "",
            updatedAt: 0
        )
    }

    func register(optimisticFallback: [Resume]) -> (token: UUID, handle: [Resume]) {
        let token = UUID()
        lock.lock()
        entries[token] = Entry(token: token, optimisticFallback: optimisticFallback, resolved: nil)
        order.append(token)
        if order.count > 24 {
            let evicted = order.removeFirst()
            entries.removeValue(forKey: evicted)
        }
        lock.unlock()
        return (token, [Self.makeMarker(token: token)])
    }

    func resolve(token: UUID, exactSnapshots: [Resume]) {
        lock.lock()
        if var entry = entries[token] {
            entry.resolved = exactSnapshots
            entries[token] = entry
        }
        lock.unlock()
    }

    func consume(from resumes: [Resume]) -> ConsumedBatch {
        lock.lock()
        defer { lock.unlock() }
        var resolvedOut: [Resume] = []
        var fallbackOut: [Resume] = []
        var pending: [UUID] = []
        for item in resumes {
            if let token = Self.token(from: item) {
                if let entry = entries[token] {
                    if let resolved = entry.resolved {
                        resolvedOut.append(contentsOf: resolved)
                        entries.removeValue(forKey: token)
                        order.removeAll { $0 == token }
                    } else {
                        fallbackOut.append(contentsOf: entry.optimisticFallback)
                        pending.append(token)
                    }
                }
            } else if !Self.isMarker(item) {
                resolvedOut.append(item)
            }
        }
        return ConsumedBatch(
            alreadyResolved: resolvedOut,
            pendingFallback: fallbackOut,
            pendingTokens: pending
        )
    }

    func takeResolved(token: UUID) -> [Resume]? {
        lock.lock()
        defer { lock.unlock() }
        guard let entry = entries.removeValue(forKey: token) else {
            return nil
        }
        order.removeAll { $0 == token }
        return entry.resolved ?? entry.optimisticFallback
    }
}

private struct BundleAccountConfig: Sendable {
    let supabaseURL: String
    let supabaseKey: String
    let traktClientId: String
    let simklClientId: String
    let anilistClientId: String
    let malClientId: String

    static func fromMainBundle() -> BundleAccountConfig {
        let info = Bundle.main.infoDictionary ?? [:]
        func trimmed(_ key: String) -> String {
            (info[key] as? String)?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
        }
        return BundleAccountConfig(
            supabaseURL: trimmed("PolaritySupabaseURL"),
            supabaseKey: trimmed("PolaritySupabaseKey"),
            traktClientId: trimmed("PolarityTraktClientID"),
            simklClientId: trimmed("PolaritySimklClientID"),
            anilistClientId: trimmed("PolarityAniListClientID"),
            malClientId: trimmed("PolarityMALClientID")
        )
    }
}

private struct LaunchAppearanceCache: Codable, Equatable {
    var colorScheme: String
    var theme: String
    var accentColor: String
    var uiFont: String
    var displayLanguage: String
    var reduceMotion: String
    var cardSize: String
    var showCardTitles: Bool
    var showCardDetails: Bool
    var showCardRatings: Bool
    var cardRatingPosition: String
    var ratingColors: Bool
    var ratingsEnabled: Bool
    var ratingsImdb: Bool
    var hideEpisodeThumbs: Bool
    var hideEpisodeDescriptions: Bool
    var watchedThreshold: Int

    init(from settings: PolarSettingsDocument) {
        self.colorScheme = settings.colorScheme
        self.theme = settings.theme
        self.accentColor = settings.accentColor
        self.uiFont = settings.uiFont
        self.displayLanguage = settings.displayLanguage
        self.reduceMotion = settings.reduceMotion
        self.cardSize = settings.cardSize
        self.showCardTitles = settings.showCardTitles
        self.showCardDetails = settings.showCardDetails
        self.showCardRatings = settings.showCardRatings
        self.cardRatingPosition = settings.cardRatingPosition
        self.ratingColors = settings.ratingColors
        self.ratingsEnabled = settings.ratingsEnabled
        self.ratingsImdb = settings.ratingsImdb
        self.hideEpisodeThumbs = settings.hideEpisodeThumbs
        self.hideEpisodeDescriptions = settings.hideEpisodeDescriptions
        self.watchedThreshold = settings.watchedThreshold
    }

    private enum CodingKeys: String, CodingKey {
        case colorScheme, theme, accentColor, uiFont, displayLanguage, reduceMotion
        case cardSize, showCardTitles, showCardDetails, showCardRatings, cardRatingPosition
        case ratingColors, ratingsEnabled, ratingsImdb, hideEpisodeThumbs, hideEpisodeDescriptions
        case watchedThreshold
    }

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        colorScheme = try c.decode(String.self, forKey: .colorScheme)
        theme = try c.decode(String.self, forKey: .theme)
        accentColor = try c.decode(String.self, forKey: .accentColor)
        uiFont = try c.decode(String.self, forKey: .uiFont)
        displayLanguage = try c.decode(String.self, forKey: .displayLanguage)
        reduceMotion = try c.decode(String.self, forKey: .reduceMotion)
        cardSize = try c.decode(String.self, forKey: .cardSize)
        showCardTitles = try c.decode(Bool.self, forKey: .showCardTitles)
        showCardDetails = try c.decode(Bool.self, forKey: .showCardDetails)
        showCardRatings = try c.decode(Bool.self, forKey: .showCardRatings)
        cardRatingPosition = try c.decode(String.self, forKey: .cardRatingPosition)
        ratingColors = try c.decode(Bool.self, forKey: .ratingColors)
        ratingsEnabled = try c.decode(Bool.self, forKey: .ratingsEnabled)
        ratingsImdb = try c.decodeIfPresent(Bool.self, forKey: .ratingsImdb) ?? true
        hideEpisodeThumbs = try c.decode(Bool.self, forKey: .hideEpisodeThumbs)
        hideEpisodeDescriptions = try c.decode(Bool.self, forKey: .hideEpisodeDescriptions)
        watchedThreshold = try c.decode(Int.self, forKey: .watchedThreshold)
    }

    func apply(to settings: inout PolarSettingsDocument) {
        settings.colorScheme = colorScheme
        settings.theme = theme
        settings.accentColor = accentColor
        settings.uiFont = uiFont
        settings.displayLanguage = displayLanguage
        settings.reduceMotion = reduceMotion
        settings.cardSize = cardSize
        settings.showCardTitles = showCardTitles
        settings.showCardDetails = showCardDetails
        settings.showCardRatings = showCardRatings
        settings.cardRatingPosition = cardRatingPosition
        settings.ratingColors = ratingColors
        settings.ratingsEnabled = ratingsEnabled
        settings.ratingsImdb = ratingsImdb
        settings.hideEpisodeThumbs = hideEpisodeThumbs
        settings.hideEpisodeDescriptions = hideEpisodeDescriptions
        settings.watchedThreshold = watchedThreshold
    }
}

private struct MinimalBootstrapSnapshot: Sendable {
    let indexSource: String
    let shelves: [Shelf]
    let library: [SavedTitle]
    let libraryIDs: Set<String>
    let continueWatching: [Resume]
    let continueWatchingMetaIDs: Set<String>
    let accountStatus: AccountStatusInfo
    let settings: PolarSettingsDocument?
}

private struct SecondaryBootstrapSnapshot: Sendable {
    let secretsPlace: SecretsPlace
    let watchHistory: [Resume]
    let watchHistoryMetaIDs: Set<String>
    let playlists: [PlaylistRecord]
    let downloads: [OfflineDownload]
    let downloadsStorage: DownloadsStorageSummary
    let downloadProgressByVideo: [String: Resume]
    let addons: [InstalledAddonInfo]
    let addonCatalogs: [AddonCatalogInfo]
    let trackers: [TrackerStatusInfo]
    let secretsStatus: ConfiguredSecretsInfo
}

private struct LocalStateSnapshot: Sendable {
    let indexSource: String
    let secretsPlace: SecretsPlace
    let shelves: [Shelf]
    let library: [SavedTitle]
    let libraryIDs: Set<String>
    let continueWatching: [Resume]
    let continueWatchingMetaIDs: Set<String>
    let watchHistory: [Resume]
    let watchHistoryMetaIDs: Set<String>
    let startedShowIDs: Set<String>
    let playlists: [PlaylistRecord]
    let downloads: [OfflineDownload]
    let downloadsStorage: DownloadsStorageSummary
    let downloadProgressByVideo: [String: Resume]
    let addons: [InstalledAddonInfo]
    let addonCatalogs: [AddonCatalogInfo]
    let accountStatus: AccountStatusInfo
    let trackers: [TrackerStatusInfo]
    let secretsStatus: ConfiguredSecretsInfo
    let settings: PolarSettingsDocument?
}

private struct ProgressSliceSnapshot: Sendable {
    let continueWatching: [Resume]
    let continueWatchingMetaIDs: Set<String>
    let watchHistory: [Resume]
    let watchHistoryMetaIDs: Set<String>
    let startedShowIDs: Set<String>
    let downloadProgressByVideo: [String: Resume]
}

private struct DownloadsSliceSnapshot: Sendable {
    let downloads: [OfflineDownload]
    let downloadsStorage: DownloadsStorageSummary
    let downloadProgressByVideo: [String: Resume]
}

private struct LibrarySliceSnapshot: Sendable {
    let library: [SavedTitle]
    let libraryIDs: Set<String>
    let shelves: [Shelf]
}

private struct AddonsSliceSnapshot: Sendable {
    let addons: [InstalledAddonInfo]
    let addonCatalogs: [AddonCatalogInfo]
    let shelves: [Shelf]
}

private struct SettingsSliceSnapshot: Sendable {
    let indexSource: String
    let secretsStatus: ConfiguredSecretsInfo
    let shelves: [Shelf]
    let settings: PolarSettingsDocument?
}

private struct CachedHardwareCapabilities: Sendable {
    let screen: UInt16
    let hdr: Bool
    let dolbyVision: Bool
    let hevc: Bool
    let av1: Bool
    let form: DeviceFormFactor
}

/// Cold-launch profile gate state when device-local "Choose Profile on Launch" is enabled.
public enum LaunchProfileGate: Equatable, Sendable {
    case none
    case choosing
    case resolved
}

/// Device-local cached profile roster read synchronously before Rust core bootstrap completes
/// so the startup profile picker renders pixel-ready on frame 1 beneath the launch intro.
public struct LaunchProfileRoster: Codable, Equatable, Sendable {
    public struct Entry: Codable, Equatable, Sendable, Identifiable {
        public let id: String
        public let name: String
        public let avatar: String
        public let hasPin: Bool

        public init(id: String, name: String, avatar: String, hasPin: Bool) {
            self.id = id
            self.name = name
            self.avatar = avatar
            self.hasPin = hasPin
        }
    }

    public var entries: [Entry]
    public var activeID: String?

    public init(entries: [Entry] = [], activeID: String? = nil) {
        self.entries = entries
        self.activeID = activeID
    }
}

/// Central `@Observable` application state driving the native SwiftUI iOS/iPadOS shell.
/// Keeps all mutations optimistic and delegates domain rules to `PolarClient` (Rust).
@Observable
@MainActor
public final class AppModel {
    /// Posted when `clearAllCaches()` or `resetSettings()` clears cached data so in-memory
    /// browse/hero/anime session caches clear immediately.
    public static let didClearAllCachesNotification = Notification.Name("app.getpolar.didClearAllCaches")
    /// Posted whenever active profile/account/PIN boundaries change (`selectProfile`, `deleteProfile`,
    /// `signOut`, `updateProfileLock`, sign-in) so temporary Guardian PIN management sessions revoke centrally.
    public static let didRevokeManageSessionNotification = Notification.Name("app.getpolar.didRevokeManageSession")

    public private(set) var client: PolarClient?
    public private(set) var startError: String?
    /// `true` briefly on cold start while `PolarClient` + initial local snapshot hydrate off MainActor.
    public private(set) var isBootstrapping: Bool = false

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
    public private(set) var library: [SavedTitle] = [] {
        didSet { libraryRevision &+= 1 }
    }
    /// O(1) monotonic revision bumped whenever `library` mutates.
    public private(set) var libraryRevision: Int = 0
    public private(set) var libraryIDs: Set<String> = []
    public private(set) var continueWatching: [Resume] = [] {
        didSet { continueWatchingRevision &+= 1 }
    }
    /// O(1) monotonic revision bumped whenever `continueWatching` mutates.
    public private(set) var continueWatchingRevision: Int = 0
    /// Cached O(1) lookup set of `metaId`s currently in `continueWatching`.
    public private(set) var continueWatchingMetaIDs: Set<String> = []
    public private(set) var watchHistory: [Resume] = [] {
        didSet { watchHistoryRevision &+= 1 }
    }
    /// O(1) monotonic revision bumped whenever `watchHistory` mutates.
    public private(set) var watchHistoryRevision: Int = 0
    /// O(1) monotonic revision bumped on every optimistic progress mutation AND every post-commit
    /// progress snapshot (`applyProgressSnapshot`, `applyLocalStateSnapshot(applyProgress: true)`),
    /// ensuring `TitleDetailView` refreshes episode badges after off-main `ffiQueue` SQLite commits.
    public private(set) var progressRevision: Int = 0
    /// Cached O(1) lookup set of `metaId`s currently in `watchHistory`.
    public private(set) var watchHistoryMetaIDs: Set<String> = []
    /// Cached show IDs started or watched in the active space (used for notification scope filtering).
    public private(set) var startedShowIDs: Set<String> = []
    /// Cached reactive unread notification count for Home's bell badge (episodes + download alerts).
    public private(set) var unreadNotificationCount: Int = 0
    /// Cached video IDs of offline downloads that meet or exceed `PolarWatched.threshold`.
    public private(set) var watchedDownloadVideoIDs: Set<String> = []
    public private(set) var playlists: [PlaylistRecord] = [] {
        didSet { playlistsRevision &+= 1 }
    }
    /// O(1) monotonic revision bumped whenever `playlists` mutates.
    public private(set) var playlistsRevision: Int = 0
    /// Cached display metadata for playlist entries hydrated from local stores or `client.meta`.
    public private(set) var hydratedPlaylistMeta: [String: ResolvedPlaylistItemDisplay] = [:] {
        didSet { hydratedPlaylistMetaRevision &+= 1 }
    }
    /// O(1) monotonic revision bumped whenever `hydratedPlaylistMeta` mutates.
    public private(set) var hydratedPlaylistMetaRevision: Int = 0
    public private(set) var downloads: [OfflineDownload] = [] {
        didSet { downloadsRevision &+= 1 }
    }
    /// O(1) monotonic revision bumped whenever `downloads` mutates.
    public private(set) var downloadsRevision: Int = 0
    /// Cached `videoId -> Resume` map covering all downloaded shows/movies so SwiftUI rows
    /// never invoke synchronous FFI `progressForVideo` during `body` evaluation.
    public private(set) var downloadProgressByVideo: [String: Resume] = [:] {
        didSet { downloadProgressRevision &+= 1 }
    }
    /// O(1) monotonic revision bumped whenever `downloadProgressByVideo` mutates.
    public private(set) var downloadProgressRevision: Int = 0
    public private(set) var downloadsStorage: DownloadsStorageSummary?
    public private(set) var recentNotificationEpisodes: [CalendarEntryInfo] = []
    public let localFiles: LocalFilesManager
    public let watchParty: WatchPartySession
    public let notifications: NotificationsManager
    public let pinLimiter: PinAttemptLimiter
    public private(set) var trackers: [TrackerStatusInfo] = []
    /// Narrow visual/typography/localization snapshot updated only when appearance settings change,
    /// isolating root view trees from frequently mutated playback/source settings.
    public private(set) var appearancePreferences: PolarAppearancePreferences = PolarAppearancePreferences()
    public private(set) var settings: PolarSettingsDocument = PolarSettingsDocument() {
        didSet {
            if oldValue.theme != settings.theme || oldValue.accentColor != settings.accentColor {
                PolarColors.applyAccent(settings.resolvedAccentHex)
            }
            if oldValue.uiFont != settings.uiFont {
                PolarFont.applyFontPreference(settings.uiFont)
            }
            if oldValue.watchedThreshold != settings.watchedThreshold {
                PolarWatched.threshold = Double(settings.watchedThreshold) / 100
                recomputeWatchedDownloadVideoIDs()
            }
            if oldValue.displayLanguage != settings.displayLanguage {
                PolarL10n.shared.apply(settingCode: settings.displayLanguage)
            }
            if oldValue.animeNo4k != settings.animeNo4k {
                PolarSettingsDocument.syncAnimeNo4kPreference(settings.animeNo4k, defaults: defaults)
            }
            let nextAppearance = PolarAppearancePreferences(from: settings)
            if appearancePreferences != nextAppearance {
                appearancePreferences = nextAppearance
            }
            persistLaunchAppearanceCacheIfNeeded()
        }
    }
    public private(set) var secretsStatus: ConfiguredSecretsInfo = ConfiguredSecretsInfo(
        hasTmdbKey: false,
        hasMdblistKey: false,
        hasOmdbKey: false,
        hasSeekrKey: false
    )
    public private(set) var addons: [InstalledAddonInfo] = [] {
        didSet { addonsRevision &+= 1 }
    }
    public private(set) var addonCatalogs: [AddonCatalogInfo] = [] {
        didSet { addonsRevision &+= 1 }
    }
    /// O(1) monotonic revision bumped whenever `addons` or `addonCatalogs` changes (including
    /// install, remove, enable/disable, reorder, and manifest refresh).
    public private(set) var addonsRevision: Int = 0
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
    ) {
        didSet {
            persistLaunchProfileRosterIfNeeded()
        }
    }
    /// Cold-launch profile selection gate (`.choosing` on frame 1 when enabled and signed-in roster exists).
    public private(set) var launchProfileGate: LaunchProfileGate = .none
    /// Cached roster read synchronously from `UserDefaults` so frame 1 of Startup Profile Picker never flashes empty.
    public private(set) var cachedLaunchRoster: [LaunchProfileRoster.Entry] = []
    /// Device-local preference controlling whether Polarity shows the Startup Profile Selection screen on cold launch.
    public var chooseProfileOnLaunch: Bool = false {
        didSet {
            guard oldValue != chooseProfileOnLaunch else { return }
            defaults.set(chooseProfileOnLaunch, forKey: Self.chooseProfileOnLaunchKey)
            if chooseProfileOnLaunch {
                persistLaunchProfileRosterIfNeeded()
            }
        }
    }
    public static let chooseProfileOnLaunchKey = "polarity.launch.chooseProfile"
    private static let launchProfileRosterKey = "polarity.launchProfileRoster.v1"
    @ObservationIgnored private var lastPersistedLaunchRoster: LaunchProfileRoster?
    @ObservationIgnored private var queuedDeepLinksDuringProfileGate: [URL] = []

    public private(set) var isSyncing: Bool = false
    public private(set) var lastSyncSummary: AccountSyncResult?
    public var accountError: String?
    public var lastError: String?
    /// Monotonically bumped whenever `recordLastError` sets a user-facing error, so UI observers
    /// can present toasts even when two consecutive operations fail with identical text.
    public private(set) var lastErrorNonce: UInt64 = 0

    private let defaults: UserDefaults
    private let synchronousFFI: Bool
    private let ffiQueue = DispatchQueue(label: "app.getpolar.appmodel.ffi", qos: .userInitiated)
    private let undoStash = UndoSnapshotStash()
    private let fullReloadGen = AtomicGeneration()
    private let progressGen = AtomicGeneration()
    private let downloadsGen = AtomicGeneration()
    private let libraryGen = AtomicGeneration()
    private let playlistsGen = AtomicGeneration()
    private let addonsGen = AtomicGeneration()
    private let settingsGen = AtomicGeneration()
    private let trackersGen = AtomicGeneration()
    private let eventBridge: AppEventBridge?
    private let recentKeyPrefix = "polarity.recentSearches.v1"
    private let launchAppearanceCacheKey = "polarity.launchAppearanceCache.v1"
    private var lastPersistedLaunchCache: LaunchAppearanceCache?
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
    private var lastUpcomingScheduleRefreshAt: Date = .distantPast
    private var upcomingNotificationsRefreshTask: Task<Void, Never>?
    private var isTrackingNotificationPrefs = false

    public var activeProfile: AccountProfile? {
        guard let id = accountStatus.activeProfileId else { return nil }
        return accountStatus.profiles.first { $0.id == id }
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
        self.synchronousFFI = false
        self.localFiles = LocalFilesManager(defaults: defaults)
        self.watchParty = WatchPartySession()
        self.notifications = NotificationsManager(defaults: defaults)
        self.pinLimiter = PinAttemptLimiter(defaults: defaults)
        self.recentSearches = []

        let sink = AppEventBridge()
        self.eventBridge = sink
        self.client = nil
        self.startError = nil
        self.isBootstrapping = true

        restoreLaunchAppearanceCache()
        restoreLaunchProfileGate()
        applyAppearancePreferences()
        wireNotificationRouting()
        startObservingNotificationPreferencesIfNeeded()

        let bundleConfig = BundleAccountConfig.fromMainBundle()
        let queue = ffiQueue
        let fullGen = fullReloadGen.current()
        let fullGenBox = fullReloadGen
        let progGen = progressGen.current()
        let dlGen = downloadsGen.current()
        let plGen = playlistsGen.current()
        let addGen = addonsGen.current()
        let trkGen = trackersGen.current()

        // Phase 1 (.userInteractive): open PolarClient and hydrate only the minimal Home/shell
        // slices needed to leave `isBootstrapping` immediately; defer secondary slices (downloads
        // disk walk, N× progressFor, addons, playlists, trackers, watchHistory) to Phase 2.
        queue.async(qos: .userInteractive) { [weak self] in
            do {
                let paths = try PolarClient.defaultPaths()
                let createdClient = try PolarClient(paths: paths, secrets: KeychainSecretStore(), events: sink)
                Self.configureAccount(createdClient, using: bundleConfig)
                let minimal = Self.computeMinimalBootstrapSnapshot(using: createdClient)
                Task { @MainActor [weak self] in
                    self?.completeMinimalBootstrap(client: createdClient, sink: sink, snapshot: minimal)
                }

                // Phase 2 (.utility): hydrate remaining secondary slices right behind Phase 1
                // without delaying tab-shell mount or Home's featured fetch.
                queue.async(qos: .utility) { [weak self] in
                    guard fullGenBox.current() == fullGen else { return }
                    let secondary = Self.computeSecondaryBootstrapSnapshot(using: createdClient)
                    Task { @MainActor [weak self] in
                        self?.applySecondaryBootstrapSnapshot(
                            secondary,
                            client: createdClient,
                            expectedFullGen: fullGen,
                            expectedProgressGen: progGen,
                            expectedDownloadsGen: dlGen,
                            expectedPlaylistsGen: plGen,
                            expectedAddonsGen: addGen,
                            expectedTrackersGen: trkGen
                        )
                    }
                }
            } catch {
                let redacted = CoreDiagnostics.redact(error.localizedDescription)
                Task { @MainActor [weak self] in
                    self?.failBootstrap(errorMessage: redacted)
                }
            }
        }
    }

    /// Designated initializer for tests and previews with an explicit `PolarClient`.
    public init(client: PolarClient, defaults: UserDefaults = .standard) {
        self.defaults = defaults
        self.synchronousFFI = true
        self.eventBridge = nil
        self.localFiles = LocalFilesManager(defaults: defaults)
        self.watchParty = WatchPartySession(client: client)
        self.notifications = NotificationsManager(defaults: defaults)
        self.pinLimiter = PinAttemptLimiter(defaults: defaults)
        self.recentSearches = []
        self.client = client
        self.startError = nil
        self.isBootstrapping = false
        self.chooseProfileOnLaunch = defaults.bool(forKey: Self.chooseProfileOnLaunchKey)
        wireNotificationRouting()
        startObservingNotificationPreferencesIfNeeded()
        reloadLocalStateSync()
        applyAppearancePreferences()
    }

    private func completeMinimalBootstrap(
        client createdClient: PolarClient,
        sink: AppEventBridge,
        snapshot: MinimalBootstrapSnapshot
    ) {
        SmokeDiagnostics.registerSharedClient(createdClient)
        sink.attach(self)
        watchParty.bind(client: createdClient)
        self.client = createdClient
        self.startError = nil

        if indexSource != snapshot.indexSource { indexSource = snapshot.indexSource }
        if shelves != snapshot.shelves { shelves = snapshot.shelves }
        if library != snapshot.library {
            library = snapshot.library
            libraryIDs = snapshot.libraryIDs
        }
        if continueWatching != snapshot.continueWatching {
            continueWatching = snapshot.continueWatching
        }
        if continueWatchingMetaIDs != snapshot.continueWatchingMetaIDs {
            continueWatchingMetaIDs = snapshot.continueWatchingMetaIDs
        }
        progressRevision &+= 1
        let nextStarted = continueWatchingMetaIDs.union(watchHistoryMetaIDs)
        if startedShowIDs != nextStarted {
            startedShowIDs = nextStarted
        }
        if accountStatus != snapshot.accountStatus {
            accountStatus = snapshot.accountStatus
        }
        notifications.setActiveSpace(snapshot.accountStatus.activeSpace)
        if loadedRecentSearchesSpace != snapshot.accountStatus.activeSpace {
            reloadRecentSearches(for: snapshot.accountStatus.activeSpace)
        }
        if let rawSettings = snapshot.settings {
            let nextSettings = resolvedSettingsWithScopedPrefs(rawSettings, for: snapshot.accountStatus.activeSpace)
            if settings != nextSettings {
                settings = nextSettings
            }
        }
        applyStartPageOnce()
        applyAppearancePreferences()
        recomputeUnreadNotificationCount()
        reconcileLaunchProfileGateAfterBootstrap()
        self.isBootstrapping = false

        if accountStatus.signedIn && accountStatus.configured {
            Task { [weak self] in
                await self?.syncNow()
            }
        }
    }

    private func applySecondaryBootstrapSnapshot(
        _ snapshot: SecondaryBootstrapSnapshot,
        client: PolarClient,
        expectedFullGen: UInt64,
        expectedProgressGen: UInt64,
        expectedDownloadsGen: UInt64,
        expectedPlaylistsGen: UInt64,
        expectedAddonsGen: UInt64,
        expectedTrackersGen: UInt64
    ) {
        guard fullReloadGen.current() == expectedFullGen else { return }
        var needsUnreadRefresh = false
        var needsWatchedDownloadsRefresh = false

        if secretsPlace != snapshot.secretsPlace { secretsPlace = snapshot.secretsPlace }
        if secretsStatus != snapshot.secretsStatus { secretsStatus = snapshot.secretsStatus }

        if progressGen.current() == expectedProgressGen {
            if watchHistory != snapshot.watchHistory {
                watchHistory = snapshot.watchHistory
            }
            if watchHistoryMetaIDs != snapshot.watchHistoryMetaIDs {
                watchHistoryMetaIDs = snapshot.watchHistoryMetaIDs
            }
            let nextStarted = continueWatchingMetaIDs.union(watchHistoryMetaIDs)
            if startedShowIDs != nextStarted {
                startedShowIDs = nextStarted
                needsUnreadRefresh = true
            }
            if downloadProgressByVideo != snapshot.downloadProgressByVideo {
                downloadProgressByVideo = snapshot.downloadProgressByVideo
                needsWatchedDownloadsRefresh = true
            }
            progressRevision &+= 1
        }

        if playlistsGen.current() == expectedPlaylistsGen && playlists != snapshot.playlists {
            playlists = snapshot.playlists
        }

        if downloadsGen.current() == expectedDownloadsGen {
            detectFinishedDownloads(previous: lastDownloadStates, current: snapshot.downloads, client: client)
            lastDownloadStates = Dictionary(uniqueKeysWithValues: snapshot.downloads.map { ($0.id, $0.state) })
            if downloads != snapshot.downloads {
                downloads = snapshot.downloads
                needsUnreadRefresh = true
            }
            if downloadsStorage != snapshot.downloadsStorage {
                downloadsStorage = snapshot.downloadsStorage
            }
        }

        if addonsGen.current() == expectedAddonsGen {
            if addons != snapshot.addons { addons = snapshot.addons }
            if addonCatalogs != snapshot.addonCatalogs { addonCatalogs = snapshot.addonCatalogs }
        }

        if trackersGen.current() == expectedTrackersGen && trackers != snapshot.trackers {
            trackers = snapshot.trackers
        }

        if needsWatchedDownloadsRefresh {
            recomputeWatchedDownloadVideoIDs()
        }
        if needsUnreadRefresh {
            recomputeUnreadNotificationCount()
        }
        watchParty.refreshState()
        scheduleUpcomingNotificationsRefresh()
    }

    private func failBootstrap(errorMessage: String) {
        self.client = nil
        self.startError = errorMessage
        self.isBootstrapping = false
        if launchProfileGate == .choosing {
            launchProfileGate = .none
        }
        reloadRecentSearches(for: "local")
        applyAppearancePreferences()
    }

    private func restoreLaunchAppearanceCache() {
        guard let data = defaults.data(forKey: launchAppearanceCacheKey),
              let cached = try? JSONDecoder().decode(LaunchAppearanceCache.self, from: data) else {
            return
        }
        lastPersistedLaunchCache = cached
        var restored = settings
        cached.apply(to: &restored)
        settings = restored
    }

    private func persistLaunchAppearanceCacheIfNeeded() {
        guard !synchronousFFI else { return }
        let next = LaunchAppearanceCache(from: settings)
        guard next != lastPersistedLaunchCache else { return }
        lastPersistedLaunchCache = next
        if let data = try? JSONEncoder().encode(next) {
            defaults.set(data, forKey: launchAppearanceCacheKey)
        }
    }

    private func restoreLaunchProfileGate() {
        let enabled = defaults.bool(forKey: Self.chooseProfileOnLaunchKey)
        chooseProfileOnLaunch = enabled
        guard let data = defaults.data(forKey: Self.launchProfileRosterKey),
              let roster = try? JSONDecoder().decode(LaunchProfileRoster.self, from: data) else {
            cachedLaunchRoster = []
            launchProfileGate = .none
            return
        }
        lastPersistedLaunchRoster = roster
        cachedLaunchRoster = roster.entries
        launchProfileGate = (enabled && !roster.entries.isEmpty) ? .choosing : .none
    }

    private func persistLaunchProfileRosterIfNeeded() {
        guard !synchronousFFI else { return }
        if !accountStatus.signedIn || accountStatus.profiles.isEmpty {
            if lastPersistedLaunchRoster != nil || !cachedLaunchRoster.isEmpty {
                lastPersistedLaunchRoster = nil
                cachedLaunchRoster = []
                defaults.removeObject(forKey: Self.launchProfileRosterKey)
            }
            return
        }
        let next = LaunchProfileRoster(
            entries: accountStatus.profiles.map {
                LaunchProfileRoster.Entry(id: $0.id, name: $0.name, avatar: $0.avatar, hasPin: $0.hasPin)
            },
            activeID: accountStatus.activeProfileId
        )
        guard next != lastPersistedLaunchRoster else { return }
        lastPersistedLaunchRoster = next
        cachedLaunchRoster = next.entries
        if let data = try? JSONEncoder().encode(next) {
            defaults.set(data, forKey: Self.launchProfileRosterKey)
        }
    }

    private func reconcileLaunchProfileGateAfterBootstrap() {
        guard launchProfileGate == .choosing else { return }
        if !accountStatus.signedIn || accountStatus.profiles.isEmpty {
            launchProfileGate = .none
            replayQueuedDeepLinksAfterProfileGate()
        }
    }

    /// Resolves the cold-launch profile gate once a profile has been chosen (called under cover
    /// by `ProfileSwitchCoordinator`) and replays any cold-launch deep links queued during selection.
    public func resolveLaunchProfileGate() {
        guard launchProfileGate == .choosing else { return }
        launchProfileGate = .resolved
        replayQueuedDeepLinksAfterProfileGate()
    }

    private func replayQueuedDeepLinksAfterProfileGate() {
        guard !queuedDeepLinksDuringProfileGate.isEmpty else { return }
        let queued = queuedDeepLinksDuringProfileGate
        queuedDeepLinksDuringProfileGate.removeAll()
        for url in queued {
            handleDeepLink(url)
        }
    }

    private func applyAppearancePreferences() {
        PolarColors.applyAccent(settings.resolvedAccentHex)
        PolarFont.applyFontPreference(settings.uiFont)
        PolarWatched.threshold = Double(settings.watchedThreshold) / 100
        PolarL10n.shared.apply(settingCode: settings.displayLanguage)
        PolarSettingsDocument.syncAnimeNo4kPreference(settings.animeNo4k, defaults: defaults)
        let nextAppearance = PolarAppearancePreferences(from: settings)
        if appearancePreferences != nextAppearance {
            appearancePreferences = nextAppearance
        }
        recomputeWatchedDownloadVideoIDs()
    }

    private func resolvedSettingsWithScopedPrefs(
        _ incoming: PolarSettingsDocument,
        for space: String
    ) -> PolarSettingsDocument {
        var doc = incoming
        if let persisted = PolarSettingsDocument.persistedAnimeNo4k(for: space, defaults: defaults) {
            doc.animeNo4k = doc.animeNo4k || persisted
        }
        return doc
    }

    private func postRevokeManageSession() {
        NotificationCenter.default.post(name: Self.didRevokeManageSessionNotification, object: self)
    }

    private func scheduleUpcomingNotificationsRefresh(debounce: Duration? = nil) {
        guard !synchronousFFI else { return }
        upcomingNotificationsRefreshTask?.cancel()
        upcomingNotificationsRefreshTask = Task { @MainActor [weak self] in
            if let debounce {
                try? await Task.sleep(for: debounce)
            }
            guard let self, !Task.isCancelled, !self.isSigningOut, let client = self.client else { return }
            self.notifications.syncPreferencesFromDefaults()
            await self.notifications.refreshUpcomingSchedule(using: client, startedShowIDs: self.startedShowIDs)
            self.lastUpcomingScheduleRefreshAt = Date()
        }
    }

    private func startObservingNotificationPreferencesIfNeeded() {
        guard !isTrackingNotificationPrefs else { return }
        isTrackingNotificationPrefs = true
        withObservationTracking {
            _ = notifications.episodesEnabled
            _ = notifications.seasonsEnabled
            _ = notifications.downloadsEnabled
            _ = notifications.scope
            _ = notifications.readIDs
        } onChange: { [weak self] in
            Task { @MainActor [weak self] in
                guard let self else { return }
                self.isTrackingNotificationPrefs = false
                self.recomputeUnreadNotificationCount()
                self.startObservingNotificationPreferencesIfNeeded()
            }
        }
    }

    private func recomputeUnreadNotificationCount() {
        let next = notifications.unreadCount(
            episodes: recentNotificationEpisodes,
            downloads: downloads,
            startedShowIDs: startedShowIDs
        )
        if unreadNotificationCount != next {
            unreadNotificationCount = next
        }
    }

    private func recomputeWatchedDownloadVideoIDs() {
        let threshold = Double(settings.watchedThreshold) / 100.0
        let next = Set(downloadProgressByVideo.compactMap { videoId, resume in
            resume.duration > 0 && resume.progressFraction >= threshold ? videoId : nil
        })
        if watchedDownloadVideoIDs != next {
            watchedDownloadVideoIDs = next
        }
    }

    private func syncProgressDerivedCaches() {
        let nextCWIDs = Set(continueWatching.map(\.metaId))
        if continueWatchingMetaIDs != nextCWIDs {
            continueWatchingMetaIDs = nextCWIDs
        }
        let nextHistoryIDs = Set(watchHistory.map(\.metaId))
        if watchHistoryMetaIDs != nextHistoryIDs {
            watchHistoryMetaIDs = nextHistoryIDs
        }
        let nextStarted = nextCWIDs.union(nextHistoryIDs)
        if startedShowIDs != nextStarted {
            startedShowIDs = nextStarted
            recomputeUnreadNotificationCount()
        }
        recomputeWatchedDownloadVideoIDs()
    }

    private func wireNotificationRouting() {
        notifications.onRouteTap = { [weak self] route in
            guard let self else { return }
            self.applyNotificationRoute(route)
        }
    }

    public func applyNotificationRoute(_ route: NotificationRouteInfo) {
        appliedStartPage = true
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

    private nonisolated static func configureAccount(_ client: PolarClient, using config: BundleAccountConfig) {
        if !config.supabaseURL.isEmpty && !config.supabaseKey.isEmpty {
            _ = client.configureAccount(url: config.supabaseURL, publishableKey: config.supabaseKey)
        }
        client.configureTrackers(
            config: TrackerClientConfig(
                traktClientId: config.traktClientId,
                simklClientId: config.simklClientId,
                anilistClientId: config.anilistClientId,
                malClientId: config.malClientId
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

    // MARK: - Off-Main FFI Snapshots & Atomic Application

    private nonisolated static func computeDownloadProgressMap(
        using client: PolarClient,
        metaIDs: Set<String>
    ) -> [String: Resume] {
        guard !metaIDs.isEmpty else { return [:] }
        var nextMap: [String: Resume] = [:]
        for metaId in metaIDs {
            for entry in client.progressFor(metaId: metaId) {
                nextMap[entry.videoId] = entry
            }
        }
        return nextMap
    }

    private nonisolated static func computeMinimalBootstrapSnapshot(
        using client: PolarClient
    ) -> MinimalBootstrapSnapshot {
        let indexSource = client.indexSource()
        let shelves = client.homeShelves()
        let library = client.library()
        let libraryIDs = Set(library.map(\.id))
        let continueWatching = client.continueWatching()
        let continueWatchingMetaIDs = Set(continueWatching.map(\.metaId))
        let accountStatus = client.accountStatus()
        let settings: PolarSettingsDocument? = (try? client.settingsJson()).map {
            PolarSettingsDocument.from(jsonString: $0)
        }
        return MinimalBootstrapSnapshot(
            indexSource: indexSource,
            shelves: shelves,
            library: library,
            libraryIDs: libraryIDs,
            continueWatching: continueWatching,
            continueWatchingMetaIDs: continueWatchingMetaIDs,
            accountStatus: accountStatus,
            settings: settings
        )
    }

    private nonisolated static func computeSecondaryBootstrapSnapshot(
        using client: PolarClient
    ) -> SecondaryBootstrapSnapshot {
        let secretsPlace = client.secretsPlace()
        let watchHistory = client.watchHistory()
        let watchHistoryMetaIDs = Set(watchHistory.map(\.metaId))
        let playlists = client.playlists()
        let downloads = client.downloads()
        let downloadsStorage = client.downloadsStorage()
        let downloadProgressByVideo = computeDownloadProgressMap(
            using: client,
            metaIDs: Set(downloads.map(\.metaId))
        )
        let addons = client.addons()
        let addonCatalogs = client.addonCatalogs()
        let trackers = client.trackersStatus()
        let secretsStatus = client.secretsStatus()
        return SecondaryBootstrapSnapshot(
            secretsPlace: secretsPlace,
            watchHistory: watchHistory,
            watchHistoryMetaIDs: watchHistoryMetaIDs,
            playlists: playlists,
            downloads: downloads,
            downloadsStorage: downloadsStorage,
            downloadProgressByVideo: downloadProgressByVideo,
            addons: addons,
            addonCatalogs: addonCatalogs,
            trackers: trackers,
            secretsStatus: secretsStatus
        )
    }

    private nonisolated static func computeLocalStateSnapshot(using client: PolarClient) -> LocalStateSnapshot {
        let indexSource = client.indexSource()
        let secretsPlace = client.secretsPlace()
        let shelves = client.homeShelves()
        let library = client.library()
        let libraryIDs = Set(library.map(\.id))
        let continueWatching = client.continueWatching()
        let continueWatchingMetaIDs = Set(continueWatching.map(\.metaId))
        let watchHistory = client.watchHistory()
        let watchHistoryMetaIDs = Set(watchHistory.map(\.metaId))
        let startedShowIDs = continueWatchingMetaIDs.union(watchHistoryMetaIDs)
        let playlists = client.playlists()
        let downloads = client.downloads()
        let downloadsStorage = client.downloadsStorage()
        let downloadProgressByVideo = computeDownloadProgressMap(
            using: client,
            metaIDs: Set(downloads.map(\.metaId))
        )
        let addons = client.addons()
        let addonCatalogs = client.addonCatalogs()
        let accountStatus = client.accountStatus()
        let trackers = client.trackersStatus()
        let secretsStatus = client.secretsStatus()
        let settings: PolarSettingsDocument? = (try? client.settingsJson()).map {
            PolarSettingsDocument.from(jsonString: $0)
        }
        return LocalStateSnapshot(
            indexSource: indexSource,
            secretsPlace: secretsPlace,
            shelves: shelves,
            library: library,
            libraryIDs: libraryIDs,
            continueWatching: continueWatching,
            continueWatchingMetaIDs: continueWatchingMetaIDs,
            watchHistory: watchHistory,
            watchHistoryMetaIDs: watchHistoryMetaIDs,
            startedShowIDs: startedShowIDs,
            playlists: playlists,
            downloads: downloads,
            downloadsStorage: downloadsStorage,
            downloadProgressByVideo: downloadProgressByVideo,
            addons: addons,
            addonCatalogs: addonCatalogs,
            accountStatus: accountStatus,
            trackers: trackers,
            secretsStatus: secretsStatus,
            settings: settings
        )
    }

    private nonisolated static func computeProgressSliceSnapshot(
        using client: PolarClient,
        downloadMetaIDs: Set<String>
    ) -> ProgressSliceSnapshot {
        let continueWatching = client.continueWatching()
        let continueWatchingMetaIDs = Set(continueWatching.map(\.metaId))
        let watchHistory = client.watchHistory()
        let watchHistoryMetaIDs = Set(watchHistory.map(\.metaId))
        let startedShowIDs = continueWatchingMetaIDs.union(watchHistoryMetaIDs)
        let downloadProgressByVideo = computeDownloadProgressMap(using: client, metaIDs: downloadMetaIDs)
        return ProgressSliceSnapshot(
            continueWatching: continueWatching,
            continueWatchingMetaIDs: continueWatchingMetaIDs,
            watchHistory: watchHistory,
            watchHistoryMetaIDs: watchHistoryMetaIDs,
            startedShowIDs: startedShowIDs,
            downloadProgressByVideo: downloadProgressByVideo
        )
    }

    private nonisolated static func computeDownloadsSliceSnapshot(using client: PolarClient) -> DownloadsSliceSnapshot {
        let downloads = client.downloads()
        let downloadsStorage = client.downloadsStorage()
        let downloadProgressByVideo = computeDownloadProgressMap(
            using: client,
            metaIDs: Set(downloads.map(\.metaId))
        )
        return DownloadsSliceSnapshot(
            downloads: downloads,
            downloadsStorage: downloadsStorage,
            downloadProgressByVideo: downloadProgressByVideo
        )
    }

    private nonisolated static func computeLibrarySliceSnapshot(using client: PolarClient) -> LibrarySliceSnapshot {
        let library = client.library()
        return LibrarySliceSnapshot(
            library: library,
            libraryIDs: Set(library.map(\.id)),
            shelves: client.homeShelves()
        )
    }

    private nonisolated static func computeAddonsSliceSnapshot(using client: PolarClient) -> AddonsSliceSnapshot {
        AddonsSliceSnapshot(
            addons: client.addons(),
            addonCatalogs: client.addonCatalogs(),
            shelves: client.homeShelves()
        )
    }

    private nonisolated static func computeSettingsSliceSnapshot(
        using client: PolarClient,
        includeDocument: Bool
    ) -> SettingsSliceSnapshot {
        let doc: PolarSettingsDocument? = includeDocument
            ? (try? client.settingsJson()).map { PolarSettingsDocument.from(jsonString: $0) }
            : nil
        return SettingsSliceSnapshot(
            indexSource: client.indexSource(),
            secretsStatus: client.secretsStatus(),
            shelves: client.homeShelves(),
            settings: doc
        )
    }

    private func applyLocalStateSnapshot(
        _ snapshot: LocalStateSnapshot,
        client: PolarClient,
        applyLibrary: Bool = true,
        applySettings: Bool = true,
        applyProgress: Bool = true,
        applyPlaylists: Bool = true,
        applyDownloads: Bool = true,
        applyAddons: Bool = true,
        applyTrackers: Bool = true,
        forceUnreadRefresh: Bool = false
    ) {
        var needsUnreadRefresh = forceUnreadRefresh
        var needsWatchedDownloadsRefresh = false

        if applySettings && indexSource != snapshot.indexSource { indexSource = snapshot.indexSource }
        if secretsPlace != snapshot.secretsPlace { secretsPlace = snapshot.secretsPlace }
        if applyLibrary && applyAddons && applySettings && shelves != snapshot.shelves {
            shelves = snapshot.shelves
        }

        if applyLibrary && library != snapshot.library {
            library = snapshot.library
            libraryIDs = snapshot.libraryIDs
        }

        if applyProgress {
            if continueWatching != snapshot.continueWatching {
                continueWatching = snapshot.continueWatching
            }
            if continueWatchingMetaIDs != snapshot.continueWatchingMetaIDs {
                continueWatchingMetaIDs = snapshot.continueWatchingMetaIDs
            }
            if watchHistory != snapshot.watchHistory {
                watchHistory = snapshot.watchHistory
            }
            if watchHistoryMetaIDs != snapshot.watchHistoryMetaIDs {
                watchHistoryMetaIDs = snapshot.watchHistoryMetaIDs
            }
            if startedShowIDs != snapshot.startedShowIDs {
                startedShowIDs = snapshot.startedShowIDs
                needsUnreadRefresh = true
            }
            progressRevision &+= 1
        }

        if applyPlaylists && playlists != snapshot.playlists { playlists = snapshot.playlists }

        if applyDownloads {
            detectFinishedDownloads(previous: lastDownloadStates, current: snapshot.downloads, client: client)
            lastDownloadStates = Dictionary(uniqueKeysWithValues: snapshot.downloads.map { ($0.id, $0.state) })
            if downloads != snapshot.downloads {
                downloads = snapshot.downloads
                needsUnreadRefresh = true
            }
            if downloadsStorage != snapshot.downloadsStorage { downloadsStorage = snapshot.downloadsStorage }
        }

        if applyProgress && downloadProgressByVideo != snapshot.downloadProgressByVideo {
            downloadProgressByVideo = snapshot.downloadProgressByVideo
            needsWatchedDownloadsRefresh = true
        }

        if applyAddons {
            if addons != snapshot.addons { addons = snapshot.addons }
            if addonCatalogs != snapshot.addonCatalogs { addonCatalogs = snapshot.addonCatalogs }
        }

        let previousSpace = accountStatus.activeSpace
        if accountStatus != snapshot.accountStatus { accountStatus = snapshot.accountStatus }
        if notifications.activeSpace != snapshot.accountStatus.activeSpace {
            notifications.setActiveSpace(snapshot.accountStatus.activeSpace)
            needsUnreadRefresh = true
        }
        if loadedRecentSearchesSpace != snapshot.accountStatus.activeSpace {
            reloadRecentSearches(for: snapshot.accountStatus.activeSpace)
        }

        if applyTrackers && trackers != snapshot.trackers { trackers = snapshot.trackers }
        if applySettings && secretsStatus != snapshot.secretsStatus { secretsStatus = snapshot.secretsStatus }

        if applySettings, let rawSettings = snapshot.settings {
            let nextSettings = resolvedSettingsWithScopedPrefs(rawSettings, for: snapshot.accountStatus.activeSpace)
            if settings != nextSettings {
                settings = nextSettings
                needsWatchedDownloadsRefresh = true
            } else if previousSpace != snapshot.accountStatus.activeSpace {
                PolarSettingsDocument.syncAnimeNo4kPreference(settings.animeNo4k, defaults: defaults)
            }
        }

        if needsWatchedDownloadsRefresh {
            recomputeWatchedDownloadVideoIDs()
        }
        if needsUnreadRefresh {
            recomputeUnreadNotificationCount()
        }

        applyStartPageOnce()
        watchParty.refreshState()
    }

    private func applyProgressSnapshot(_ snapshot: ProgressSliceSnapshot) {
        var needsUnreadRefresh = false
        if continueWatching != snapshot.continueWatching {
            continueWatching = snapshot.continueWatching
        }
        if continueWatchingMetaIDs != snapshot.continueWatchingMetaIDs {
            continueWatchingMetaIDs = snapshot.continueWatchingMetaIDs
        }
        if watchHistory != snapshot.watchHistory {
            watchHistory = snapshot.watchHistory
        }
        if watchHistoryMetaIDs != snapshot.watchHistoryMetaIDs {
            watchHistoryMetaIDs = snapshot.watchHistoryMetaIDs
        }
        if startedShowIDs != snapshot.startedShowIDs {
            startedShowIDs = snapshot.startedShowIDs
            needsUnreadRefresh = true
        }
        if downloadProgressByVideo != snapshot.downloadProgressByVideo {
            downloadProgressByVideo = snapshot.downloadProgressByVideo
            recomputeWatchedDownloadVideoIDs()
        }
        if needsUnreadRefresh {
            recomputeUnreadNotificationCount()
        }
        progressRevision &+= 1
    }

    private func applyDownloadsSnapshot(_ snapshot: DownloadsSliceSnapshot, client: PolarClient) {
        detectFinishedDownloads(previous: lastDownloadStates, current: snapshot.downloads, client: client)
        lastDownloadStates = Dictionary(uniqueKeysWithValues: snapshot.downloads.map { ($0.id, $0.state) })
        if downloads != snapshot.downloads {
            downloads = snapshot.downloads
            recomputeUnreadNotificationCount()
        }
        if downloadsStorage != snapshot.downloadsStorage {
            downloadsStorage = snapshot.downloadsStorage
        }
        if downloadProgressByVideo != snapshot.downloadProgressByVideo {
            downloadProgressByVideo = snapshot.downloadProgressByVideo
            recomputeWatchedDownloadVideoIDs()
        }
    }

    private func applyLibrarySnapshot(_ snapshot: LibrarySliceSnapshot) {
        var changed = false
        if library != snapshot.library {
            library = snapshot.library
            libraryIDs = snapshot.libraryIDs
            changed = true
        }
        if shelves != snapshot.shelves {
            shelves = snapshot.shelves
        }
        if changed {
            scheduleUpcomingNotificationsRefresh(debounce: .seconds(1))
        }
    }

    private func applyAddonsSnapshot(_ snapshot: AddonsSliceSnapshot) {
        if addons != snapshot.addons { addons = snapshot.addons }
        if addonCatalogs != snapshot.addonCatalogs { addonCatalogs = snapshot.addonCatalogs }
        if shelves != snapshot.shelves { shelves = snapshot.shelves }
    }

    private func applySettingsSnapshot(_ snapshot: SettingsSliceSnapshot) {
        if indexSource != snapshot.indexSource { indexSource = snapshot.indexSource }
        if secretsStatus != snapshot.secretsStatus { secretsStatus = snapshot.secretsStatus }
        if shelves != snapshot.shelves { shelves = snapshot.shelves }
        if let rawSettings = snapshot.settings {
            let nextSettings = resolvedSettingsWithScopedPrefs(rawSettings, for: accountStatus.activeSpace)
            if settings != nextSettings {
                settings = nextSettings
            }
        }
    }

    private func reloadLocalStateSync() {
        guard let client else { return }
        let snapshot = Self.computeLocalStateSnapshot(using: client)
        applyLocalStateSnapshot(snapshot, client: client, forceUnreadRefresh: true)
    }

    public func reloadLocalState() {
        guard let client else { return }
        if synchronousFFI {
            reloadLocalStateSync()
            return
        }
        let gen = fullReloadGen.next()
        let fullGenBox = fullReloadGen
        let libGen = libraryGen.current()
        let setGen = settingsGen.current()
        let progGen = progressGen.current()
        let plGen = playlistsGen.current()
        let dlGen = downloadsGen.current()
        let addGen = addonsGen.current()
        let trkGen = trackersGen.current()
        ffiQueue.async { [weak self] in
            guard fullGenBox.current() == gen else { return }
            let snapshot = Self.computeLocalStateSnapshot(using: client)
            Task { @MainActor [weak self] in
                guard let self, self.fullReloadGen.current() == gen else { return }
                self.applyLocalStateSnapshot(
                    snapshot,
                    client: client,
                    applyLibrary: self.libraryGen.current() == libGen,
                    applySettings: self.settingsGen.current() == setGen,
                    applyProgress: self.progressGen.current() == progGen,
                    applyPlaylists: self.playlistsGen.current() == plGen,
                    applyDownloads: self.downloadsGen.current() == dlGen,
                    applyAddons: self.addonsGen.current() == addGen,
                    applyTrackers: self.trackersGen.current() == trkGen
                )
            }
        }
    }

    public func reloadLocalStateAsync() async {
        guard let client else { return }
        if synchronousFFI {
            reloadLocalStateSync()
            return
        }
        let gen = fullReloadGen.next()
        let fullGenBox = fullReloadGen
        let libGen = libraryGen.current()
        let setGen = settingsGen.current()
        let progGen = progressGen.current()
        let plGen = playlistsGen.current()
        let dlGen = downloadsGen.current()
        let addGen = addonsGen.current()
        let trkGen = trackersGen.current()
        let snapshot: LocalStateSnapshot? = await withCheckedContinuation { continuation in
            ffiQueue.async {
                guard fullGenBox.current() == gen else {
                    continuation.resume(returning: nil)
                    return
                }
                let snap = Self.computeLocalStateSnapshot(using: client)
                continuation.resume(returning: snap)
            }
        }
        guard let snapshot, fullReloadGen.current() == gen else { return }
        applyLocalStateSnapshot(
            snapshot,
            client: client,
            applyLibrary: libraryGen.current() == libGen,
            applySettings: settingsGen.current() == setGen,
            applyProgress: progressGen.current() == progGen,
            applyPlaylists: playlistsGen.current() == plGen,
            applyDownloads: downloadsGen.current() == dlGen,
            applyAddons: addonsGen.current() == addGen,
            applyTrackers: trackersGen.current() == trkGen
        )
    }

    private func reloadProgressSliceSync() {
        guard let client else { return }
        let snapshot = Self.computeProgressSliceSnapshot(using: client, downloadMetaIDs: Set(downloads.map(\.metaId)))
        applyProgressSnapshot(snapshot)
    }

    private func reloadProgressSlice() {
        guard let client else { return }
        if synchronousFFI {
            reloadProgressSliceSync()
            return
        }
        let gen = progressGen.next()
        let progGenBox = progressGen
        let downloadMetaIDs = Set(downloads.map(\.metaId))
        ffiQueue.async { [weak self] in
            guard progGenBox.current() == gen else { return }
            let snapshot = Self.computeProgressSliceSnapshot(using: client, downloadMetaIDs: downloadMetaIDs)
            Task { @MainActor [weak self] in
                guard let self, self.progressGen.current() == gen else { return }
                self.applyProgressSnapshot(snapshot)
            }
        }
    }

    private func reloadDownloadsSliceSync() {
        guard let client else { return }
        let snapshot = Self.computeDownloadsSliceSnapshot(using: client)
        applyDownloadsSnapshot(snapshot, client: client)
    }

    private func reloadDownloadsSlice() {
        guard let client else { return }
        if synchronousFFI {
            reloadDownloadsSliceSync()
            return
        }
        let gen = downloadsGen.next()
        let dlGenBox = downloadsGen
        ffiQueue.async { [weak self] in
            guard dlGenBox.current() == gen else { return }
            let snapshot = Self.computeDownloadsSliceSnapshot(using: client)
            Task { @MainActor [weak self] in
                guard let self, self.downloadsGen.current() == gen else { return }
                self.applyDownloadsSnapshot(snapshot, client: client)
            }
        }
    }

    private func reloadLibrarySliceSync() {
        guard let client else { return }
        let snapshot = Self.computeLibrarySliceSnapshot(using: client)
        applyLibrarySnapshot(snapshot)
    }

    private func reloadLibrarySlice() {
        guard let client else { return }
        if synchronousFFI {
            reloadLibrarySliceSync()
            return
        }
        let gen = libraryGen.next()
        let libGenBox = libraryGen
        ffiQueue.async { [weak self] in
            guard libGenBox.current() == gen else { return }
            let snapshot = Self.computeLibrarySliceSnapshot(using: client)
            Task { @MainActor [weak self] in
                guard let self, self.libraryGen.current() == gen else { return }
                self.applyLibrarySnapshot(snapshot)
            }
        }
    }

    private func reloadPlaylistsSlice() {
        guard let client else { return }
        if synchronousFFI {
            let nextPlaylists = client.playlists()
            if playlists != nextPlaylists { playlists = nextPlaylists }
            return
        }
        let gen = playlistsGen.next()
        let plGenBox = playlistsGen
        ffiQueue.async { [weak self] in
            guard plGenBox.current() == gen else { return }
            let nextPlaylists = client.playlists()
            Task { @MainActor [weak self] in
                guard let self, self.playlistsGen.current() == gen else { return }
                if self.playlists != nextPlaylists { self.playlists = nextPlaylists }
            }
        }
    }

    private func reloadAddonsSlice() {
        guard let client else { return }
        if synchronousFFI {
            let snapshot = Self.computeAddonsSliceSnapshot(using: client)
            applyAddonsSnapshot(snapshot)
            return
        }
        let gen = addonsGen.next()
        let addGenBox = addonsGen
        ffiQueue.async { [weak self] in
            guard addGenBox.current() == gen else { return }
            let snapshot = Self.computeAddonsSliceSnapshot(using: client)
            Task { @MainActor [weak self] in
                guard let self, self.addonsGen.current() == gen else { return }
                self.applyAddonsSnapshot(snapshot)
            }
        }
    }

    private func reloadAddonsSliceAsync() async {
        guard let client else { return }
        if synchronousFFI {
            let snapshot = Self.computeAddonsSliceSnapshot(using: client)
            applyAddonsSnapshot(snapshot)
            return
        }
        let gen = addonsGen.next()
        let addGenBox = addonsGen
        let snapshot: AddonsSliceSnapshot? = await withCheckedContinuation { continuation in
            ffiQueue.async {
                guard addGenBox.current() == gen else {
                    continuation.resume(returning: nil)
                    return
                }
                continuation.resume(returning: Self.computeAddonsSliceSnapshot(using: client))
            }
        }
        guard let snapshot, addonsGen.current() == gen else { return }
        applyAddonsSnapshot(snapshot)
    }

    private func reloadSettingsSlice() {
        guard let client else { return }
        if synchronousFFI {
            let snapshot = Self.computeSettingsSliceSnapshot(using: client, includeDocument: true)
            applySettingsSnapshot(snapshot)
            return
        }
        let gen = settingsGen.next()
        let setGenBox = settingsGen
        ffiQueue.async { [weak self] in
            guard setGenBox.current() == gen else { return }
            let snapshot = Self.computeSettingsSliceSnapshot(using: client, includeDocument: true)
            Task { @MainActor [weak self] in
                guard let self, self.settingsGen.current() == gen else { return }
                self.applySettingsSnapshot(snapshot)
            }
        }
    }

    private func reloadTrackersSlice() {
        guard let client else { return }
        if synchronousFFI {
            let nextTrackers = client.trackersStatus()
            if trackers != nextTrackers { trackers = nextTrackers }
            return
        }
        let gen = trackersGen.next()
        let trkGenBox = trackersGen
        ffiQueue.async { [weak self] in
            guard trkGenBox.current() == gen else { return }
            let nextTrackers = client.trackersStatus()
            Task { @MainActor [weak self] in
                guard let self, self.trackersGen.current() == gen else { return }
                if self.trackers != nextTrackers { self.trackers = nextTrackers }
            }
        }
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
        recomputeUnreadNotificationCount()
        lastNotificationInboxRefreshAt = Date()
    }

    /// Foreground lifecycle hook for `.active`: runs throttled account sync, refreshes Watch Party
    /// socket state, and updates notification badge counts when stale.
    public func handleSceneDidBecomeActive() {
        watchParty.handleForeground()
        notifications.syncPreferencesFromDefaults()
        recomputeUnreadNotificationCount()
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
        if now.timeIntervalSince(lastUpcomingScheduleRefreshAt) >= 60 {
            scheduleUpcomingNotificationsRefresh()
        }
    }

    /// Background lifecycle hook for `.background`: flushes pending debounced settings & Rust store,
    /// triggers immediate sync if one was queued, and marks Watch Party away if not playing audio.
    public func handleSceneDidEnterBackground(isPlayingAudio: Bool = false) {
        flushPendingSettingsWrite()
        if let client {
            if synchronousFFI {
                try? client.flush()
            } else {
                ffiQueue.async {
                    try? client.flush()
                }
            }
        }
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
        PolarSettingsDocument.persistAnimeNo4k(next.animeNo4k, for: accountStatus.activeSpace, defaults: defaults)
        settings = next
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
        PolarSettingsDocument.persistAnimeNo4k(next.animeNo4k, for: accountStatus.activeSpace, defaults: defaults)
        settings = next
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
        if synchronousFFI {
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
            return
        }

        let gen = settingsGen.next()
        let setGenBox = settingsGen
        let bridge = eventBridge
        ffiQueue.async { [weak self] in
            do {
                let existing = (try? client.settingsJson()) ?? "{}"
                let merged = try next.mergedJSON(into: existing, secretOverrides: secretOverrides)
                bridge?.beginSuppressing([.settings])
                do {
                    try client.updateSettingsJson(json: merged)
                    try? client.flush()
                } catch {
                    bridge?.endSuppressing([.settings])
                    throw error
                }
                bridge?.endSuppressing([.settings])
                guard setGenBox.current() == gen else { return }
                let snapshot = Self.computeSettingsSliceSnapshot(using: client, includeDocument: false)
                Task { @MainActor [weak self] in
                    guard let self, self.settingsGen.current() == gen else { return }
                    self.applySettingsSnapshot(snapshot)
                }
            } catch {
                let message = error.localizedDescription
                Task { @MainActor [weak self] in
                    self?.recordLastError(message)
                }
            }
        }
        scheduleBackgroundSync()
    }

    private nonisolated static func mergeJSONObject(
        patch: [String: Any],
        into base: inout [String: Any]
    ) {
        for (key, value) in patch {
            if let nestedPatch = value as? [String: Any],
               var existingNested = base[key] as? [String: Any] {
                mergeJSONObject(patch: nestedPatch, into: &existingNested)
                base[key] = existingNested
            } else {
                base[key] = value
            }
        }
    }

    /// Serializes a raw JSON object patch (e.g. `tmdbModules`) onto `ffiQueue` directly behind any
    /// queued `saveSettings` writes, reloads `settings` & `indexSource` cleanly, and returns a
    /// redacted error message on failure or `nil` on success.
    public func patchRawSettingsObjectAsync(_ jsonPatchData: Data) async -> String? {
        flushPendingSettingsWrite()
        lastError = nil
        guard let client else {
            let message = "Core is unavailable."
            recordLastError(message)
            return message
        }
        let clearsBrowseCaches: Bool
        do {
            guard let parsedPatch = try JSONSerialization.jsonObject(with: jsonPatchData) as? [String: Any] else {
                let message = "Invalid settings update payload."
                recordLastError(message)
                return message
            }
            clearsBrowseCaches = parsedPatch["tmdbModules"] != nil
            if synchronousFFI {
                let existing = (try? client.settingsJson()) ?? "{}"
                var raw = (try? JSONSerialization.jsonObject(with: Data(existing.utf8)) as? [String: Any]) ?? [:]
                Self.mergeJSONObject(patch: parsedPatch, into: &raw)
                let mergedData = try JSONSerialization.data(withJSONObject: raw, options: [])
                let merged = String(decoding: mergedData, as: UTF8.self)
                try withBatchedLocalReload(suppressing: [.settings]) {
                    try client.updateSettingsJson(json: merged)
                    try? client.flush()
                }
                let snapshot = Self.computeSettingsSliceSnapshot(using: client, includeDocument: true)
                applySettingsSnapshot(snapshot)
                if clearsBrowseCaches {
                    NotificationCenter.default.post(name: Self.didClearAllCachesNotification, object: self)
                }
                scheduleBackgroundSync()
                return nil
            }
        } catch {
            let redacted = CoreDiagnostics.redact(error.localizedDescription)
            recordLastError(redacted)
            return redacted
        }

        let gen = settingsGen.next()
        let setGenBox = settingsGen
        let bridge = eventBridge
        let result: (errorMessage: String?, snapshot: SettingsSliceSnapshot?) = await withCheckedContinuation { continuation in
            ffiQueue.async {
                var errorMessage: String?
                bridge?.beginSuppressing([.settings])
                do {
                    let existing = (try? client.settingsJson()) ?? "{}"
                    var raw = (try? JSONSerialization.jsonObject(with: Data(existing.utf8)) as? [String: Any]) ?? [:]
                    guard let patch = try JSONSerialization.jsonObject(with: jsonPatchData) as? [String: Any] else {
                        throw CoreError.Unsupported(message: "Invalid settings update payload.")
                    }
                    Self.mergeJSONObject(patch: patch, into: &raw)
                    let mergedData = try JSONSerialization.data(withJSONObject: raw, options: [])
                    let merged = String(decoding: mergedData, as: UTF8.self)
                    try client.updateSettingsJson(json: merged)
                    try? client.flush()
                } catch {
                    errorMessage = error.localizedDescription
                }
                bridge?.endSuppressing([.settings])
                let snapshot: SettingsSliceSnapshot? = setGenBox.current() == gen
                    ? Self.computeSettingsSliceSnapshot(using: client, includeDocument: true)
                    : nil
                continuation.resume(returning: (errorMessage, snapshot))
            }
        }
        if let snapshot = result.snapshot, settingsGen.current() == gen {
            applySettingsSnapshot(snapshot)
        }
        if let errorMessage = result.errorMessage {
            let redacted = CoreDiagnostics.redact(errorMessage)
            recordLastError(redacted)
            return redacted
        }
        if clearsBrowseCaches {
            NotificationCenter.default.post(name: Self.didClearAllCachesNotification, object: self)
        }
        scheduleBackgroundSync()
        return nil
    }

    /// Removes a single API key (`tmdbKey`, `mdblistKey`, `omdbKey`, `seekrKey`) from Settings and Keychain.
    public func clearSecretKey(_ key: String) {
        saveSettings(settings, secretOverrides: [key: nil])
    }

    /// Resets all preferences back to Polarity iOS defaults, optionally keeping Keychain API keys.
    public func resetSettings(keepSecrets: Bool = true) {
        debouncedSettingsTask?.cancel()
        debouncedSettingsTask = nil
        pendingDebouncedSettings = nil
        lastError = nil
        guard let client else { return }

        let iosDefaults = PolarSettingsDocument()
        PolarSettingsDocument.persistAnimeNo4k(false, for: accountStatus.activeSpace, defaults: defaults)

        if synchronousFFI {
            do {
                try withBatchedLocalReload(suppressing: [.settings, .addons]) {
                    try client.resetSettings(keepSecrets: keepSecrets)
                    let existing = (try? client.settingsJson()) ?? "{}"
                    let merged = try iosDefaults.mergedJSON(into: existing)
                    try client.updateSettingsJson(json: merged)
                    try? client.flush()
                }
                reloadLocalStateSync()
                NotificationCenter.default.post(name: Self.didClearAllCachesNotification, object: self)
                scheduleBackgroundSync()
            } catch {
                recordLastError(error.localizedDescription)
            }
            return
        }

        settings = iosDefaults
        let setGen = settingsGen.next()
        let addGen = addonsGen.next()
        let fullGen = fullReloadGen.next()
        let fullGenBox = fullReloadGen
        let libGen = libraryGen.current()
        let progGen = progressGen.current()
        let plGen = playlistsGen.current()
        let dlGen = downloadsGen.current()
        let trkGen = trackersGen.current()
        let bridge = eventBridge
        ffiQueue.async { [weak self] in
            do {
                bridge?.beginSuppressing([.settings, .addons])
                do {
                    try client.resetSettings(keepSecrets: keepSecrets)
                    let existing = (try? client.settingsJson()) ?? "{}"
                    let merged = try iosDefaults.mergedJSON(into: existing)
                    try client.updateSettingsJson(json: merged)
                    try? client.flush()
                } catch {
                    bridge?.endSuppressing([.settings, .addons])
                    throw error
                }
                bridge?.endSuppressing([.settings, .addons])
                guard fullGenBox.current() == fullGen else { return }
                let snapshot = Self.computeLocalStateSnapshot(using: client)
                Task { @MainActor [weak self] in
                    guard let self, self.fullReloadGen.current() == fullGen else { return }
                    self.applyLocalStateSnapshot(
                        snapshot,
                        client: client,
                        applyLibrary: self.libraryGen.current() == libGen,
                        applySettings: self.settingsGen.current() == setGen,
                        applyProgress: self.progressGen.current() == progGen,
                        applyPlaylists: self.playlistsGen.current() == plGen,
                        applyDownloads: self.downloadsGen.current() == dlGen,
                        applyAddons: self.addonsGen.current() == addGen,
                        applyTrackers: self.trackersGen.current() == trkGen
                    )
                    NotificationCenter.default.post(name: Self.didClearAllCachesNotification, object: self)
                }
            } catch {
                let message = error.localizedDescription
                Task { @MainActor [weak self] in
                    self?.recordLastError(message)
                }
            }
        }
        scheduleBackgroundSync()
    }

    private func drainFFIQueue() async {
        guard !synchronousFFI else { return }
        let queue = ffiQueue
        await withCheckedContinuation { (continuation: CheckedContinuation<Void, Never>) in
            queue.async {
                continuation.resume()
            }
        }
    }

    private func commitAddonsMutationOffMain(
        client: PolarClient,
        operation: @escaping @Sendable (PolarClient) throws -> Void
    ) {
        let gen = addonsGen.next()
        let addGenBox = addonsGen
        let bridge = eventBridge
        ffiQueue.async { [weak self] in
            var errorMessage: String?
            bridge?.beginSuppressing([.addons])
            do {
                try operation(client)
                try? client.flush()
            } catch {
                errorMessage = error.localizedDescription
            }
            bridge?.endSuppressing([.addons])

            guard addGenBox.current() == gen else {
                if let errorMessage {
                    Task { @MainActor [weak self] in
                        self?.recordLastError(errorMessage)
                    }
                }
                return
            }
            let snapshot = Self.computeAddonsSliceSnapshot(using: client)
            Task { @MainActor [weak self] in
                guard let self else { return }
                if let errorMessage {
                    self.recordLastError(errorMessage)
                }
                if self.addonsGen.current() == gen {
                    self.applyAddonsSnapshot(snapshot)
                }
            }
        }
    }

    public func setAddonDisabled(manifestUrl: String, disabled: Bool) {
        lastError = nil
        guard let client else { return }
        if let idx = addons.firstIndex(where: { $0.manifestUrl == manifestUrl }), addons[idx].disabled != disabled {
            var next = addons
            next[idx].disabled = disabled
            addons = next
        }
        if synchronousFFI {
            do {
                _ = try withBatchedLocalReload(suppressing: [.addons]) {
                    try client.addonSetDisabled(manifestUrl: manifestUrl, disabled: disabled)
                }
                reloadAddonsSlice()
                scheduleBackgroundSync()
            } catch {
                recordLastError(error.localizedDescription)
                reloadAddonsSlice()
            }
            return
        }
        commitAddonsMutationOffMain(client: client) { client in
            _ = try client.addonSetDisabled(manifestUrl: manifestUrl, disabled: disabled)
        }
        scheduleBackgroundSync()
    }

    /// Async add-on enable/disable returning a redacted error string on FFI failure or `nil` on success,
    /// updating optimistic state immediately and reverting to ground-truth Rust state on failure.
    public func setAddonDisabledAsync(_ id: String, disabled: Bool) async -> String? {
        lastError = nil
        guard let client else {
            let message = "Core is unavailable."
            recordLastError(message)
            return message
        }
        if let idx = addons.firstIndex(where: { $0.manifestUrl == id }), addons[idx].disabled != disabled {
            var next = addons
            next[idx].disabled = disabled
            addons = next
        }
        if synchronousFFI {
            do {
                _ = try withBatchedLocalReload(suppressing: [.addons]) {
                    try client.addonSetDisabled(manifestUrl: id, disabled: disabled)
                }
                reloadAddonsSlice()
                scheduleBackgroundSync()
                return nil
            } catch {
                let redacted = CoreDiagnostics.redact(error.localizedDescription)
                recordLastError(redacted)
                reloadAddonsSlice()
                return redacted
            }
        }

        let gen = addonsGen.next()
        let addGenBox = addonsGen
        let bridge = eventBridge
        let result: (errorMessage: String?, snapshot: AddonsSliceSnapshot?) = await withCheckedContinuation { continuation in
            ffiQueue.async {
                var errorMessage: String?
                bridge?.beginSuppressing([.addons])
                do {
                    _ = try client.addonSetDisabled(manifestUrl: id, disabled: disabled)
                    try? client.flush()
                } catch {
                    errorMessage = error.localizedDescription
                }
                bridge?.endSuppressing([.addons])
                let snapshot: AddonsSliceSnapshot? = addGenBox.current() == gen
                    ? Self.computeAddonsSliceSnapshot(using: client)
                    : nil
                continuation.resume(returning: (errorMessage, snapshot))
            }
        }
        if let snapshot = result.snapshot, addonsGen.current() == gen {
            applyAddonsSnapshot(snapshot)
        }
        if let errorMessage = result.errorMessage {
            let redacted = CoreDiagnostics.redact(errorMessage)
            recordLastError(redacted)
            return redacted
        }
        scheduleBackgroundSync()
        return nil
    }

    public func removeAddon(manifestUrl: String) {
        lastError = nil
        guard let client else { return }
        addons.removeAll { $0.manifestUrl == manifestUrl }
        addonCatalogs.removeAll { $0.manifestUrl == manifestUrl }
        if synchronousFFI {
            do {
                _ = try withBatchedLocalReload(suppressing: [.addons]) {
                    try client.addonRemove(manifestUrl: manifestUrl)
                }
                reloadAddonsSlice()
                scheduleBackgroundSync()
            } catch {
                recordLastError(error.localizedDescription)
                reloadAddonsSlice()
            }
            return
        }
        commitAddonsMutationOffMain(client: client) { client in
            _ = try client.addonRemove(manifestUrl: manifestUrl)
        }
        scheduleBackgroundSync()
    }

    /// Async add-on removal returning a redacted error string on FFI failure or `nil` on success,
    /// updating optimistic state immediately and reverting to ground-truth Rust state on failure.
    public func removeAddonAsync(_ id: String) async -> String? {
        lastError = nil
        guard let client else {
            let message = "Core is unavailable."
            recordLastError(message)
            return message
        }
        addons.removeAll { $0.manifestUrl == id }
        addonCatalogs.removeAll { $0.manifestUrl == id }
        if synchronousFFI {
            do {
                _ = try withBatchedLocalReload(suppressing: [.addons]) {
                    try client.addonRemove(manifestUrl: id)
                }
                reloadAddonsSlice()
                scheduleBackgroundSync()
                return nil
            } catch {
                let redacted = CoreDiagnostics.redact(error.localizedDescription)
                recordLastError(redacted)
                reloadAddonsSlice()
                return redacted
            }
        }

        let gen = addonsGen.next()
        let addGenBox = addonsGen
        let bridge = eventBridge
        let result: (errorMessage: String?, snapshot: AddonsSliceSnapshot?) = await withCheckedContinuation { continuation in
            ffiQueue.async {
                var errorMessage: String?
                bridge?.beginSuppressing([.addons])
                do {
                    _ = try client.addonRemove(manifestUrl: id)
                    try? client.flush()
                } catch {
                    errorMessage = error.localizedDescription
                }
                bridge?.endSuppressing([.addons])
                let snapshot: AddonsSliceSnapshot? = addGenBox.current() == gen
                    ? Self.computeAddonsSliceSnapshot(using: client)
                    : nil
                continuation.resume(returning: (errorMessage, snapshot))
            }
        }
        if let snapshot = result.snapshot, addonsGen.current() == gen {
            applyAddonsSnapshot(snapshot)
        }
        if let errorMessage = result.errorMessage {
            let redacted = CoreDiagnostics.redact(errorMessage)
            recordLastError(redacted)
            return redacted
        }
        scheduleBackgroundSync()
        return nil
    }

    public func moveAddon(from: Int, to: Int) {
        lastError = nil
        guard let client, from >= 0, to >= 0 else { return }
        if from < addons.count, to < addons.count, from != to {
            var next = addons
            let moved = next.remove(at: from)
            next.insert(moved, at: to)
            addons = next
        }
        if synchronousFFI {
            do {
                _ = try withBatchedLocalReload(suppressing: [.addons]) {
                    try client.addonMove(from: UInt32(from), to: UInt32(to))
                }
                reloadAddonsSlice()
                scheduleBackgroundSync()
            } catch {
                recordLastError(error.localizedDescription)
                reloadAddonsSlice()
            }
            return
        }
        let fromIdx = UInt32(from)
        let toIdx = UInt32(to)
        commitAddonsMutationOffMain(client: client) { client in
            _ = try client.addonMove(from: fromIdx, to: toIdx)
        }
        scheduleBackgroundSync()
    }

    @discardableResult
    public func refreshAddon(manifestUrl: String) async throws -> InstalledAddonInfo {
        lastError = nil
        guard let client else { throw CoreError.Unsupported(message: "Core is unavailable.") }
        let refreshed = try await client.addonRefresh(manifestUrl: manifestUrl)
        await reloadAddonsSliceAsync()
        addonsRevision &+= 1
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
        let freed = client?.clearCache() ?? 0
        NotificationCenter.default.post(name: Self.didClearAllCachesNotification, object: self)
        return freed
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
        if synchronousFFI {
            do {
                let confirmed = try withBatchedLocalReload(suppressing: [.library]) {
                    try client.toggleLibrary(item: card.asSavedTitle)
                }
                if confirmed != nextSaved {
                    reloadLibrarySliceSync()
                }
                scheduleBackgroundSync()
                return confirmed
            } catch {
                recordLastError(error.localizedDescription)
                reloadLibrarySliceSync()
                return wasSaved
            }
        }

        let gen = libraryGen.next()
        let savedItem = card.asSavedTitle
        let bridge = eventBridge
        ffiQueue.async { [weak self] in
            do {
                bridge?.beginSuppressing([.library])
                let confirmed: Bool
                do {
                    confirmed = try client.toggleLibrary(item: savedItem)
                    try? client.flush()
                } catch {
                    bridge?.endSuppressing([.library])
                    throw error
                }
                bridge?.endSuppressing([.library])
                if confirmed != nextSaved {
                    let snapshot = Self.computeLibrarySliceSnapshot(using: client)
                    Task { @MainActor [weak self] in
                        guard let self, self.libraryGen.current() == gen else { return }
                        self.applyLibrarySnapshot(snapshot)
                    }
                }
            } catch {
                let message = error.localizedDescription
                let snapshot = Self.computeLibrarySliceSnapshot(using: client)
                Task { @MainActor [weak self] in
                    guard let self else { return }
                    self.recordLastError(message)
                    if self.libraryGen.current() == gen {
                        self.applyLibrarySnapshot(snapshot)
                    }
                }
            }
        }
        scheduleBackgroundSync()
        scheduleUpcomingNotificationsRefresh(debounce: .seconds(1))
        return nextSaved
    }

    // MARK: - Accounts, Multi-Profile & Sync

    @discardableResult
    public func configureAccount(url: String, publishableKey: String) -> Bool {
        guard let client else { return false }
        let ok = client.configureAccount(url: url, publishableKey: publishableKey)
        if ok {
            var next = accountStatus
            next.configured = true
            accountStatus = next
        }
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
        flushPendingSettingsWrite()
        await drainFFIQueue()
        let status = try await client.accountVerifyCode(email: email, code: code)
        syncGeneration &+= 1
        accountStatus = status
        notifications.setActiveSpace(status.activeSpace)
        postRevokeManageSession()
        await reloadLocalStateAsync()
        if status.activeProfileId != nil {
            await syncNow()
        }
        scheduleUpcomingNotificationsRefresh()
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
        flushPendingSettingsWrite()
        await drainFFIQueue()
        let claim = try await client.accountTvClaim(poll: poll)
        if case let .approved(status) = claim {
            syncGeneration &+= 1
            accountStatus = status
            notifications.setActiveSpace(status.activeSpace)
            postRevokeManageSession()
            await reloadLocalStateAsync()
            if status.activeProfileId != nil {
                await syncNow()
            }
            scheduleUpcomingNotificationsRefresh()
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
            await reloadLocalStateAsync()
        } catch {
            accountError = CoreDiagnostics.redact(error.localizedDescription)
        }
    }

    @discardableResult
    public func createProfile(name: String, avatar: String?) async throws -> AccountProfile {
        guard let client else { throw CoreError.Unsupported(message: "Core is unavailable.") }
        let created = try await client.accountCreateProfile(name: name, avatar: avatar)
        await reloadLocalStateAsync()
        return created
    }

    @discardableResult
    public func updateProfile(id: String, name: String?, avatar: String?) async throws -> AccountProfile {
        guard let client else { throw CoreError.Unsupported(message: "Core is unavailable.") }
        let updated = try await client.accountUpdateProfile(profileId: id, name: name, avatar: avatar)
        await reloadLocalStateAsync()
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
        postRevokeManageSession()
        await reloadLocalStateAsync()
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
        await drainFFIQueue()
        accountStatus = try await client.accountDeleteProfile(profileId: id)
        pinLimiter.clear(for: id)
        defaults.removeObject(forKey: recentSearchesKey(for: id))
        PolarSettingsDocument.clearPersistedAnimeNo4k(for: id, defaults: defaults)
        notifications.clearReadIDs(for: id)
        postRevokeManageSession()
        let activeChanged = previousActive == id || accountStatus.activeProfileId != previousActive
        if activeChanged {
            syncGeneration &+= 1
            watchParty.leaveParty()
            notifications.clearPending()
            notifications.setActiveSpace(accountStatus.activeSpace)
            hydratedPlaylistMeta = [:]
            recentNotificationEpisodes = []
            recomputeUnreadNotificationCount()
        }
        await reloadLocalStateAsync()
        if activeChanged {
            scheduleUpcomingNotificationsRefresh()
        }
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

    public func selectProfile(id: String, importLocal: Bool = false, pin: String? = nil, awaitSync: Bool = true) async throws {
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
        await drainFFIQueue()
        notifications.clearPending()
        postRevokeManageSession()
        accountStatus = try await client.accountSelectProfile(profileId: id, importLocal: importLocal)
        notifications.setActiveSpace(accountStatus.activeSpace)
        hydratedPlaylistMeta = [:]
        recentNotificationEpisodes = []
        recomputeUnreadNotificationCount()
        await reloadLocalStateAsync()
        if accountStatus.configured {
            if awaitSync {
                await syncNow()
            } else {
                Task { [weak self] in
                    await self?.syncNow()
                }
            }
        }
        scheduleUpcomingNotificationsRefresh()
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
                self.flushPendingSettingsWrite()
                await self.drainFFIQueue()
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
                    await self.reloadLocalStateAsync()
                    self.lastSyncFinishedAt = Date()
                    self.scheduleUpcomingNotificationsRefresh()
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
        flushPendingSettingsWrite()
        await drainFFIQueue()
        try client.accountSetPassphrase(passphrase: passphrase)
        await reloadLocalStateAsync()
        await syncNow()
    }

    public func unlockPassphrase(_ passphrase: String) async throws -> AccountSyncResult {
        guard let client else { throw CoreError.Unsupported(message: "Core is unavailable.") }
        accountError = nil
        flushPendingSettingsWrite()
        await drainFFIQueue()
        let result = try await client.accountUnlockPassphrase(passphrase: passphrase)
        lastSyncSummary = result
        await reloadLocalStateAsync()
        return result
    }

    public func removePassphrase() async throws {
        guard let client else { throw CoreError.Unsupported(message: "Core is unavailable.") }
        flushPendingSettingsWrite()
        await drainFFIQueue()
        try client.accountRemovePassphrase()
        await reloadLocalStateAsync()
        await syncNow()
    }

    public func setupSources() -> [SetupSourceInfo] {
        client?.accountSetupSources() ?? []
    }

    @discardableResult
    public func copySetup(fromSpaceId: String) async throws -> [String] {
        guard let client else { throw CoreError.Unsupported(message: "Core is unavailable.") }
        flushPendingSettingsWrite()
        await drainFFIQueue()
        let missing = try await client.accountCopySetup(fromSpaceId: fromSpaceId)
        await reloadLocalStateAsync()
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
        await drainFFIQueue()
        notifications.clearPending()
        postRevokeManageSession()
        do {
            accountStatus = try await client.accountSignOut(flushFirst: flushFirst)
            syncGeneration &+= 1
            needsResync = false
            lastSyncSummary = nil
            accountError = nil
            hydratedPlaylistMeta = [:]
            recentNotificationEpisodes = []
            // Clear profile-scoped recent searches, notification read IDs, and animeNo4k on sign-out.
            if previousSpace != "local" {
                defaults.removeObject(forKey: recentSearchesKey(for: previousSpace))
                PolarSettingsDocument.clearPersistedAnimeNo4k(for: previousSpace, defaults: defaults)
                notifications.clearReadIDs(for: previousSpace)
            }
            for profileId in previousProfileIDs {
                defaults.removeObject(forKey: recentSearchesKey(for: profileId))
                PolarSettingsDocument.clearPersistedAnimeNo4k(for: profileId, defaults: defaults)
                notifications.clearReadIDs(for: profileId)
            }
            defaults.removeObject(forKey: recentSearchesKey(for: "local"))
            defaults.removeObject(forKey: recentKeyPrefix)
            defaults.removeObject(forKey: Self.launchProfileRosterKey)
            lastPersistedLaunchRoster = nil
            cachedLaunchRoster = []
            if launchProfileGate == .choosing {
                launchProfileGate = .none
            }
            recentSearches = []
            loadedRecentSearchesSpace = accountStatus.activeSpace
            notifications.setActiveSpace(accountStatus.activeSpace)
            recomputeUnreadNotificationCount()
            await reloadLocalStateAsync()
            scheduleUpcomingNotificationsRefresh()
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
            if !resolvedBatch.isEmpty {
                var updated = hydratedPlaylistMeta
                for (id, display) in resolvedBatch {
                    updated[id] = display
                }
                if updated != hydratedPlaylistMeta {
                    hydratedPlaylistMeta = updated
                }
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
        var next = playlists
        next.removeAll { $0.id == created.id }
        next.insert(created, at: 0)
        if playlists != next {
            playlists = next
        }
        reloadPlaylistsSlice()
        scheduleBackgroundSync()
        return created
    }

    public func renamePlaylist(id: String, name: String) throws {
        guard let client else { throw CoreError.Unsupported(message: "Core is unavailable.") }
        let changed = try withBatchedLocalReload(suppressing: [.playlists]) {
            try client.playlistRename(id: id, name: name)
        }
        if changed {
            let trimmed = String(name.trimmingCharacters(in: .whitespacesAndNewlines).prefix(60))
            if !trimmed.isEmpty, let idx = playlists.firstIndex(where: { $0.id == id }) {
                var next = playlists
                var updated = next.remove(at: idx)
                updated.name = trimmed
                updated.updatedAt = max(updated.updatedAt, UInt64(max(0, Date().timeIntervalSince1970 * 1000)))
                next.insert(updated, at: 0)
                playlists = next
            }
        }
        reloadPlaylistsSlice()
        scheduleBackgroundSync()
    }

    public func deletePlaylist(id: String) throws {
        guard let client else { throw CoreError.Unsupported(message: "Core is unavailable.") }
        let changed = try withBatchedLocalReload(suppressing: [.playlists]) {
            try client.playlistDelete(id: id)
        }
        if changed {
            var next = playlists
            next.removeAll { $0.id == id }
            if playlists != next {
                playlists = next
            }
        }
        reloadPlaylistsSlice()
        scheduleBackgroundSync()
    }

    public func togglePlaylistMembership(playlistId: String, card: Card) throws {
        guard let client else { throw CoreError.Unsupported(message: "Core is unavailable.") }
        let exists = playlists.first(where: { $0.id == playlistId })?.items.contains(where: { $0.id == card.id }) ?? false
        let entry = PlaylistEntry(id: card.id, kind: card.kind, name: card.name, poster: card.poster)
        let changed: Bool = try withBatchedLocalReload(suppressing: [.playlists]) {
            if exists {
                return try client.playlistRemoveItem(id: playlistId, itemId: card.id)
            } else {
                return try client.playlistAddItem(id: playlistId, item: entry)
            }
        }
        if changed, let idx = playlists.firstIndex(where: { $0.id == playlistId }) {
            var next = playlists
            var updated = next.remove(at: idx)
            if exists {
                updated.items.removeAll { $0.id == card.id }
            } else if !updated.items.contains(where: { $0.id == card.id }) {
                updated.items.append(entry)
            }
            updated.updatedAt = max(updated.updatedAt, UInt64(max(0, Date().timeIntervalSince1970 * 1000)))
            next.insert(updated, at: 0)
            playlists = next
        }
        reloadPlaylistsSlice()
        scheduleBackgroundSync()
    }

    public func movePlaylistItem(playlistId: String, from: Int, to: Int) throws {
        guard let client else { throw CoreError.Unsupported(message: "Core is unavailable.") }
        guard from >= 0, to >= 0 else { return }
        let changed = try withBatchedLocalReload(suppressing: [.playlists]) {
            try client.playlistMoveItem(id: playlistId, from: UInt32(from), to: UInt32(to))
        }
        if changed, let idx = playlists.firstIndex(where: { $0.id == playlistId }) {
            var next = playlists
            var updated = next.remove(at: idx)
            if from < updated.items.count, to < updated.items.count, from != to {
                let moved = updated.items.remove(at: from)
                updated.items.insert(moved, at: to)
                updated.updatedAt = max(updated.updatedAt, UInt64(max(0, Date().timeIntervalSince1970 * 1000)))
                next.insert(updated, at: 0)
                playlists = next
            }
        }
        reloadPlaylistsSlice()
        scheduleBackgroundSync()
    }

    public func downloadForVideo(_ videoId: String) -> OfflineDownload? {
        downloads.first { $0.id == videoId }
    }

    private func commitDownloadsMutationOffMain(
        client: PolarClient,
        operation: @escaping @Sendable (PolarClient) throws -> Void
    ) {
        let gen = downloadsGen.next()
        let dlGenBox = downloadsGen
        let bridge = eventBridge
        ffiQueue.async { [weak self] in
            var errorMessage: String?
            bridge?.beginSuppressing([.downloads])
            do {
                try operation(client)
            } catch {
                errorMessage = error.localizedDescription
            }
            bridge?.endSuppressing([.downloads])

            guard dlGenBox.current() == gen else {
                if let errorMessage {
                    Task { @MainActor [weak self] in
                        self?.recordLastError(errorMessage)
                    }
                }
                return
            }
            let snapshot = Self.computeDownloadsSliceSnapshot(using: client)
            Task { @MainActor [weak self] in
                guard let self else { return }
                if let errorMessage {
                    self.recordLastError(errorMessage)
                }
                if self.downloadsGen.current() == gen {
                    self.applyDownloadsSnapshot(snapshot, client: client)
                }
            }
        }
    }

    @discardableResult
    public func startDownload(source: Source, request: SourceSheetRequest) throws -> OfflineDownload {
        lastError = nil
        guard let client else { throw CoreError.Unsupported(message: "Core is unavailable.") }
        let lowerURL = source.url.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        guard lowerURL.hasPrefix("http://") || lowerURL.hasPrefix("https://") else {
            throw CoreError.Unsupported(message: "Only direct HTTP/HTTPS video sources can be downloaded.")
        }
        let quality = source.label.isEmpty ? source.addon : source.label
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
            quality: quality,
            url: source.url,
            headers: source.headers
        )
        if synchronousFFI {
            let started = try withBatchedLocalReload(suppressing: [.downloads]) {
                try client.downloadStart(input: input)
            }
            reloadDownloadsSliceSync()
            return started
        }

        let optimistic = OfflineDownload(
            id: request.videoId,
            metaId: request.card.id,
            kind: request.card.kind,
            name: request.card.name,
            poster: request.card.poster,
            background: request.card.background,
            season: request.season,
            episode: request.episode,
            episodeTitle: request.episodeTitle,
            quality: quality,
            url: source.url,
            file: "",
            received: 0,
            total: nil,
            state: .downloading,
            error: nil,
            addedAt: UInt64(max(0, Date().timeIntervalSince1970 * 1000))
        )
        var next = downloads
        next.removeAll { $0.id == optimistic.id }
        next.append(optimistic)
        downloads = next
        lastDownloadStates[optimistic.id] = .downloading

        commitDownloadsMutationOffMain(client: client) { client in
            _ = try client.downloadStart(input: input)
        }
        return optimistic
    }

    public func pauseDownload(id: String) {
        lastError = nil
        guard let client else { return }
        if let idx = downloads.firstIndex(where: { $0.id == id }), downloads[idx].state == .downloading {
            var next = downloads
            next[idx].state = .paused
            downloads = next
            lastDownloadStates[id] = .paused
        }
        if synchronousFFI {
            withBatchedLocalReload(suppressing: [.downloads]) {
                client.downloadPause(videoId: id)
            }
            reloadDownloadsSliceSync()
            return
        }
        commitDownloadsMutationOffMain(client: client) { client in
            client.downloadPause(videoId: id)
        }
    }

    public func resumeDownload(id: String) {
        lastError = nil
        guard let client else { return }
        if let idx = downloads.firstIndex(where: { $0.id == id }),
           downloads[idx].state == .paused || downloads[idx].state == .failed {
            var next = downloads
            next[idx].state = .downloading
            next[idx].error = nil
            downloads = next
            lastDownloadStates[id] = .downloading
        }
        if synchronousFFI {
            withBatchedLocalReload(suppressing: [.downloads]) {
                client.downloadResume(videoId: id)
            }
            reloadDownloadsSliceSync()
            return
        }
        commitDownloadsMutationOffMain(client: client) { client in
            client.downloadResume(videoId: id)
        }
    }

    public func deleteDownload(id: String) {
        lastError = nil
        guard let client else { return }
        let next = downloads.filter { $0.id != id }
        if downloads != next {
            downloads = next
            recomputeUnreadNotificationCount()
        }
        lastDownloadStates.removeValue(forKey: id)
        if synchronousFFI {
            withBatchedLocalReload(suppressing: [.downloads]) {
                _ = client.downloadDelete(videoId: id)
            }
            reloadDownloadsSliceSync()
            return
        }
        commitDownloadsMutationOffMain(client: client) { client in
            _ = client.downloadDelete(videoId: id)
        }
    }

    private func applyOptimisticMarkWatched(_ resumes: [Resume]) {
        guard !resumes.isEmpty else { return }
        let nowMs = UInt64(max(0, Date().timeIntervalSince1970 * 1000))
        let markedVideoIDs = Set(resumes.map(\.videoId))
        let downloadedIDs = Set(downloads.map(\.id))

        let nextContinue = continueWatching.filter { !markedVideoIDs.contains($0.videoId) }
        var nextHistory = watchHistory
        var nextDlProgress = downloadProgressByVideo

        for item in resumes {
            let dur = item.duration > 60 ? item.duration : 3600
            let completed = Resume(
                metaId: item.metaId,
                videoId: item.videoId,
                kind: item.kind,
                name: item.name,
                poster: item.poster,
                background: item.background,
                season: item.season,
                episode: item.episode,
                episodeTitle: item.episodeTitle,
                position: dur,
                duration: dur,
                streamJson: item.streamJson,
                updatedAt: max(item.updatedAt, nowMs)
            )
            nextHistory.removeAll { $0.metaId == completed.metaId }
            nextHistory.insert(completed, at: 0)
            if downloadedIDs.contains(completed.videoId) || nextDlProgress[completed.videoId] != nil {
                nextDlProgress[completed.videoId] = completed
            }
        }

        if continueWatching != nextContinue { continueWatching = nextContinue }
        if watchHistory != nextHistory { watchHistory = nextHistory }
        if downloadProgressByVideo != nextDlProgress { downloadProgressByVideo = nextDlProgress }
        syncProgressDerivedCaches()
        progressRevision &+= 1
    }

    private func applyOptimisticMarkUnwatched(videoIds: [String]) {
        guard !videoIds.isEmpty else { return }
        let idSet = Set(videoIds)
        let nextContinue = continueWatching.filter { !idSet.contains($0.videoId) }
        let nextHistory = watchHistory.filter { !idSet.contains($0.videoId) }
        var nextDlProgress = downloadProgressByVideo
        for id in idSet {
            nextDlProgress.removeValue(forKey: id)
        }
        if continueWatching != nextContinue { continueWatching = nextContinue }
        if watchHistory != nextHistory { watchHistory = nextHistory }
        if downloadProgressByVideo != nextDlProgress { downloadProgressByVideo = nextDlProgress }
        syncProgressDerivedCaches()
        progressRevision &+= 1
    }

    private func applyOptimisticRestoreResumes(_ resumes: [Resume]) {
        guard !resumes.isEmpty else { return }
        let threshold = Double(settings.watchedThreshold) / 100.0
        let downloadedIDs = Set(downloads.map(\.id))
        var nextContinue = continueWatching
        var nextHistory = watchHistory
        var nextDlProgress = downloadProgressByVideo

        for entry in resumes {
            nextContinue.removeAll { $0.videoId == entry.videoId }
            nextHistory.removeAll { $0.videoId == entry.videoId }
            if entry.position > 0 {
                let finished = entry.duration > 0 && entry.progressFraction >= threshold
                if !finished {
                    nextContinue.removeAll { $0.metaId == entry.metaId }
                    nextContinue.insert(entry, at: 0)
                }
                nextHistory.removeAll { $0.metaId == entry.metaId }
                nextHistory.insert(entry, at: 0)
                if downloadedIDs.contains(entry.videoId) || nextDlProgress[entry.videoId] != nil {
                    nextDlProgress[entry.videoId] = entry
                }
            } else {
                nextDlProgress.removeValue(forKey: entry.videoId)
            }
        }

        if continueWatching != nextContinue { continueWatching = nextContinue }
        if watchHistory != nextHistory { watchHistory = nextHistory }
        if downloadProgressByVideo != nextDlProgress { downloadProgressByVideo = nextDlProgress }
        syncProgressDerivedCaches()
        progressRevision &+= 1
    }

    private func commitProgressMutationOffMain(
        client: PolarClient,
        operation: @escaping @Sendable (PolarClient) throws -> Void
    ) {
        let gen = progressGen.next()
        let progGenBox = progressGen
        let downloadMetaIDs = Set(downloads.map(\.metaId))
        let bridge = eventBridge
        ffiQueue.async { [weak self] in
            var errorMessage: String?
            bridge?.beginSuppressing([.progress])
            do {
                try operation(client)
                try? client.flush()
            } catch {
                errorMessage = error.localizedDescription
            }
            bridge?.endSuppressing([.progress])

            guard progGenBox.current() == gen else {
                if let errorMessage {
                    Task { @MainActor [weak self] in
                        self?.recordLastError(errorMessage)
                    }
                }
                return
            }
            let snapshot = Self.computeProgressSliceSnapshot(using: client, downloadMetaIDs: downloadMetaIDs)
            Task { @MainActor [weak self] in
                guard let self else { return }
                if let errorMessage {
                    self.recordLastError(errorMessage)
                }
                if self.progressGen.current() == gen {
                    self.applyProgressSnapshot(snapshot)
                }
            }
        }
    }

    public func markWatched(resume: Resume) {
        lastError = nil
        applyOptimisticMarkWatched([resume])
        guard let client else { return }
        if synchronousFFI {
            do {
                try withBatchedLocalReload(suppressing: [.progress]) {
                    try client.markWatched(resume: resume)
                }
                reloadProgressSliceSync()
                scheduleBackgroundSync()
            } catch {
                recordLastError(error.localizedDescription)
                reloadProgressSliceSync()
            }
            return
        }
        commitProgressMutationOffMain(client: client) { client in
            try client.markWatched(resume: resume)
        }
        scheduleBackgroundSync()
    }

    public func markUnwatched(videoId: String) {
        lastError = nil
        applyOptimisticMarkUnwatched(videoIds: [videoId])
        guard let client else { return }
        if synchronousFFI {
            do {
                _ = try withBatchedLocalReload(suppressing: [.progress]) {
                    try client.markUnwatched(videoId: videoId)
                }
                reloadProgressSliceSync()
                scheduleBackgroundSync()
            } catch {
                recordLastError(error.localizedDescription)
                reloadProgressSliceSync()
            }
            return
        }
        commitProgressMutationOffMain(client: client) { client in
            _ = try client.markUnwatched(videoId: videoId)
        }
        scheduleBackgroundSync()
    }

    private func cachedKnownProgressByVideo() -> [String: Resume] {
        var map = downloadProgressByVideo
        for entry in watchHistory {
            map[entry.videoId] = entry
        }
        for entry in continueWatching {
            map[entry.videoId] = entry
        }
        return map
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

        if synchronousFFI {
            var priorByVideo: [String: Resume] = [:]
            for metaId in candidateMetaIDs {
                for entry in client.progressFor(metaId: metaId) where idSet.contains(entry.videoId) {
                    priorByVideo[entry.videoId] = entry
                }
            }
            let snapshots = videoIds.compactMap { priorByVideo[$0] }
            applyOptimisticMarkUnwatched(videoIds: videoIds)
            do {
                try withBatchedLocalReload(suppressing: [.progress]) {
                    for id in videoIds {
                        _ = try client.markUnwatched(videoId: id)
                    }
                }
            } catch {
                recordLastError(error.localizedDescription)
            }
            reloadProgressSliceSync()
            scheduleBackgroundSync()
            return snapshots
        }

        let cachedByVideo = cachedKnownProgressByVideo()
        // Never fabricate fake watched `3600/3600` placeholders: keep only genuine cached progress
        // for immediate optimistic undo while exact ground-truth snapshots resolve on `ffiQueue`.
        let optimisticFallback: [Resume] = videoIds.compactMap { id in
            guard let existing = cachedByVideo[id], existing.position > 0 else { return nil }
            return existing
        }
        let (batchToken, handle) = undoStash.register(optimisticFallback: optimisticFallback)
        let stash = undoStash
        let metaIDs = candidateMetaIDs

        applyOptimisticMarkUnwatched(videoIds: videoIds)

        commitProgressMutationOffMain(client: client) { client in
            var priorByVideo: [String: Resume] = [:]
            for metaId in metaIDs {
                for entry in client.progressFor(metaId: metaId)
                where idSet.contains(entry.videoId) && entry.position > 0 {
                    priorByVideo[entry.videoId] = entry
                }
            }
            let exactSnapshots = videoIds.compactMap { priorByVideo[$0] }
            stash.resolve(token: batchToken, exactSnapshots: exactSnapshots)
            for id in videoIds {
                _ = try client.markUnwatched(videoId: id)
            }
        }
        scheduleBackgroundSync()
        return handle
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
        let libraryByID = Dictionary(uniqueKeysWithValues: library.map { ($0.id, $0) })
        let nowMs = UInt64(max(0, Date().timeIntervalSince1970 * 1000))

        if synchronousFFI {
            var existingByVideo: [String: Resume] = [:]
            for metaId in metaIDs {
                for entry in client.progressFor(metaId: metaId) {
                    existingByVideo[entry.videoId] = entry
                }
            }
            var snapshots: [Resume] = []
            var resumesToMark: [Resume] = []
            resumesToMark.reserveCapacity(items.count)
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
                resumesToMark.append(
                    Resume(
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
                )
            }
            applyOptimisticMarkWatched(resumesToMark)
            do {
                try withBatchedLocalReload(suppressing: [.progress]) {
                    for resume in resumesToMark {
                        try client.markWatched(resume: resume)
                    }
                }
            } catch {
                recordLastError(error.localizedDescription)
            }
            reloadProgressSliceSync()
            scheduleBackgroundSync()
            return snapshots
        }

        let cachedByVideo = cachedKnownProgressByVideo()
        var placeholderSnapshots: [Resume] = []
        var optimisticResumes: [Resume] = []
        placeholderSnapshots.reserveCapacity(items.count)
        optimisticResumes.reserveCapacity(items.count)

        for item in items {
            let cachedPrior = cachedByVideo[item.videoId]
            let savedTitle = libraryByID[item.metaId]
            let parsedSE = Self.parseSeasonEpisode(from: item.videoId)
            let priorDuration = cachedPrior?.duration ?? 0
            let dur = item.duration > 0 ? item.duration : (priorDuration > 0 ? priorDuration : 3600)
            if let cachedPrior {
                placeholderSnapshots.append(cachedPrior)
            } else {
                placeholderSnapshots.append(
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
            let resolvedName: String = if let priorName = cachedPrior?.name, !priorName.isEmpty {
                priorName
            } else {
                savedTitle?.name ?? item.metaId
            }
            optimisticResumes.append(
                Resume(
                    metaId: item.metaId,
                    videoId: item.videoId,
                    kind: item.kind,
                    name: resolvedName,
                    poster: cachedPrior?.poster ?? savedTitle?.poster,
                    background: cachedPrior?.background,
                    season: cachedPrior?.season ?? parsedSE.season,
                    episode: cachedPrior?.episode ?? parsedSE.episode,
                    episodeTitle: cachedPrior?.episodeTitle,
                    position: dur,
                    duration: dur,
                    streamJson: cachedPrior?.streamJson ?? "",
                    updatedAt: nowMs
                )
            )
        }

        let (batchToken, handle) = undoStash.register(optimisticFallback: placeholderSnapshots)
        let stash = undoStash
        applyOptimisticMarkWatched(optimisticResumes)

        commitProgressMutationOffMain(client: client) { client in
            var existingByVideo: [String: Resume] = [:]
            for metaId in metaIDs {
                for entry in client.progressFor(metaId: metaId) {
                    existingByVideo[entry.videoId] = entry
                }
            }
            var exactSnapshots: [Resume] = []
            var resumesToMark: [Resume] = []
            exactSnapshots.reserveCapacity(items.count)
            resumesToMark.reserveCapacity(items.count)
            for item in items {
                let prior = existingByVideo[item.videoId]
                let savedTitle = libraryByID[item.metaId]
                let parsedSE = Self.parseSeasonEpisode(from: item.videoId)
                let priorDuration = prior?.duration ?? 0
                let dur = item.duration > 0 ? item.duration : (priorDuration > 0 ? priorDuration : 3600)
                if let prior {
                    exactSnapshots.append(prior)
                } else {
                    exactSnapshots.append(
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
                resumesToMark.append(
                    Resume(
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
                )
            }
            // Resolve exact snapshots BEFORE mutating SQLite so mid-batch throws never lose Undo state.
            stash.resolve(token: batchToken, exactSnapshots: exactSnapshots)
            for resume in resumesToMark {
                try client.markWatched(resume: resume)
            }
        }
        scheduleBackgroundSync()
        return handle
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
        let defaultDuration: Double = if let runtimeSec, runtimeSec > 0 {
            runtimeSec
        } else {
            3600
        }
        let nowMs = UInt64(max(0, Date().timeIntervalSince1970 * 1000))

        if synchronousFFI {
            let existingByVideo = Dictionary(
                uniqueKeysWithValues: client.progressFor(metaId: card.id).map { ($0.videoId, $0) }
            )
            var snapshots: [Resume] = []
            var resumesToMark: [Resume] = []
            resumesToMark.reserveCapacity(episodes.count)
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
                resumesToMark.append(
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
                        position: dur,
                        duration: dur,
                        streamJson: prior?.streamJson ?? "",
                        updatedAt: nowMs
                    )
                )
            }
            applyOptimisticMarkWatched(resumesToMark)
            do {
                try withBatchedLocalReload(suppressing: [.progress]) {
                    for resume in resumesToMark {
                        try client.markWatched(resume: resume)
                    }
                }
            } catch {
                recordLastError(error.localizedDescription)
            }
            reloadProgressSliceSync()
            scheduleBackgroundSync()
            return snapshots
        }

        let cachedByVideo = cachedKnownProgressByVideo()
        var placeholderSnapshots: [Resume] = []
        var optimisticResumes: [Resume] = []
        placeholderSnapshots.reserveCapacity(episodes.count)
        optimisticResumes.reserveCapacity(episodes.count)

        for ep in episodes {
            let cachedPrior = cachedByVideo[ep.id]
            if let cachedPrior {
                placeholderSnapshots.append(cachedPrior)
            } else {
                placeholderSnapshots.append(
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
            let priorDuration = cachedPrior?.duration ?? 0
            let dur = priorDuration > 0 ? priorDuration : defaultDuration
            optimisticResumes.append(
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
                    position: dur,
                    duration: dur,
                    streamJson: cachedPrior?.streamJson ?? "",
                    updatedAt: nowMs
                )
            )
        }

        let (batchToken, handle) = undoStash.register(optimisticFallback: placeholderSnapshots)
        let stash = undoStash
        applyOptimisticMarkWatched(optimisticResumes)

        commitProgressMutationOffMain(client: client) { client in
            let existingByVideo = Dictionary(
                uniqueKeysWithValues: client.progressFor(metaId: card.id).map { ($0.videoId, $0) }
            )
            var exactSnapshots: [Resume] = []
            var resumesToMark: [Resume] = []
            exactSnapshots.reserveCapacity(episodes.count)
            resumesToMark.reserveCapacity(episodes.count)
            for ep in episodes {
                let prior = existingByVideo[ep.id]
                if let prior {
                    exactSnapshots.append(prior)
                } else {
                    exactSnapshots.append(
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
                resumesToMark.append(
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
                        position: dur,
                        duration: dur,
                        streamJson: prior?.streamJson ?? "",
                        updatedAt: nowMs
                    )
                )
            }
            // Resolve exact snapshots BEFORE mutating SQLite so mid-batch throws never lose Undo state.
            stash.resolve(token: batchToken, exactSnapshots: exactSnapshots)
            for resume in resumesToMark {
                try client.markWatched(resume: resume)
            }
        }
        scheduleBackgroundSync()
        return handle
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
        let threshold = Double(settings.watchedThreshold) / 100.0

        if synchronousFFI {
            let entries = client.progressFor(metaId: metaId)
            let unfinished = entries.filter { entry in
                entry.position > 0 && (entry.duration <= 0 || entry.progressFraction < threshold)
            }
            guard !unfinished.isEmpty else { return [] }

            let targetVideoIDs = unfinished.map(\.videoId)
            let nextContinue = continueWatching.filter { !targetVideoIDs.contains($0.videoId) }
            if continueWatching != nextContinue {
                continueWatching = nextContinue
                syncProgressDerivedCaches()
            }

            do {
                try withBatchedLocalReload(suppressing: [.progress]) {
                    for entry in unfinished {
                        _ = try client.markUnwatched(videoId: entry.videoId)
                    }
                }
            } catch {
                recordLastError(error.localizedDescription)
            }
            reloadProgressSliceSync()
            scheduleBackgroundSync()
            return unfinished
        }

        let optimisticFallback = continueWatching.filter { $0.metaId == metaId }
        let nextContinue = continueWatching.filter { $0.metaId != metaId }
        if continueWatching != nextContinue {
            continueWatching = nextContinue
            syncProgressDerivedCaches()
        }
        progressRevision &+= 1
        let (batchToken, handle) = undoStash.register(optimisticFallback: optimisticFallback)
        let stash = undoStash

        commitProgressMutationOffMain(client: client) { client in
            let entries = client.progressFor(metaId: metaId)
            let unfinished = entries.filter { entry in
                entry.position > 0 && (entry.duration <= 0 || entry.progressFraction < threshold)
            }
            stash.resolve(token: batchToken, exactSnapshots: unfinished)
            for entry in unfinished {
                _ = try client.markUnwatched(videoId: entry.videoId)
            }
        }
        scheduleBackgroundSync()
        return handle
    }

    /// Removes a single in-progress `videoId` from Continue Watching while preserving every other
    /// episode's watched state, returning its prior `Resume` snapshot for an Undo toast.
    @discardableResult
    public func removeFromContinueWatching(videoId: String, metaId: String) -> [Resume] {
        lastError = nil
        guard let client else { return [] }

        if synchronousFFI {
            let matching = client.progressFor(metaId: metaId).filter { $0.videoId == videoId }
            let snapshots = matching.isEmpty
                ? continueWatching.filter { $0.videoId == videoId }
                : matching

            applyOptimisticMarkUnwatched(videoIds: [videoId])

            do {
                try withBatchedLocalReload(suppressing: [.progress]) {
                    _ = try client.markUnwatched(videoId: videoId)
                }
            } catch {
                recordLastError(error.localizedDescription)
            }
            reloadProgressSliceSync()
            scheduleBackgroundSync()
            return snapshots
        }

        let cachedByVideo = cachedKnownProgressByVideo()
        let optimisticFallback: [Resume] = cachedByVideo[videoId].map { [$0] } ?? []
        let (batchToken, handle) = undoStash.register(optimisticFallback: optimisticFallback)
        let stash = undoStash

        applyOptimisticMarkUnwatched(videoIds: [videoId])

        commitProgressMutationOffMain(client: client) { client in
            let matching = client.progressFor(metaId: metaId).filter { $0.videoId == videoId && $0.position > 0 }
            stash.resolve(token: batchToken, exactSnapshots: matching.isEmpty ? optimisticFallback : matching)
            _ = try client.markUnwatched(videoId: videoId)
        }
        scheduleBackgroundSync()
        return handle
    }

    /// Restores previously snapshotted `Resume` records (e.g. from Continue Watching removal or
    /// batched episode Undo toasts). Entries with `position > 0` are re-saved via `saveProgress`;
    /// zero-position sentinel entries (previously unwatched) are marked unwatched.
    public func restoreResumes(_ resumes: [Resume]) {
        lastError = nil
        guard let client, !resumes.isEmpty else { return }

        if synchronousFFI {
            let sanitized = resumes.filter { !UndoSnapshotStash.isMarker($0) }
            guard !sanitized.isEmpty else { return }
            applyOptimisticRestoreResumes(sanitized)
            do {
                try withBatchedLocalReload(suppressing: [.progress]) {
                    for entry in sanitized {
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
            reloadProgressSliceSync()
            scheduleBackgroundSync()
            return
        }

        let consumed = undoStash.consume(from: resumes)
        let alreadyResolved = consumed.alreadyResolved
        let immediateResumes = alreadyResolved + consumed.pendingFallback
        let pendingTokens = consumed.pendingTokens
        let stash = undoStash

        guard !immediateResumes.isEmpty || !pendingTokens.isEmpty else { return }
        if !immediateResumes.isEmpty {
            applyOptimisticRestoreResumes(immediateResumes)
        } else {
            progressRevision &+= 1
        }

        commitProgressMutationOffMain(client: client) { client in
            var effective = alreadyResolved
            for token in pendingTokens {
                if let resolved = stash.takeResolved(token: token) {
                    effective.append(contentsOf: resolved)
                }
            }
            for entry in effective {
                if entry.position > 0 {
                    try client.saveProgress(resume: entry)
                } else {
                    _ = try client.markUnwatched(videoId: entry.videoId)
                }
            }
        }
        scheduleBackgroundSync()
    }

    /// Reads per-title progress rows serialized on `ffiQueue` behind any queued progress writes
    /// so UI views (`TitleDetailView`) never race ahead of off-main SQLite mutations.
    public func progressForAsync(metaId: String) async -> [Resume] {
        guard let client else { return [] }
        if synchronousFFI {
            return client.progressFor(metaId: metaId)
        }
        return await withCheckedContinuation { continuation in
            ffiQueue.async {
                continuation.resume(returning: client.progressFor(metaId: metaId))
            }
        }
    }

    private nonisolated static func parseSeasonEpisode(from videoId: String) -> (season: UInt32?, episode: UInt32?) {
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
        if !synchronousFFI {
            ffiQueue.sync {}
        }
        return try client.exportLibraryJson()
    }

    @discardableResult
    public func importLibraryJSON(_ json: String) throws -> LibraryImportSummary {
        guard let client else { throw CoreError.Unsupported(message: "Core is unavailable.") }
        let summary = try client.importLibraryJson(json: json)
        reloadLocalState()
        scheduleBackgroundSync()
        scheduleUpcomingNotificationsRefresh(debounce: .seconds(1))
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
        if launchProfileGate == .choosing {
            queuedDeepLinksDuringProfileGate.append(url)
            return
        }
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
                let subroute = url.pathComponents
                    .filter { $0 != "/" }
                    .first?
                    .trimmingCharacters(in: .whitespacesAndNewlines)
                    .lowercased()
                    ?? Self.queryValue(in: comps, names: ["section", "route", "page"])?
                        .trimmingCharacters(in: .whitespacesAndNewlines)
                        .lowercased()
                if let subroute, !subroute.isEmpty {
                    pendingSettingsRoute = subroute
                }
                showingSettings = true
            } else if host == "home" {
                appliedStartPage = true
                suppressNextTabDrawerClose = false
                selectedTab = .home
            } else if host == "discover" {
                appliedStartPage = true
                suppressNextTabDrawerClose = false
                selectedTab = .discover
            } else if host == "anime" {
                appliedStartPage = true
                suppressNextTabDrawerClose = false
                selectedTab = .anime
            } else if host == "library" {
                appliedStartPage = true
                suppressNextTabDrawerClose = false
                selectedTab = .library
            } else if host == "search" {
                appliedStartPage = true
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

    private static let cachedHardwareCapabilities: CachedHardwareCapabilities = {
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
        return CachedHardwareCapabilities(
            screen: screenHeight,
            hdr: hdrSupported,
            dolbyVision: dvSupported,
            hevc: hevcSupported,
            av1: av1Supported,
            form: form
        )
    }()

    public func currentDeviceCapabilities() -> DeviceCapabilities {
        let hw = Self.cachedHardwareCapabilities
        return DeviceCapabilities(
            screen: hw.screen,
            preferScreen: settings.preferScreenResolution,
            hdr: hw.hdr,
            dolbyVision: hw.dolbyVision,
            hevc: hw.hevc,
            av1: hw.av1,
            form: hw.form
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
