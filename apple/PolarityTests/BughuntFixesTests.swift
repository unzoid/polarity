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

        // An unrestricted profile without a PIN can add a profile without being prompted for another user's PIN,
        // while editing a restricted Kids profile still requires a Guardian PIN.
        let unlockedAdult = Self.makeProfile(id: "p-open", name: "Open", hasPin: false)
        #expect(ProfileGuardPolicy.guardProfileForCreation(profiles: [guardian, unlockedAdult], activeProfile: unlockedAdult) == nil)
        #expect(ProfileGuardPolicy.guardProfileForManagement(of: kids, profiles: [guardian, unlockedAdult, kids], activeProfile: unlockedAdult)?.id == "p-adult")

        // When no profile has a PIN, no PIN gate is required even from Kids.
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

    // MARK: - Wave 3 Polish & Security Regression Coverage

    private static func makeClient() throws -> (PolarClient, URL) {
        let dir = FileManager.default.temporaryDirectory
            .appendingPathComponent("polar-bughunt-tests-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        let paths = ClientPaths(
            dataDir: dir.path,
            cacheDir: dir.appendingPathComponent("cache").path,
            downloadsDir: dir.appendingPathComponent("downloads").path
        )
        let client = try PolarClient(paths: paths, secrets: InMemoryKeychainStore(), events: nil)
        return (client, dir)
    }

    private static func makeScoredSource(
        addon: String = "AddonA",
        url: String = "https://media.example.org/stream.mkv",
        resolution: UInt16 = 1080,
        dolbyVision: Bool = false,
        codec: String? = "hevc",
        lowQuality: Bool = false,
        languages: [String] = ["en"],
        tags: [String] = [],
        source: String? = "WEB-DL"
    ) -> ScoredSourceItem {
        ScoredSourceItem(
            source: Source(
                addon: addon,
                label: "\(resolution)p",
                text: "Open Film",
                url: url,
                headers: [],
                otherEpisode: false,
                streamJson: #"{"url":"\#(url)"}"#
            ),
            quality: SourceQualityInfo(
                resolution: resolution,
                hdr: false,
                hdr10Plus: false,
                dolbyVision: dolbyVision,
                codec: codec,
                sizeBytes: 4_000_000_000,
                lowQualitySource: lowQuality,
                languages: languages,
                tags: tags,
                source: source
            ),
            score: 80,
            rankPosition: 1,
            reasons: []
        )
    }

    @Test("PinAttemptLimiter enforces 3 free attempts, exponential backoff ladder, persistence, and clear")
    @MainActor
    func pinAttemptLimiterBackoffAndReset() {
        let suiteName = "polarity.bughunt.pin.\(UUID().uuidString)"
        let defaults = UserDefaults(suiteName: suiteName)!
        defer { defaults.removePersistentDomain(forName: suiteName) }

        let key = "polarity.pinTries.test"
        let limiter = PinAttemptLimiter(defaults: defaults, storageKey: key)
        let profileId = "profile-guardian"
        let otherProfileId = "profile-teen"
        let t0 = Date(timeIntervalSince1970: 1_750_000_000)

        // Wait ladder: 0, 0 before 3rd fail, then 30s -> 60s -> 300s -> 900s -> 3600s (clamped).
        #expect(PinAttemptLimiter.waitDuration(afterFails: 0) == 0)
        #expect(PinAttemptLimiter.waitDuration(afterFails: 1) == 0)
        #expect(PinAttemptLimiter.waitDuration(afterFails: 2) == 0)
        #expect(PinAttemptLimiter.waitDuration(afterFails: 3) == 30)
        #expect(PinAttemptLimiter.waitDuration(afterFails: 4) == 60)
        #expect(PinAttemptLimiter.waitDuration(afterFails: 5) == 300)
        #expect(PinAttemptLimiter.waitDuration(afterFails: 6) == 900)
        #expect(PinAttemptLimiter.waitDuration(afterFails: 7) == 3600)
        #expect(PinAttemptLimiter.waitDuration(afterFails: 9) == 3600)

        // Attempts 1 & 2 have no lockout; 3rd failure initiates 30s lockout.
        _ = limiter.recordFailure(for: profileId, now: t0)
        #expect(!limiter.isLockedOut(for: profileId, now: t0))
        _ = limiter.recordFailure(for: profileId, now: t0)
        #expect(!limiter.isLockedOut(for: profileId, now: t0))

        let expectedLadder: [TimeInterval] = [30, 60, 300, 900, 3600, 3600]
        for (offset, expectedSeconds) in expectedLadder.enumerated() {
            let stepNow = t0.addingTimeInterval(Double(offset) * 5000)
            _ = limiter.recordFailure(for: profileId, now: stepNow)
            #expect(limiter.isLockedOut(for: profileId, now: stepNow))
            #expect(abs(limiter.remainingLockoutSeconds(for: profileId, now: stepNow) - expectedSeconds) < 0.01)
            #expect(limiter.lockoutMessage(for: profileId, now: stepNow) != nil)
            // After wait expires, lockout clears naturally while fail count stays tracked.
            let afterExpiry = stepNow.addingTimeInterval(expectedSeconds + 1)
            #expect(!limiter.isLockedOut(for: profileId, now: afterExpiry))
            #expect(limiter.remainingLockoutSeconds(for: profileId, now: afterExpiry) == 0)
        }

        // Another profile maintains independent state and persists across instances.
        for _ in 0..<3 {
            _ = limiter.recordFailure(for: otherProfileId, now: t0)
        }
        let reloaded = PinAttemptLimiter(defaults: defaults, storageKey: key)
        #expect(reloaded.isLockedOut(for: otherProfileId, now: t0))
        #expect(reloaded.record(for: profileId).fails == 8)

        // clear(for:) resets target profile's lockout without touching other profiles.
        reloaded.clear(for: profileId)
        #expect(reloaded.record(for: profileId) == .none)
        #expect(!reloaded.isLockedOut(for: profileId, now: t0))
        #expect(reloaded.isLockedOut(for: otherProfileId, now: t0))
    }

    @Test("SourceFilterState badges emit TrueHD+Atmos and extended tags, SourceFacets keeps multi, and defaultFilter honors audioLanguage")
    func sourceFilteringBadgesFacetsAndDefaultLanguage() {
        // 1. TrueHD Atmos emits both Atmos and TrueHD badges without mutual exclusion.
        let truehdAtmos = SourceQualityInfo(
            resolution: 2160,
            hdr: false,
            hdr10Plus: false,
            dolbyVision: true,
            codec: "hevc",
            sizeBytes: 55_000_000_000,
            lowQualitySource: false,
            languages: ["en"],
            tags: ["TrueHD Atmos", "Remux"],
            source: "BluRay"
        )
        let atmosBadges = SourceFilterState.badges(for: truehdAtmos, maxCount: 6).map(\.label)
        #expect(atmosBadges.contains("DV"))
        #expect(atmosBadges.contains("Atmos"))
        #expect(atmosBadges.contains("TrueHD"))
        #expect(atmosBadges.contains("Remux"))

        // 2. Extended badges emit AV2, 10-bit, 3D, and CAM (honoring maxCount, without a "Last Played" badge).
        let extended = SourceQualityInfo(
            resolution: 1080,
            hdr: false,
            hdr10Plus: false,
            dolbyVision: false,
            codec: "av2",
            sizeBytes: 3_000_000_000,
            lowQualitySource: true,
            languages: ["en"],
            tags: ["10-bit", "3D"],
            source: "WEB-DL"
        )
        let allExtended = SourceFilterState.badges(for: extended, maxCount: 6)
        let extendedLabels = allExtended.map(\.label)
        #expect(extendedLabels.contains("AV2"))
        #expect(extendedLabels.contains("10-bit"))
        #expect(extendedLabels.contains("3D"))
        #expect(extendedLabels.contains("CAM"))
        #expect(!extendedLabels.contains("Last Played"))

        let capped = SourceFilterState.badges(for: extended, maxCount: 3)
        #expect(capped.count == 3)

        // 2b. SourceIdentity & LastUsedResolver handle URLs, torrents (infoHash#fileIdx), and series continuity.
        let packHash = String(repeating: "a", count: 40)
        #expect(
            SourceIdentity.key(streamJson: #"{"infoHash":"\#(packHash.uppercased())","fileIdx":2}"#)
                == "\(packHash)#2"
        )
        #expect(
            SourceIdentity.key(streamJson: #"{"infoHash":"\#(packHash.uppercased())"}"#)
                == "\(packHash)#0"
        )
        let prevEp = Resume(
            metaId: "tt0000999",
            videoId: "tt0000999:1:4",
            kind: "series",
            name: "Series",
            poster: nil,
            background: nil,
            season: 1,
            episode: 4,
            episodeTitle: nil,
            position: 200,
            duration: 2400,
            streamJson: #"{"url":"https://media.example.org/ep4.mkv","infoHash":"\#(packHash.uppercased())","fileIdx":3,"behaviorHints":{"bingeGroup":"grp-1"}}"#,
            updatedAt: 500
        )
        let ep5Binge = ScoredSourceItem(
            source: Source(
                addon: "Open",
                label: "1080p",
                text: "Ep 5",
                url: "https://media.example.org/ep5-binge.mkv",
                headers: [],
                otherEpisode: false,
                streamJson: #"{"url":"https://media.example.org/ep5-binge.mkv","behaviorHints":{"bingeGroup":"grp-1"}}"#
            ),
            quality: SourceQualityInfo(
                resolution: 1080,
                hdr: false,
                hdr10Plus: false,
                dolbyVision: false,
                codec: nil,
                sizeBytes: nil,
                lowQualitySource: false,
                languages: ["en"],
                tags: [],
                source: nil
            ),
            score: 10,
            rankPosition: 1,
            reasons: []
        )
        let ep5Pack = ScoredSourceItem(
            source: Source(
                addon: "Open",
                label: "1080p",
                text: "Ep 5 Pack",
                url: "https://media.example.org/ep5-pack.mkv",
                headers: [],
                otherEpisode: false,
                streamJson: #"{"url":"https://media.example.org/ep5-pack.mkv","infoHash":"\#(packHash)","fileIdx":4}"#
            ),
            quality: ep5Binge.quality,
            score: 9,
            rankPosition: 2,
            reasons: []
        )
        let resolvedSeries = LastUsedResolver.resolve(
            progress: [prevEp],
            metaId: "tt0000999",
            videoId: "tt0000999:1:5",
            items: [ep5Binge, ep5Pack],
            isSeries: true
        )
        #expect(resolvedSeries == LastUsedMatch(key: "https://media.example.org/ep5-pack.mkv", kind: .series(via: .infoHash, season: 1, episode: 4)))
        let lifted = LastUsedResolver.liftingFirst([ep5Binge, ep5Pack], matchingKey: resolvedSeries?.key) { _ in true }
        #expect(lifted.first?.source.url == "https://media.example.org/ep5-pack.mkv")
        let notLifted = LastUsedResolver.liftingFirst([ep5Binge, ep5Pack], matchingKey: resolvedSeries?.key) { _ in false }
        #expect(notLifted.first?.source.url == "https://media.example.org/ep5-binge.mkv")

        // 3. SourceFacets retains "multi" ("Multi-audio") alongside explicit languages.
        let enRemux = Self.makeScoredSource(
            url: "https://media.example.org/en.mkv",
            languages: ["en"],
            tags: ["Remux"]
        )
        let jaWeb = Self.makeScoredSource(
            url: "https://media.example.org/ja.mkv",
            languages: ["ja"],
            tags: []
        )
        let multiWeb = Self.makeScoredSource(
            url: "https://media.example.org/multi.mkv",
            languages: ["multi"],
            tags: []
        )
        let ptWeb = Self.makeScoredSource(
            url: "https://media.example.org/pt.mkv",
            languages: ["pt"],
            tags: []
        )
        let facets = SourceFacets(items: [enRemux, jaWeb, multiWeb], filter: SourceFilterState())
        let multiFacet = facets.languages.first(where: { $0.key == "multi" })
        #expect(multiFacet != nil)
        #expect(multiFacet?.label == "Multi-audio")
        #expect(multiFacet?.count == 1)
        #expect(facets.languages.first(where: { $0.key == "en" })?.count == 2)
        #expect(facets.languages.first(where: { $0.key == "ja" })?.count == 2)

        // 4. defaultFilter honors non-English audioLanguage, ignores English, and keeps playable items.
        var jaSettings = PolarSettingsDocument()
        jaSettings.audioLanguage = "ja"
        jaSettings.sourceAutoTags = ["remux"]
        let jaFilter = SourceFilterState.defaultFilter(for: [enRemux, jaWeb], settings: jaSettings)
        #expect(jaFilter.language == "ja")
        #expect(jaFilter.tags.isEmpty) // "remux" dropped because it would eliminate the Japanese source

        var ptSettings = PolarSettingsDocument()
        ptSettings.audioLanguage = "pt-BR"
        let ptFilter = SourceFilterState.defaultFilter(for: [enRemux, ptWeb], settings: ptSettings)
        #expect(ptFilter.language == "pt")

        var enSettings = PolarSettingsDocument()
        enSettings.audioLanguage = "en"
        #expect(SourceFilterState.defaultFilter(for: [enRemux, jaWeb], settings: enSettings).language == nil)

        var frSettings = PolarSettingsDocument()
        frSettings.audioLanguage = "fr"
        #expect(SourceFilterState.defaultFilter(for: [enRemux, jaWeb], settings: frSettings).language == nil)
    }

    @Test("PlayerStatsSnapshot.formatSampleRate and SleepTimerChoice.endOfEpisode.label format accurately")
    func playerStatsSampleRateAndSleepTimerLabels() {
        #expect(PlayerStatsSnapshot.formatSampleRate(44100) == "44.1 kHz")
        #expect(PlayerStatsSnapshot.formatSampleRate(48000) == "48 kHz")
        #expect(PlayerStatsSnapshot.formatSampleRate(96000) == "96 kHz")
        #expect(PlayerStatsSnapshot.formatSampleRate(44150) == "44.15 kHz")
        #expect(PlayerStatsSnapshot.formatSampleRate(800) == "800 Hz")
        #expect(PlayerStatsSnapshot.formatSampleRate(0) == "0 Hz")

        let statsWithAudio = PlayerStatsSnapshot(engine: .libmpv, audioSampleRateHz: 44100)
        #expect(statsWithAudio.formattedAudioSampleRate == "44.1 kHz")
        let statsWithoutAudio = PlayerStatsSnapshot(engine: .avPlayer, audioSampleRateHz: nil)
        #expect(statsWithoutAudio.formattedAudioSampleRate == nil)

        #expect(SleepTimerChoice.endOfEpisode.label(isSeries: false) == "End of Video")
        #expect(SleepTimerChoice.endOfEpisode.label(isSeries: true) == "End of Episode")
        #expect(SleepTimerChoice.minutes30.label(isSeries: false) == "30 min")
        #expect(SleepTimerChoice.minutes30.label(isSeries: true) == "30 min")
    }

    @Test("FriendsView.extractFriendCode parses codes and deep links without mangling prose")
    @MainActor
    func friendsExtractCodeAndShareItem() {
        #expect(FriendsView.extractFriendCode(from: "ABCD-2345") == "ABCD2345")
        #expect(FriendsView.extractFriendCode(from: "abcd-2345") == "ABCD2345")
        #expect(FriendsView.extractFriendCode(from: "polarity://friend/ABCD-2345") == "ABCD2345")
        #expect(FriendsView.extractFriendCode(from: "https://getpolar.app/friend?code=ABCD-2345") == "ABCD2345")

        // Legacy share prose with an embedded code extracts the actual code (never "ADDMEONP").
        #expect(
            FriendsView.extractFriendCode(from: "Add me on Polarity with friend code ABCD-2345") == "ABCD2345"
        )
        // Multi-word prose without a valid code pattern is rejected instead of mangled into an 8-char code.
        #expect(FriendsView.extractFriendCode(from: "Add me on Polarity today").isEmpty)
        #expect(FriendsView.extractFriendCode(from: "Hello from Polarity").isEmpty)

        // Share sheet emits a clean deep-link URL rather than prose.
        #expect(FriendsView.friendShareItem(for: "ABCD2345").absoluteString == "polarity://friend/ABCD-2345")
    }

    @Test("AppModel.removeFromContinueWatching preserves completed episodes and restoreResumes restores snapshot")
    @MainActor
    func continueWatchingRemovalPreservesCompletedAndRestoresSnapshot() throws {
        let (client, dir) = try Self.makeClient()
        defer { try? FileManager.default.removeItem(at: dir) }

        let suiteName = "polarity.bughunt.cw.\(UUID().uuidString)"
        let defaults = UserDefaults(suiteName: suiteName)!
        defer { defaults.removePersistentDomain(forName: suiteName) }

        let model = AppModel(client: client, defaults: defaults)
        let metaId = "tt0000900"

        // Episode 1: completed (position/duration >= PolarWatched.threshold).
        let completedEp = Resume(
            metaId: metaId,
            videoId: "\(metaId):1:1",
            kind: "series",
            name: "Open Series",
            poster: nil,
            background: nil,
            season: 1,
            episode: 1,
            episodeTitle: "Pilot",
            position: 2300,
            duration: 2400,
            streamJson: "",
            updatedAt: 100
        )
        #expect(completedEp.progressFraction >= PolarWatched.threshold)

        // Episode 2: in-progress (position/duration < PolarWatched.threshold).
        let inProgressEp = Resume(
            metaId: metaId,
            videoId: "\(metaId):1:2",
            kind: "series",
            name: "Open Series",
            poster: nil,
            background: nil,
            season: 1,
            episode: 2,
            episodeTitle: "Second Act",
            position: 600,
            duration: 2400,
            streamJson: "",
            updatedAt: 200
        )
        #expect(inProgressEp.progressFraction < PolarWatched.threshold)

        try client.saveProgress(resume: completedEp)
        try client.saveProgress(resume: inProgressEp)
        model.reloadLocalState()

        #expect(model.continueWatching.contains(where: { $0.videoId == inProgressEp.videoId }))

        // Removing from Continue Watching resets ONLY the unfinished episode and returns its snapshot.
        let removedSnapshot = model.removeFromContinueWatching(metaId: metaId)
        #expect(removedSnapshot.map(\.videoId) == [inProgressEp.videoId])
        #expect(abs((removedSnapshot.first?.position ?? 0) - 600) < 0.01)

        // Completed episode 1 remains watched; unfinished episode 2 leaves Continue Watching.
        let afterRemoval = client.progressFor(metaId: metaId)
        let ep1After = afterRemoval.first(where: { $0.videoId == completedEp.videoId })
        #expect((ep1After?.progressFraction ?? 0) >= PolarWatched.threshold)
        #expect(model.watchHistory.contains(where: { $0.videoId == completedEp.videoId }))
        #expect(!model.continueWatching.contains(where: { $0.videoId == inProgressEp.videoId }))
        #expect((afterRemoval.first(where: { $0.videoId == inProgressEp.videoId })?.position ?? 0) == 0)

        // restoreResumes brings back the removed in-progress snapshot without harming episode 1.
        model.restoreResumes(removedSnapshot)
        let afterRestore = client.progressFor(metaId: metaId)
        let ep2Restored = afterRestore.first(where: { $0.videoId == inProgressEp.videoId })
        #expect(abs((ep2Restored?.position ?? 0) - 600) < 0.01)
        #expect(model.continueWatching.contains(where: { $0.videoId == inProgressEp.videoId }))
        #expect((afterRestore.first(where: { $0.videoId == completedEp.videoId })?.progressFraction ?? 0) >= PolarWatched.threshold)

        // Zero-position sentinel passed to restoreResumes marks that video unwatched cleanly.
        let unwatchedSentinel = Resume(
            metaId: metaId,
            videoId: inProgressEp.videoId,
            kind: "series",
            name: "Open Series",
            poster: nil,
            background: nil,
            season: 1,
            episode: 2,
            episodeTitle: "Second Act",
            position: 0,
            duration: 2400,
            streamJson: "",
            updatedAt: 300
        )
        model.restoreResumes([unwatchedSentinel])
        #expect(!model.continueWatching.contains(where: { $0.videoId == inProgressEp.videoId }))
        #expect((client.progressFor(metaId: metaId).first(where: { $0.videoId == completedEp.videoId })?.progressFraction ?? 0) >= PolarWatched.threshold)
    }

    // MARK: - Launch Stage Primitives & Choose Profile on Launch Gate

    @Test("Launch stage primitives expose matching brand geometry, horizon stops, and avatar palettes")
    func launchStagePrimitives() {
        let bounds = CGRect(x: 0, y: 0, width: 393, height: 852)
        let safe = UIEdgeInsets(top: 59, left: 0, bottom: 34, right: 0)
        let wf = StartupPickerMetrics.wordmarkFrame(in: bounds, safeArea: safe)
        let delta = StartupPickerMetrics.deltaGlyphCenter(in: bounds, safeArea: safe)

        #expect(abs(wf.minY - (59 + 24)) < 0.01)
        #expect(abs(wf.height - 26) < 0.01)
        #expect(abs(wf.midX - bounds.midX) < 0.01)
        #expect(delta.x > wf.minX && delta.x < wf.maxX)
        #expect(delta.y > wf.minY && delta.y < wf.maxY)
        #expect(StartupPickerMetrics.showsWordmark(in: bounds, isRegularWidth: false))
        #expect(!StartupPickerMetrics.showsWordmark(in: CGRect(x: 0, y: 0, width: 852, height: 393), isRegularWidth: false))

        let path = PolarBrandMarkShape.cgPath(in: CGRect(x: 0, y: 0, width: 72, height: 72))
        #expect(!path.isEmpty)
        #expect(!PolarHorizonGlow.horizonStops(for: .dark).isEmpty)
        #expect(!PolarHorizonGlow.horizonStops(for: .light).isEmpty)
        let palette = ProfileAvatarView.palette(for: "aurora")
        #expect(palette.from != palette.to)
    }

    @Test("Choose Profile on Launch defaults to off, persists per device, and queues cold-launch deep links while choosing")
    @MainActor
    func chooseProfileOnLaunchGateAndDeepLinkQueue() throws {
        let suiteName = "app.getpolar.tests.launchProfileGate.\(UUID().uuidString)"
        let defaults = UserDefaults(suiteName: suiteName)!
        defer { defaults.removePersistentDomain(forName: suiteName) }

        // Default is off.
        #expect(defaults.bool(forKey: AppModel.chooseProfileOnLaunchKey) == false)

        // Seed cached roster + opt-in flag before cold launch.
        let roster = LaunchProfileRoster(
            entries: [
                .init(id: "p-1", name: "Alex", avatar: "aurora", hasPin: false),
                .init(id: "p-2", name: "Sam", avatar: "ember", hasPin: true),
            ],
            activeID: "p-1"
        )
        defaults.set(true, forKey: AppModel.chooseProfileOnLaunchKey)
        defaults.set(try JSONEncoder().encode(roster), forKey: "polarity.launchProfileRoster.v1")

        let model = AppModel(defaults: defaults)
        #expect(model.chooseProfileOnLaunch == true)
        #expect(model.launchProfileGate == .choosing)
        #expect(model.cachedLaunchRoster.map(\.id) == ["p-1", "p-2"])

        // Deep link arriving while on the Startup Profile Picker is queued rather than opening behind the gate.
        let partyURL = URL(string: "polarity://party?code=AB23CD")!
        model.handleDeepLink(partyURL)
        #expect(model.pendingPartyCode == nil)
        #expect(model.showingWatchParty == false)

        // Resolving the gate replays the queued deep link cleanly.
        model.resolveLaunchProfileGate()
        #expect(model.launchProfileGate == .resolved)
        #expect(model.pendingPartyCode == "AB23CD")
        #expect(model.showingWatchParty == true)

        // Toggling preference off writes immediately to UserDefaults.
        model.chooseProfileOnLaunch = false
        #expect(defaults.bool(forKey: AppModel.chooseProfileOnLaunchKey) == false)
    }
}
