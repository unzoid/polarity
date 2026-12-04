import { beforeEach, describe, expect, test } from "bun:test";
import "./storageStub";
import { NEUTRAL, scoreOne, scoreSources, type Device, type MatchContext } from "../src/lib/playback/bestMatch";
import { PAUSE_SCREEN_AFTER_MS, PAUSE_SCREEN_EXIT_MS, pauseDetails } from "../src/lib/playback/pauseScreen";
import { savedDownload, savedSource, sourceKey } from "../src/lib/playback/savedSource";
import {
  autoPickOrder, compareBy, defaultFilter, featuredMatchSummary,
  forgetPlayerSourceChoices, sourceBadges, sourceRow, tagsOf,
} from "../src/lib/playback/sources";
import type { Meta, RankedStream, Settings, Stream, StreamQuality } from "../src/lib/types";

const GB = 1e9;
const fx = (label: string, quality: Partial<StreamQuality> = {}, extra: Partial<RankedStream> = {}): RankedStream => ({
  addon: "Open Films",
  label,
  stream: { url: `https://media.example.com/${encodeURIComponent(label)}.mkv`, title: label },
  quality: { resolution: 2160, hdr: false, dolbyVision: false, lowQualitySource: false, direct: true, languages: [], tags: [], ...quality },
  ...extra,
});
const makeDevice = (patch: Partial<Device> = {}): Device => ({ screen: 2160, preferScreen: true, hdr: true, dolbyVision: true, hevc: true, av1: true, ...patch });
const makeCtx = (patch: Partial<MatchContext> = {}): MatchContext => ({ ...NEUTRAL, device: makeDevice(), runtimeSec: 7200, now: 1_700_000_000_000, ...patch });

beforeEach(() => forgetPlayerSourceChoices());

describe("pauseScreen exit timing and facts formatting", () => {
  test("PAUSE_SCREEN_EXIT_MS is a crisp 160ms fade-out budget shorter than entrance delay", () => {
    expect(PAUSE_SCREEN_EXIT_MS).toBe(160);
    expect(PAUSE_SCREEN_EXIT_MS).toBeGreaterThan(0);
    expect(PAUSE_SCREEN_EXIT_MS).toBeLessThan(PAUSE_SCREEN_AFTER_MS);
  });

  test("pauseDetails formats facts from episode release year, certification and primary genres", () => {
    const series: Meta = {
      id: "tt0000001", type: "series", name: "Quiet Harbour", releaseInfo: "2021–2025",
      certification: " TV-14 ", genres: ["Drama", "Mystery", "Thriller"],
      videos: [
        { id: "tt0000001:2:4", title: "Low Tide", season: 2, episode: 4, released: "2024-11-03T00:00:00.000Z", overview: "Lanterns along the quay." },
        { id: "tt0000001:2:5", title: "Fog Bell", season: 2, episode: 5 },
      ],
    };
    expect(pauseDetails(series, "tt0000001:2:4")?.facts).toBe("2024 · TV-14 · Drama, Mystery");
    expect(pauseDetails(series, "tt0000001:2:5")?.facts).toBe("2021–2025 · TV-14 · Drama, Mystery");
  });

  test.each([
    [{ id: "tt0000002", name: "Glass Coast", releaseInfo: " 2023 ", genres: ["Adventure"] }, "2023 · Adventure"],
    [{ id: "tt0000003", name: "Paper Compass", certification: "PG", genres: [""] }, "PG"],
    [{ id: "tt0000004", name: "Silent Pier", releaseInfo: "   ", certification: " ", genres: [] }, undefined],
  ] as [Partial<Meta> & { id: string; name: string }, string | undefined][])(
    "pauseDetails omits missing fact segments (%j)",
    (patch, expected) => {
      const meta: Meta = { type: "movie", videos: [], ...patch };
      expect(pauseDetails(meta, meta.id)?.facts).toBe(expected);
    },
  );
});

describe("sources badge parsing, ranking and match summaries", () => {
  test("tagsOf normalizes raw range, audio, codec and edition tokens without duplicates", () => {
    const tags = tagsOf(fx("2160p", {
      dolbyVision: true, hdr: true, codec: "x265",
      tags: ["DoVi", "HDR10plus", "TrueHD", "Atmos", "DTSX", "7.1", "10bit", "Remux", "IMAX", "3D"],
    }));
    for (const t of ["dv", "hdr10+", "hdr", "truehd", "atmos", "dts:x", "7.1", "hevc", "10-bit", "remux", "imax", "3d"]) {
      expect(tags).toContain(t);
    }
    expect(new Set(tags).size).toBe(tags.length);
    expect(tagsOf(fx("1080p", { codec: "AVC", tags: ["DTSHD", "5.1"] }))).toEqual(expect.arrayContaining(["h.264", "dts-hd", "5.1"]));
  });

  test("sourceBadges derives micro-badges from quality while omitting tokens already in the row title", () => {
    const minimal = fx("2160p · 48.0 GB", { dolbyVision: true, hdr: true, codec: "HEVC", sizeBytes: 48 * GB, tags: ["Atmos", "TrueHD", "7.1", "Remux", "10-bit", "IMAX"] });
    expect(sourceRow(minimal).title).toBe("2160p");
    expect(sourceBadges(minimal)).toEqual([
      { key: "dv", label: "DV", kind: "range" }, { key: "atmos", label: "Atmos", kind: "audio" },
      { key: "truehd", label: "TrueHD", kind: "audio" }, { key: "7.1", label: "7.1", kind: "audio" },
      { key: "hevc", label: "HEVC", kind: "codec" }, { key: "remux", label: "Remux", kind: "edition" },
      { key: "imax", label: "IMAX", kind: "edition" }, { key: "10-bit", label: "10-bit", kind: "edition" },
    ]);
    expect(sourceBadges(fx("4K · Dolby Vision · HEVC · 48.0 GB", { dolbyVision: true, hdr: true, codec: "HEVC", sizeBytes: 48 * GB, tags: ["Atmos", "Remux"] }))).toEqual([
      { key: "atmos", label: "Atmos", kind: "audio" }, { key: "remux", label: "Remux", kind: "edition" },
    ]);
    expect(sourceBadges(fx("4K · HDR10+ · AV1 · 18.0 GB", { hdr: true, codec: "AV1", sizeBytes: 18 * GB, tags: ["HDR10+", "5.1"] }))).toEqual([
      { key: "5.1", label: "5.1", kind: "audio" },
    ]);
    expect(sourceBadges(fx("2160p", { hdr: true, codec: "AV1", tags: ["DTS-HD", "5.1"] }))).toEqual([
      { key: "hdr", label: "HDR", kind: "range" }, { key: "dts-hd", label: "DTS-HD", kind: "audio" },
      { key: "5.1", label: "5.1", kind: "audio" }, { key: "av1", label: "AV1", kind: "codec" },
    ]);
  });

  test("featuredMatchSummary condenses top positive scoring reasons and drops unknown/negative ones", () => {
    const match = scoreOne(
      fx("Quiet.Harbour.2025.2160p.WEB-DL.DV.HEVC", { dolbyVision: true, hdr: true, codec: "HEVC", languages: ["en"], sizeBytes: 18 * GB }),
      makeCtx({ ownLanguage: { code: "en", from: "title" } }),
    );
    expect(featuredMatchSummary(match)).toBe("Fits this display · Direct stream · Original audio");
    const unknownOnly = scoreOne(fx("Mystery.Stream", { resolution: undefined, direct: false }), makeCtx({ device: makeDevice({ preferScreen: false }) }));
    expect(featuredMatchSummary(unknownOnly)).toBeNull();
    expect(featuredMatchSummary(undefined)).toBeNull();
  });

  test("autoPickOrder and compareBy rank playable matches first and exclude CAM and wrong-episode streams", () => {
    const cam = fx("Quiet.Harbour.2025.2160p.HDCAM-NOTREAL", { lowQualitySource: true, sizeBytes: 8 * GB });
    const wrongEp = fx("Quiet.Harbour.S01E02.2160p.WEB-DL.DV-NOTREAL", { dolbyVision: true, hdr: true, sizeBytes: 14 * GB }, { otherEpisode: true, fileEpisode: "S01E02" });
    const uhdDv = fx("Quiet.Harbour.S01E01.2160p.WEB-DL.DV.HEVC-MADEUP", { dolbyVision: true, hdr: true, codec: "HEVC", sizeBytes: 12 * GB });
    const fhd = fx("Quiet.Harbour.S01E01.1080p.WEB-DL.H264-MADEUP", { resolution: 1080, codec: "H.264", sizeBytes: 4 * GB });
    const unsized = fx("Quiet.Harbour.S01E01.720p.WEB-MADEUP", { resolution: 720, sizeBytes: undefined });

    const settings = { sourceAutoTags: ["dv", "imax"], audioLanguage: "en" } as unknown as Settings;
    expect(defaultFilter([uhdDv, fhd], settings).tags).toEqual(["dv"]);
    expect(autoPickOrder([cam, wrongEp, fhd, uhdDv], settings, undefined, makeCtx()).map((r) => r.label)).toEqual([uhdDv.label]);

    const pool = [unsized, uhdDv, fhd];
    const scores = scoreSources(pool, makeCtx());
    expect([...pool].sort(compareBy("sizeAsc", scores)).map((r) => r.label)).toEqual([fhd.label, uhdDv.label, unsized.label]);
    expect([...pool].sort(compareBy("quality", scores)).map((r) => r.label)).toEqual([uhdDv.label, fhd.label, unsized.label]);
  });
});

describe("savedSource and savedDownload matching invariants", () => {
  const target = { metaId: "tt0000001", videoId: "tt0000001:1:3" };
  const webStream: Stream = { url: "https://media.example.com/harbour-s01e03.mkv" };
  const altStream: Stream = { url: "https://media.example.com/harbour-s01e03-720p.mkv" };

  test.each([
    [webStream, "https://media.example.com/harbour-s01e03.mkv"],
    [{ infoHash: "ABCDEF0123456789ABCDEF0123456789ABCDEF01" }, "abcdef0123456789abcdef0123456789abcdef01#0"],
    [{ infoHash: "ABCDEF0123456789ABCDEF0123456789ABCDEF01", fileIdx: 4 }, "abcdef0123456789abcdef0123456789abcdef01#4"],
    [{ ytId: "aaaaaaaaaaa" }, "aaaaaaaaaaa"],
    [{}, ""],
  ] as [Stream, string][])("sourceKey normalizes %j", (stream, expected) => {
    expect(sourceKey(stream)).toBe(expected);
  });

  test("savedSource matches only the exact metaId + videoId while still offered in the current answer", () => {
    const freshWeb = fx("1080p", {}, { stream: { ...webStream, title: "Freshly Ranked" } });
    const freshAlt = fx("720p", { resolution: 720 }, { stream: altStream });
    expect(savedSource({ ...target, stream: webStream }, target, [freshAlt, freshWeb])).toBe(freshWeb);
    expect(savedSource({ ...target, stream: webStream }, target, [freshAlt])).toBeUndefined();
    expect(savedSource({ metaId: "tt0000009", videoId: target.videoId, stream: webStream }, target, [freshWeb])).toBeUndefined();
    expect(savedSource({ metaId: target.metaId, videoId: "tt0000001:1:4", stream: webStream }, target, [freshWeb])).toBeUndefined();
    const hashOffered = fx("1080p", {}, { stream: { infoHash: "b".repeat(40), fileIdx: 0 } });
    expect(savedSource({ ...target, stream: { infoHash: "B".repeat(40) } }, target, [hashOffered])).toBe(hashOffered);
  });

  test("savedDownload resumes a finished local download only when metaId, videoId and sourceKey match", () => {
    const localDownload: Stream = { url: "https://media.example.com/downloads/tt0000001-1-3.mkv" };
    expect(savedDownload({ ...target, stream: localDownload }, target, localDownload)).toBe(localDownload);
    expect(savedDownload({ ...target, stream: webStream }, target, localDownload)).toBeUndefined();
    expect(savedDownload({ metaId: "tt0000002", videoId: target.videoId, stream: localDownload }, target, localDownload)).toBeUndefined();
  });
});
