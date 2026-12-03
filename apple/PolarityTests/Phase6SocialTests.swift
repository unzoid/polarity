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
        model.handleDeepLink(URL(string: "https://polarity.app/party/xy-98-zw")!)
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
}
