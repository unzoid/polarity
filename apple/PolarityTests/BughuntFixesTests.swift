import CoreGraphics
import Foundation
import PolarFFI
import PolarKit
import SwiftUI
import Testing
@testable import Polarity

@Suite("Apple Screen Audit Regression Tests")
struct BughuntFixesTests {
    // MARK: - Helpers

    private static func makeDate(year: Int, month: Int, day: Int) -> Date {
        var cal = Calendar(identifier: .gregorian)
        cal.timeZone = TimeZone(secondsFromGMT: 0)!
        return cal.date(from: DateComponents(year: year, month: month, day: day, hour: 12))!
    }

    private static func makeProfile(
        id: String,
        name: String,
        hasPin: Bool = false,
        viewingLimit: UInt8? = nil,
        hideUnrated: Bool = false
    ) -> AccountProfile {
        AccountProfile(
            id: id,
            name: name,
            avatar: "fox",
            position: 0,
            hasPin: hasPin,
            viewingLimit: viewingLimit,
            hideUnrated: hideUnrated
        )
    }

    private static func makeCard(
        id: String,
        poster: String? = "https://example.com/poster.jpg",
        background: String? = nil
    ) -> Card {
        Card(
            id: id,
            kind: "movie",
            name: "Title \(id)",
            poster: poster,
            background: background,
            logo: nil,
            releaseInfo: "2024",
            rating: "8.0"
        )
    }

    private static func makeAnimeCard(
        id: String = "anilist:1",
        genres: [String] = ["Adventure"],
        mature: Bool = false
    ) -> AnimeCard {
        AnimeCard(
            id: id,
            kind: "series",
            name: "Sample Anime",
            titleEnglish: "Sample Anime",
            titleRomaji: "Sample Anime",
            titleNative: nil,
            poster: "https://example.com/poster.jpg",
            background: nil,
            description: nil,
            year: 2025,
            score: 8.2,
            genres: genres,
            format: "TV",
            status: "RELEASING",
            episodes: 12,
            duration: 24,
            seasonHint: nil,
            seasonLabel: nil,
            airingAt: nil,
            airingEpisode: nil,
            airingLabel: nil,
            malId: nil,
            anilistId: 1,
            kitsuId: nil,
            mature: mature
        )
    }

    private static func makeEpisode(season: UInt32, episode: UInt32) -> Episode {
        Episode(
            id: "tt0000001:\(season):\(episode)",
            season: season,
            episode: episode,
            title: "Episode \(episode)",
            overview: nil,
            thumbnail: nil,
            released: "2025-01-01"
        )
    }

    // MARK: - APPLE-1: Non-Gregorian Calendars

    @Test("APPLE-1: Anime archive years always use Gregorian calendar and clamp maxYear >= 1970")
    func animeArchiveYearsNonGregorian() {
        let sampleDate = Self.makeDate(year: 2026, month: 7, day: 15)
        let calendars: [Calendar.Identifier] = [
            .gregorian,
            .japanese,
            .republicOfChina,
            .islamicCivil,
            .buddhist,
        ]
        for id in calendars {
            var cal = Calendar(identifier: id)
            cal.timeZone = TimeZone(secondsFromGMT: 0)!
            let years = AnimeCatalogHelpers.archiveYears(for: sampleDate, calendar: cal)
            #expect(years.first == 2027)
            #expect(years.last == 1970)
            #expect(years.count == (2027 - 1970 + 1))

            let season = AnimeSeasonOption.current(date: sampleDate, calendar: cal)
            #expect(season.year == 2026)
            #expect(season.season == .summer)
        }

        // Clamping protects against any sub-1970 year input.
        #expect(AnimeCatalogHelpers.clampedArchiveYears(maxYear: 8) == [1970])
        #expect(AnimeCatalogHelpers.clampedArchiveYears(maxYear: 0) == [1970])
        #expect(AnimeCatalogHelpers.clampedArchiveYears(maxYear: 1969) == [1970])
        #expect(AnimeCatalogHelpers.clampedArchiveYears(maxYear: 1970) == [1970])
        #expect(AnimeCatalogHelpers.clampedArchiveYears(maxYear: 1972) == [1972, 1971, 1970])
    }

    @Test("APPLE-1: Calendar ISO month prefix stays Gregorian across non-Gregorian device calendars")
    func calendarIsoMonthPrefixNonGregorian() {
        let sampleDate = Self.makeDate(year: 2026, month: 7, day: 15)
        for id in [Calendar.Identifier.gregorian, .japanese, .republicOfChina, .islamicCivil, .buddhist] {
            var cal = Calendar(identifier: id)
            cal.timeZone = TimeZone(secondsFromGMT: 0)!
            #expect(CalendarView.isoMonthPrefix(for: sampleDate, calendar: cal) == "2026-07-")
        }
    }

    // MARK: - APPLE-2: Viewing Limits & Guardian PIN Policy

    @Test("APPLE-2: ViewingLimit maps age limits, certifications, buckets, hideUnrated, and anime")
    func viewingLimitFiltering() {
        #expect(ViewingLimit.certMaxBucket(for: nil) == nil)
        #expect(ViewingLimit.certMaxBucket(for: 7) == 1)
        #expect(ViewingLimit.certMaxBucket(for: 10) == 2)
        #expect(ViewingLimit.certMaxBucket(for: 13) == 3)
        #expect(ViewingLimit.certMaxBucket(for: 17) == 4)
        #expect(ViewingLimit.certMaxBucket(for: 18) == 5)

        #expect(ViewingLimit.minAge(for: "G") == 0)
        #expect(ViewingLimit.minAge(for: "TV-PG") == 10)
        #expect(ViewingLimit.minAge(for: "PG-13") == 13)
        #expect(ViewingLimit.minAge(for: "R") == 17)
        #expect(ViewingLimit.minAge(for: "FSK 12") == 12)
        #expect(ViewingLimit.minAge(for: "16+") == 16)
        #expect(ViewingLimit.minAge(for: "NR") == nil)
        #expect(ViewingLimit.minAge(for: "Unrated") == nil)
        #expect(ViewingLimit.minAge(for: nil) == nil)

        let kidsStrict = ViewingLimit(limit: 10, hideUnrated: true)
        #expect(kidsStrict.isAllowed(certification: "G"))
        #expect(kidsStrict.isAllowed(certification: "PG"))
        #expect(kidsStrict.isAllowed(certification: "TV-PG"))
        #expect(!kidsStrict.isAllowed(certification: "PG-13"))
        #expect(!kidsStrict.isAllowed(certification: "TV-MA"))
        #expect(!kidsStrict.isAllowed(certification: nil))
        #expect(!kidsStrict.isAllowed(certification: "NR"))
        #expect(kidsStrict.isAllowed(certBucket: 2))
        #expect(!kidsStrict.isAllowed(certBucket: 3))
        #expect(!kidsStrict.isAllowed(certBucket: 0))

        let kidsPermissiveUnrated = ViewingLimit(limit: 10, hideUnrated: false)
        #expect(kidsPermissiveUnrated.isAllowed(certification: nil))
        #expect(kidsPermissiveUnrated.isAllowed(certBucket: 0))
        #expect(!kidsPermissiveUnrated.isAllowed(certification: "R"))

        let matureAnime = Self.makeAnimeCard(genres: ["Action"], mature: true)
        let ecchiAnime = Self.makeAnimeCard(genres: ["Comedy", "Ecchi"], mature: false)
        let familyAnime = Self.makeAnimeCard(genres: ["Adventure"], mature: false)
        #expect(!kidsStrict.isAllowed(anime: matureAnime, resolvedCertification: "PG"))
        #expect(!kidsStrict.isAllowed(anime: ecchiAnime, resolvedCertification: "PG"))
        #expect(!kidsStrict.isAllowed(anime: familyAnime, resolvedCertification: nil))
        #expect(kidsStrict.isAllowed(anime: familyAnime, resolvedCertification: "TV-PG"))
        #expect(kidsPermissiveUnrated.isAllowed(anime: familyAnime, resolvedCertification: nil))

        let unrestricted = ViewingLimit(limit: nil, hideUnrated: true)
        #expect(unrestricted.isAllowed(certification: "NC-17"))
        #expect(unrestricted.isAllowed(anime: matureAnime))
    }

    @Test("APPLE-2: ProfileGuardPolicy gates Add Profile and management behind Guardian PIN")
    func profileGuardPolicy() {
        let guardian = Self.makeProfile(id: "p-adult", name: "Parent", hasPin: true, viewingLimit: nil)
        let kids = Self.makeProfile(id: "p-kids", name: "Kids", hasPin: false, viewingLimit: 10, hideUnrated: true)
        let teenLocked = Self.makeProfile(id: "p-teen", name: "Teen", hasPin: true, viewingLimit: 13)

        // While Kids profile is active, creating a new profile requires Guardian PIN.
        #expect(ProfileGuardPolicy.guardProfileForCreation(profiles: [guardian, kids], activeProfile: kids)?.id == "p-adult")
        // Editing/deleting Kids profile also requires Guardian PIN.
        #expect(ProfileGuardPolicy.guardProfileForManagement(of: kids, profiles: [guardian, kids], activeProfile: kids)?.id == "p-adult")
        // Editing a PIN-locked target verifies that target's PIN.
        #expect(ProfileGuardPolicy.guardProfileForManagement(of: teenLocked, profiles: [guardian, teenLocked], activeProfile: guardian)?.id == "p-teen")

        // When no profile has a PIN, no PIN gate is required.
        let unlockedAdult = Self.makeProfile(id: "p-open", name: "Open", hasPin: false)
        #expect(ProfileGuardPolicy.guardProfileForCreation(profiles: [unlockedAdult, kids], activeProfile: kids) == nil)
    }

    // MARK: - APPLE-4: Add-on Deep-Link URL Validation

    @Test("APPLE-4: AddonDeepLinkValidator accepts valid public HTTPS manifests and blocks unsafe targets")
    func addonDeepLinkValidation() {
        switch AddonDeepLinkValidator.validateDeepLinkURL("https://addons.example.com/v1/manifest.json") {
        case .success(let normalized):
            #expect(normalized == "https://addons.example.com/v1/manifest.json")
        case .failure(let err):
            Issue.record("Unexpected validation failure: \(err)")
        }

        switch AddonDeepLinkValidator.validateDeepLinkURL("stremio://addons.example.com/manifest.json") {
        case .success(let normalized):
            #expect(normalized == "https://addons.example.com/manifest.json")
        case .failure(let err):
            Issue.record("Unexpected stremio:// validation failure: \(err)")
        }

        #expect(AddonDeepLinkValidator.validateDeepLinkURL("http://addons.example.com/manifest.json") == .failure(.requiresHTTPS))
        #expect(AddonDeepLinkValidator.validateDeepLinkURL("https://user:pass@addons.example.com/manifest.json") == .failure(.credentialsNotAllowed))
        #expect(AddonDeepLinkValidator.validateDeepLinkURL("https://addons.example.com/manifest.json#frag") == .failure(.fragmentNotAllowed))
        #expect(AddonDeepLinkValidator.validateDeepLinkURL("https://addons.example.com/not-a-manifest") == .failure(.invalidManifestPath))

        let blockedHosts = [
            "https://localhost/manifest.json",
            "https://sub.localhost/manifest.json",
            "https://nas.local/manifest.json",
            "https://intranet/manifest.json",
            "https://127.0.0.1/manifest.json",
            "https://127.1/manifest.json",
            "https://10.0.0.5/manifest.json",
            "https://172.16.0.5/manifest.json",
            "https://192.168.1.10/manifest.json",
            "https://169.254.169.254/latest/meta-data/manifest.json",
            "https://metadata.google.internal/manifest.json",
            "https://[::1]/manifest.json",
            "https://[::ffff:192.168.1.1]/manifest.json",
            "https://[fe80::1]/manifest.json",
            "https://[fc00::1]/manifest.json",
        ]
        for url in blockedHosts {
            #expect(
                AddonDeepLinkValidator.validateDeepLinkURL(url) == .failure(.localOrPrivateHost),
                "Expected localOrPrivateHost rejection for \(url)"
            )
        }

        #expect(!AddonDeepLinkValidator.isLocalOrPrivateHost("1.1.1.1"))
        #expect(!AddonDeepLinkValidator.isLocalOrPrivateHost("catalog.example.org"))
    }

    // MARK: - APPLE-7: Watch Party Invite Code Extraction

    @Test("APPLE-7: WatchPartySheetView.extractPartyCode parses share prose, URLs, and raw codes")
    @MainActor
    func watchPartyExtractCode() {
        let proseWithDeepLink = "Watch Dune with me on Polarity · polarity://party/AB23CD (Party code: AB23CD)"
        #expect(WatchPartySheetView.extractPartyCode(from: proseWithDeepLink) == "AB23CD")

        let proseWithWebLink = "Watch with me on Polarity · https://getpolar.app/party/?t=XY98ZW"
        #expect(WatchPartySheetView.extractPartyCode(from: proseWithWebLink) == "XY98ZW")

        let proseWithCodeTokenOnly = "Join my room on Polarity (Party code: K9M2P4)!"
        #expect(WatchPartySheetView.extractPartyCode(from: proseWithCodeTokenOnly) == "K9M2P4")

        let schemeLessURL = "getpolar.app/party/Q7R8S9"
        #expect(WatchPartySheetView.extractPartyCode(from: schemeLessURL) == "Q7R8S9")

        let rawHyphenated = "ab-23-cd"
        #expect(WatchPartySheetView.extractPartyCode(from: rawHyphenated) == "AB23CD")
    }

    // MARK: - APPLE-14: Fine-Scrub Incremental Deltas

    @Test("APPLE-14: PlayerScrubber fine-scrub sensitivity transition never snaps backward")
    @MainActor
    func scrubberIncrementalSensitivityTransition() {
        let width: CGFloat = 300
        let duration: Double = 300

        // Scrub +150pt at 1.0x sensitivity -> 150s
        let step1 = PlayerScrubber.nextScrubPosition(current: 0, deltaX: 150, absY: 0, width: width, duration: duration)
        #expect(abs(step1.position - 150) < 0.001)
        #expect(step1.speedLabel == nil)

        // Move vertically into half-speed zone (absY = 60) and move +10pt right -> must advance by +5s to 155s (never snap back!)
        let step2 = PlayerScrubber.nextScrubPosition(current: step1.position, deltaX: 10, absY: 60, width: width, duration: duration)
        #expect(abs(step2.position - 155) < 0.001)
        #expect(step2.speedLabel == "Half-Speed Scrubbing")

        // Move vertically into quarter-speed zone (absY = 120) and move +20pt right -> must advance by +5s to 160s
        let step3 = PlayerScrubber.nextScrubPosition(current: step2.position, deltaX: 20, absY: 120, width: width, duration: duration)
        #expect(abs(step3.position - 160) < 0.001)
        #expect(step3.speedLabel == "Fine Scrubbing")

        // Clamps cleanly at edges.
        let clampedEnd = PlayerScrubber.nextScrubPosition(current: 295, deltaX: 50, absY: 0, width: width, duration: duration)
        #expect(clampedEnd.position == duration)
        #expect(clampedEnd.hitEdge)

        let clampedStart = PlayerScrubber.nextScrubPosition(current: 5, deltaX: -50, absY: 0, width: width, duration: duration)
        #expect(clampedStart.position == 0)
        #expect(clampedStart.hitEdge)
    }

    // MARK: - APPLE-29: Search Scope Fallback & Discover Pagination Deduplication

    @Test("APPLE-29: SearchView.resolveEffectiveScope falls back to .all when selected scope is absent")
    @MainActor
    func searchScopeFallback() {
        let available: [SearchView.ResultScope] = [.all, .movies, .people]
        #expect(SearchView.resolveEffectiveScope(selected: .anime, available: available) == .all)
        #expect(SearchView.resolveEffectiveScope(selected: .movies, available: available) == .movies)
        #expect(SearchView.resolveEffectiveScope(selected: .series, available: []) == .all)
    }

    @Test("APPLE-29: CatalogGridContent.appendUniqueWithArtwork deduplicates within page and enforces artwork")
    @MainActor
    func discoverPaginationDedupeAndArtwork() {
        let existing = [Self.makeCard(id: "tt1")]
        let incoming = [
            Self.makeCard(id: "tt1"),                                      // duplicate of existing
            Self.makeCard(id: "tt2", poster: nil, background: nil),        // missing artwork
            Self.makeCard(id: "tt3", poster: "https://example.com/3.jpg"), // valid
            Self.makeCard(id: "tt3", poster: "https://example.com/3.jpg"), // duplicate within incoming
            Self.makeCard(id: "tt4", poster: nil, background: "https://example.com/4bg.jpg"), // valid via background
        ]
        let merged = CatalogGridContent.appendUniqueWithArtwork(existing: existing, incoming: incoming)
        #expect(merged.map(\.id) == ["tt1", "tt3", "tt4"])

        // Repeated duplicate page terminates pagination (`added.isEmpty == true`) even when prior cards were filtered out.
        var seenIds = Set<String>()
        let page1 = [Self.makeCard(id: "tt10"), Self.makeCard(id: "tt11")]
        let added1 = CatalogGridContent.filterUnseenWithArtwork(incoming: page1, seenIds: &seenIds)
        #expect(added1.map(\.id) == ["tt10", "tt11"])
        let addedRepeat = CatalogGridContent.filterUnseenWithArtwork(incoming: page1, seenIds: &seenIds)
        #expect(addedRepeat.isEmpty)
    }

    // MARK: - APPLE-30: Per-Season Episode Flag Lookup

    @Test("APPLE-30: EpisodeFlagLookup isolates per-season filler/recap flags in multi-season modes")
    func episodeFlagLookupSeasonIsolation() {
        let s1e2 = Self.makeEpisode(season: 1, episode: 2)
        let s2e2 = Self.makeEpisode(season: 2, episode: 2)
        let s2e5 = Self.makeEpisode(season: 2, episode: 5)
        let s0e2 = Self.makeEpisode(season: 0, episode: 2)

        let season1Flags = EpisodeFlagSet(filler: [2], recap: [3])
        let season2Flags = EpisodeFlagSet(filler: [5], recap: [2])
        let bySeason: [UInt32: EpisodeFlagSet] = [1: season1Flags, 2: season2Flags]

        // Non-absolute multi-season mode (e.g. custom TMDB order or non-continuous absolute):
        #expect(EpisodeFlagLookup.isFiller(episode: s1e2, flagNumber: 2, absoluteFlags: season1Flags, flagsBySeason: bySeason, useAbsoluteFlags: false))
        #expect(!EpisodeFlagLookup.isFiller(episode: s2e2, flagNumber: 2, absoluteFlags: season1Flags, flagsBySeason: bySeason, useAbsoluteFlags: false))
        #expect(EpisodeFlagLookup.isRecap(episode: s2e2, flagNumber: 2, absoluteFlags: season1Flags, flagsBySeason: bySeason, useAbsoluteFlags: false))
        #expect(EpisodeFlagLookup.isFiller(episode: s2e5, flagNumber: 5, absoluteFlags: season1Flags, flagsBySeason: bySeason, useAbsoluteFlags: false))
        // Specials (season 0) never inherit regular season filler/recap flags.
        #expect(!EpisodeFlagLookup.isFiller(episode: s0e2, flagNumber: 2, absoluteFlags: season1Flags, flagsBySeason: bySeason, useAbsoluteFlags: false))

        // Continuous absolute mode uses absolute flags with absolute numbering.
        let absFlags = EpisodeFlagSet(filler: [26], recap: [])
        #expect(EpisodeFlagLookup.isFiller(episode: s2e2, flagNumber: 26, absoluteFlags: absFlags, flagsBySeason: bySeason, useAbsoluteFlags: true))
        #expect(!EpisodeFlagLookup.isFiller(episode: s2e2, flagNumber: 2, absoluteFlags: absFlags, flagsBySeason: bySeason, useAbsoluteFlags: true))
    }

    // MARK: - APPLE-31: Card Titles Suppression & TitleDrawerOverlay Non-Negative Frame

    @Test("APPLE-31: PolarityCardStyleHelper clears showDetails when showCardTitles is false")
    func cardStyleSuppressesDetailsWhenTitlesHidden() {
        var settings = PolarSettingsDocument()
        settings.showCardTitles = false
        settings.showCardDetails = true
        let hiddenStyle = PolarityCardStyleHelper.effectiveCardStyle(for: settings)
        #expect(!hiddenStyle.showTitles)
        #expect(!hiddenStyle.showDetails)

        settings.showCardTitles = true
        settings.showCardDetails = true
        let shownStyle = PolarityCardStyleHelper.effectiveCardStyle(for: settings)
        #expect(shownStyle.showTitles)
        #expect(shownStyle.showDetails)
    }

    @Test("APPLE-31: TitleDrawerOverlay.restFrame clamps dimensions to >= 0 for zero and compact geometry")
    func titleDrawerRestFrameNeverNegative() {
        let zeroCompact = TitleDrawerOverlay.restFrame(
            geoSize: .zero,
            safeAreaInsets: EdgeInsets(),
            isRegularWidth: false
        )
        #expect(zeroCompact.screen.width >= 0)
        #expect(zeroCompact.screen.height >= 0)
        #expect(zeroCompact.rest.width >= 0)
        #expect(zeroCompact.rest.height >= 0)

        let zeroRegular = TitleDrawerOverlay.restFrame(
            geoSize: .zero,
            safeAreaInsets: EdgeInsets(),
            isRegularWidth: true
        )
        #expect(zeroRegular.rest.width >= 0)
        #expect(zeroRegular.rest.height >= 0)

        let narrowRegular = TitleDrawerOverlay.restFrame(
            geoSize: CGSize(width: 40, height: 10),
            safeAreaInsets: EdgeInsets(top: 44, leading: 0, bottom: 0, trailing: 0),
            isRegularWidth: true
        )
        #expect(narrowRegular.rest.width >= 0)
        #expect(narrowRegular.rest.height >= 0)
    }
}
