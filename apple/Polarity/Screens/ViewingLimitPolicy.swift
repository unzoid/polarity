import Foundation
import PolarFFI
import PolarKit
import SwiftUI

/// Active profile parental viewing restrictions (`viewingLimit` / `hideUnrated`),
/// matching `src/lib/catalog/ageRating.ts`, `src/lib/catalog/viewingLimit.ts`,
/// and `src/lib/catalog/smartSearch.ts::viewingLimitToCertMax`.
struct ViewingLimit: Equatable, Sendable {
    static let notice = "Not shown at this profile's limit"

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
        "R": 17,
        "NC-17": 18,
        "X": 18,
        "TV-Y": 0,
        "TV-Y7": 7,
        "TV-Y7-FV": 7,
        "TV-G": 0,
        "TV-PG": 10,
        "TV-14": 14,
        "TV-MA": 17,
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

/// Centralized Guardian PIN policy for Profile creation, editing, and deletion (`APPLE-2`).
enum ProfileGuardPolicy {
    /// Returns the profile whose PIN must be verified before adding a new profile.
    /// Whenever any PIN-locked profile exists, adding a profile requires Guardian PIN verification
    /// so restricted profiles cannot bypass parental controls by creating a new unrestricted profile.
    static func guardProfileForCreation(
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

    /// Returns the profile whose PIN must be verified before editing or deleting `target`.
    static func guardProfileForManagement(
        of target: AccountProfile,
        profiles: [AccountProfile],
        activeProfile: AccountProfile?
    ) -> AccountProfile? {
        if target.hasPin { return target }
        if target.viewingLimit != nil || activeProfile?.viewingLimit != nil {
            return guardProfileForCreation(profiles: profiles, activeProfile: activeProfile)
        }
        return nil
    }
}

/// Resolves and caches age certifications for catalog cards and title details using the local PSRC v2
/// smart-search index and optional `PolarClient.ratings` metadata without touching `PolarKit`.
@MainActor
final class ViewingLimitCertificationResolver {
    static let shared = ViewingLimitCertificationResolver()

    /// Cached certification by title ID (`nil` inner value means checked and unrated/unknown).
    private var cache: [String: String?] = [:]

    private init() {}

    func cachedCertification(for id: String) -> String?? {
        cache[id]
    }

    func seed(from hits: [SmartHitFfi]) {
        for hit in hits {
            guard let label = ViewingLimit.certificationLabel(forBucket: hit.certBucket) else { continue }
            cache[hit.card.id] = label
        }
    }

    func seed(id: String, rated: String?) {
        guard !id.isEmpty else { return }
        if let rated = rated?.trimmingCharacters(in: .whitespacesAndNewlines), !rated.isEmpty {
            cache[id] = rated
        } else if cache[id] == nil {
            cache[id] = .some(nil)
        }
    }

    /// Resolves a title's age certification. Uses local on-device `smartSearchV2` for fast browse filtering;
    /// when `allowNetworkRatings` is true (detail/playback gates), also consults `client.ratings`.
    func resolveCertification(
        id: String,
        name: String,
        kind: String,
        client: PolarClient?,
        allowNetworkRatings: Bool = false
    ) async -> String? {
        if let existing = cache[id] {
            if let existing {
                return existing
            }
            if !allowNetworkRatings {
                return nil
            }
        }

        guard let client else { return nil }

        // 1. Local on-device PSRC v2 lookup by title name, matched strictly on canonical ID.
        let trimmedName = name.trimmingCharacters(in: .whitespacesAndNewlines)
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
            let allHits = out.hits + out.neighbors
            seed(from: allHits)
            if let match = allHits.first(where: { $0.card.id == id }),
               let label = ViewingLimit.certificationLabel(forBucket: match.certBucket) {
                cache[id] = label
                return label
            }
        }

        // 2. For single-title detail/playback checks, consult ratings metadata (`rated`) if available.
        if allowNetworkRatings, id.hasPrefix("tt") {
            let r = await client.ratings(imdbId: id, kind: kind)
            guard !Task.isCancelled else { return nil }
            if let rated = r.rated?.trimmingCharacters(in: .whitespacesAndNewlines), !rated.isEmpty {
                cache[id] = rated
                return rated
            }
        }

        guard !Task.isCancelled else { return nil }
        cache[id] = .some(nil)
        return nil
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
        if card.id.hasPrefix("local:") { return true }

        if let anime {
            if anime.mature, (limit.limit ?? Int.max) < 18 { return false }
            for genre in anime.genres {
                let lower = genre.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
                if lower == "hentai", (limit.limit ?? Int.max) < 18 { return false }
                if lower == "ecchi", (limit.limit ?? Int.max) < 16 { return false }
            }
        }

        if let ratedHint = ratedHint?.trimmingCharacters(in: .whitespacesAndNewlines), !ratedHint.isEmpty {
            cache[card.id] = ratedHint
            return limit.isAllowed(certification: ratedHint)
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

    func filterCards(
        _ cards: [Card],
        limit: ViewingLimit,
        client: PolarClient?
    ) async -> [Card] {
        guard limit.isRestricted, !cards.isEmpty else { return cards }
        var out: [Card] = []
        out.reserveCapacity(cards.count)
        for card in cards {
            if Task.isCancelled { return out }
            let cert = await resolveCertification(
                id: card.id,
                name: card.name,
                kind: card.kind,
                client: client,
                allowNetworkRatings: false
            )
            if limit.isAllowed(certification: cert) {
                out.append(card)
            }
        }
        return out
    }

    func filterAnime(
        _ items: [AnimeCard],
        limit: ViewingLimit,
        client: PolarClient?
    ) async -> [AnimeCard] {
        guard limit.isRestricted, !items.isEmpty else { return items }
        var out: [AnimeCard] = []
        out.reserveCapacity(items.count)
        for item in items {
            if Task.isCancelled { return out }
            if item.mature, (limit.limit ?? Int.max) < 18 { continue }
            var genreBlocked = false
            for genre in item.genres {
                let lower = genre.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
                if (lower == "hentai" && (limit.limit ?? Int.max) < 18)
                    || (lower == "ecchi" && (limit.limit ?? Int.max) < 16) {
                    genreBlocked = true
                    break
                }
            }
            if genreBlocked { continue }

            let lookupName = item.titleEnglish ?? item.titleRomaji ?? item.name
            let cert = await resolveCertification(
                id: item.id,
                name: lookupName,
                kind: item.kind,
                client: client,
                allowNetworkRatings: false
            )
            if limit.isAllowed(anime: item, resolvedCertification: cert) {
                out.append(item)
            }
        }
        return out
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
