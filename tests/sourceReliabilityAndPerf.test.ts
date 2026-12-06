import "./storageStub";
import { afterEach, describe, expect, test } from "bun:test";
import { QueryClient } from "@tanstack/react-query";
import { api, clearInFlightStreams } from "../src/lib/api";
import { playContextStore } from "../src/lib/anime/playContext";
import { applyAnimeStreamsTransform, keys, streamsQuery } from "../src/lib/net/queries";
import { NEUTRAL, scoreSources } from "../src/lib/playback/bestMatch";
import { sourceKey } from "../src/lib/playback/savedSource";
import {
  computeFacets,
  languageLabel,
  matches,
  NO_FILTER,
  RES_LABELS,
  resKey,
  TAG_LABELS,
  tagsOf,
  type Facet,
  type ResKey,
  type SourceFilter,
} from "../src/lib/playback/sources";
import { clearTitleMatchCache, findWrongTitles } from "../src/lib/playback/titleMatch";
import { sliceEpisodeCount } from "../src/components/shared/title/ShowTitleSurface";
import type { RankedStream, StreamsResult } from "../src/lib/types";
import { memoryStorage } from "./helpers/stubs";

function makeStream(i: number, overrides: Partial<RankedStream> & { quality?: Partial<RankedStream["quality"]> } = {}): RankedStream {
  const { quality, ...rest } = overrides;
  return {
    stream: { url: `https://media.example.invalid/s${i}.mkv` },
    addon: `Addon${i % 4}`,
    label: `1080p #${i}`,
    quality: {
      resolution: 1080,
      hdr: false,
      dolbyVision: false,
      lowQualitySource: false,
      direct: true,
      languages: [],
      tags: [],
      ...quality,
    },
    ...rest,
  };
}

/** Reference naive 4x-`matches()` facet computation for exact differential property testing. */
function naiveFacets(
  all: readonly RankedStream[],
  filter: SourceFilter,
  view: readonly { r: RankedStream; match: boolean; other: boolean }[],
  matched: number,
) {
  const addons = new Map<string, number>();
  const sources = new Map<string, number>();
  const resCounts = new Map<ResKey, number>();
  const langs = new Map<string, number>();
  const inc = <K,>(m: Map<K, number>, k: K, by = 1) => m.set(k, (m.get(k) ?? 0) + by);
  const seed = <K,>(m: Map<K, number>, k: K) => { if (!m.has(k)) m.set(k, 0); };
  const toFacets = (m: Map<string, number>, label = (k: string) => k): Facet[] => [...m].map(([key, count]) => ({ key, label: label(key), count }));
  const byCountThenLabel = (a: Facet, b: Facet) => b.count - a.count || a.label.localeCompare(b.label);
  let multiCount = 0;
  let maxBytes = 0;

  for (const r of all) {
    const rk = resKey(r);
    const rl = r.quality.languages?.length ? r.quality.languages : ["en"];
    seed(addons, r.addon);
    if (r.quality.source) seed(sources, r.quality.source);
    seed(resCounts, rk);
    for (const c of rl) seed(langs, c);
    const b = r.quality.sizeBytes ?? 0;
    if (b > maxBytes) maxBytes = b;

    if (matches(r, filter, "addon")) inc(addons, r.addon);
    if (r.quality.source && matches(r, filter, "source")) inc(sources, r.quality.source);
    if (matches(r, filter, "res")) inc(resCounts, rk);
    if (matches(r, filter, "lang")) {
      if (rl.length === 1) {
        if (rl[0] === "multi") multiCount++;
        else inc(langs, rl[0]);
      } else if (rl.includes("multi")) {
        multiCount++;
      } else {
        for (let j = 0; j < rl.length; j++) if (rl.indexOf(rl[j]) === j) inc(langs, rl[j]);
      }
    }
  }
  if (multiCount > 0) for (const c of langs.keys()) inc(langs, c, multiCount);

  const tagCounts = new Map<string, number>();
  for (const { r, match, other } of view) if (!other && match) for (const t of tagsOf(r)) inc(tagCounts, t);
  return {
    addons: toFacets(addons),
    sources: toFacets(sources).sort(byCountThenLabel),
    res: (["2160", "1080", "720", "other"] as ResKey[]).filter((k) => resCounts.has(k)).map((key) => ({ key, label: RES_LABELS[key], count: resCounts.get(key)! })),
    langs: toFacets(langs, languageLabel).sort(byCountThenLabel),
    tags: Object.keys(TAG_LABELS)
      .filter((k) => filter.tags.includes(k) || ((tagCounts.get(k) ?? 0) > 0 && (tagCounts.get(k) ?? 0) < matched))
      .map((key) => ({ key, label: TAG_LABELS[key], count: tagCounts.get(key) ?? 0 })),
    maxGb: maxBytes > 0 ? Math.ceil(maxBytes / 1e9) : 0,
  };
}

describe("single-pass 5-bit facets equivalence", () => {
  test("computeFacets matches naive 4x matches() across 250 randomized filter combinations", () => {
    let seed = 0x51a7f3c9;
    const rand = () => {
      seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0;
      return seed / 0x100000000;
    };
    const pick = <T,>(arr: readonly T[]): T => arr[Math.floor(rand() * arr.length)]!;

    const addonPool = ["Alpha", "Beta", "Gamma", "Delta"];
    const sourcePool = [undefined, "WebGroup", "DiscGroup", "SubGroup", "EncodeGroup"];
    const resPool = [2160, 1440, 1080, 720, 480, undefined];
    const langPool: string[][] = [[], ["en"], ["ja"], ["es"], ["en", "ja"], ["multi"], ["en", "multi"], ["fr", "fr"]];
    const tagPool = ["Remux", "Atmos", "HEVC", "10-bit", "BluRay", "IMAX"];

    const streams: RankedStream[] = Array.from({ length: 80 }, (_, i) =>
      makeStream(i, {
        addon: pick(addonPool),
        otherEpisode: rand() < 0.12,
        quality: {
          resolution: pick(resPool),
          source: pick(sourcePool),
          hdr: rand() < 0.35,
          dolbyVision: rand() < 0.2,
          hdr10Plus: rand() < 0.1,
          languages: pick(langPool),
          sizeBytes: rand() < 0.85 ? Math.round((0.4 + rand() * 35) * 1e9) : undefined,
          tags: tagPool.filter(() => rand() < 0.25),
          codec: pick([undefined, "HEVC", "AV1", "H.264"]),
        },
      }),
    );

    const sizeRanges: ([number, number] | null)[] = [null, [0, 2], [2, 8], [8, 20], [20, 10000]];
    const resChoices: (ResKey | null)[] = [null, "2160", "1080", "720", "other"];
    const langChoices: (string | null)[] = [null, "en", "ja", "es", "fr", "multi"];
    const tagChoices = ["dv", "hdr", "remux", "atmos", "hevc", "10-bit"];

    for (let trial = 0; trial < 250; trial++) {
      const filter: SourceFilter = {
        addon: rand() < 0.35 ? pick(addonPool) : null,
        source: rand() < 0.35 ? (pick(sourcePool) ?? null) : null,
        res: rand() < 0.35 ? pick(resChoices) : null,
        lang: rand() < 0.35 ? pick(langChoices) : null,
        size: rand() < 0.35 ? pick(sizeRanges) : null,
        tags: rand() < 0.35 ? tagChoices.filter(() => rand() < 0.3) : [],
      };
      const view = streams.map((r) => ({ r, match: matches(r, filter), other: !!r.otherEpisode }));
      const matched = view.filter((x) => !x.other && x.match).length;
      expect(computeFacets(streams, filter, view, matched)).toEqual(naiveFacets(streams, filter, view, matched));
    }
    expect(computeFacets([], NO_FILTER, [], 0)).toEqual(naiveFacets([], NO_FILTER, [], 0));
  });
});

describe("titleMatch cross-snapshot LRU cache", () => {
  afterEach(() => clearTitleMatchCache());

  test("returns identical classifications across partial waves and handles cache eviction cleanly", () => {
    const wanted = { names: ["Silver Harbor"], originalLanguage: "en", isSeries: true };
    const good1 = makeStream(1, { stream: { url: "https://media.example.invalid/1.mkv", behaviorHints: { filename: "Silver.Harbor.S01E05.1080p.WEB-DL.mkv" } } });
    const bad1 = makeStream(2, { stream: { url: "https://media.example.invalid/2.mkv", behaviorHints: { filename: "COBALT.S01E05.2160p.WEB-DL.mkv" } } });
    const badRow = makeStream(3, { stream: { url: "https://media.example.invalid/3.mkv", title: "Iron.Citadel.S01E05.1080p.WEB-DL" } });

    // Wave 1 (partial)
    const w1 = findWrongTitles([good1, bad1], wanted);
    expect(w1.get(bad1)).toBe("COBALT");
    expect(w1.has(good1)).toBe(false);

    // Wave 2 (new object instances with same filenames — must hit string-keyed LRU and give exact same results)
    const good1Copy = makeStream(10, { stream: { url: "https://media.example.invalid/1.mkv", behaviorHints: { filename: "Silver.Harbor.S01E05.1080p.WEB-DL.mkv" } } });
    const bad1Copy = makeStream(11, { stream: { url: "https://media.example.invalid/2.mkv", behaviorHints: { filename: "COBALT.S01E05.2160p.WEB-DL.mkv" } } });
    const w2 = findWrongTitles([good1Copy, bad1Copy, badRow], wanted);
    expect(w2.get(bad1Copy)).toBe("COBALT");
    expect(w2.get(badRow)).toBe("Iron Citadel");
    expect(w2.has(good1Copy)).toBe(false);

    // Different wanted title must NEVER collide with cached result for the same filename.
    const wOther = findWrongTitles([good1Copy, bad1Copy], { names: ["Cobalt"], originalLanguage: "en", isSeries: true });
    expect(wOther.get(good1Copy)).toBe("Silver Harbor");
    expect(wOther.has(bad1Copy)).toBe(false);
  });
});

describe("applyAnimeStreamsTransform WeakMap identity & lazy dense rank", () => {
  test("preserves RankedStream and StreamsResult object identity across repeated calls", () => {
    const unlabeled = makeStream(1, { quality: { resolution: 1080, languages: [] } });
    const labeled = makeStream(2, { quality: { resolution: 1080, languages: ["en"] } });
    const uhd = makeStream(3, { quality: { resolution: 2160, languages: [] } });
    const wave1: StreamsResult = { streams: [unlabeled, labeled], failed: [] };
    const wave2: StreamsResult = { streams: [unlabeled, labeled, uhd], failed: [] };

    const out1a = applyAnimeStreamsTransform(wave1, true, false);
    const out1b = applyAnimeStreamsTransform(wave1, true, false);
    expect(out1a).toBe(out1b);
    expect(out1a.streams[0]!.quality.languages).toEqual(["ja"]);
    expect(out1a.streams[1]).toBe(labeled);

    const out2 = applyAnimeStreamsTransform(wave2, true, true);
    expect(out2.streams[0]).toBe(out1a.streams[0]); // Exact same transformed RankedStream identity!
    expect(out2.streams[1]).toBe(labeled);
    expect(out2.hidden).toBe(1);
  });

  test("scoreSources computes lazy dense ranks accurately on first access", () => {
    const a = makeStream(1, { quality: { resolution: 2160, direct: true } });
    const b = makeStream(2, { quality: { resolution: 1080, direct: true } });
    const c = makeStream(3, { quality: { resolution: 1080, direct: true } });
    const d = makeStream(4, { quality: { resolution: 720, direct: true } });
    const scores = scoreSources([d, b, a, c], NEUTRAL);
    expect(scores.get(a)!.rank).toEqual({ position: 1, of: 4 });
    expect(scores.get(b)!.rank).toEqual({ position: 2, of: 4 });
    expect(scores.get(c)!.rank).toEqual({ position: 2, of: 4 });
    expect(scores.get(d)!.rank).toEqual({ position: 4, of: 4 });
  });

  test("sourceKey handles externalUrl without colliding with empty streams", () => {
    expect(sourceKey({ externalUrl: "https://watch.example.invalid/title" })).toBe("https://watch.example.invalid/title");
    expect(sourceKey({})).toBe("");
  });
});

describe("playContext.rememberMany batching & gapped-season episode count", () => {
  test("sliceEpisodeCount uses max episode number so trailing episodes on gapped seasons are kept", () => {
    expect(sliceEpisodeCount([])).toBe(0);
    // Episodes 2..12: length is 11, max episode number is 12.
    const gapped: [string, number, number][] = Array.from({ length: 11 }, (_, i) => [`tt0090001:1:${i + 2}`, i + 2, i + 2]);
    expect(sliceEpisodeCount(gapped)).toBe(12);

    const disk = memoryStorage();
    let writes = 0;
    const countedStorage = {
      getItem: (k: string) => disk.getItem(k),
      setItem: (k: string, v: string) => { writes++; disk.setItem(k, v); },
    };
    const store = playContextStore(countedStorage);
    store.rememberMany("tt0090001", [
      { ids: { mal: 101, kitsu: 201, anilist: 301, count: sliceEpisodeCount(gapped) }, episodes: gapped },
      { ids: { mal: 102, kitsu: 202, anilist: 302, count: 12 }, episodes: [["tt0090001:2:1", 1, 13], ["tt0090001:2:12", 12, 24]] },
    ]);
    // Both seasons persisted in ONE localStorage write!
    expect(writes).toBe(1);
    // Episode 12 (which exceeded gapped.length=11) is preserved!
    expect(store.altIds("tt0090001:1:12")).toEqual(["kitsu:201:12"]);
    expect(store.absolute("tt0090001:1:12")).toBe(12);
    expect(store.altIds("tt0090001:2:12")).toEqual(["kitsu:202:12"]);
    // Top-level title context preserves season 1's kitsu instead of being clobbered by season 2.
    expect(store.altIds("tt0090001")).toEqual(["kitsu:201"]);
  });
});

describe("inFlightStreams invalidation, bypassCache, and streamsPartial token guard", () => {
  const g = globalThis as Record<string, unknown>;
  const origWindow = g.window;

  afterEach(() => {
    clearInFlightStreams();
    if (origWindow === undefined) delete g.window;
    else g.window = origWindow;
  });

  test("addon mutations clear inFlightStreams and bypassCache starts a fresh IPC call", async () => {
    const pending: ((v: StreamsResult) => void)[] = [];
    const bypassFlags: boolean[] = [];
    g.window = {
      __TAURI_INTERNALS__: {
        invoke: (cmd: string, args: Record<string, unknown> = {}) => {
          if (cmd === "streams") {
            bypassFlags.push(Boolean(args.bypassCache));
            return new Promise<StreamsResult>((resolve) => pending.push(resolve));
          }
          if (cmd === "addon_set_enabled" || cmd === "addon_reorder") return Promise.resolve(null);
          return Promise.resolve(null);
        },
        transformCallback: () => 1,
      },
    };

    const p1 = api.streams("movie", "tt0091001");
    const p1Dup = api.streams("movie", "tt0091001");
    expect(p1Dup).toBe(p1);
    expect(pending).toHaveLength(1);
    expect(bypassFlags).toEqual([false]);

    // bypassCache=true bypasses inFlightStreams dedupe and passes bypassCache: true to Tauri.
    const pBypass = api.streams("movie", "tt0091001", undefined, { bypassCache: true });
    expect(pBypass).not.toBe(p1);
    expect(pending).toHaveLength(2);
    expect(bypassFlags).toEqual([false, true]);

    // Addon mutation clears inFlightStreams so the next call starts a fresh IPC instead of reusing pBypass.
    await api.setAddonEnabled("addon-a", false);
    const pAfterMut = api.streams("movie", "tt0091001");
    expect(pAfterMut).not.toBe(pBypass);
    expect(pending).toHaveLength(3);

    for (const r of pending) r({ streams: [], failed: [] });
    await Promise.all([p1, pBypass, pAfterMut]);
  });

  test("streamsPartial token guard prevents a stale finishing fetch from deleting a newer fetch's partial cache", async () => {
    const qc = new QueryClient({ defaultOptions: { queries: { retry: false } } });
    const callbacks: ((p: StreamsResult) => void)[] = [];
    const resolvers: ((v: StreamsResult) => void)[] = [];
    const origStreams = api.streams;
    api.streams = ((_ty, _vid, onPartial) => {
      if (onPartial) callbacks.push(onPartial);
      return new Promise<StreamsResult>((resolve) => resolvers.push(resolve));
    }) as typeof api.streams;

    try {
      const q1 = streamsQuery("movie", "tt0092001");
      const q2 = streamsQuery("movie", "tt0092001", { bypassCache: true });
      const f1 = q1.queryFn({ client: qc });
      const f2 = q2.queryFn({ client: qc });

      const freshStream = makeStream(99, { label: "Fresh 4K" });
      callbacks[1]!({ streams: [freshStream], failed: [], waiting: ["Slow"] });
      expect(qc.getQueryData<StreamsResult>(keys.streamsPartial("movie", "tt0092001"))?.streams).toEqual([freshStream]);

      // Stale fetch #1 settles first: its finally block MUST NOT remove fetch #2's streamsPartial!
      resolvers[0]!({ streams: [], failed: ["Old"] });
      await f1;
      expect(qc.getQueryData<StreamsResult>(keys.streamsPartial("movie", "tt0092001"))?.streams).toEqual([freshStream]);

      // Fetch #2 settles: now its finally block cleans up streamsPartial.
      resolvers[1]!({ streams: [freshStream], failed: [] });
      await f2;
      expect(qc.getQueryData<StreamsResult>(keys.streamsPartial("movie", "tt0092001"))).toBeUndefined();
    } finally {
      api.streams = origStreams;
    }
  });
});
