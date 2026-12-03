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
    }
}
