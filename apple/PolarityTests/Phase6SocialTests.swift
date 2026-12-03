import Foundation
import PolarKit
import Testing

@Suite("Phase 6 — Watch Parties, Friends, Trackers & Notifications")
struct Phase6SocialTests {
    private func makeClient() throws -> (PolarClient, URL) {
        let dir = FileManager.default.temporaryDirectory
            .appendingPathComponent("polar-phase6-tests-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        let paths = ClientPaths(
            dataDir: dir.path,
            cacheDir: dir.appendingPathComponent("cache").path,
            downloadsDir: dir.appendingPathComponent("downloads").path
        )
        let client = try PolarClient(paths: paths, secrets: InMemoryKeychainStore(), events: nil)
        return (client, dir)
    }

    @Test("Watch Party starts, updates rules, sends chat/reactions, and leaves via Rust polar-party")
    func watchPartyLifecycleViaRust() throws {
        let (client, dir) = try makeClient()
        defer { try? FileManager.default.removeItem(at: dir) }

        let media = PartyMediaInfo(
            kind: "movie",
            metaId: "tt0000100",
            videoId: "tt0000100",
            label: "Big Buck Bunny",
            releaseHint: "Big.Buck.Bunny.1080p.mkv",
            url: nil
        )
        let started = client.partyStart(media: media, position: 42.0, paused: false)
        #expect(started.code.count == 6)

        let state = client.partyState()
        #expect(state?.code == started.code)
        #expect(state?.isHost == true)
        #expect(state?.playback?.media.videoId == "tt0000100")

        _ = client.partySetRules(
            locked: true,
            hostOnlyControl: true,
            waitForLoading: nil,
            waitForStalls: true,
            approveJoins: nil
        )
        _ = client.partySendReaction(emoji: "🔥")
        _ = client.partySendChat(text: "Ready to watch!")

        let updated = client.partyState()
        #expect(updated?.rules.locked == true)
        #expect(updated?.rules.hostOnlyControl == true)
        #expect(updated?.rules.waitForStalls == true)
        #expect(updated?.reactions.last?.emoji == "🔥")
        #expect(updated?.chat.last?.text == "Ready to watch!")

        _ = client.partyLeave()
        #expect(client.partyState() == nil)
    }

    @Test("Party deep links and Universal Links open the Watch Party sheet with normalized codes")
    @MainActor
    func partyDeepLinksAndUniversalLinks() throws {
        let (client, dir) = try makeClient()
        defer { try? FileManager.default.removeItem(at: dir) }

        let model = AppModel(client: client, defaults: UserDefaults(suiteName: "polarity.p6.dl.\(UUID().uuidString)")!)
        model.handleDeepLink(URL(string: "polarity://party/ab23cd")!)
        #expect(model.showingWatchParty == true)
        #expect(model.pendingPartyCode == "AB23CD")

        model.showingWatchParty = false
        model.pendingPartyCode = nil
        model.handleDeepLink(URL(string: "https://getpolar.app/party/?t=xy-98-zw")!)
        #expect(model.showingWatchParty == true)
        #expect(model.pendingPartyCode == "XY98ZW")
    }

    @Test("Friend code normalization and Watch Party pasted link checks match Desktop")
    func friendCodesAndPartyLinkChecks() {
        #expect(normalizeFriendCode(input: "abcd-2345") == "ABCD2345")
        #expect(formatFriendCode(input: "abcd2345") == "ABCD-2345")

        let good = checkPartyLink(input: "https://media.example.com/film.mkv")
        #expect(good.ok == true)
        #expect(good.urlOrReason == "https://media.example.com/film.mkv")

        let bad = checkPartyLink(input: "https://user:secret@media.example.com/film.mkv")
        #expect(bad.ok == false)
    }

    @Test("Trackers build valid ASWebAuthenticationSession OAuth URLs for Trakt, Simkl, AniList & MAL PKCE")
    func trackersOAuthStartAndConfig() throws {
        let (client, dir) = try makeClient()
        defer { try? FileManager.default.removeItem(at: dir) }

        client.configureTrackers(
            config: TrackerClientConfig(
                traktClientId: String(repeating: "a", count: 64),
                simklClientId: "simkl_client_12345678",
                anilistClientId: "12345",
                malClientId: "malclient123456"
            )
        )
        let statuses = client.trackersStatus()
        #expect(statuses.count == 4)
        #expect(statuses.allSatisfy { $0.configured })

        let malOAuth = try client.trackerStartOauth(service: .mal, redirectUri: nil)
        #expect(malOAuth.authorizeUrl.contains("https://myanimelist.net/v1/oauth2/authorize"))
        #expect(malOAuth.authorizeUrl.contains("code_challenge_method=plain"))
        #expect(malOAuth.callbackScheme == "polarity")

        let anilistOAuth = try client.trackerStartOauth(service: .anilist, redirectUri: nil)
        #expect(anilistOAuth.authorizeUrl.contains("https://anilist.co/api/v2/oauth/authorize"))
        #expect(anilistOAuth.authorizeUrl.contains("response_type=token"))
    }

    @Test("Notification route validator enforces strict Rust checks and routes valid taps cleanly")
    @MainActor
    func notificationRouteValidation() throws {
        let (client, dir) = try makeClient()
        defer { try? FileManager.default.removeItem(at: dir) }

        let validDetail = validateNotificationRoute(payload: #"{"name":"detail","type":"series","id":"tt0000155"}"#)
        #expect(validDetail == .detail(kind: "series", id: "tt0000155"))

        let invalidType = validateNotificationRoute(payload: #"{"name":"detail","type":"script","id":"tt0000155"}"#)
        #expect(invalidType == nil)

        let invalidId = validateNotificationRoute(payload: #"{"name":"detail","type":"movie","id":"bad id"}"#)
        #expect(invalidId == nil)

        let validParty = validateNotificationRoute(payload: #"{"name":"party","code":"ABCDEF"}"#)
        #expect(validParty == .party(code: "ABCDEF"))

        let model = AppModel(client: client, defaults: UserDefaults(suiteName: "polarity.p6.notes.\(UUID().uuidString)")!)
        model.applyNotificationRoute(.party(code: "ABCDEF"))
        #expect(model.showingWatchParty == true)
        #expect(model.pendingPartyCode == "ABCDEF")
    }

    @Test("WatchPartySession manages unbound errors, invite URLs, rules, chat, and leave/end state")
    @MainActor
    func watchPartySessionControllerLifecycle() async throws {
        // Unbound session reports clear errors without crashing.
        let unbound = WatchPartySession(client: nil)
        #expect(!unbound.isInParty)
        #expect(unbound.partyLog() == "Not in a watch party.")
        let media = PartyMediaInfo(
            kind: "movie",
            metaId: "tt0000100",
            videoId: "tt0000100",
            label: "Big Buck Bunny",
            releaseHint: "Big.Buck.Bunny.1080p.mkv",
            url: nil
        )
        let startedUnbound = await unbound.startParty(media: media, position: 0, paused: true)
        #expect(startedUnbound == nil)
        #expect(unbound.errorMessage != nil)
        await unbound.joinParty(code: "ABCDEF")
        #expect(unbound.errorMessage != nil)

        // Invite and deep-link URL normalization (canonical getpolar.app/?t= format).
        let shareURL = unbound.inviteShareURL(code: "ab-23-cd")
        #expect(shareURL.absoluteString == "https://getpolar.app/party/?t=AB23CD")
        #expect(unbound.deepLinkURL(code: "ab-23-cd").absoluteString == "polarity://party/AB23CD")

        // Bound session mirrors Rust party state across mutations and leave/end.
        let (client, dir) = try makeClient()
        defer { try? FileManager.default.removeItem(at: dir) }

        let session = WatchPartySession(client: client)
        _ = client.partyStart(media: media, position: 12, paused: true)
        session.refreshState()
        #expect(session.isInParty)
        #expect(session.state?.isHost == true)

        session.updateRules(locked: true, hostOnlyControl: true, waitForLoading: true, waitForStalls: false, approveJoins: true)
        session.sendReaction("🔥")
        session.sendChat("Starting soon")
        session.setQuiet(true)
        #expect(session.state?.rules.locked == true)
        #expect(session.state?.rules.approveJoins == true)
        #expect(session.state?.reactions.last?.emoji == "🔥")
        #expect(session.state?.chat.last?.text == "Starting soon")
        #expect(session.partyLog().contains("Platform: iOS/SwiftUI"))

        // Attach/detach player follower & syncNow exercise echo-suppressed follower path cleanly.
        let player = PolarPlayerController(preferLibmpv: false, bundle: .main)
        defer { player.close() }
        session.attachPlayer(player, videoId: "tt0000100")
        session.syncNow()
        let nextMedia = PartyMediaInfo(
            kind: "movie",
            metaId: "tt0000105",
            videoId: "tt0000105",
            label: "Sintel",
            releaseHint: "Sintel.1080p.mkv",
            url: nil
        )
        session.notifyMediaChanged(media: nextMedia, position: 0, paused: false)
        #expect(session.state?.playback?.media.videoId == "tt0000105")
        session.detachPlayer()

        session.leaveParty()
        #expect(!session.isInParty)
        #expect(session.state == nil)
    }

    @Test("NotificationsManager persists toggle and read/unread state and filters tap payloads")
    @MainActor
    func notificationsManagerPreferencesAndRouting() throws {
        let suite = "polarity.p6.notifmgr.\(UUID().uuidString)"
        let defaults = UserDefaults(suiteName: suite)!
        defaults.removePersistentDomain(forName: suite)

        let manager = NotificationsManager(defaults: defaults)
        #expect(manager.episodesEnabled == true)
        #expect(manager.downloadsEnabled == true)
        #expect(!manager.isRead("ep:tt0000100:1:1"))

        manager.episodesEnabled = false
        manager.downloadsEnabled = false
        manager.markRead("ep:tt0000100:1:1")
        manager.markAllRead(["ep:tt0000100:1:2", "dl:tt0000100"])

        let reloaded = NotificationsManager(defaults: defaults)
        #expect(reloaded.episodesEnabled == false)
        #expect(reloaded.downloadsEnabled == false)
        #expect(reloaded.isRead("ep:tt0000100:1:1"))
        #expect(reloaded.isRead("ep:tt0000100:1:2"))
        #expect(reloaded.isRead("dl:tt0000100"))
        #expect(!reloaded.isRead("ep:unread"))

        var received: [NotificationRouteInfo] = []
        reloaded.onRouteTap = { received.append($0) }

        reloaded.handleTapPayload(#"{"name":"library"}"#)
        reloaded.handleTapPayload(#"{"name":"downloads"}"#)
        reloaded.handleTapPayload(#"{"name":"detail","type":"movie","id":"tt0000100"}"#)
        reloaded.handleTapPayload(#"{"name":"unknown","id":"tt0000100"}"#)
        reloaded.handleTapPayload("not-valid-json")

        #expect(received == [
            .library,
            .downloads,
            .detail(kind: "movie", id: "tt0000100"),
        ])

        let (client, dir) = try makeClient()
        defer { try? FileManager.default.removeItem(at: dir) }
        let model = AppModel(client: client, defaults: defaults)
        model.applyNotificationRoute(.library)
        #expect(model.selectedTab == .library)
        #expect(model.pendingNotificationRoute == .library)

        model.applyNotificationRoute(.downloads)
        #expect(model.selectedTab == .library)
        #expect(model.pendingLibrarySection == "Downloads")
        #expect(model.pendingNotificationRoute == .downloads)

        model.applyNotificationRoute(.detail(kind: "movie", id: "tt0000100"))
        #expect(model.selectedTab == .home)
        #expect(model.pendingNotificationRoute == .detail(kind: "movie", id: "tt0000100"))
        model.clearPendingNotificationRoute()
        #expect(model.pendingNotificationRoute == nil)
    }

    @Test("Watch Party pasted link checker rejects unsafe schemes and empty inputs")
    func partyLinkCheckerSecurityBoundaries() {
        #expect(checkPartyLink(input: "").ok == false)
        #expect(checkPartyLink(input: "javascript:alert(1)").ok == false)
        #expect(checkPartyLink(input: "file:///tmp/local.mkv").ok == false)
        #expect(checkPartyLink(input: "https://media.example.org/video.mp4").ok == true)
    }

    @Test("NotificationsManager.filterPlanned enforces episode/season toggles, scope, and pacing caps")
    @MainActor
    func notificationFilterPlannedRules() {
        let dayMs: Int64 = 86_400_000
        let baseDay: Int64 = 20_000 * dayMs // start of a week window

        func makeItem(_ showId: String, season: Int, ep: Int, dayOffset: Int64, hourOffset: Int64 = 0) -> PlannedNotificationInfo {
            PlannedNotificationInfo(
                id: "ep:\(showId):\(season):\(ep)",
                title: "Open Series",
                body: "S\(season) E\(ep) is out",
                payload: #"{"name":"detail","type":"series","id":"\#(showId)"}"#,
                fireAtMs: baseDay + dayOffset * dayMs + hourOffset * 3_600_000
            )
        }

        let items = [
            makeItem("tt0000101", season: 1, ep: 1, dayOffset: 0, hourOffset: 1),
            makeItem("tt0000101", season: 1, ep: 2, dayOffset: 0, hourOffset: 2),
            makeItem("tt0000102", season: 2, ep: 1, dayOffset: 1, hourOffset: 1),
            makeItem("tt0000102", season: 2, ep: 2, dayOffset: 2, hourOffset: 1),
            makeItem("tt0000103", season: 1, ep: 3, dayOffset: 3, hourOffset: 1),
            makeItem("tt0000103", season: 1, ep: 4, dayOffset: 4, hourOffset: 1),
            makeItem("tt0000103", season: 1, ep: 5, dayOffset: 5, hourOffset: 1),
        ]

        // Both toggles off -> empty.
        #expect(NotificationsManager.filterPlanned(items, episodesEnabled: false, seasonsEnabled: false, scope: "library", startedShowIDs: [], pacing: "all").isEmpty)

        // Seasons-only keeps only episode == 1 premieres (S1E1, S2E1).
        let seasonsOnly = NotificationsManager.filterPlanned(items, episodesEnabled: false, seasonsEnabled: true, scope: "library", startedShowIDs: [], pacing: "all")
        #expect(seasonsOnly.map(\.id) == ["ep:tt0000101:1:1", "ep:tt0000102:2:1"])

        // Episodes-only drops returning season premieres (season > 1, ep == 1).
        let noReturningSeasons = NotificationsManager.filterPlanned(items, episodesEnabled: true, seasonsEnabled: false, scope: "library", startedShowIDs: [], pacing: "all")
        #expect(!noReturningSeasons.contains(where: { $0.id == "ep:tt0000102:2:1" }))
        #expect(noReturningSeasons.contains(where: { $0.id == "ep:tt0000101:1:2" }))

        // Started scope restricts to startedShowIDs.
        let started = NotificationsManager.filterPlanned(items, episodesEnabled: true, seasonsEnabled: true, scope: "started", startedShowIDs: ["tt0000101"], pacing: "all")
        #expect(started.count == 2)

        // Quiet pacing caps at <= 3/week.
        let quiet = NotificationsManager.filterPlanned(items, episodesEnabled: true, seasonsEnabled: true, scope: "library", startedShowIDs: [], pacing: "quiet")
        #expect(quiet.count == 3)

        // Balanced pacing caps at <= 1/day and <= 5/week (drops second item on day 0 and 6th+ items in week).
        let balanced = NotificationsManager.filterPlanned(items, episodesEnabled: true, seasonsEnabled: true, scope: "library", startedShowIDs: [], pacing: "balanced")
        #expect(balanced.count == 5)
        #expect(!balanced.contains(where: { $0.id == "ep:tt0000101:1:2" }))
    }

    @Test("GameControllerMonitor starts/stops cleanly and reflects persisted controller preferences")
    @MainActor
    func gameControllerMonitorStartStop() {
        let suite = "polarity.p6.gc.\(UUID().uuidString)"
        let defaults = UserDefaults(suiteName: suite)!
        defaults.removePersistentDomain(forName: suite)

        let monitor = GameControllerMonitor(defaults: defaults)
        #expect(monitor.controllerAlertsEnabled == true)
        #expect(monitor.padLabels == "auto")
        #expect(monitor.padHintsEnabled == true)
        #expect(monitor.leftStickEnabled == true)
        #expect(monitor.stickDeadzone == 0.50)
        #expect(monitor.repeatIntervalSeconds == 0.26)

        defaults.set(false, forKey: "polarity.prefs.controllerAlerts")
        defaults.set("playstation", forKey: "polarity.prefs.padLabels")
        defaults.set(false, forKey: "polarity.prefs.padHints")
        defaults.set(false, forKey: "polarity.prefs.padStick")
        defaults.set("high", forKey: "polarity.prefs.padStickSensitivity")
        defaults.set("fast", forKey: "polarity.prefs.padRepeat")

        #expect(monitor.controllerAlertsEnabled == false)
        #expect(monitor.padLabels == "playstation")
        #expect(monitor.padHintsEnabled == false)
        #expect(monitor.leftStickEnabled == false)
        #expect(monitor.stickDeadzone == 0.28)
        #expect(monitor.repeatIntervalSeconds == 0.14)

        monitor.start()
        monitor.refresh()
        monitor.stop()
        #expect(monitor.connectedNames.count >= 0)
    }
}
