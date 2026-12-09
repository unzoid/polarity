import Foundation
import PolarKit
import SwiftUI
import UIKit
import VideoToolbox

/// One horizontal shelf of titles on Apple TV Home.
struct TvRow: Identifiable, Hashable, Sendable {
    let id: String
    let title: String
    let cards: [Card]
}

/// What the Apple TV app shows and keeps: one `PolarClient` (from `PolarKit`) for the whole app,
/// Home's shelves (including personalized rows and add-on catalogs), Continue Watching, and My Library.
@MainActor
final class Library: ObservableObject {
    /// `nil` only when `PolarClient` couldn't open its sandbox folders (`startProblem` says why).
    let client: PolarClient?
    let startProblem: String?
    /// Why the local data file couldn't be read at start (`client.storageProblem()`).
    let storageProblem: String?

    @Published private(set) var rows: [TvRow] = []
    @Published private(set) var continueWatching: [Resume] = []
    @Published private(set) var savedLibrary: [SavedTitle] = []
    @Published private(set) var savedIDs: Set<String> = []
    @Published private(set) var settings: PolarSettingsDocument = PolarSettingsDocument()
    @Published private(set) var loading = false

    /// Counts Home loads so only the latest load's rows are kept.
    private var homeLoads = 0

    init() {
        do {
            let opened = try PolarClient.makeDefault()
            Library.configureAccountFromBundle(opened)
            client = opened
            startProblem = nil
            storageProblem = opened.storageProblem()
            refreshLocalState()
        } catch {
            client = nil
            startProblem = error.localizedDescription
            storageProblem = nil
        }
    }

    private static func configureAccountFromBundle(_ client: PolarClient) {
        let info = Bundle.main.infoDictionary ?? [:]
        let url = (info["PolaritySupabaseURL"] as? String)?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
        let key = (info["PolaritySupabaseKey"] as? String)?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
        if !url.isEmpty && !key.isEmpty {
            _ = client.configureAccount(url: url, publishableKey: key)
        }
    }

    /// Loads Home's rows once; Continue Watching and My Library come from the local store immediately.
    func loadHome() async {
        guard rows.isEmpty, !loading else { return }
        await reloadHome()
    }

    /// Reloads Home shelves (index + personalized "Because you watched" + enabled add-on catalogs),
    /// dropping any earlier load still in flight.
    func reloadHome() async {
        guard let client else { return }
        homeLoads += 1
        let load = homeLoads
        loading = true
        refreshLocalState()

        let shelves = client.homeShelves()
        let addonCatalogs = client.addonCatalogs()

        let indexRows = await Self.fetchIndexRows(client: client, shelves: shelves)
        guard !Task.isCancelled, load == homeLoads else {
            if load == homeLoads { loading = false }
            return
        }
        let addonRows = await Self.fetchAddonRows(client: client, catalogs: addonCatalogs)

        guard !Task.isCancelled, load == homeLoads else {
            if load == homeLoads { loading = false }
            return
        }
        rows = (indexRows + addonRows).filter { !$0.cards.isEmpty }
        loading = false
    }

    private static func fetchIndexRows(client: PolarClient, shelves: [Shelf]) async -> [TvRow] {
        await withTaskGroup(of: (Int, TvRow?).self) { group in
            for (idx, shelf) in shelves.enumerated() {
                group.addTask {
                    let cards: [Card]?
                    switch shelf.kind {
                    case .catalog:
                        cards = try? await client.catalog(
                            kind: shelf.contentType,
                            id: shelf.catalogId,
                            skip: 0,
                            genre: shelf.genre
                        )
                    case .because:
                        if let seedId = shelf.seedId {
                            cards = try? await client.recommend(kind: shelf.contentType, id: seedId)
                        } else {
                            cards = nil
                        }
                    }
                    guard let cards, !cards.isEmpty else { return (idx, nil) }
                    return (idx, TvRow(id: shelf.key, title: shelf.title, cards: cards))
                }
            }
            var ordered: [(Int, TvRow)] = []
            for await (idx, row) in group {
                if let row { ordered.append((idx, row)) }
            }
            return ordered.sorted { $0.0 < $1.0 }.map(\.1)
        }
    }

    private static func fetchAddonRows(client: PolarClient, catalogs: [AddonCatalogInfo]) async -> [TvRow] {
        await withTaskGroup(of: (Int, TvRow?).self) { group in
            for (idx, cat) in catalogs.enumerated() {
                group.addTask {
                    guard let cards = try? await client.addonCatalog(
                        manifestUrl: cat.manifestUrl,
                        kind: cat.kind,
                        catalogId: cat.catalogId,
                        skip: 0,
                        genre: nil
                    ), !cards.isEmpty else {
                        return (idx, nil)
                    }
                    let title = cat.title.localizedCaseInsensitiveContains(cat.addonName)
                        ? cat.title
                        : "\(cat.title) · \(cat.addonName)"
                    let key = "addon/\(idx)/\(cat.kind)/\(cat.catalogId)"
                    return (idx, TvRow(id: key, title: title, cards: cards))
                }
            }
            var ordered: [(Int, TvRow)] = []
            for await (idx, row) in group {
                if let row { ordered.append((idx, row)) }
            }
            return ordered.sorted { $0.0 < $1.0 }.map(\.1)
        }
    }

    /// Refreshes Continue Watching, My Library, and persisted settings from `PolarClient`.
    func refreshLocalState() {
        guard let client else { return }
        continueWatching = client.continueWatching()
        let saved = client.library()
        savedLibrary = saved
        savedIDs = Set(saved.map(\.id))
        refreshSettings()
    }

    /// Loads `PolarSettingsDocument` from `PolarClient` and syncs runtime `PolarL10n`.
    func refreshSettings() {
        guard let client else { return }
        if let json = try? client.settingsJson() {
            let loaded = PolarSettingsDocument.from(jsonString: json)
            if settings != loaded {
                settings = loaded
            }
            PolarL10n.shared.apply(settingCode: loaded.displayLanguage)
        }
    }

    /// Updates and persists the profile's interface display language (`""` = System default,
    /// or one of the 25 supported BCP 47 codes), switching runtime localization immediately.
    func setDisplayLanguage(_ code: String) {
        var next = settings
        next.displayLanguage = code
        settings = next
        PolarL10n.shared.apply(settingCode: code)
        guard let client else { return }
        do {
            let existing = (try? client.settingsJson()) ?? "{}"
            let merged = try next.mergedJSON(into: existing)
            try client.updateSettingsJson(json: merged)
            try? client.flush()
            Task { await syncIfSignedIn() }
        } catch {
            NSLog("polar: displayLanguage not saved: %@", error.localizedDescription)
        }
    }

    /// Continue Watching again, after something played.
    func refreshProgress() {
        refreshLocalState()
    }

    func isSaved(_ id: String) -> Bool {
        savedIDs.contains(id)
    }

    /// Toggles a title in My Library and syncs in the background if signed in.
    @discardableResult
    func toggleSaved(card: Card) -> Bool {
        guard let client else { return false }
        let saved = (try? client.toggleLibrary(item: card.asSavedTitle)) ?? isSaved(card.id)
        try? client.flush()
        refreshLocalState()
        Task { await syncIfSignedIn() }
        return saved
    }

    /// Pushes/pulls account changes when signed in and a profile is active.
    func syncIfSignedIn() async {
        guard let client else { return }
        let status = client.accountStatus()
        guard status.configured, status.signedIn, status.activeProfileId != nil else { return }
        if (try? await client.accountSyncNow()) != nil {
            refreshLocalState()
        }
    }

    /// Apple TV device capabilities for `PolarClient.sources(...)` scoring.
    func deviceCapabilities() -> DeviceCapabilities {
        let activeScreen = UIApplication.shared.connectedScenes
            .compactMap { $0 as? UIWindowScene }
            .first?.screen
        let nativeBounds = activeScreen?.nativeBounds ?? CGRect(x: 0, y: 0, width: 3840, height: 2160)
        let shortSide = min(nativeBounds.width, nativeBounds.height)
        let screenHeight = UInt16(min(max(Int(shortSide.rounded()), 720), 4320))
        return DeviceCapabilities(
            screen: screenHeight,
            preferScreen: true,
            hdr: true,
            dolbyVision: true,
            hevc: VTIsHardwareDecodeSupported(kCMVideoCodecType_HEVC),
            av1: VTIsHardwareDecodeSupported(kCMVideoCodecType_AV1),
            form: .tv
        )
    }
}

/// One video to find sources for and play: a movie, or one episode of a show.
struct Playing: Hashable, Sendable {
    let card: Card
    /// The movie's id, or the episode's (`tt…:1:5`): what add-ons are asked for.
    let videoId: String
    let episode: Episode?
    /// Where to start, in seconds (from Continue Watching).
    let resumeAt: Double

    /// The progress entry for this video at `position` of `duration`.
    func resume(position: Double, duration: Double, streamJson: String) -> Resume {
        Resume(
            metaId: card.id,
            videoId: videoId,
            kind: card.kind,
            name: card.name,
            poster: card.poster,
            background: card.background,
            season: episode?.season,
            episode: episode?.episode,
            episodeTitle: episode?.title,
            position: position,
            duration: duration,
            streamJson: streamJson,
            updatedAt: 0
        )
    }
}

extension Resume {
    /// What to play to carry on.
    var playing: Playing {
        let ep = season.flatMap { s in
            episode.map { e in
                Episode(id: videoId, season: s, episode: e, title: episodeTitle ?? "", overview: nil, thumbnail: nil, released: nil)
            }
        }
        return Playing(card: asCard, videoId: videoId, episode: ep, resumeAt: position)
    }
}
