import Foundation
import PolarKit
import Testing

@Suite("Phase 3 PolarPlayer Engine & Controls Tests")
struct PolarPlayerTests {
    @Test("tuneOptions maps PlayerTune presets from Rust crates/player")
    func tuneOptionsMapFromRust() {
        let state = PlayerTuneState(
            dialogueBoost: true,
            volumeLeveling: true,
            drcProfile: .lateNight,
            deband: .on,
            hwdec: true,
            zoomFill: true
        )
        let opts = Dictionary(uniqueKeysWithValues: tuneOptions(tune: state.asRustTune()).map { ($0.name, $0.value) })
        #expect(opts["af"]?.contains("equalizer") == true)
        #expect(opts["af"]?.contains("dynaudnorm") == true)
        #expect(opts["ad-lavc-o"] == "drc_scale=1")
        #expect(opts["deband"] == "yes")
        #expect(opts["hwdec"] == "videotoolbox-copy")
    }

    @Test("PlaybackTrack parses audio and subtitle entries from mpv track-list JSON")
    func parsesTrackListJSON() {
        let json = """
        [
          {"id": 1, "type": "video", "codec": "hevc", "selected": true},
          {"id": 1, "type": "audio", "title": "Main", "lang": "eng", "codec": "eac3", "selected": true},
          {"id": 2, "type": "sub", "title": "English SDH", "lang": "eng", "codec": "subrip", "selected": false}
        ]
        """
        let tracks = PlaybackTrack.parseMpvTrackList(json: json)
        #expect(tracks.count == 2)
        #expect(tracks[0].kind == "audio")
        #expect(tracks[0].selected == true)
        #expect(tracks[0].label.contains("ENG"))
        #expect(tracks[1].kind == "sub")
        #expect(tracks[1].label.contains("English SDH"))
    }

    @Test("SkipSegmentHit activates within intro and recap windows")
    func skipSegmentDetection() {
        let segs = SkipSegments(
            intro: SkipSpan(start: 30, end: 90),
            recap: SkipSpan(start: 0, end: 25),
            outro: SkipSpan(start: 1200, end: 1260),
            postCredits: nil
        )
        #expect(SkipSegmentHit.active(at: 10, in: segs)?.kind == .recap)
        #expect(SkipSegmentHit.active(at: 45, in: segs)?.kind == .intro)
        #expect(SkipSegmentHit.active(at: 200, in: segs) == nil)
    }

    @Test("PlaybackSessionRequest resolves next regular episode across seasons")
    func resolvesNextEpisode() {
        let card = Card(
            id: "tt0000010",
            kind: "series",
            name: "Open Series",
            poster: nil,
            background: nil,
            logo: nil,
            releaseInfo: nil,
            rating: nil
        )
        let source = Source(
            addon: "Test",
            label: "1080p",
            text: "",
            url: "https://media.example.com/film.mkv",
            headers: [],
            otherEpisode: false,
            streamJson: ""
        )
        let eps = [
            Episode(id: "tt0000010:1:1", season: 1, episode: 1, title: "Pilot", overview: nil, thumbnail: nil, released: nil),
            Episode(id: "tt0000010:2:1", season: 2, episode: 1, title: "Season Two", overview: nil, thumbnail: nil, released: nil),
            Episode(id: "tt0000010:0:1", season: 0, episode: 1, title: "Special", overview: nil, thumbnail: nil, released: nil),
        ]
        let req = PlaybackSessionRequest(
            card: card,
            videoId: "tt0000010:1:1",
            source: source,
            episodes: eps
        )
        #expect(req.nextEpisode?.id == "tt0000010:2:1")

        let lastRegular = PlaybackSessionRequest(
            card: card,
            videoId: "tt0000010:2:1",
            source: source,
            episodes: eps
        )
        #expect(lastRegular.nextEpisode == nil)
    }

    @Test("PolarPlayerController boots libmpv via runtime dlopen when embedded and closes cleanly")
    @MainActor
    func controllerBootsLibmpvWhenEmbedded() {
        let controller = PolarPlayerController(preferLibmpv: true, bundle: .main)
        let probe = LibmpvProbe.probe(bundle: .main)
        if probe.isLoaded {
            #expect(controller.engineKind == .libmpv)
        } else {
            #expect(controller.engineKind == .avPlayer)
        }
        controller.applyTune(PlayerTuneState(dialogueBoost: true, zoomFill: true))
        controller.applySubtitleAppearance(SubtitleAppearance(scale: 1.2, delaySeconds: 0.5, verticalPosition: 90))
        controller.setSpeed(1.25)
        controller.setVolume(80)
        controller.close()
    }

    @Test("PolarPlayerController falls back cleanly to AVPlayer when libmpv is disabled")
    @MainActor
    func controllerFallsBackToAVPlayer() {
        let controller = PolarPlayerController(preferLibmpv: false, bundle: .main)
        #expect(controller.engineKind == .avPlayer)
        controller.applyTune(PlayerTuneState(zoomFill: true))
        controller.close()
        // Calling close() a second time must be idempotent.
        controller.close()
    }

    @Test("PlaybackTimeFormat formats clock strings cleanly across edge cases")
    func playbackTimeFormatting() {
        #expect(PlaybackTimeFormat.clock(-5) == "0:00")
        #expect(PlaybackTimeFormat.clock(0) == "0:00")
        #expect(PlaybackTimeFormat.clock(.nan) == "0:00")
        #expect(PlaybackTimeFormat.clock(.infinity) == "0:00")
        #expect(PlaybackTimeFormat.clock(5) == "0:05")
        #expect(PlaybackTimeFormat.clock(59.9) == "0:59")
        #expect(PlaybackTimeFormat.clock(65) == "1:05")
        #expect(PlaybackTimeFormat.clock(3600) == "1:00:00")
        #expect(PlaybackTimeFormat.clock(3661.7) == "1:01:01")
    }

    @Test("PlaybackTrack parser handles malformed JSON, empty fields, and multiple tracks")
    func parsesTrackListEdgeCases() {
        #expect(PlaybackTrack.parseMpvTrackList(json: "not json").isEmpty)
        #expect(PlaybackTrack.parseMpvTrackList(json: "[]").isEmpty)

        let json = """
        [
          {"id": 1, "type": "video", "codec": "h264", "selected": true},
          {"id": 4, "type": "audio", "lang": "", "selected": false},
          {"id": 5, "type": "sub", "title": "Forced", "lang": "ja", "selected": true}
        ]
        """
        let tracks = PlaybackTrack.parseMpvTrackList(json: json)
        #expect(tracks.count == 2)
        #expect(tracks[0].id == 4)
        #expect(tracks[0].lang == nil)
        #expect(tracks[0].label == "Track 4")
        #expect(tracks[1].id == 5)
        #expect(tracks[1].lang == "ja")
        #expect(tracks[1].selected == true)
        #expect(tracks[1].label == "Forced · JA")
    }

    @Test("SkipSegmentHit respects end-1s guard, nil segments, and recap precedence")
    func skipSegmentBoundaryRules() {
        #expect(SkipSegmentHit.active(at: 10, in: nil) == nil)

        let overlapping = SkipSegments(
            intro: SkipSpan(start: 20, end: 90),
            recap: SkipSpan(start: 0, end: 30),
            outro: SkipSpan(start: 1200, end: 1260),
            postCredits: SkipSpan(start: 1260, end: 1300)
        )
        // Recap takes precedence in overlap [20, 29).
        #expect(SkipSegmentHit.active(at: 25, in: overlapping)?.kind == .recap)
        // Within 1s of recap end (29.5) drops recap and matches intro.
        #expect(SkipSegmentHit.active(at: 29.5, in: overlapping)?.kind == .intro)
        // Within 1s of intro end (89.2) returns nil so button hides right before end.
        #expect(SkipSegmentHit.active(at: 89.2, in: overlapping) == nil)
        // Gap between segments returns nil.
        #expect(SkipSegmentHit.active(at: 200, in: overlapping) == nil)
    }

    @Test("PlayerPreferences normalizes ISO 639-2 codes, regional tags, and subtitle font faces")
    func playerPreferencesLanguageAndFonts() {
        #expect(PlayerPreferences.base("eng") == "en")
        #expect(PlayerPreferences.base("jpn") == "ja")
        #expect(PlayerPreferences.base("fra") == "fr")
        #expect(PlayerPreferences.base("deu") == "de")
        #expect(PlayerPreferences.base("pob") == "pt")
        #expect(PlayerPreferences.base("pt-BR") == "pt")
        #expect(PlayerPreferences.base("  ") == "")
        #expect(PlayerPreferences.base(nil) == "")

        #expect(PlayerPreferences.migrated("eng") == "en")
        #expect(PlayerPreferences.migrated("pt-BR") == "pt-BR")
        #expect(PlayerPreferences.migrated("same") == "same")
        #expect(PlayerPreferences.migrated("original") == "original")

        var prefs = PlayerPreferences()
        prefs.subtitleFont = "System"
        #expect(prefs.subtitleFontFace == "Helvetica Neue")
        prefs.subtitleFont = "Segoe UI Semibold"
        #expect(prefs.subtitleFontFace == "Helvetica Neue")
        prefs.subtitleFont = ""
        #expect(prefs.subtitleFontFace == "Helvetica Neue")
        prefs.subtitleFont = "OpenDyslexic"
        #expect(prefs.subtitleFontFace == "OpenDyslexic")
    }

    @Test("PlaybackSessionRequest resolves next special separately from regular episodes")
    func resolvesNextSpecialAndUnknownEpisode() {
        let card = Card(id: "tt0000011", kind: "series", name: "Open Series", poster: nil, background: nil, logo: nil, releaseInfo: nil, rating: nil)
        let source = Source(addon: "Test", label: "1080p", text: "", url: "https://media.example.com/film.mkv", headers: [], otherEpisode: false, streamJson: "")
        let eps = [
            Episode(id: "tt0000011:0:1", season: 0, episode: 1, title: "OVA 1", overview: nil, thumbnail: nil, released: nil),
            Episode(id: "tt0000011:1:1", season: 1, episode: 1, title: "Pilot", overview: nil, thumbnail: nil, released: nil),
            Episode(id: "tt0000011:0:2", season: 0, episode: 2, title: "OVA 2", overview: nil, thumbnail: nil, released: nil),
        ]
        let specialReq = PlaybackSessionRequest(card: card, videoId: "tt0000011:0:1", source: source, episodes: eps)
        #expect(specialReq.nextEpisode?.id == "tt0000011:0:2")

        let unknownReq = PlaybackSessionRequest(card: card, videoId: "tt0000011:9:9", source: source, episodes: eps)
        #expect(unknownReq.nextEpisode == nil)
    }

    @Test("PolarPlayerController clamps negative volume and seek values safely")
    @MainActor
    func controllerStateClamping() {
        let controller = PolarPlayerController(preferLibmpv: false, bundle: .main)
        defer { controller.close() }

        controller.setVolume(-25)
        #expect(controller.volume == 0)
        controller.setVolume(250)
        #expect(controller.volume == 150)

        controller.setSpeed(1.5)
        #expect(controller.speed == 1.5)

        controller.seek(to: -10)
        #expect(controller.position == 0)
        controller.seek(by: -50)
        #expect(controller.position == 0)
        controller.seekPreview(to: -15)
        #expect(controller.position == 0)
    }

    @Test("tuneOptions maps pure and livingRoom DRC profiles and deband modes")
    func tuneOptionsAllProfiles() {
        let pure = PlayerTuneState(dialogueBoost: false, volumeLeveling: false, drcProfile: .pure, deband: .off, hwdec: false)
        let pureOpts = Dictionary(uniqueKeysWithValues: tuneOptions(tune: pure.asRustTune(audioChannels: 6)).map { ($0.name, $0.value) })
        #expect(pureOpts["deband"] == "no")
        #expect(pureOpts["hwdec"] == "no")

        let autoDeband = PlayerTuneState(drcProfile: .livingRoom, deband: .auto, hwdec: true)
        let autoOpts = Dictionary(uniqueKeysWithValues: tuneOptions(tune: autoDeband.asRustTune()).map { ($0.name, $0.value) })
        #expect(!autoOpts.isEmpty)
    }

    @Test("PlayerTuneState persists and reloads audio, video, aspect, and HDR preferences")
    func playerTunePersistenceRoundTrip() {
        let suite = "polarity.tune.\(UUID().uuidString)"
        let defaults = UserDefaults(suiteName: suite)!
        defaults.removePersistentDomain(forName: suite)

        #expect(PlayerTuneState.loadSaved(from: defaults) == PlayerTuneState())

        let saved = PlayerTuneState(
            dialogueBoost: true,
            volumeLeveling: true,
            drcProfile: .lateNight,
            deband: .on,
            hwdec: false,
            zoomFill: true,
            aspectMode: .fill,
            deinterlace: true,
            hdrMode: .sdr,
            bufferPreset: .large,
            audioDelaySeconds: 0.0
        )
        saved.save(to: defaults)

        let loaded = PlayerTuneState.loadSaved(from: defaults)
        #expect(loaded == saved)
        #expect(loaded.zoomFill == true)
        #expect(loaded.aspectMode == .fill)
        #expect(loaded.hdrMode == .sdr)
        #expect(loaded.deinterlace == true)
        #expect(loaded.bufferPreset == .large)
        #expect(loaded.bufferPreset.readAheadSeconds == 300)
        #expect(loaded.bufferPreset.maxBytes == "128MiB")
        // Verify bidirectional sync into Settings `polarity.prefs.*` keys.
        #expect(defaults.bool(forKey: "polarity.prefs.dialogueBoost") == true)
        #expect(defaults.string(forKey: "polarity.prefs.buffer") == "large")
        #expect(defaults.string(forKey: "polarity.prefs.hdrOutput") == "sdr")
    }

    @Test("SkipSegmentHit detects credits and post-credits jumps accurately")
    func skipSegmentCreditsAndPostCredits() {
        let plainCredits = SkipSegments(
            intro: nil,
            recap: nil,
            outro: SkipSpan(start: 1200, end: 1260),
            postCredits: nil
        )
        #expect(SkipSegmentHit.active(at: 1210, in: plainCredits, includeCredits: false) == nil)
        let creditsHit = SkipSegmentHit.active(at: 1210, in: plainCredits, includeCredits: true)
        #expect(creditsHit?.kind == .credits)
        #expect(creditsHit?.endSeconds == 1260)

        let withPostCredits = SkipSegments(
            intro: nil,
            recap: nil,
            outro: SkipSpan(start: 1200, end: 1320),
            postCredits: SkipSpan(start: 1290, end: 1320)
        )
        let postHit = SkipSegmentHit.active(at: 1215, in: withPostCredits, includeCredits: false)
        #expect(postHit?.kind == .postCredits)
        #expect(postHit?.endSeconds == 1290)
    }

    @Test("PlaybackChapter parses mpv chapter-list, resolves titles, derives skip segments, and merges with online spans")
    func playbackChaptersAndSkipDerivation() {
        let json = """
        [
          {"title": "01. Previously On", "time": 0},
          {"title": "02. Opening Credits", "time": 45},
          {"title": "03. Main Story", "time": 135},
          {"title": "04. End Credits", "time": 1320}
        ]
        """
        let chapters = PlaybackChapter.parseMpvChapterList(json: json)
        #expect(chapters.count == 4)
        #expect(PlaybackChapter.title(at: 50, in: chapters) == "02. Opening Credits")
        #expect(PlaybackChapter.title(at: 200, in: chapters) == "03. Main Story")

        let derived = PlaybackChapter.deriveSkipSegments(from: chapters, duration: 1410)
        #expect(derived?.recap?.start == 0)
        #expect(derived?.recap?.end == 45)
        #expect(derived?.intro?.start == 45)
        #expect(derived?.intro?.end == 135)
        #expect(derived?.outro?.start == 1320)
        #expect(derived?.outro?.end == 1410)

        // File chapters win over online spans while preserving online-only fields (e.g. postCredits).
        let online = SkipSegments(
            intro: SkipSpan(start: 40, end: 130),
            recap: nil,
            outro: nil,
            postCredits: SkipSpan(start: 1400, end: 1410)
        )
        let merged = PlaybackChapter.mergeSkipSegments(online: online, chapters: derived)
        #expect(merged?.intro?.start == 45)
        #expect(merged?.postCredits?.start == 1400)
    }

    @Test("SourceReliabilityTracker demotes failed URLs/add-ons within TTL and recovers on success or expiry")
    @MainActor
    func sourceReliabilityTrackerDemotionAndRecovery() {
        let tracker = SourceReliabilityTracker(ttl: 300)
        let source = Source(
            addon: "AddonAlpha",
            label: "1080p",
            text: "Open Film",
            url: "https://media.example.com/alpha.mkv",
            headers: [],
            otherEpisode: false,
            streamJson: ""
        )
        let t0 = Date(timeIntervalSince1970: 1_000_000)

        #expect(!tracker.isURLRecentlyFailed(source.url, now: t0))
        #expect(!tracker.isAddonRecentlyFailed(source.addon, now: t0))

        tracker.recordFailure(source: source, now: t0)
        #expect(tracker.isURLRecentlyFailed(source.url, now: t0.addingTimeInterval(60)))
        #expect(tracker.isAddonRecentlyFailed(source.addon, now: t0.addingTimeInterval(60)))

        // Healthy playback immediately clears demotion for both URL and add-on.
        tracker.recordSuccess(source: source)
        #expect(!tracker.isURLRecentlyFailed(source.url, now: t0.addingTimeInterval(60)))
        #expect(!tracker.isAddonRecentlyFailed(source.addon, now: t0.addingTimeInterval(60)))

        // Expiry past TTL clears failure entries automatically.
        tracker.recordFailure(source: source, now: t0)
        #expect(!tracker.isURLRecentlyFailed(source.url, now: t0.addingTimeInterval(301)))
        #expect(!tracker.isAddonRecentlyFailed(source.addon, now: t0.addingTimeInterval(301)))

        tracker.recordFailure(source: source, now: t0)
        tracker.clear()
        #expect(!tracker.isURLRecentlyFailed(source.url, now: t0))
        #expect(!tracker.isAddonRecentlyFailed(source.addon, now: t0))
    }

    @Test("SourceAutoPickPlanner prioritizes saved source & bingeGroup, excludes lowQuality/otherEpisode, and fails over cross-addon")
    @MainActor
    func sourceAutoPickPlannerPriorityAndFailover() {
        func makeItem(
            addon: String,
            url: String,
            res: UInt16 = 1080,
            lowQuality: Bool = false,
            otherEpisode: Bool = false,
            bingeGroup: String? = nil
        ) -> ScoredSourceItem {
            let streamJson = bingeGroup.map { #"{"url":"\#(url)","behaviorHints":{"bingeGroup":"\#($0)"}}"# } ?? #"{"url":"\#(url)"}"#
            return ScoredSourceItem(
                source: Source(
                    addon: addon,
                    label: "\(res)p",
                    text: "Open Film",
                    url: url,
                    headers: [],
                    otherEpisode: otherEpisode,
                    streamJson: streamJson
                ),
                quality: SourceQualityInfo(
                    resolution: res,
                    hdr: false,
                    hdr10Plus: false,
                    dolbyVision: false,
                    codec: "hevc",
                    sizeBytes: 2_000_000_000,
                    lowQualitySource: lowQuality,
                    languages: ["en"],
                    tags: [],
                    source: "WEB-DL"
                ),
                score: 50,
                rankPosition: 1,
                reasons: []
            )
        }

        let cam = makeItem(addon: "AddonA", url: "https://media.example.com/cam.mkv", lowQuality: true)
        let wrongEp = makeItem(addon: "AddonA", url: "https://media.example.com/wrong.mkv", otherEpisode: true)
        let primary = makeItem(addon: "AddonA", url: "https://media.example.com/primary.mkv", res: 2160)
        let bingeMatch = makeItem(addon: "AddonB", url: "https://media.example.com/binge.mkv", res: 1080, bingeGroup: "group-1")
        let saved = makeItem(addon: "AddonC", url: "https://media.example.com/saved.mkv", res: 1080)

        let items = [cam, wrongEp, primary, bingeMatch, saved]
        let tracker = SourceReliabilityTracker(ttl: 300)
        let settings = PolarSettingsDocument()

        // Binge group helper parses behaviorHints.bingeGroup cleanly.
        #expect(SourceAutoPickPlanner.extractBingeGroup(from: bingeMatch.source.streamJson) == "group-1")
        #expect(SourceAutoPickPlanner.extractBingeGroup(from: "invalid") == nil)

        // Saved source wins first, then bingeGroup match, then healthy non-CAM, with CAM last and otherEpisode excluded.
        let ordered = SourceAutoPickPlanner.buildCandidates(
            from: items,
            settings: settings,
            isAnime: false,
            savedSourceURL: saved.source.url,
            preferredBingeGroup: "group-1",
            tracker: tracker
        )
        #expect(ordered.map(\.url) == [
            "https://media.example.com/saved.mkv",
            "https://media.example.com/binge.mkv",
            "https://media.example.com/primary.mkv",
            "https://media.example.com/cam.mkv",
        ])

        // Failing the saved source demotes it to last resort and promotes healthy alternatives.
        tracker.recordFailure(source: saved.source)
        let afterFail = SourceAutoPickPlanner.buildCandidates(
            from: items,
            settings: settings,
            isAnime: false,
            savedSourceURL: saved.source.url,
            tracker: tracker
        )
        #expect(afterFail.first?.url == "https://media.example.com/primary.mkv")
        #expect(afterFail.last?.url == "https://media.example.com/saved.mkv")

        // Anime hideAnime4k filters out 2160p sources when non-4K options exist.
        let animeNo4k = SourceAutoPickPlanner.buildCandidates(
            from: [primary, bingeMatch],
            settings: settings,
            isAnime: true,
            hideAnime4k: true,
            tracker: SourceReliabilityTracker()
        )
        #expect(animeNo4k.map(\.url) == ["https://media.example.com/binge.mkv"])

        // nextCrossAddonIndex skips failed add-ons to try a different add-on first, falling back to 0.
        let remaining = [primary.source, cam.source, bingeMatch.source]
        #expect(SourceAutoPickPlanner.nextCrossAddonIndex(in: remaining, failedAddons: ["AddonA"]) == 2)
        #expect(SourceAutoPickPlanner.nextCrossAddonIndex(in: remaining, failedAddons: ["AddonA", "AddonB"]) == 0)
        #expect(SourceAutoPickPlanner.nextCrossAddonIndex(in: [], failedAddons: ["AddonA"]) == 0)
    }

    @Test("PolarPlayerController resets paused state on start and toggles play/pause cleanly")
    @MainActor
    func controllerResetsPauseOnStartAndTogglesCleanly() {
        let card = Card(
            id: "tt0000099",
            kind: "movie",
            name: "Sample Feature",
            poster: nil,
            background: nil,
            logo: nil,
            releaseInfo: nil,
            rating: nil
        )
        let source = Source(
            addon: "Test",
            label: "1080p",
            text: "",
            url: "https://media.example.com/film.mkv",
            headers: [],
            otherEpisode: false,
            streamJson: ""
        )
        let req = PlaybackSessionRequest(
            card: card,
            videoId: "tt0000099",
            source: source,
            episodes: []
        )

        for preferLibmpv in [true, false] {
            let controller = PolarPlayerController(preferLibmpv: preferLibmpv, bundle: .main)
            controller.setPaused(true)
            #expect(controller.paused == true)

            controller.start(request: req, client: nil, fresh: true)
            #expect(controller.paused == false)

            controller.togglePause()
            #expect(controller.paused == true)

            controller.togglePause()
            #expect(controller.paused == false)

            controller.close()
        }
    }
}
