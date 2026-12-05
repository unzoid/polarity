import { afterEach, describe, expect, test } from "bun:test";
import {
  closePickForMe,
  createPickDeck,
  DEFAULT_PICK_FILTERS,
  filterPickCandidates,
  formatPickMinutes,
  isPickForMeOpen,
  openPickForMe,
  parseRuntimeMinutes,
  resolvePickPool,
  watchedIdSet,
  type PickCandidate,
} from "../src/lib/library/picker";
import type { LibraryItem, Progress } from "../src/lib/types";
import type { Playlist } from "../src/lib/library/playlists";

function makeRng(seed = 42) {
  let state = seed >>> 0;
  return () => {
    state = (1664525 * state + 1013904223) >>> 0;
    return state / 0x1_0000_0000;
  };
}

const POOL: PickCandidate[] = [
  { id: "tt0000001", type: "movie", name: "Harbour Lights", runtimeMinutes: 84 },
  { id: "tt0000002", type: "movie", name: "Glass Meridian", runtimeMinutes: 112 },
  { id: "tt0000003", type: "movie", name: "Winter Echo", runtimeMinutes: 158 },
  { id: "tt0000004", type: "series", name: "The Long Orbit", runtimeMinutes: 48 },
  { id: "tt0000005", type: "series", name: "Quiet Signal" },
];

afterEach(() => {
  closePickForMe();
});

describe("runtime helpers", () => {
  test("parses common runtime strings and numbers into minutes", () => {
    expect(parseRuntimeMinutes("118 min")).toBe(118);
    expect(parseRuntimeMinutes("1h 45m")).toBe(105);
    expect(parseRuntimeMinutes("2 hr 10 min")).toBe(130);
    expect(parseRuntimeMinutes("2h")).toBe(120);
    expect(parseRuntimeMinutes("88")).toBe(88);
    expect(parseRuntimeMinutes(94.4)).toBe(94);
    expect(parseRuntimeMinutes("")).toBeUndefined();
    expect(parseRuntimeMinutes(0)).toBeUndefined();
    expect(parseRuntimeMinutes(-10)).toBeUndefined();
    expect(parseRuntimeMinutes("unknown")).toBeUndefined();
  });

  test("formats minutes concisely", () => {
    expect(formatPickMinutes(48)).toBe("48m");
    expect(formatPickMinutes(84)).toBe("1h 24m");
    expect(formatPickMinutes(120)).toBe("2h");
    expect(formatPickMinutes(135)).toBe("2h 15m");
    expect(formatPickMinutes(0)).toBeUndefined();
    expect(formatPickMinutes(undefined)).toBeUndefined();
  });
});

describe("watchedIdSet and resolvePickPool", () => {
  test("watchedIdSet marks only titles meeting completion threshold", () => {
    const history: Pick<Progress, "metaId" | "position" | "duration">[] = [
      { metaId: "tt0000001", position: 5400, duration: 5400 },
      { metaId: "tt0000002", position: 1200, duration: 5400 },
      { metaId: "tt0000003", position: 0, duration: 0 },
      { metaId: "tt0000004", position: 2600, duration: 2700 },
    ];
    const watched = watchedIdSet(history, 0.92);
    expect(watched.has("tt0000001")).toBe(true);
    expect(watched.has("tt0000002")).toBe(false);
    expect(watched.has("tt0000003")).toBe(false);
    expect(watched.has("tt0000004")).toBe(true);
  });

  test("watchedIdSet marks series watched only when facts.lastEpisode matches videoId", () => {
    const history: Pick<Progress, "metaId" | "videoId" | "type" | "position" | "duration">[] = [
      { metaId: "tt0000010", videoId: "tt0000010", type: "movie", position: 5400, duration: 5400 },
      { metaId: "tt0000011", videoId: "tt0000011:1:1", type: "series", position: 3000, duration: 3000 },
      { metaId: "tt0000012", videoId: "tt0000012:1:6", type: "series", position: 3000, duration: 3000 },
      { metaId: "tt0000013", videoId: "tt0000013:1:1", type: "series", position: 3000, duration: 3000 },
    ];
    const facts = new Map([
      ["tt0000011", { lastEpisode: "tt0000011:1:8" }],
      ["tt0000012", { lastEpisode: "tt0000012:1:6" }],
    ]);

    const watched = watchedIdSet(history, 0.92, facts);
    expect(watched.has("tt0000010")).toBe(true);  // movie completed
    expect(watched.has("tt0000011")).toBe(false); // only ep 1 of 8 watched
    expect(watched.has("tt0000012")).toBe(true);  // final episode watched
    expect(watched.has("tt0000013")).toBe(false); // unknown lastEpisode -> not falsely marked watched

    // Also supports 2-argument watchedIdSet(history, facts) overload with default threshold.
    const watchedShort = watchedIdSet(history, facts);
    expect(watchedShort.has("tt0000010")).toBe(true);
    expect(watchedShort.has("tt0000011")).toBe(false);
    expect(watchedShort.has("tt0000012")).toBe(true);
    expect(watchedShort.has("tt0000013")).toBe(false);
  });

  test("resolvePickPool resolves saved items and fills missing playlist fields from saved", () => {
    const saved: LibraryItem[] = [
      { id: "tt0000001", type: "movie", name: "Harbour Lights", poster: "https://art.example/1.jpg", addedAt: 10 },
      { id: "tt0000002", type: "series", name: "The Long Orbit", addedAt: 20 },
    ];
    const playlists: Playlist[] = [
      {
        id: "pl-weekend",
        name: "Weekend",
        updatedAt: 100,
        items: [
          { id: "tt0000001", type: "movie" },
          { id: "tt0000099", type: "movie", name: "Paper Sky" },
        ],
      },
    ];

    expect(resolvePickPool({ source: "saved", saved, playlists }).map((i) => i.id)).toEqual(["tt0000001", "tt0000002"]);

    const plPool = resolvePickPool({ source: "playlist", playlistId: "pl-weekend", saved, playlists });
    expect(plPool).toEqual([
      { id: "tt0000001", type: "movie", name: "Harbour Lights", poster: "https://art.example/1.jpg", addedAt: 10 },
      { id: "tt0000099", type: "movie", name: "Paper Sky", poster: undefined, addedAt: undefined },
    ]);

    expect(resolvePickPool({ source: "playlist", playlistId: "missing", saved, playlists: [] })).toEqual([]);
  });
});

describe("filterPickCandidates", () => {
  test("filters by source (saved vs unwatched vs playlist) and deduplicates", () => {
    const watched = new Set(["tt0000001", "tt0000004"]);
    const dupPool = [...POOL, POOL[0]];

    const saved = filterPickCandidates(dupPool, { source: "saved", type: "all", maxMinutes: null }, watched);
    expect(saved.map((i) => i.id)).toEqual(["tt0000001", "tt0000002", "tt0000003", "tt0000004", "tt0000005"]);

    const unwatched = filterPickCandidates(dupPool, { source: "unwatched", type: "all", maxMinutes: null }, watched);
    expect(unwatched.map((i) => i.id)).toEqual(["tt0000002", "tt0000003", "tt0000005"]);

    const playlists: Pick<Playlist, "id" | "items">[] = [
      { id: "pl-1", items: [{ id: "tt0000002", type: "movie" }, { id: "tt0000005", type: "series" }] },
    ];
    const fromPlaylist = filterPickCandidates(
      dupPool,
      { source: "playlist", playlistId: "pl-1", type: "all", maxMinutes: null },
      watched,
      undefined,
      playlists,
    );
    expect(fromPlaylist.map((i) => i.id)).toEqual(["tt0000002", "tt0000005"]);

    const fromMissingPlaylist = filterPickCandidates(
      dupPool,
      { source: "playlist", playlistId: "pl-none", type: "all", maxMinutes: null },
      watched,
      undefined,
      playlists,
    );
    expect(fromMissingPlaylist).toEqual([]);
  });

  test("filters by content type", () => {
    const movies = filterPickCandidates(POOL, { source: "saved", type: "movie", maxMinutes: null }, []);
    expect(movies.map((i) => i.id)).toEqual(["tt0000001", "tt0000002", "tt0000003"]);

    const series = filterPickCandidates(POOL, { source: "saved", type: "series", maxMinutes: null }, []);
    expect(series.map((i) => i.id)).toEqual(["tt0000004", "tt0000005"]);
  });

  test("filters by maxMinutes while gracefully keeping unknown runtimes", () => {
    // Under 2h (120m): excludes Winter Echo (158m), keeps Quiet Signal (unknown runtime).
    const under2h = filterPickCandidates(POOL, { source: "saved", type: "all", maxMinutes: 120 }, []);
    expect(under2h.map((i) => i.id)).toEqual(["tt0000001", "tt0000002", "tt0000004", "tt0000005"]);

    // Short (<90m): excludes Glass Meridian (112m) & Winter Echo (158m), keeps Harbour Lights (84m), Long Orbit (48m), Quiet Signal (unknown).
    const short = filterPickCandidates(POOL, { source: "saved", type: "all", maxMinutes: 90 }, []);
    expect(short.map((i) => i.id)).toEqual(["tt0000001", "tt0000004", "tt0000005"]);

    // Explicit runtimesById overrides/supplements item metadata (Map and Record).
    const runtimes = new Map<string, number>([["tt0000005", 130]]);
    const withMap = filterPickCandidates(POOL, { source: "saved", type: "all", maxMinutes: 90 }, [], runtimes);
    expect(withMap.map((i) => i.id)).toEqual(["tt0000001", "tt0000004"]);

    const withRecord = filterPickCandidates(
      POOL,
      { source: "saved", type: "all", maxMinutes: 120 },
      [],
      { tt0000003: 100 },
    );
    expect(withRecord.map((i) => i.id)).toContain("tt0000003");
  });
});

describe("createPickDeck", () => {
  test("handles empty pool cleanly", () => {
    const deck = createPickDeck([], makeRng(1));
    expect(deck.size).toBe(0);
    expect(deck.current()).toBeNull();
    expect(deck.position()).toBe(0);
    expect(deck.remaining()).toBe(0);
    expect(deck.cycle()).toBe(0);
    expect(deck.skips()).toBe(0);
    expect(deck.next()).toBeNull();
    expect(deck.order()).toEqual([]);
  });

  test("handles single-item pool cleanly", () => {
    const only = [POOL[0]];
    const deck = createPickDeck(only, makeRng(2));
    expect(deck.size).toBe(1);
    expect(deck.current()?.id).toBe("tt0000001");
    expect(deck.position()).toBe(1);
    expect(deck.remaining()).toBe(0);

    expect(deck.next()?.id).toBe("tt0000001");
    expect(deck.cycle()).toBe(1);
    expect(deck.skips()).toBe(1);
  });

  test("visits every candidate exactly once per pass and never repeats consecutively across wraps", () => {
    const deck = createPickDeck(POOL, makeRng(7));
    expect(deck.size).toBe(POOL.length);

    const firstPass: string[] = [];
    let prev = deck.current()!;
    firstPass.push(prev.id);
    expect(deck.position()).toBe(1);
    expect(deck.remaining()).toBe(POOL.length - 1);

    for (let i = 1; i < POOL.length; i++) {
      const next = deck.next()!;
      expect(next.id).not.toBe(prev.id);
      firstPass.push(next.id);
      prev = next;
    }

    expect(new Set(firstPass).size).toBe(POOL.length);
    expect(deck.cycle()).toBe(0);
    expect(deck.remaining()).toBe(0);

    // Wrap across 4 full passes: never the same id twice in a row.
    for (let pass = 1; pass <= 4; pass++) {
      const seen = new Set<string>();
      for (let i = 0; i < POOL.length; i++) {
        const next = deck.next()!;
        expect(next.id).not.toBe(prev.id);
        seen.add(next.id);
        prev = next;
      }
      expect(seen.size).toBe(POOL.length);
      expect(deck.cycle()).toBe(pass);
    }
  });

  test("guarantees no consecutive repeat on wrap even with degenerate RNG and 2-item pool", () => {
    const pair = POOL.slice(0, 2);
    for (const rng of [() => 0, () => 0.999999]) {
      const deck = createPickDeck(pair, rng);
      let prev = deck.current()!;
      for (let i = 0; i < 10; i++) {
        const next = deck.next()!;
        expect(next.id).not.toBe(prev.id);
        prev = next;
      }
    }
  });

  test("weighted shuffle still visits every candidate once without repeats", () => {
    const deck = createPickDeck(POOL, makeRng(99), (item) => (item.id === "tt0000001" ? 5 : 1));
    const seen = new Set<string>([deck.current()!.id]);
    let prev = deck.current()!;
    for (let i = 1; i < POOL.length; i++) {
      const next = deck.next()!;
      expect(next.id).not.toBe(prev.id);
      seen.add(next.id);
      prev = next;
    }
    expect(seen.size).toBe(POOL.length);
    const wrapped = deck.next()!;
    expect(wrapped.id).not.toBe(prev.id);
  });

  test("deduplicates repeated candidate ids", () => {
    const deck = createPickDeck([POOL[0], POOL[0], POOL[1]], makeRng(3));
    expect(deck.size).toBe(2);
  });
});

describe("open-state store", () => {
  test("toggles open state cleanly via openPickForMe / closePickForMe", () => {
    expect(DEFAULT_PICK_FILTERS.source).toBe("unwatched");
    expect(isPickForMeOpen()).toBe(false);

    openPickForMe();
    expect(isPickForMeOpen()).toBe(true);

    closePickForMe();
    expect(isPickForMeOpen()).toBe(false);

    // Calling close again is a no-op.
    closePickForMe();
    expect(isPickForMeOpen()).toBe(false);

    openPickForMe({ source: "saved", type: "movie" });
    expect(isPickForMeOpen()).toBe(true);
  });
});
