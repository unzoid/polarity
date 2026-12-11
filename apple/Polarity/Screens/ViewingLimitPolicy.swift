import Foundation
import Observation
import PolarFFI
import PolarKit
import SwiftUI

/// Active profile parental viewing restrictions (`viewingLimit` / `hideUnrated`),
/// matching `src/lib/catalog/ageRating.ts`, `src/lib/catalog/viewingLimit.ts`,
/// and `src/lib/catalog/smartSearch.ts::viewingLimitToCertMax`.
struct ViewingLimit: Equatable, Sendable {
    static var notice: String {
        PolarL10n.string("apple_settings.viewingLimitNotice", defaultValue: "Not shown at this profile's limit")
    }

    /// Maximum allowed age rating (e.g. `10` for Kids, `13` for 13+); `nil` means unrestricted.
    let limit: Int?
    /// When `limit != nil` and `true`, titles without a known age certification are hidden.
    let hideUnrated: Bool

    var isRestricted: Bool { limit != nil }

    /// Stable key for `.task(id:)` modifiers so views reload on profile switches or lock changes.
    var cacheKey: String {
        guard let limit else { return "none" }
        return "\(limit):\(hideUnrated ? 1 : 0)"
    }

    /// Maps the numeric age viewing limit to PSRC v2 `cert_bucket` ceiling (`1=G .. 5=NC-17`).
    var certMaxBucket: UInt8? {
        Self.certMaxBucket(for: limit)
    }

    @MainActor
    static func active(for model: AppModel) -> ViewingLimit {
        active(for: model.activeProfile)
    }

    static func active(for profile: AccountProfile?) -> ViewingLimit {
        guard let profile, let raw = profile.viewingLimit, raw > 0 else {
            return ViewingLimit(limit: nil, hideUnrated: false)
        }
        return ViewingLimit(limit: Int(raw), hideUnrated: profile.hideUnrated)
    }

    static func certMaxBucket(for limit: Int?) -> UInt8? {
        guard let limit else { return nil }
        if limit < 8 { return 1 }   // G / TV-Y / TV-G
        if limit < 13 { return 2 }  // PG / TV-Y7 / TV-PG
        if limit < 17 { return 3 }  // PG-13 / TV-14
        if limit < 18 { return 4 }  // R / TV-MA
        return 5                    // NC-17
    }

    static func certificationLabel(forBucket bucket: UInt8) -> String? {
        switch bucket {
        case 1: "G"
        case 2: "PG"
        case 3: "PG-13"
        case 4: "R"
        case 5: "NC-17"
        default: nil
        }
    }

    private static let certificationAges: [String: Int] = [
        "G": 0,
        "PG": 8,
        "PG-13": 13,
        "PG13": 13,
        "R": 17,
        "NC-17": 18,
        "NC17": 18,
        "X": 18,
        "TV-Y": 0,
        "TVY": 0,
        "TV-Y7": 7,
        "TVY7": 7,
        "TV-Y7-FV": 7,
        "TV-G": 0,
        "TVG": 0,
        "TV-PG": 10,
        "TVPG": 10,
        "TV-14": 14,
        "TV14": 14,
        "TV-MA": 17,
        "TVMA": 17,
        "U": 0,
        "UC": 0,
        "12A": 12,
        "15": 15,
        "18": 18,
        "R18": 18,
        "RX": 18,
        "R+": 17,
        "MA15+": 15,
        "AL": 0,
        "TP": 0,
        "APPROVED": 0,
        "PASSED": 0,
    ]

    private static let unratedTokens: Set<String> = [
        "NR", "UNRATED", "NOT RATED", "N/A", "-",
    ]

    private static let numericAgeRegex: NSRegularExpression? = try? NSRegularExpression(
        pattern: #"^(?:FSK[\s-]*)?-?(\d{1,2})\+?$"#
    )

    static func minAge(for certification: String?) -> Int? {
        guard let raw = certification else { return nil }
        let normalized = raw.trimmingCharacters(in: .whitespacesAndNewlines).uppercased()
        guard !normalized.isEmpty, !unratedTokens.contains(normalized) else { return nil }
        if let mapped = certificationAges[normalized] {
            return mapped
        }
        guard let regex = numericAgeRegex,
              let match = regex.firstMatch(
                  in: normalized,
                  range: NSRange(normalized.startIndex..., in: normalized)
              ),
              let range = Range(match.range(at: 1), in: normalized) else {
            return nil
        }
        return Int(normalized[range])
    }

    func isAllowed(certification: String?) -> Bool {
        guard let limit else { return true }
        guard let age = Self.minAge(for: certification) else {
            return !hideUnrated
        }
        return age <= limit
    }

    func isAllowed(certBucket: UInt8) -> Bool {
        isAllowed(certification: Self.certificationLabel(forBucket: certBucket))
    }

    /// Evaluates an `AnimeCard` using AniList `mature` flag, mature genres, and an optional resolved certification.
    func isAllowed(anime: AnimeCard, resolvedCertification: String? = nil) -> Bool {
        guard let limit else { return true }
        if anime.mature, limit < 18 {
            return false
        }
        for genre in anime.genres {
            let lower = genre.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
            if lower == "hentai", limit < 18 { return false }
            if lower == "ecchi", limit < 16 { return false }
        }
        if let resolvedCertification {
            return isAllowed(certification: resolvedCertification)
        }
        return !hideUnrated
    }
}

/// Centralized Guardian PIN policy for Profile management and sensitive Account/Add-on settings (`ManageGate`).
enum ProfileGuardPolicy {
    /// Resolves the guardian profile whose PIN gates restricted-profile actions, preferring the
    /// active unrestricted PIN-locked profile, then the first unrestricted PIN-locked profile, then any PIN-locked profile.
    private static func guardianProfile(
        profiles: [AccountProfile],
        activeProfile: AccountProfile?
    ) -> AccountProfile? {
        if let active = activeProfile, active.hasPin && active.viewingLimit == nil {
            return active
        }
        if let guardian = profiles.first(where: { $0.hasPin && $0.viewingLimit == nil }) {
            return guardian
        }
        return profiles.first(where: { $0.hasPin })
    }

    /// Returns the profile whose PIN must be verified before adding a new profile.
    /// Restricted profiles (`viewingLimit != nil`) require a Guardian PIN so they cannot bypass
    /// parental controls by creating a new unrestricted profile; unrestricted profiles can add
    /// profiles directly without entering another member's PIN.
    static func guardProfileForCreation(
        profiles: [AccountProfile],
        activeProfile: AccountProfile?
    ) -> AccountProfile? {
        guard activeProfile?.viewingLimit != nil else { return nil }
        return guardianProfile(profiles: profiles, activeProfile: activeProfile)
    }

    /// Returns the profile whose PIN must be verified before editing or deleting `target`.
    static func guardProfileForManagement(
        of target: AccountProfile,
        profiles: [AccountProfile],
        activeProfile: AccountProfile?
    ) -> AccountProfile? {
        if target.hasPin { return target }
        if target.viewingLimit != nil || activeProfile?.viewingLimit != nil {
            return guardianProfile(profiles: profiles, activeProfile: activeProfile)
        }
        return nil
    }

    /// Returns the guardian profile whose PIN must be verified before sensitive Account, Add-on,
    /// or API Key mutations when the active profile has a viewing limit (`ManageGate`).
    static func guardProfileForAccountManage(
        profiles: [AccountProfile],
        activeProfile: AccountProfile?
    ) -> AccountProfile? {
        guard activeProfile?.viewingLimit != nil else { return nil }
        return guardianProfile(profiles: profiles, activeProfile: activeProfile)
    }

    /// Convenience check for whether a Guardian PIN prompt is currently required to modify
    /// Account, Add-on, or Services settings.
    static func requiresAccountManageGate(
        profiles: [AccountProfile],
        activeProfile: AccountProfile?
    ) -> Bool {
        guardProfileForAccountManage(profiles: profiles, activeProfile: activeProfile) != nil
    }
}

/// Resolves and caches age certifications for catalog cards, Library, Playlists, Calendar,
/// Notifications, Watch Party, and title details using bounded-concurrency off-`@MainActor`
/// PSRC v2 smart-search batches and optional `PolarClient.ratings` metadata.
@Observable
@MainActor
final class ViewingLimitCertificationResolver {
    static let shared = ViewingLimitCertificationResolver()

    /// Default concurrency limit for off-`@MainActor` batch certification lookups.
    static let defaultBatchConcurrency = 6

    /// Cached certification by title ID (`nil` inner value means checked locally and unrated/unknown).
    private var cache: [String: String?] = [:]
    /// Title IDs whose `client.ratings` network metadata has already been checked.
    @ObservationIgnored private var networkCheckedIDs: Set<String> = []
    /// Monotonic counter bumped whenever cache entries change so views using sync helpers refresh once per batch.
    private(set) var revision: UInt64 = 0

    private struct LookupQuery: Sendable {
        let id: String
        let name: String
        let kind: String
        let skipLocalSearch: Bool
        let allowNetworkRatings: Bool
    }

    private struct DiscoveredCert: Sendable {
        let id: String
        let certification: String
    }

    private struct LookupOutcome: Sendable {
        let id: String
        let certification: String?
        let checkedNetwork: Bool
        let discovered: [DiscoveredCert]
    }

    private init() {}

    // MARK: - Cache Inspection & Seeding

    func cachedCertification(for id: String) -> String?? {
        _ = revision
        return cache[id]
    }

    func seed(from hits: [SmartHitFfi]) {
        var changed = false
        for hit in hits {
            guard let label = ViewingLimit.certificationLabel(forBucket: hit.certBucket) else { continue }
            if cache[hit.card.id] != .some(label) {
                cache[hit.card.id] = label
                changed = true
            }
        }
        if changed {
            revision &+= 1
        }
    }

    func seed(id: String, rated: String?) {
        guard !id.isEmpty else { return }
        if let cleaned = Self.cleanCertification(rated) {
            if cache[id] != .some(cleaned) {
                cache[id] = cleaned
                revision &+= 1
            }
        } else if cache[id] == nil {
            cache[id] = .some(nil)
            revision &+= 1
        }
    }

    /// Seeds the certification cache from fetched metadata (`meta.certification` / `ratings.rated`).
    func seed(id: String, certification: String?) {
        seed(id: id, rated: certification)
    }

    /// Seeds the certification cache from a fetched `TitleRatings` payload.
    func seed(from ratings: TitleRatings, id: String) {
        guard !id.isEmpty else { return }
        networkCheckedIDs.insert(id)
        seed(id: id, rated: ratings.rated)
    }

    /// Seeds the certification cache from a fetched `Title` and its optional certification string.
    func seed(from title: Title, certification: String?) {
        seed(id: title.card.id, rated: certification)
    }

    /// Batch-seeds certifications from fetched metadata without clobbering already-known ratings with `nil`.
    func seed(certifications: [String: String?]) {
        var changed = false
        for (id, raw) in certifications where !id.isEmpty {
            if let cleaned = Self.cleanCertification(raw) {
                if cache[id] != .some(cleaned) {
                    cache[id] = cleaned
                    changed = true
                }
            } else if cache[id] == nil {
                cache[id] = .some(nil)
                changed = true
            }
        }
        if changed {
            revision &+= 1
        }
    }

    // MARK: - Synchronous Cache Helpers (SwiftUI `body`-safe)

    /// Synchronously checks whether a title ID is allowed using only cached certifications.
    /// Safe to read inside SwiftUI `body`; pairs with `prefetchCertifications` / `filter*` in `.task`.
    func isCachedTitleAllowed(id: String, limit: ViewingLimit) -> Bool {
        _ = revision
        guard limit.isRestricted else { return true }
        if id.hasPrefix("local:") { return !limit.hideUnrated }
        if let entry = cache[id] {
            return limit.isAllowed(certification: entry)
        }
        return !limit.hideUnrated
    }

    func filterCached<T>(_ items: [T], limit: ViewingLimit, id: (T) -> String) -> [T] {
        _ = revision
        guard limit.isRestricted, !items.isEmpty else { return items }
        return items.filter { isCachedTitleAllowed(id: id($0), limit: limit) }
    }

    func filterCachedCards(_ cards: [Card], limit: ViewingLimit) -> [Card] {
        filterCached(cards, limit: limit, id: \.id)
    }

    func filterCachedResumes(_ items: [Resume], limit: ViewingLimit) -> [Resume] {
        filterCached(items, limit: limit, id: \.metaId)
    }

    func filterCachedSavedTitles(_ items: [SavedTitle], limit: ViewingLimit) -> [SavedTitle] {
        filterCached(items, limit: limit, id: \.id)
    }

    func filterCachedDownloads(_ items: [OfflineDownload], limit: ViewingLimit) -> [OfflineDownload] {
        filterCached(items, limit: limit, id: \.metaId)
    }

    func filterCachedCalendarEntries(_ items: [CalendarEntryInfo], limit: ViewingLimit) -> [CalendarEntryInfo] {
        filterCached(items, limit: limit, id: \.showId)
    }

    func filterCachedPlaylistEntries(_ items: [PlaylistEntry], limit: ViewingLimit) -> [PlaylistEntry] {
        filterCached(items, limit: limit, id: \.id)
    }

    // MARK: - Single & Batched Async Resolution (Off `@MainActor`)

    /// Resolves a single title's age certification off `@MainActor`.
    /// Uses local on-device `smartSearchV2` for fast browse filtering; when `allowNetworkRatings`
    /// is true (detail/playback/Watch Party gates), also consults `client.ratings`.
    func resolveCertification(
        id: String,
        name: String,
        kind: String,
        client: PolarClient?,
        allowNetworkRatings: Bool = false
    ) async -> String? {
        if id.hasPrefix("local:") { return nil }
        if let existing = cache[id] {
            if let existing {
                return existing
            }
            if !allowNetworkRatings || networkCheckedIDs.contains(id) || !id.hasPrefix("tt") {
                return nil
            }
        }

        guard let client else { return nil }

        let query = LookupQuery(
            id: id,
            name: name,
            kind: kind,
            skipLocalSearch: cache[id] != nil,
            allowNetworkRatings: allowNetworkRatings
        )
        let outcome = await Self.resolveSingleOffMainActor(query, client: client)
        guard !Task.isCancelled else { return cache[id] ?? nil }
        applyOutcomes([outcome])
        return cache[id] ?? nil
    }

    /// Resolves certifications for a batch of titles concurrently off `@MainActor` with bounded concurrency.
    @discardableResult
    func resolveCertifications(
        for items: [(id: String, name: String, kind: String)],
        client: PolarClient?,
        allowNetworkRatings: Bool = false,
        maxConcurrent: Int = ViewingLimitCertificationResolver.defaultBatchConcurrency
    ) async -> [String: String?] {
        guard !items.isEmpty else { return [:] }

        var queries: [LookupQuery] = []
        var seenIDs: Set<String> = []
        queries.reserveCapacity(items.count)

        for item in items {
            let id = item.id
            guard !id.isEmpty, !id.hasPrefix("local:"), seenIDs.insert(id).inserted else { continue }
            if let existing = cache[id] {
                if existing != nil { continue }
                if !allowNetworkRatings || networkCheckedIDs.contains(id) || !id.hasPrefix("tt") {
                    continue
                }
                queries.append(
                    LookupQuery(
                        id: id,
                        name: item.name,
                        kind: item.kind,
                        skipLocalSearch: true,
                        allowNetworkRatings: true
                    )
                )
            } else {
                queries.append(
                    LookupQuery(
                        id: id,
                        name: item.name,
                        kind: item.kind,
                        skipLocalSearch: false,
                        allowNetworkRatings: allowNetworkRatings
                    )
                )
            }
        }

        if let client, !queries.isEmpty {
            let outcomes = await Self.resolveBatchOffMainActor(
                queries,
                client: client,
                maxConcurrent: max(1, maxConcurrent)
            )
            if !Task.isCancelled {
                applyOutcomes(outcomes)
            }
        }

        var resolved: [String: String?] = [:]
        resolved.reserveCapacity(items.count)
        for item in items {
            resolved[item.id] = cache[item.id] ?? nil
        }
        return resolved
    }

    /// Pre-warms the certification cache for a list of cards off `@MainActor`.
    func prefetchCertifications(
        for cards: [Card],
        client: PolarClient?,
        allowNetworkRatings: Bool = false
    ) async {
        guard !cards.isEmpty else { return }
        _ = await resolveCertifications(
            for: cards.map { ($0.id, $0.name, $0.kind) },
            client: client,
            allowNetworkRatings: allowNetworkRatings
        )
    }

    // MARK: - Title & Collection Filtering Helpers

    func isTitleAllowed(
        id: String,
        name: String,
        kind: String,
        ratedHint: String? = nil,
        limit: ViewingLimit,
        client: PolarClient?,
        allowNetworkRatings: Bool = true
    ) async -> Bool {
        guard limit.isRestricted else { return true }
        if id.hasPrefix("local:") { return !limit.hideUnrated }

        if let cleaned = Self.cleanCertification(ratedHint) {
            seed(id: id, rated: cleaned)
            return limit.isAllowed(certification: cleaned)
        }

        let resolved = await resolveCertification(
            id: id,
            name: name,
            kind: kind,
            client: client,
            allowNetworkRatings: allowNetworkRatings
        )
        return limit.isAllowed(certification: resolved)
    }

    func isCardAllowed(
        _ card: Card,
        anime: AnimeCard? = nil,
        ratedHint: String? = nil,
        limit: ViewingLimit,
        client: PolarClient?,
        allowNetworkRatings: Bool = true
    ) async -> Bool {
        guard limit.isRestricted else { return true }
        if card.id.hasPrefix("local:") { return !limit.hideUnrated }

        if let anime {
            if Self.isAnimeBlockedByFlags(anime, limit: limit) {
                return false
            }
        }

        if let cleaned = Self.cleanCertification(ratedHint) {
            seed(id: card.id, rated: cleaned)
            return limit.isAllowed(certification: cleaned)
        }

        let resolved = await resolveCertification(
            id: card.id,
            name: card.name,
            kind: card.kind,
            client: client,
            allowNetworkRatings: allowNetworkRatings
        )
        return limit.isAllowed(certification: resolved)
    }

    /// Generic bounded-concurrency filter usable by Home, Library, Playlists, Calendar, Notifications, and Watch Party.
    func filterItems<T>(
        _ items: [T],
        limit: ViewingLimit,
        client: PolarClient?,
        allowNetworkRatings: Bool = false,
        id: (T) -> String,
        name: (T) -> String,
        kind: (T) -> String
    ) async -> [T] {
        guard limit.isRestricted, !items.isEmpty else { return items }
        let descriptors = items.map { (id: id($0), name: name($0), kind: kind($0)) }
        let certs = await resolveCertifications(
            for: descriptors,
            client: client,
            allowNetworkRatings: allowNetworkRatings
        )
        guard !Task.isCancelled else { return [] }
        return items.filter { item in
            let itemId = id(item)
            if itemId.hasPrefix("local:") { return !limit.hideUnrated }
            let cert = certs[itemId] ?? nil
            return limit.isAllowed(certification: cert)
        }
    }

    func filterCards(
        _ cards: [Card],
        limit: ViewingLimit,
        client: PolarClient?,
        allowNetworkRatings: Bool = false
    ) async -> [Card] {
        await filterItems(
            cards,
            limit: limit,
            client: client,
            allowNetworkRatings: allowNetworkRatings,
            id: \.id,
            name: \.name,
            kind: \.kind
        )
    }

    func filterAnime(
        _ items: [AnimeCard],
        limit: ViewingLimit,
        client: PolarClient?,
        allowNetworkRatings: Bool = false
    ) async -> [AnimeCard] {
        guard limit.isRestricted, !items.isEmpty else { return items }

        // Synchronously drop entries already blocked by AniList mature flag or adult genres before lookup.
        let candidates = items.filter { !Self.isAnimeBlockedByFlags($0, limit: limit) }
        guard !candidates.isEmpty else { return [] }

        let descriptors = candidates.map { item in
            let lookupName = item.titleEnglish ?? item.titleRomaji ?? item.name
            return (id: item.id, name: lookupName, kind: item.kind)
        }
        let certs = await resolveCertifications(
            for: descriptors,
            client: client,
            allowNetworkRatings: allowNetworkRatings
        )
        guard !Task.isCancelled else { return [] }

        return candidates.filter { item in
            let cert = certs[item.id] ?? nil
            return limit.isAllowed(anime: item, resolvedCertification: cert)
        }
    }

    func filterResumes(
        _ items: [Resume],
        limit: ViewingLimit,
        client: PolarClient?,
        allowNetworkRatings: Bool = false
    ) async -> [Resume] {
        await filterItems(
            items,
            limit: limit,
            client: client,
            allowNetworkRatings: allowNetworkRatings,
            id: \.metaId,
            name: \.name,
            kind: \.kind
        )
    }

    func filterSavedTitles(
        _ items: [SavedTitle],
        limit: ViewingLimit,
        client: PolarClient?,
        allowNetworkRatings: Bool = false
    ) async -> [SavedTitle] {
        await filterItems(
            items,
            limit: limit,
            client: client,
            allowNetworkRatings: allowNetworkRatings,
            id: \.id,
            name: \.name,
            kind: \.kind
        )
    }

    func filterDownloads(
        _ items: [OfflineDownload],
        limit: ViewingLimit,
        client: PolarClient?,
        allowNetworkRatings: Bool = false
    ) async -> [OfflineDownload] {
        await filterItems(
            items,
            limit: limit,
            client: client,
            allowNetworkRatings: allowNetworkRatings,
            id: \.metaId,
            name: \.name,
            kind: \.kind
        )
    }

    func filterPlaylistEntries(
        _ items: [PlaylistEntry],
        resolvedNames: [String: String] = [:],
        limit: ViewingLimit,
        client: PolarClient?,
        allowNetworkRatings: Bool = false
    ) async -> [PlaylistEntry] {
        await filterItems(
            items,
            limit: limit,
            client: client,
            allowNetworkRatings: allowNetworkRatings,
            id: \.id,
            name: { entry in
                if let resolved = resolvedNames[entry.id], !resolved.isEmpty {
                    return resolved
                }
                return entry.name ?? ""
            },
            kind: \.kind
        )
    }

    func filterCalendarEntries(
        _ items: [CalendarEntryInfo],
        limit: ViewingLimit,
        client: PolarClient?,
        allowNetworkRatings: Bool = false
    ) async -> [CalendarEntryInfo] {
        await filterItems(
            items,
            limit: limit,
            client: client,
            allowNetworkRatings: allowNetworkRatings,
            id: \.showId,
            name: \.showName,
            kind: { _ in "series" }
        )
    }

    // MARK: - Private Off-MainActor Batch Worker

    nonisolated private static func cleanCertification(_ raw: String?) -> String? {
        guard let trimmed = raw?.trimmingCharacters(in: .whitespacesAndNewlines), !trimmed.isEmpty else {
            return nil
        }
        return trimmed
    }

    nonisolated private static func isAnimeBlockedByFlags(_ item: AnimeCard, limit: ViewingLimit) -> Bool {
        guard let maxAge = limit.limit else { return false }
        if item.mature, maxAge < 18 { return true }
        for genre in item.genres {
            let lower = genre.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
            if lower == "hentai", maxAge < 18 { return true }
            if lower == "ecchi", maxAge < 16 { return true }
        }
        return false
    }

    nonisolated private static func resolveBatchOffMainActor(
        _ queries: [LookupQuery],
        client: PolarClient,
        maxConcurrent: Int
    ) async -> [LookupOutcome] {
        guard !queries.isEmpty else { return [] }
        return await withTaskGroup(of: LookupOutcome.self, returning: [LookupOutcome].self) { group in
            var nextIndex = 0
            let initialCount = min(maxConcurrent, queries.count)
            for _ in 0..<initialCount {
                let query = queries[nextIndex]
                nextIndex += 1
                group.addTask {
                    await resolveSingleOffMainActor(query, client: client)
                }
            }

            var outcomes: [LookupOutcome] = []
            outcomes.reserveCapacity(queries.count)

            while let outcome = await group.next() {
                outcomes.append(outcome)
                if !Task.isCancelled, nextIndex < queries.count {
                    let query = queries[nextIndex]
                    nextIndex += 1
                    group.addTask {
                        await resolveSingleOffMainActor(query, client: client)
                    }
                }
            }
            return outcomes
        }
    }

    nonisolated private static func resolveSingleOffMainActor(
        _ query: LookupQuery,
        client: PolarClient
    ) async -> LookupOutcome {
        var discovered: [DiscoveredCert] = []

        // 1. Local on-device PSRC v2 lookup by title name, matched strictly on canonical ID.
        if !query.skipLocalSearch {
            let trimmedName = query.name.trimmingCharacters(in: .whitespacesAndNewlines)
            if !trimmedName.isEmpty {
                let req = SmartSearchRequestFfi(
                    query: trimmedName,
                    limit: 12,
                    excludeSignals: [],
                    allowAnime: true,
                    certMax: nil,
                    hideUnrated: false,
                    pivot: nil
                )
                let out = await client.smartSearchV2(req: req)
                if Task.isCancelled {
                    return LookupOutcome(id: query.id, certification: nil, checkedNetwork: false, discovered: [])
                }
                let allHits = out.hits + out.neighbors
                discovered.reserveCapacity(allHits.count)
                var directMatch: String?
                for hit in allHits {
                    guard let label = ViewingLimit.certificationLabel(forBucket: hit.certBucket) else { continue }
                    discovered.append(DiscoveredCert(id: hit.card.id, certification: label))
                    if directMatch == nil && hit.card.id == query.id {
                        directMatch = label
                    }
                }
                if let directMatch {
                    return LookupOutcome(
                        id: query.id,
                        certification: directMatch,
                        checkedNetwork: false,
                        discovered: discovered
                    )
                }
            }
        }

        // 2. Consult ratings metadata (`rated`) when enabled for detail/playback/explicit lookups.
        if query.allowNetworkRatings, query.id.hasPrefix("tt") {
            let ratings = await client.ratings(imdbId: query.id, kind: query.kind)
            if Task.isCancelled {
                return LookupOutcome(id: query.id, certification: nil, checkedNetwork: false, discovered: discovered)
            }
            let cleaned = cleanCertification(ratings.rated)
            return LookupOutcome(
                id: query.id,
                certification: cleaned,
                checkedNetwork: true,
                discovered: discovered
            )
        }

        return LookupOutcome(
            id: query.id,
            certification: nil,
            checkedNetwork: false,
            discovered: discovered
        )
    }

    private func applyOutcomes(_ outcomes: [LookupOutcome]) {
        var changed = false
        for outcome in outcomes {
            for hit in outcome.discovered {
                if cache[hit.id] != .some(hit.certification) {
                    cache[hit.id] = hit.certification
                    changed = true
                }
            }
            if outcome.checkedNetwork {
                networkCheckedIDs.insert(outcome.id)
            }
            if let cert = outcome.certification {
                if cache[outcome.id] != .some(cert) {
                    cache[outcome.id] = cert
                    changed = true
                }
            } else if cache[outcome.id] == nil {
                cache[outcome.id] = .some(nil)
                changed = true
            }
        }
        if changed {
            revision &+= 1
        }
    }
}

/// Ensures `PolarCardStyle` honors `showCardTitles == false` by suppressing card details
/// when titles are hidden (`APPLE-31`).
enum PolarityCardStyleHelper {
    static func effectiveCardStyle(for settings: PolarSettingsDocument) -> PolarCardStyle {
        var style = settings.cardStyle
        if !style.showTitles {
            style.showDetails = false
        }
        return style
    }
}

extension View {
    /// Applies `.polarPreferences(settings)` with the `showCardTitles == false` details guard (`APPLE-31`).
    func polarityPreferences(_ settings: PolarSettingsDocument) -> some View {
        self
            .polarPreferences(settings)
            .environment(\.polarCardStyle, PolarityCardStyleHelper.effectiveCardStyle(for: settings))
    }
}
