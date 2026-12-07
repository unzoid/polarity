import "./storageStub";
import { afterEach, describe, expect, test } from "bun:test";
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { setActiveLock } from "../src/lib/account/unlock";
import { filterAnimeHomeWithinLimit, keepAnimeWithinLimit, useAnimeHomeCatalog, useAnimeSchedule } from "../src/lib/anime/catalog";
import { slug, useEpisodeFlags } from "../src/lib/anime/episodeFlags";
import { api } from "../src/lib/api";
import { useAddonSearches } from "../src/lib/catalog/addonRows";
import { isUnifiedEntryWithinLimit, type UnifiedSearchEntry } from "../src/lib/catalog/useUnifiedSearch";
import { BUDGET, clearCached, readCached, writeCached } from "../src/lib/net/deviceCache";
import { Limiter, limitedFetch, setLimiterClockForTests } from "../src/lib/net/limiter";
import { settingsMutation, smartSearchV2Key, useSmartSearchV2 } from "../src/lib/net/queries";
import { keys } from "../src/lib/net/queryKeys";
import type { AnimeHomeCatalog, AnimeItem, InstalledAddon, MetaPreview, Settings, SmartSearchResponseV2 } from "../src/lib/types";

function renderHook<T>(qc: QueryClient, viewingLimit: number | null, hideUnrated: boolean, useHook: () => T): T {
  setActiveLock(viewingLimit === null ? null : { pin: null, viewingLimit, hideUnrated });
  let out!: T;
  function Probe() {
    out = useHook();
    return null;
  }
  try {
    renderToStaticMarkup(createElement(QueryClientProvider, { client: qc }, createElement(Probe)));
  } finally {
    setActiveLock(null);
  }
  return out;
}

describe("LIB-7: api.ts singleflight inFlight cleared on space switch and mutations", () => {
  const g = globalThis as { window?: unknown };
  let prevWin: unknown;
  afterEach(() => {
    if (prevWin === undefined) delete g.window;
    else g.window = prevWin;
  });

  test("activateSpace and mutations drop stale in-flight read promises", async () => {
    prevWin = g.window;
    let releaseFirstLib!: (v: unknown) => void;
    let libCalls = 0;
    let settingsCalls = 0;
    let releaseFirstSettings!: (v: unknown) => void;

    g.window = {
      __TAURI_INTERNALS__: {
        invoke: async (cmd: string, args: Record<string, unknown> = {}) => {
          if (cmd === "library_list") {
            libCalls++;
            if (libCalls === 1) return new Promise((r) => (releaseFirstLib = r));
            return [{ id: "tt-profile-b", type: "movie", name: "Profile B Film", addedAt: 2 }];
          }
          if (cmd === "settings_get") {
            settingsCalls++;
            if (settingsCalls === 1) return new Promise((r) => (releaseFirstSettings = r));
            return { seekStep: 20 };
          }
          if (cmd === "settings_set") return args.settings;
          if (cmd === "space_activate") return null;
          return null;
        },
      },
    };

    await api.activateSpace("profile-a");
    const firstLib = api.library();
    await api.activateSpace("profile-b");
    const secondLib = api.library();
    expect(secondLib).not.toBe(firstLib);
    expect(await secondLib).toEqual([{ id: "tt-profile-b", type: "movie", name: "Profile B Film", addedAt: 2 }]);
    releaseFirstLib([{ id: "tt-profile-a", type: "movie", name: "Profile A Film", addedAt: 1 }]);
    expect(await firstLib).toEqual([{ id: "tt-profile-a", type: "movie", name: "Profile A Film", addedAt: 1 }]);

    // In-flight settings_get must not be reused after saveSettings mutation.
    const firstSettings = api.settings();
    await api.saveSettings({ seekStep: 20 } as Settings);
    const secondSettings = api.settings();
    expect(secondSettings).not.toBe(firstSettings);
    expect(await secondSettings).toEqual({ seekStep: 20 } as Settings);
    releaseFirstSettings({ seekStep: 10 });
    expect(await firstSettings).toEqual({ seekStep: 10 } as Settings);

    await api.activateSpace(null);
  });
});

describe("LIB-8: Viewing limit enforced across anime catalog hooks", () => {
  const safe: AnimeItem = { id: "tt1", type: "series", titles: { english: "Safe Show" }, name: "Safe Show", format: "TV", certification: "TV-PG" };
  const tvMa: AnimeItem = { id: "tt2", type: "series", titles: { english: "Adult Show" }, name: "Adult Show", format: "TV", certification: "TV-MA" };
  const matureFlag: AnimeItem = { id: "tt3", type: "series", titles: { english: "Mature Flag" }, name: "Mature Flag", format: "TV", certification: "PG", mature: true };
  const unrated: AnimeItem = { id: "tt4", type: "series", titles: { english: "Unrated Show" }, name: "Unrated Show", format: "TV" };

  test("keepAnimeWithinLimit and filterAnimeHomeWithinLimit enforce certification, mature flag, and hideUnrated", () => {
    expect(keepAnimeWithinLimit([safe, tvMa, matureFlag, unrated], { limit: 12, hideUnrated: true }).map((a) => a.id)).toEqual(["tt1"]);
    expect(keepAnimeWithinLimit([safe, tvMa, matureFlag, unrated], { limit: 12, hideUnrated: false }).map((a) => a.id)).toEqual(["tt1", "tt4"]);
    expect(keepAnimeWithinLimit([safe, tvMa, matureFlag, unrated], { limit: null, hideUnrated: true }).map((a) => a.id)).toEqual(["tt1", "tt2", "tt3", "tt4"]);

    const home: AnimeHomeCatalog = {
      season: [safe, tvMa],
      trending: [matureFlag, unrated],
      upcoming: [safe],
      top: [tvMa],
      popular: [safe, unrated],
      movies: [tvMa],
    };
    const filtered = filterAnimeHomeWithinLimit(home, { limit: 12, hideUnrated: true });
    expect(filtered.season.map((a) => a.id)).toEqual(["tt1"]);
    expect(filtered.trending).toEqual([]);
    expect(filtered.top).toEqual([]);
    expect(filtered.popular.map((a) => a.id)).toEqual(["tt1"]);
    expect(filtered.movies).toEqual([]);
  });

  test("useAnimeHomeCatalog and useAnimeSchedule apply viewing limit via React Query select", () => {
    const qc = new QueryClient({ defaultOptions: { queries: { retry: false } } });
    qc.setQueryData(keys.anime.catalogHome, {
      season: [safe, tvMa], trending: [], upcoming: [], top: [], popular: [], movies: [],
    } satisfies AnimeHomeCatalog);
    qc.setQueryData(keys.anime.catalogSchedule("monday"), [safe, tvMa, unrated]);

    const homeRes = renderHook(qc, 12, true, () => useAnimeHomeCatalog());
    expect(homeRes.data?.season.map((a) => a.id)).toEqual(["tt1"]);

    const schedRes = renderHook(qc, 12, true, () => useAnimeSchedule("monday"));
    expect(schedRes.data?.map((a) => a.id)).toEqual(["tt1"]);
  });
});

describe("LIB-9: Unified Search & SmartSearchV2 viewing limit enforcement", () => {
  test("isUnifiedEntryWithinLimit filters coarse-bucket leaks (TV-PG at limit=9, TV-14 at limit=13) and hydrated R/TV-MA certs", () => {
    const tvPg: UnifiedSearchEntry = { kind: "meta", id: "series:tt1", item: { id: "tt1", type: "series", name: "PG Show", certification: "TV-PG" } };
    const tv14: UnifiedSearchEntry = { kind: "meta", id: "series:tt2", item: { id: "tt2", type: "series", name: "14 Show", certification: "TV-14" } };
    const hydratedR: UnifiedSearchEntry = { kind: "meta", id: "movie:tt3", item: { id: "tt3", type: "movie", name: "R Film", certification: "R" } };
    const kidG: UnifiedSearchEntry = { kind: "meta", id: "movie:tt4", item: { id: "tt4", type: "movie", name: "G Film", certification: "G" } };

    // TV-PG has minAge=10, so limit=9 MUST block it even though certMax bucket=2 allows PG/TV-PG!
    expect(isUnifiedEntryWithinLimit(tvPg, { limit: 9, hideUnrated: false })).toBe(false);
    expect(isUnifiedEntryWithinLimit(kidG, { limit: 9, hideUnrated: false })).toBe(true);
    // TV-14 has minAge=14, so limit=13 MUST block it even though certMax bucket=3 allows PG-13/TV-14!
    expect(isUnifiedEntryWithinLimit(tv14, { limit: 13, hideUnrated: false })).toBe(false);
    expect(isUnifiedEntryWithinLimit(hydratedR, { limit: 12, hideUnrated: false })).toBe(false);
  });

  test("useSmartSearchV2 applies withinLimit to hits & neighbors and smartSearchV2Key varies with certMax/hideUnrated", () => {
    const qc = new QueryClient({ defaultOptions: { queries: { retry: false } } });
    const req = { query: "space", certMax: 2, hideUnrated: false };
    const payload = {
      query: "space",
      confidence: 1,
      hits: [
        { hit: { id: "tt1", mediaType: "movie" }, preview: { id: "tt1", type: "movie", name: "G Film", certification: "G" } },
        { hit: { id: "tt2", mediaType: "series" }, preview: { id: "tt2", type: "series", name: "TV-PG Show", certification: "TV-PG" } },
        { hit: { id: "tt3", mediaType: "movie" }, preview: { id: "tt3", type: "movie", name: "R Film", certification: "R" } },
      ],
      neighbors: [
        { hit: { id: "tt4", mediaType: "movie" }, preview: { id: "tt4", type: "movie", name: "NC-17 Film", certification: "NC-17" } },
      ],
    } as unknown as SmartSearchResponseV2;
    qc.setQueryData(keys.smartSearchV2(smartSearchV2Key(req)), payload);

    const res = renderHook(qc, 9, false, () => useSmartSearchV2(req, true));
    expect(res.data?.hits.map((h) => h.preview.id)).toEqual(["tt1"]);
    expect(res.data?.neighbors).toEqual([]);
  });
});

describe("LIB-10: useAddonSearches enforces profile viewing limit", () => {
  test("mature and unrated items from add-on catalog search are filtered out", () => {
    const qc = new QueryClient({ defaultOptions: { queries: { retry: false } } });
    const addons: InstalledAddon[] = [
      {
        manifestUrl: "https://addon.example/manifest.json",
        enabled: true,
        manifest: {
          id: "test.addon",
          name: "Test Addon",
          version: "1.0.0",
          resources: ["catalog"],
          types: ["movie"],
          catalogs: [{ type: "movie", id: "top", name: "Top", extra: [{ name: "search" }] }],
        },
      },
    ];
    qc.setQueryData(keys.addons, addons);
    qc.setQueryData(keys.addonSearch("test.addon", "movie", "top", "ocean"), [
      { id: "tt1", type: "movie", name: "Safe Ocean", certification: "PG" },
      { id: "tt2", type: "movie", name: "Dark Ocean", certification: "R" },
      { id: "tt3", type: "movie", name: "Unknown Ocean" },
    ] satisfies MetaPreview[]);

    const rows = renderHook(qc, 12, true, () => useAddonSearches("ocean"));
    expect(rows).toHaveLength(1);
    expect(rows[0]!.items?.map((i) => i.id)).toEqual(["tt1"]);
  });
});

describe("LIB-11: settingsMutation serializes concurrent patches without clobbering", () => {
  const g = globalThis as { window?: unknown };
  let prevWin: unknown;
  afterEach(() => {
    if (prevWin === undefined) delete g.window;
    else g.window = prevWin;
  });

  test("two overlapping mutations apply sequentially onto disk and cache, preserving both fields", async () => {
    prevWin = g.window;
    let disk: Settings = { seekStep: 10, autoplayNext: false, language: "en" } as unknown as Settings;
    const writes: Settings[] = [];
    let releaseFirst!: () => void;
    let call = 0;

    g.window = {
      __TAURI_INTERNALS__: {
        invoke: async (cmd: string, args: Record<string, unknown> = {}) => {
          if (cmd === "settings_get") return { ...disk };
          if (cmd === "settings_set") {
            const myCall = ++call;
            const next = { ...(args.settings as Settings) };
            if (myCall === 1) await new Promise<void>((r) => (releaseFirst = r));
            disk = next;
            writes.push(next);
            return { ...disk };
          }
          return null;
        },
      },
    };

    const qc = new QueryClient({ defaultOptions: { queries: { retry: false } } });
    qc.setQueryData(keys.settings, { ...disk });

    const mut1 = qc.getMutationCache().build(qc, settingsMutation(qc));
    const mut2 = qc.getMutationCache().build(qc, settingsMutation(qc));

    const p1 = mut1.execute({ seekStep: 30 } as Partial<Settings>);
    await Bun.sleep(5);
    const p2 = mut2.execute({ autoplayNext: true } as Partial<Settings>);
    await Bun.sleep(5);

    // Optimistic cache already has BOTH patches while write #1 is still in flight.
    expect(qc.getQueryData<Settings>(keys.settings)).toMatchObject({ seekStep: 30, autoplayNext: true });
    expect(writes).toHaveLength(0);

    releaseFirst();
    await Promise.all([p1, p2]);

    // Write #2 MUST have seen write #1's seekStep: 30 and persisted BOTH fields!
    expect(writes).toHaveLength(2);
    expect(writes[0]).toMatchObject({ seekStep: 30, autoplayNext: false });
    expect(writes[1]).toMatchObject({ seekStep: 30, autoplayNext: true });
    expect(disk).toMatchObject({ seekStep: 30, autoplayNext: true });
    expect(qc.getQueryData<Settings>(keys.settings)).toMatchObject({ seekStep: 30, autoplayNext: true });
  });
});

describe("LIB-27: deviceCache cleans up orphaned entries on oversize, quota failure, and clearCached", () => {
  const g = globalThis as { localStorage?: Storage };
  let prevStorage: Storage | undefined;
  afterEach(() => {
    if (prevStorage === undefined) delete g.localStorage;
    else g.localStorage = prevStorage;
  });

  function makeQuotaStorage(opts: { failKeys?: Set<string>; failIndex?: boolean } = {}) {
    const map = new Map<string, string>();
    const s = {
      get length() { return map.size; },
      key: (i: number) => [...map.keys()][i] ?? null,
      getItem: (k: string) => map.get(k) ?? null,
      setItem: (k: string, v: string) => {
        if (opts.failIndex && k === "polar.cache-index") throw new Error("QuotaExceededError");
        if (opts.failKeys?.has(k)) throw new Error("QuotaExceededError");
        map.set(k, v);
      },
      removeItem: (k: string) => void map.delete(k),
      clear: () => map.clear(),
    } as Storage;
    return { s, map };
  }

  test("removes stale value on > BUDGET/4 oversize, rolls back on write/index failure, and sweeps orphans in clearCached", () => {
    prevStorage = g.localStorage;
    const { s, map } = makeQuotaStorage();
    g.localStorage = s;

    // 1. Oversize update removes prior cached key rather than leaving stale data behind.
    writeCached("k1", "small", 1000);
    expect(readCached("k1", 10_000, 1000)?.data).toBe("small");
    writeCached("k1", "x".repeat(Math.floor(BUDGET / 4) + 100), 2000);
    expect(map.has("polar.cache.k1")).toBe(false);
    expect(readCached("k1", 10_000, 2000)).toBeUndefined();

    // 2. INDEX quota failure rolls back newly written PREFIX + key so it isn't orphaned.
    const q2 = makeQuotaStorage({ failIndex: true });
    g.localStorage = q2.s;
    writeCached("k2", "hello", 1000);
    expect(q2.map.has("polar.cache.k2")).toBe(false);

    // 3. clearCached() scans PREFIX keys and deletes orphans absent from INDEX.
    const q3 = makeQuotaStorage();
    g.localStorage = q3.s;
    q3.map.set("polar.cache.orphan", JSON.stringify({ at: 1000, data: "stale" }));
    q3.map.set("unrelated.key", "keep");
    clearCached();
    expect(q3.map.has("polar.cache.orphan")).toBe(false);
    expect(q3.map.get("unrelated.key")).toBe("keep");
  });
});

describe("LIB-31: episodeFlags NFD normalization and slugs-gated query key", () => {
  test("slug normalizes NFC macrons/accents via NFD and useEpisodeFlags gates on non-empty titles & includes slugs in key", () => {
    expect(slug("Café Shōnen")).toBe("cafe-shonen");
    expect(slug("Yū Yū Hakusho")).toBe("yu-yu-hakusho");
    expect(keys.anime.episodeFlags(21, "one-piece")).not.toEqual(keys.anime.episodeFlags(21, ""));

    const qc = new QueryClient({ defaultOptions: { queries: { retry: false } } });
    const noTitles = renderHook(qc, null, false, () => useEpisodeFlags(21, []));
    expect(noTitles.fetchStatus).toBe("idle");
    expect(noTitles.isPending).toBe(true);
  });
});

describe("LIB-35 (limiter): Limiter.pause clears busy after pausedUntil even if retry aborts before take()", () => {
  test("aborted 429 retry does not leave limiter.busy stuck true past pausedUntil", async () => {
    const limiter = new Limiter({ burst: 1, perMinute: 60, retries: 1, defaultWait: 1_000, maxWait: 5_000 });
    let now = 1_000;
    let resolveSleep: (() => void) | undefined;
    const fakeClock = {
      now: () => now,
      sleep: (ms: number, signal?: AbortSignal) =>
        new Promise<void>((resolve, reject) => {
          if (signal?.aborted) return reject(new DOMException("Aborted", "AbortError"));
          resolveSleep = () => {
            now += ms;
            resolve();
          };
          signal?.addEventListener("abort", () => reject(new DOMException("Aborted", "AbortError")), { once: true });
        }),
    };
    const restore = setLimiterClockForTests(limiter, fakeClock);
    try {
      const ac = new AbortController();
      const fetchStub = (async () => {
        ac.abort();
        return new Response(null, { status: 429, headers: { "Retry-After": "1" } });
      }) as unknown as typeof fetch;

      await expect(limitedFetch(limiter, "https://example.test/api", { signal: ac.signal }, { fetch: fetchStub, clock: fakeClock })).rejects.toThrow();
      expect(limiter.busy).toBe(true);

      // Flush microtask so pauseNap schedules its clock.sleep, then advance clock past pausedUntil.
      await Promise.resolve();
      await Promise.resolve();
      expect(resolveSleep).toBeDefined();
      resolveSleep!();
      await Promise.resolve();
      await Promise.resolve();
      expect(limiter.busy).toBe(false);
    } finally {
      restore();
    }
  });
});
