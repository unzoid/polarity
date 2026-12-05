import { afterEach, describe, expect, test } from "bun:test";
import "./storageStub";
import { memoryStorage } from "./helpers/stubs";
import { matchVideo, type AniZip, type AniZipEpisode } from "../src/lib/anime/anizip";
import { animeEpisodes } from "../src/lib/anime/episodes";
import { entryMeta, entryStore } from "../src/lib/anime/entries";
import { playContext, playContextStore } from "../src/lib/anime/playContext";
import { shelfEpisodes } from "../src/lib/anime/shelfEpisodes";
import type { AnimeCard } from "../src/lib/anime/anilist";
import { animeSeasonSlices } from "../src/lib/library/animeChunks";
import { applyAnimeStreamsTransform } from "../src/lib/net/queries";
import { MIN_TRIES, NEUTRAL, scoreSources, type MatchContext } from "../src/lib/playback/bestMatch";
import { recordFail, recordTry, resetSourceHistory, sourceRecord } from "../src/lib/playback/sourceHistory";
import {
  autoPickOrder,
  clearBingeGroup,
  defaultFilter,
  forgetPlayerSourceChoices,
  matches,
  rememberBingeGroup,
} from "../src/lib/playback/sources";
import { extractTitlePrefix, findWrongTitles, wantedTitleOf, type WantedTitle } from "../src/lib/playback/titleMatch";
import { isResumable, needsPick, type PlayRequest } from "../src/lib/playback/titlePlayback";
import { episodeHintFor, resolveStreamSync } from "../src/components/player/useSource";
import type { AnimeSeasonMapping, Progress, RankedStream, Settings, StreamQuality, Video } from "../src/lib/types";

const DAY = 86_400_000;
const GB = 1e9;

const ranked = (
  label: string,
  opts: {
    url?: string;
    infoHash?: string;
    fileIdx?: number;
    bingeGroup?: string;
    filename?: string;
    title?: string;
    description?: string;
    addon?: string;
    otherEpisode?: boolean;
    q?: Partial<StreamQuality>;
  } = {},
): RankedStream => ({
  stream: {
    ...(opts.infoHash ? { infoHash: opts.infoHash, fileIdx: opts.fileIdx ?? 0 } : { url: opts.url ?? `https://media.example.invalid/${encodeURIComponent(label)}.mkv` }),
    ...(opts.title !== undefined ? { title: opts.title } : {}),
    ...(opts.description !== undefined ? { description: opts.description } : {}),
    behaviorHints: {
      ...(opts.filename ? { filename: opts.filename } : {}),
      ...(opts.bingeGroup ? { bingeGroup: opts.bingeGroup } : {}),
    },
  },
  addon: opts.addon ?? "Open Addon",
  quality: {
    resolution: 1080,
    hdr: false,
    dolbyVision: false,
    lowQualitySource: false,
    direct: !opts.infoHash,
    languages: [],
    tags: [],
    ...opts.q,
  },
  label,
  otherEpisode: opts.otherEpisode,
});

afterEach(() => {
  forgetPlayerSourceChoices();
  localStorage.removeItem("polar.sourceHistory");
  resetSourceHistory(localStorage);
});

describe("C2: multi-season split-cour animeSeasonSlices & playContext", () => {
  const makeShow = (counts: number[]): Video[] => {
    const out: Video[] = [];
    counts.forEach((n, idx) => {
      for (let e = 1; e <= n; e++) out.push({ id: `tt0090001:${idx + 1}:${e}`, season: idx + 1, episode: e, title: `Episode ${e}` });
    });
    return out;
  };

  test("split-cour anime maps S3P2 to its own Kitsu ID without clamping S3P1 to 1 or corrupting absolute numbers", () => {
    // 4 seasons: S1=25, S2=12, S3=22 (split 12+10), S4=28 (split 16+12)
    const videos = makeShow([25, 12, 22, 28]);
    const mappings: AnimeSeasonMapping[] = [
      { type: "TV", season: { tmdb: 1 }, episode_offset: { tmdb: 0 }, kitsu_id: 1001, mal_id: 2001, anilist_id: 3001 },
      { type: "TV", season: { tmdb: 2 }, episode_offset: { tmdb: 0 }, kitsu_id: 1002, mal_id: 2002, anilist_id: 3002 },
      { type: "TV", season: { tmdb: 3 }, episode_offset: { tmdb: 0 }, kitsu_id: 1003, mal_id: 2003, anilist_id: 3003 },
      { type: "TV", season: { tmdb: 3 }, episode_offset: { tmdb: 12 }, kitsu_id: 1004, mal_id: 2004, anilist_id: 3004 },
      { type: "TV", season: { tmdb: 4 }, episode_offset: { tmdb: 0 }, kitsu_id: 1005, mal_id: 2005, anilist_id: 3005 },
      { type: "TV", season: { tmdb: 4 }, episode_offset: { tmdb: 16 }, kitsu_id: 1006, mal_id: 2006, anilist_id: 3006 },
    ];
    const slices = animeSeasonSlices(videos, mappings);
    expect(slices).toHaveLength(6);

    const store = playContextStore(memoryStorage());
    for (const s of slices) {
      store.remember("tt0090001", { mal: s.malId, kitsu: s.kitsuId, anilist: s.anilistId, count: s.episodes.length }, s.episodes);
    }

    // S3E17 is local episode 5 of S3P2 (17 - 12 = 5) and absolute episode 54 (25 + 12 + 17 = 54).
    expect(store.altIds("tt0090001:3:17")).toEqual(["kitsu:1004:5"]);
    expect(store.absolute("tt0090001:3:17")).toBe(54);
    // S3P1 episodes were NOT clamped to 1 or dropped by fitting().
    expect(store.altIds("tt0090001:3:1")).toEqual(["kitsu:1003:1"]);
    expect(store.altIds("tt0090001:3:12")).toEqual(["kitsu:1003:12"]);
    expect(store.absolute("tt0090001:3:12")).toBe(49);
    // S4P2 episode 17 -> local 1, abs 76.
    expect(store.altIds("tt0090001:4:17")).toEqual(["kitsu:1006:1"]);
    expect(store.absolute("tt0090001:4:17")).toBe(76);
  });

  test("long multi-season anime never maps all episodes onto Season 1 Kitsu ID", () => {
    const videos = makeShow(Array.from({ length: 16 }, () => 20)); // 320 eps across 16 seasons
    const mappings: AnimeSeasonMapping[] = Array.from({ length: 16 }, (_, i) => ({
      type: "TV",
      season: { tmdb: i + 1 },
      kitsu_id: 5001 + i,
      mal_id: 6001 + i,
      anilist_id: 7001 + i,
    }));
    const slices = animeSeasonSlices(videos, mappings);
    const store = playContextStore(memoryStorage());
    for (const s of slices) {
      store.remember("tt0090001", { mal: s.malId, kitsu: s.kitsuId, anilist: s.anilistId, count: s.episodes.length }, s.episodes);
    }
    expect(store.altIds("tt0090001:16:4")).toEqual(["kitsu:5016:4"]);
    expect(store.absolute("tt0090001:16:4")).toBe(304);
    expect(store.altIds("tt0090001:1:4")).toEqual(["kitsu:5001:4"]);
  });
});

describe("C3: titleMatch season subtitles, romaji clusters, and numeric season-pack filenames", () => {
  test("extractTitlePrefix rejects numeric basenames and falls back to parent directory segment", () => {
    expect(extractTitlePrefix("01.mkv", { isSeries: true })).toBeNull();
    expect(extractTitlePrefix("54.mkv", { isSeries: true })).toBeNull();
    expect(extractTitlePrefix("Titan Vanguard S04/01.mkv", { isSeries: true })).toBe("Titan Vanguard");
    expect(extractTitlePrefix("Titan Vanguard\\Season 4\\54.mkv", { isSeries: true })).toBe("Titan Vanguard");
    expect(extractTitlePrefix("[GrpA] Titan Vanguard - The Final Season - 01 (1080p).mkv", { isSeries: true })).toBe("Titan Vanguard");
  });

  test("findWrongTitles accepts anime season subtitles, seasonNames aliases, numeric pack paths, and minority romaji releases", () => {
    const wanted: WantedTitle = { names: ["Titan Vanguard"], originalLanguage: "ja", isSeries: true };
    const finalSeason = ranked("final", { filename: "[GrpA] Titan Vanguard - The Final Season - 01 (1080p).mkv" });
    const part2 = ranked("part2", { filename: "[GrpA] Titan Vanguard Final Part 2 - 01 (1080p).mkv" });
    const packDir = ranked("pack", { filename: "Titan Vanguard S04/01.mkv" });
    const bareNum = ranked("bare", { filename: "54.mkv", description: "Titan Vanguard - 54" });
    const english = Array.from({ length: 20 }, (_, i) => ranked(`en-${i}`, { filename: `Titan.Vanguard.S04E01.1080p.WEB-DL-GRP${i}.mkv` }));
    const romaji = [
      ranked("rom1", { filename: "[GrpA] Kyohei no Tate - 54 (1080p).mkv" }),
      ranked("rom2", { filename: "[GrpB] Kyohei no Tate - 54 (1080p).mkv" }),
    ];
    const bogus = ranked("bogus", { filename: "COBALT.S04E01.1080p.WEB-DL.mkv" });

    // With originalLanguage: "ja"
    const wrongJa = findWrongTitles([finalSeason, part2, packDir, bareNum, ...english, ...romaji, bogus], wanted);
    expect([wrongJa.has(finalSeason), wrongJa.has(part2), wrongJa.has(packDir), wrongJa.has(bareNum)]).toEqual([false, false, false, false]);
    expect([wrongJa.has(romaji[0]), wrongJa.has(romaji[1])]).toEqual([false, false]);
    expect(wrongJa.get(bogus)).toBe("COBALT");

    // Without originalLanguage (missing from Cinemeta)
    const wrongNoLang = findWrongTitles([...english, ...romaji, bogus], { names: ["Titan Vanguard"], originalLanguage: null, isSeries: true });
    expect([wrongNoLang.has(romaji[0]), wrongNoLang.has(romaji[1])]).toEqual([false, false]);
    expect(wrongNoLang.get(bogus)).toBe("COBALT");
  });

  test("wantedTitleOf includes playContext.seasonNames aliases", () => {
    playContext.remember(
      "tt0088001",
      { kitsu: 8801, anilist: 8801, names: ["Titan Vanguard: Iron Bastion"] },
      [["tt0088001:3:5", 5, 42]],
    );
    const wt = wantedTitleOf({ name: "Titan Vanguard", type: "series", videos: [] }, "tt0088001:3:5");
    expect(wt?.names).toContain("Titan Vanguard: Iron Bastion");
    expect(wt?.isAnime).toBe(true);
  });
});

describe("C7 & C8: autoPickOrder torrentsBlocked, bounded bingeGroup bonus, and M2/M3", () => {
  test("C7: torrentsBlocked demotes torrents before slicing so HTTP sources at index 5+ win", () => {
    const torrents = Array.from({ length: 6 }, (_, i) =>
      ranked(`t-${i}`, { infoHash: `0123456789abcdef0123456789abcdef0123456${i}`, q: { resolution: 2160 } }),
    );
    const http = ranked("http-720", { url: "https://media.example.invalid/ep1.mkv", q: { resolution: 720, direct: true } });
    const ordered = autoPickOrder([...torrents, http], undefined, "tt0000011", NEUTRAL, { torrentsBlocked: true });
    expect(ordered[0]).toBe(http);
  });

  test("C8: bingeGroup bonus (+12) never overrides heavy penalties and clearBingeGroup clears it", () => {
    const show = "tt0000012";
    const now = 1_800_000_000_000;
    rememberBingeGroup(show, "pack-grp");

    const clean = ranked("clean-1080", { q: { resolution: 1080, languages: ["en"] } });
    const wrongLangBinge = ranked("ru-4k-binge", { bingeGroup: "pack-grp", q: { resolution: 2160, languages: ["ru"] } });
    const ctxLang: MatchContext = { ...NEUTRAL, audioLanguage: "en", now };
    expect(autoPickOrder([wrongLangBinge, clean], undefined, show, ctxLang)[0]).toBe(clean);

    const recentFailBinge = ranked("failed-binge", { addon: "FlakyAddon", bingeGroup: "pack-grp", q: { resolution: 2160 } });
    const ctxFail: MatchContext = {
      ...NEUTRAL,
      now,
      history: (kind, name) =>
        kind === "addon" && name === "FlakyAddon"
          ? { tries: 3, starts: 0, fails: 3, through: 0, startMs: 0, lastFail: now - 300_000, recentFails: 3 }
          : undefined,
    };
    expect(autoPickOrder([recentFailBinge, clean], undefined, show, ctxFail)[0]).toBe(clean);

    const fakeDiscBinge = ranked("fake-bluray-binge", { bingeGroup: "pack-grp", q: { resolution: 2160, tags: ["BluRay"] } });
    const ctxNew: MatchContext = { ...NEUTRAL, now, aired: now - DAY };
    expect(autoPickOrder([fakeDiscBinge, clean], undefined, show, ctxNew)[0]).toBe(clean);

    // Clean bingeGroup still wins over comparable stream until cleared.
    const cleanBinge = ranked("clean-binge", { bingeGroup: "pack-grp", q: { resolution: 1080 } });
    const clean4k = ranked("clean-4k", { q: { resolution: 2160 } });
    expect(autoPickOrder([clean4k, cleanBinge], undefined, show, NEUTRAL)[0]).toBe(cleanBinge);
    clearBingeGroup(show, "pack-grp");
    expect(autoPickOrder([clean4k, cleanBinge], undefined, show, NEUTRAL)[0]).toBe(clean4k);
  });

  test("M2: defaultFilter intersects audioLanguage first then autoTags so it never produces 0 matches", () => {
    const hdrEn = ranked("hdr-en", { q: { hdr: true, languages: ["en"] } });
    const sdrJa = ranked("sdr-ja", { q: { hdr: false, languages: ["ja"] } });
    const f = defaultFilter([hdrEn, sdrJa], { sourceAutoTags: ["hdr"], audioLanguage: "ja" } as Settings);
    expect(f.lang).toBe("ja");
    expect(f.tags).toEqual([]);
    expect([hdrEn, sdrJa].some((s) => matches(s, f))).toBe(true);
  });

  test("M3: autoPickOrder respects settings.sourceSort when no per-title choice is kept", () => {
    const big = ranked("big", { q: { resolution: 2160, sizeBytes: 12 * GB } });
    const small = ranked("small", { q: { resolution: 720, sizeBytes: 0.8 * GB } });
    const mid = ranked("mid", { q: { resolution: 1080, sizeBytes: 3 * GB } });
    const ordered = autoPickOrder([big, mid, small], { sourceSort: "sizeAsc" } as Settings, "tt0000013");
    expect(ordered.map((r) => r.label)).toEqual(["small", "mid", "big"]);
  });
});

describe("C9: animeEpisodes Specials guard, Kitsu fallback, playContext foreign index, anizip sanity, season preservation", () => {
  const NOW = Date.parse("2026-11-04T12:00:00Z");
  const show = { id: 1, format: "TV", episodes: 2 } as AnimeCard;

  test("Specials (season 0) never hijack Episode 1 on Kitsu-only shows", () => {
    const videos: Video[] = [
      { id: "kitsu:99:0", title: "Special 1", season: 0, episode: 1 },
      { id: "kitsu:99:1", title: "Episode 1", season: 1, episode: 1 },
      { id: "kitsu:99:2", title: "Episode 2", season: 1, episode: 2 },
    ];
    const eps = animeEpisodes({ anime: show, zip: null, videos, titles: "english", now: NOW });
    expect(eps.map((e) => e.video?.id)).toEqual(["kitsu:99:1", "kitsu:99:2"]);
  });

  test("Kitsu fallback synthesizes episodes when videos is empty and metaLoading is false", () => {
    const zip: AniZip = {
      mappings: { imdb_id: "tt1", kitsu_id: 77 },
      episodes: {
        "1": { episode: "1", airDateUtc: "2026-10-01T12:00:00Z", title: { en: "First" } },
      },
    };
    const loaded = animeEpisodes({ anime: show, zip, videos: [], imdb: "tt1", titles: "english", now: NOW, metaLoading: false });
    expect(loaded[0]?.video?.id).toBe("kitsu:77:1");
    const loading = animeEpisodes({ anime: show, zip, videos: [], imdb: "tt1", titles: "english", now: NOW, metaLoading: true });
    expect(loading[0]?.video).toBeUndefined();
  });

  test("playContext.remember indexes synthesized Kitsu fallback videos under kitsu:<id> as well as IMDb metaId", () => {
    const store = playContextStore(memoryStorage());
    store.remember(
      "tt0099111",
      { mal: 500, kitsu: 123, anilist: 900, count: 12, names: ["Silver Harbor: Winter Arc"] },
      [["kitsu:123:5", 5, 54]],
    );
    expect(store.absolute("kitsu:123:5")).toBe(54);
    expect(store.seasonNames("kitsu:123:5")).toEqual(["Silver Harbor: Winter Arc"]);
    expect(store.episode("kitsu:123:5")).toEqual({ mal: 500, kitsu: 123, episode: 5 });
  });

  test("anizip matchVideo rejects gap-shifted ordered()[abs - 1] when air date differs by a week+", () => {
    const videos: Video[] = [
      { id: "tt1:1:1", title: "Ep 1", season: 1, episode: 1, released: "2026-01-01" },
      // Episode 2 is missing; Episode 3 sits at ordered()[1]!
      { id: "tt1:1:3", title: "Ep 3", season: 1, episode: 3, released: "2026-01-15" },
    ];
    const missingEp2: AniZipEpisode = { episode: "2", absoluteEpisodeNumber: 2, airDateUtc: "2026-01-08T12:00:00Z" };
    expect(matchVideo(missingEp2, videos)).toBeUndefined();
  });

  test("shelfEpisodes and entryMeta preserve real season numbers instead of hardcoding 1", () => {
    const shelf = shelfEpisodes(
      [{ number: 5, upcoming: false, video: { id: "tt1:3:17", title: "Ep 5", season: 3, episode: 17 } }],
      undefined,
      false,
    );
    expect(shelf[0]?.season).toBe(3);

    const store = entryStore(memoryStorage());
    store.remember("tt1", 42, { title: { english: "Season 3" } }, [["tt1:3:17", 5]]);
    const meta = entryMeta(
      { name: "Show", videos: [{ id: "tt1:3:17", title: "Ep", season: 3, episode: 17 }] },
      store.entry("tt1", 42)!,
      "Show S3",
    );
    expect(meta.videos[0]?.season).toBe(3);
  });
});

describe("M6, M7, P3, P4: decay on read, resumable check, anime transform, sync resolve & episodeHint", () => {
  test("M6: sourceRecord decays non-mutatingly on read so 30-day old failures clear failRate penalty", () => {
    const kind = { addon: "OldFlaky" };
    for (let i = 0; i < 3; i++) {
      recordTry(kind, i);
      recordFail(kind, i, { offline: false });
    }
    const fresh = sourceRecord("addon", "OldFlaky", 10)!;
    expect(fresh.tries).toBe(3);
    expect(fresh.fails).toBe(3);

    const after30Days = sourceRecord("addon", "OldFlaky", 30 * DAY)!;
    expect(after30Days.tries).toBeLessThan(MIN_TRIES);

    // Non-mutating: reading at t=10 again still reflects the stored undecayed record.
    expect(sourceRecord("addon", "OldFlaky", 10)!.tries).toBe(3);

    // Confirm scoreSources has no failRate penalty at 30 days.
    const s = ranked("ep1", { addon: "OldFlaky" });
    const m = scoreSources([s], { ...NEUTRAL, history: sourceRecord, now: 30 * DAY }).get(s)!;
    expect(m.factors.find((f) => f.factor === "failRate")?.points).toBe(0);
  });

  test("M7: isResumable + needsPick opens picker for finished, 0s, or streamless progress", () => {
    const stream = { url: "https://media.example.invalid/a.mkv" };
    const mkProg = (over: Partial<Progress>): Progress => ({ position: 300, duration: 1400, stream, ...over } as Progress);
    expect(isResumable(mkProg({ position: 1350, duration: 1400 }), 0.9)).toBe(false); // finished
    expect(isResumable(mkProg({ position: 0, duration: 1400 }), 0.9)).toBe(false); // 0s
    expect(isResumable(mkProg({ position: 25, duration: 1400 }), 0.9)).toBe(false); // <= 30s
    expect(isResumable(mkProg({ stream: undefined }), 0.9)).toBe(false); // no saved stream
    expect(isResumable(mkProg({}), 0.9)).toBe(true); // active mid-episode with stream

    const finishedReq: PlayRequest = { type: "series", metaId: "tt1", videoId: "tt1:1:1", resumable: isResumable(mkProg({ position: 1350 }), 0.9) };
    expect(needsPick(false, finishedReq)).toBe(true);
  });

  test("P3: applyAnimeStreamsTransform strips 4K when animeNo4k=true and defaults unlabeled streams to ja", () => {
    const uhd = ranked("4k", { q: { resolution: 2160, languages: [] } });
    const fhd = ranked("1080", { q: { resolution: 1080, languages: [] } });
    const out = applyAnimeStreamsTransform({ streams: [uhd, fhd], failed: [] }, true, true);
    expect(out.streams).toHaveLength(1);
    expect(out.streams[0]?.label).toBe("1080");
    expect(out.streams[0]?.quality.languages).toEqual(["ja"]);
    expect(out.hidden).toBe(1);
  });

  test("P4: resolveStreamSync skips IPC for HTTP/torrent/YouTube and defers only local files; episodeHintFor includes season/episode/absolute", () => {
    expect(resolveStreamSync({ url: "https://media.example.invalid/a.mkv" })).toEqual({ kind: "url", url: "https://media.example.invalid/a.mkv" });
    expect(resolveStreamSync({ infoHash: "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa" })).toEqual({ kind: "torrent" });
    expect(resolveStreamSync({ url: "/downloads/ep1.mkv" })).toBeNull();
    expect(resolveStreamSync({ url: "C:\\Videos\\ep1.mkv" })).toBeNull();

    playContext.remember("tt0077001", { kitsu: 7701, anilist: 7701 }, [["tt0077001:3:17", 5, 54]]);
    expect(episodeHintFor("tt0077001:3:17")).toEqual({ season: 3, episode: 17, absolute: [54] });
    expect(episodeHintFor("tt0077001")).toBeUndefined();
  });
});
