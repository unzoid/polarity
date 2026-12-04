import "./storageStub";
import { describe, expect, test } from "bun:test";
import { castableUrl } from "../src/components/player/airplay";
import { pinchDirection } from "../src/components/player/usePinch";
import { loadingArt } from "../src/lib/playback/loadingArt";
import { lookaheadStatus } from "../src/lib/playback/lookahead";
import { nowPlayingText } from "../src/lib/playback/nowPlaying";
import { readinessNote } from "../src/lib/playback/readiness";
import { resumeFrom, startPosition, type ResumeRule } from "../src/lib/playback/resume";
import { needsPick, type PlayRequest } from "../src/lib/playback/titlePlayback";
import { mpvVolume, sliderAmplitude } from "../src/lib/playback/volume";
import type { RankedStream } from "../src/lib/types";

describe("player helper primitives", () => {
  test("volume curve and mpv mapping", () => {
    const dB = (a: number) => 20 * Math.log10(a);
    expect([sliderAmplitude(0), sliderAmplitude(1), sliderAmplitude(1.5)]).toEqual([0, 1, 1]);
    expect(dB(sliderAmplitude(0.5))).toBeCloseTo(-10, 0);
    expect(dB(sliderAmplitude(0.25))).toBeCloseTo(-20, 0);
    const steps = Array.from({ length: 9 }, (_, i) => dB(sliderAmplitude((i + 2) / 10)) - dB(sliderAmplitude((i + 1) / 10)));
    for (let i = 1; i < steps.length; i++) expect(steps[i]).toBeLessThan(steps[i - 1]);
    expect([mpvVolume(0), mpvVolume(1)]).toEqual([0, 100]);
    const half = sliderAmplitude(0.5);
    expect(Math.abs((mpvVolume(half) / 100) ** 3 - half)).toBeLessThan(0.002);
    expect(mpvVolume(half)).toBeGreaterThan(65);
    expect(dB(sliderAmplitude(2, 2))).toBeCloseTo(10, 0);
    expect(sliderAmplitude(3, 2)).toBe(sliderAmplitude(2, 2));
    expect(mpvVolume(sliderAmplitude(2, 2))).toBeGreaterThan(100);
    expect(mpvVolume(sliderAmplitude(2, 2))).toBeLessThanOrEqual(200);
  });

  test("resumeFrom and startPosition precedence", () => {
    const rule: ResumeRule = { resume: true, rewind: 0, watchedFraction: 0.9 };
    expect([
      resumeFrom({ position: 100, duration: 1000 }, { ...rule, resume: false }), resumeFrom(undefined, rule),
      resumeFrom({ position: 30, duration: 1000 }, rule), resumeFrom({ position: 31, duration: 1000 }, rule),
      resumeFrom({ position: 100, duration: 1000 }, { ...rule, rewind: 10 }), resumeFrom({ position: 100, duration: 1000 }, { ...rule, rewind: 500 }),
      resumeFrom({ position: 950, duration: 1000 }, rule),
    ]).toEqual([undefined, undefined, undefined, 31, 90, 0, undefined]);
    expect([
      startPosition(50, 1920, 300), startPosition(undefined, 1920, 300),
      startPosition(null, undefined, 300), startPosition(undefined, undefined, undefined), startPosition(0, 1920, 300),
    ]).toEqual([50, 1920, 300, undefined, 0]);
  });

  test("nowPlayingText (#461), needsPick, pinchDirection (#176), and loadingArt (#391)", () => {
    expect(nowPlayingText("The Lantern Keepers")).toEqual({ title: "The Lantern Keepers" });
    expect(nowPlayingText("The Lantern Keepers", { season: 2, episode: 5, title: "The Long Night" })).toEqual({ title: "The Long Night", subtitle: "The Lantern Keepers · S2 E5" });
    for (const ep of [{ season: 1, episode: 3 }, { season: 1, episode: 3, title: "  " }, { season: 1, episode: 3, title: "The Lantern Keepers" }]) {
      expect(nowPlayingText("The Lantern Keepers", ep)).toEqual({ title: "The Lantern Keepers", subtitle: "S1 E3" });
    }
    expect(nowPlayingText("The Lantern Keepers", { season: 0, episode: 2, title: "Winter Lights" }).subtitle).toBe("The Lantern Keepers · Special 2");

    const req: PlayRequest = { type: "series", metaId: "tt0000104", videoId: "tt0000104:1:1" };
    expect([needsPick(true, req), needsPick(false, req), needsPick(false, req, { label: "1080p" } as RankedStream), needsPick(false, { ...req, resumable: true })]).toEqual([false, true, false, false]);
    expect([pinchDirection(100, 110), pinchDirection(100, 90), pinchDirection(100, 120), pinchDirection(100, 80), pinchDirection(0, 50)]).toEqual([undefined, undefined, "out", "in", undefined]);

    const meta = { logo: "https://media.example.com/title-logo.png", logos: ["https://media.example.com/title-logo.png"], background: "https://media.example.com/bg.jpg" };
    const page = { logo: "https://media.example.com/franchise-logo.png", logos: ["https://media.example.com/franchise-logo.png"], background: "https://media.example.com/franchise.jpg" };
    expect(loadingArt(meta, false, page, true)).toEqual({ ...page, pending: false });
    expect(loadingArt(meta, false, undefined, true)).toEqual({ pending: true });
    expect(loadingArt(meta, false, null, true)).toEqual({ ...meta, pending: false });
    expect(loadingArt(meta, false, undefined, false)).toEqual({ ...meta, pending: false });
    expect(loadingArt(undefined, true, undefined, false)).toEqual({ logo: undefined, logos: undefined, background: undefined, pending: true });
  });

  test("lookaheadStatus, readinessNote, and AirPlay castableUrl (#19)", () => {
    expect([lookaheadStatus(null), lookaheadStatus("reading"), lookaheadStatus("live"), lookaheadStatus("this-device")]).toEqual([
      null, "Reading ahead in the video playing now.",
      "Not reading ahead in the video playing now: it's a live stream, with nothing ahead to read.",
      "Not available on this device yet.",
    ]);
    for (const s of ["no-reader", "not-opened", "no-seeking", "stopped"] as const) expect(lookaheadStatus(s)).toMatch(/^Not reading ahead in the video playing now: .+\.$/);

    expect(readinessNote({ state: "ready", ms: 400 })?.short).toBe("Ready · starts in 0.4 s");
    expect(readinessNote({ state: "notReady", reason: "The link answered 404" })).toEqual({ short: "The link answered 404", long: "The link answered 404" });
    expect(readinessNote({ state: "slow", ms: 3004 })).toEqual({ short: "Slow to answer", long: "No answer within 3 s. Some servers take a while to open a file: this one may still play." });
    expect(readinessNote({ state: "unchecked" })).toBeUndefined();

    expect([castableUrl("https://media.example.com/film.mp4"), castableUrl("http://media.example.com/live/index.m3u8", {}), castableUrl("http://192.0.2.10:8080/film.mp4")]).toEqual([true, true, true]);
    expect(castableUrl("https://media.example.com/film.mp4", { Referer: "https://example.org/" })).toBe(false);
    for (const url of ["http://127.0.0.1:41234/stream/0", "http://localhost:8080/a.mp4", "http://[::1]:9000/a.mp4", "http://0.0.0.0/a.mp4", "file:///media/film.mp4", "asset://localhost/film.mp4", "not a link"]) {
      expect(castableUrl(url)).toBe(false);
    }
  });
});
