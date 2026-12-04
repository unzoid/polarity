import "./storageStub";
import { afterEach, describe, expect, test } from "bun:test";
import { SimklError, SimklSignedOut } from "../src/lib/simkl/api";
import { polarityIdOf, polarityIdsOf, sameSimklRef, simklRefOf, simklScrobbleBody, simklSyncBody } from "../src/lib/simkl/items";
import type { SimklLink } from "../src/lib/simkl/link";
import { simklPageUrl } from "../src/lib/simkl/page";
import { forgetSimklSeen, pullSimkl, readActivities, simklItems, simklItemsKey, simklSeenKey, type SimklPullDeps } from "../src/lib/simkl/pull";
import { enqueueSimkl, flushSimkl, pendingSimklOps, readSimklOp, simklQueueKey, type SimklQueueDeps } from "../src/lib/simkl/queue";
import { simklRatingRows, simklRatings, simklRatingsKey } from "../src/lib/simkl/ratings";
import { scrobbleSimkl } from "../src/lib/simkl/scrobble";
import { noteSimklLibrary, noteSimklWatched, rateSimkl, setSimklSpace, setSimklStatus, setSimklSyncDeps, setSimklWatchlist, syncSimkl } from "../src/lib/simkl/simklSync";
import { memoryStorage } from "./helpers/stubs";

const link: SimklLink = { token: "TOKEN", refreshToken: "REFRESH", expiresAt: 2e12, account: 42, name: "Someone" };
const T0 = "2026-03-01T00:00:00Z", T1 = "2026-03-02T00:00:00Z", T2 = "2026-03-03T00:00:00Z";
const AT = { watched_at: "2026-11-07T00:00:00.000Z" };
const ep = (n: number) => ({ kind: "episode" as const, ids: { imdb: "tt0000002" }, season: 1, number: n });

const acts = (
  all: string,
  lists: Partial<Record<"tv_shows" | "movies" | "anime", { completed?: string; plantowatch?: string; removed_from_list?: string; rated_at?: string }>> = {},
) => ({ all, settings: { all }, tv_shows: { all, ...lists.tv_shows }, movies: { all, ...lists.movies }, anime: { all, ...lists.anime } });

const show = (imdb: string, simkl: number, status: string, extra: Record<string, unknown> = {}) => ({ status, show: { title: "The Lantern Keepers", ids: { simkl, imdb } }, ...extra });
const film = (imdb: string, simkl: number, status: string, extra: Record<string, unknown> = {}) => ({ status, movie: { title: "Night Train", ids: { simkl, imdb } }, ...extra });
const rated = (key: "movie" | "show", ids: Record<string, unknown>, user_rating: unknown) => ({ user_rating, user_rated_at: T1, [key]: { title: "The Lantern Keepers", ids } });

function pullDeps(answers: (path: string, query: Record<string, string>) => unknown, low = () => false) {
  const storage = memoryStorage(), got: string[] = [], imported: [unknown[], unknown[]][] = [];
  const d: SimklPullDeps = {
    storage,
    get: async (path, query) => (got.push(`${path}?${new URLSearchParams(query)}`), answers(path, query)),
    importLibrary: async (library, progress) => void imported.push([library, progress]),
    quotaLow: low,
  };
  return { d, storage, got, imported };
}

function queueDeps(send: SimklQueueDeps["send"], over: Partial<SimklQueueDeps> = {}) {
  const storage = memoryStorage(), saved: SimklLink[] = [];
  const d: SimklQueueDeps = { storage, liveLink: async () => link, saveLink: async (_s, l) => void saved.push(l), send, ...over };
  return { d, storage, saved };
}

function syncDeps(l: SimklLink | undefined, now = () => 0) {
  const storage = memoryStorage(), calls: string[] = [];
  let current = l;
  setSimklSyncDeps({ storage, getLink: async () => current, liveLink: async () => current, flush: async () => (calls.push("flush"), "done"), pull: async () => (calls.push("pull"), null), now });
  setSimklSpace("p");
  return { storage, calls, set: (x: SimklLink | undefined) => (current = x) };
}

describe("titles, scrobbles and queue on Simkl", () => {
  test("refs, scrobble bodies, sync batches and Polarity id mapping", () => {
    for (const [id, type, out] of [
      ["tt0000001", "movie", { kind: "movie", ids: { imdb: "tt0000001" } }],
      ["tt0000002", "series", { kind: "show", ids: { imdb: "tt0000002" } }],
      ["tt0000002:0:3", "series", { kind: "episode", ids: { imdb: "tt0000002" }, season: 0, number: 3 }],
      ["kitsu:5:12", "series", { kind: "episode", ids: { kitsu: 5 }, number: 12 }],
      ["kitsu:5", "movie", { kind: "movie", ids: { kitsu: 5 } }],
      ["file:///films/a.mkv", "movie", undefined],
    ] as const) expect(simklRefOf(id, type)).toEqual(out as never);
    expect(sameSimklRef({ kind: "show", ids: { kitsu: 5 } }, { kind: "show", ids: { kitsu: 6 } })).toBe(false);
    expect(simklScrobbleBody({ kind: "movie", ids: { imdb: "tt0000001" } })).toEqual({ movie: { ids: { imdb: "tt0000001" } } });
    expect(simklScrobbleBody({ kind: "episode", ids: { imdb: "tt0000002" }, season: 2, number: 3 })).toEqual({ show: { ids: { imdb: "tt0000002" } }, episode: { season: 2, number: 3 } });
    expect(simklScrobbleBody({ kind: "episode", ids: { kitsu: 5 }, number: 12 })).toEqual({ anime: { ids: { kitsu: 5 } }, episode: { number: 12 } });
    expect(simklSyncBody([
      { ref: { kind: "movie", ids: { imdb: "tt0000001" } }, extra: AT },
      { ref: ep(1), extra: AT }, { ref: ep(2) },
      { ref: { kind: "episode", ids: { kitsu: 5 }, number: 12 }, extra: AT },
      { ref: { kind: "episode", ids: { kitsu: 5 }, number: 13 } },
    ])).toEqual({
      movies: [{ ids: { imdb: "tt0000001" }, ...AT }],
      shows: [
        { ids: { imdb: "tt0000002" }, seasons: [{ number: 1, episodes: [{ number: 1, ...AT }, { number: 2 }] }] },
        { ids: { kitsu: 5 }, episodes: [{ number: 12, ...AT }, { number: 13 }] },
      ],
    });
    expect(polarityIdsOf("anime", { simkl: 1, imdb: "tt0000002", kitsu: 5 })).toEqual(["kitsu:5", "tt0000002"]);
    expect(polarityIdsOf("shows", { simkl: 1, imdb: "tt0000002", kitsu: 5 })).toEqual(["tt0000002"]);
    expect(polarityIdOf("shows", { simkl: 1, imdb: "tt0000002", kitsu: 5 })).toBe("tt0000002");
    expect(polarityIdOf("anime", { simkl: 1, imdb: "tt0000002", kitsu: "5" })).toBe("kitsu:5");
    expect(polarityIdOf("anime", { simkl: 1, imdb: "tt0000002" })).toBe("tt0000002");
    expect(polarityIdOf("movies", { simkl: 1, imdb: "nope" })).toBeUndefined();
  });

  test("scrobbling sends progress, honors Simkl's stop action or 80%, handles 409/offline and renews once", async () => {
    const ref = ep(2), sent: [string, unknown][] = [];
    let answer: unknown = { action: "start" };
    const deps = { liveLink: async () => link, send: async (path: string, body: unknown) => (sent.push([path, body]), answer) };
    expect(await scrobbleSimkl("start", ref, 12.3456, deps)).toBe("sent");
    expect(sent[0]).toEqual(["/scrobble/start", { show: { ids: { imdb: "tt0000002" } }, episode: { season: 1, number: 2 }, progress: 12.35 }]);
    for (const [ans, action, pct, out] of [
      [{ action: "pause" }, "stop", 95, "sent"], [{ action: "scrobble" }, "stop", 85, "watched"],
      [null, "stop", 79.9, "sent"], [null, "stop", 80, "watched"], [null, "pause", 99, "sent"],
    ] as const) { answer = ans; expect(await scrobbleSimkl(action, ref, pct, deps)).toBe(out); }
    const conflict = { liveLink: async () => link, send: async () => Promise.reject(new SimklError("done", 409)) };
    expect(await scrobbleSimkl("stop", ref, 90, conflict)).toBe("watched");
    expect(await scrobbleSimkl("start", ref, 1, conflict)).toBe("none");
    expect(await scrobbleSimkl("start", ref, 1, { liveLink: async () => undefined, send: async () => ({}) })).toBe("none");
    expect(await scrobbleSimkl("stop", ref, 90, { liveLink: async () => link, send: async () => Promise.reject(new TypeError("net")) })).toBe("none");
    expect(await scrobbleSimkl("start", ref, 1, { liveLink: async () => link, send: async () => Promise.reject(new SimklError("lock", 429)) })).toBe("none");
    const renews: boolean[] = [];
    let calls = 0;
    expect(await scrobbleSimkl("pause", ref, 50, { liveLink: async (r) => (renews.push(r), link), send: async () => { if (calls++ === 0) throw new SimklSignedOut(); return {}; } })).toBe("sent");
    expect(renews).toEqual([false, true]);
  });

  test("queue deduplicates, drops bad ops, batches by direction, retries offline and renews refused tokens", async () => {
    const storage = memoryStorage();
    enqueueSimkl("p", [{ list: "history", ref: ep(1), extra: AT }, { list: "history", ref: ep(2), extra: AT }], storage);
    enqueueSimkl("p", [{ list: "history", remove: true, ref: ep(1) }], storage);
    expect(pendingSimklOps("p", storage)).toEqual([{ list: "history", ref: ep(2), extra: AT }, { list: "history", remove: true, ref: ep(1) }]);
    for (const bad of [
      { list: "history", ref: { kind: "movie", ids: { imdb: "nope" } } },
      { list: "history", ref: { kind: "movie", ids: { kitsu: -1 } } },
      { list: "history", ref: { kind: "episode", ids: { imdb: "tt1" }, number: 1 } },
      { list: "other", ref: { kind: "movie", ids: { imdb: "tt1" } } },
      { list: "ratings", ref: { kind: "movie", ids: { imdb: "tt0000001" } }, extra: { rating: 0 } },
      { list: "ratings", ref: { kind: "movie", ids: { imdb: "tt0000001" } }, extra: { rating: "9" } },
    ]) expect(readSimklOp(bad)).toBeUndefined();
    expect(readSimklOp({ list: "history", ref: { kind: "episode", ids: { kitsu: 5 }, number: 2 }, extra: { watched_at: "x", token: "y" } })).toEqual({
      list: "history", ref: { kind: "episode", ids: { kitsu: 5 }, number: 2 }, extra: { watched_at: "x" },
    });

    const sent: [string, unknown][] = [];
    const batch = queueDeps(async (path, body) => void sent.push([path, body]));
    enqueueSimkl("p", [
      { list: "history", ref: ep(1), extra: AT }, { list: "history", ref: ep(2), extra: AT },
      { list: "history", remove: true, ref: ep(3) }, { list: "history", ref: { kind: "movie", ids: { imdb: "tt0000001" } }, extra: AT },
    ], batch.storage);
    expect(await flushSimkl("p", batch.d)).toBe("done");
    expect(sent.map(([p]) => p)).toEqual(["/sync/history", "/sync/history/remove", "/sync/history"]);
    expect(sent[0][1]).toEqual({ movies: [], shows: [{ ids: { imdb: "tt0000002" }, seasons: [{ number: 1, episodes: [{ number: 1, ...AT }, { number: 2, ...AT }] }] }] });
    expect(sent[1][1]).toEqual({ movies: [], shows: [{ ids: { imdb: "tt0000002" }, seasons: [{ number: 1, episodes: [{ number: 3 }] }] }] });
    expect(batch.storage.m.has(simklQueueKey("p"))).toBe(false);
    expect(await flushSimkl("p", batch.d)).toBe("empty");

    for (const e of [new SimklError("busy", 429, "user_limit_exceeded"), new SimklError("down", 503), new TypeError("net")]) {
      const off = queueDeps(async () => Promise.reject(e));
      enqueueSimkl("p", [{ list: "history", ref: ep(1), extra: AT }], off.storage);
      expect(await flushSimkl("p", off.d)).toBe("offline");
      expect(pendingSimklOps("p", off.storage)).toHaveLength(1);
    }
    const badReq = queueDeps(async () => Promise.reject(new SimklError("wrong", 400, "wrong_parameter")));
    enqueueSimkl("p", [{ list: "history", ref: ep(1), extra: AT }], badReq.storage);
    expect(await flushSimkl("p", badReq.d)).toBe("done");
    expect(pendingSimklOps("p", badReq.storage)).toEqual([]);

    let calls = 0;
    const renewed = queueDeps(async () => { if (calls++ === 0) throw new SimklSignedOut(); });
    enqueueSimkl("p", [{ list: "history", ref: ep(1), extra: AT }], renewed.storage);
    expect(await flushSimkl("p", renewed.d)).toBe("done");
    expect(calls).toBe(2);

    const refused = queueDeps(async () => Promise.reject(new SimklSignedOut()), { liveLink: async (_s, r) => (r ? undefined : link) });
    enqueueSimkl("p", [{ list: "history", ref: ep(1), extra: AT }], refused.storage);
    expect(await flushSimkl("p", refused.d)).toBe("signed-out");
    expect(refused.saved).toEqual([{ ...link, refused: true }]);
    expect(pendingSimklOps("p", refused.storage)).toHaveLength(1);

    const none = queueDeps(async () => {}, { liveLink: async () => undefined });
    enqueueSimkl("p", [{ list: "history", ref: ep(1), extra: AT }], none.storage);
    expect(await flushSimkl("p", none.d)).toBe("signed-out");
  });

  test("watchlist and ratings flush to add-to-list, history/remove, ratings and ratings/remove", async () => {
    const sent: [string, unknown][] = [];
    const { d, storage } = queueDeps(async (path, body) => void sent.push([path, body]));
    enqueueSimkl("p", [
      { list: "watchlist", ref: { kind: "show", ids: { kitsu: 5 } }, extra: { to: "plantowatch" } },
      { list: "watchlist", remove: true, ref: { kind: "movie", ids: { imdb: "tt0000001" } } },
      { list: "watchlist", ref: { kind: "movie", ids: { imdb: "tt0000001" } }, extra: { to: "completed" } },
      { list: "ratings", ref: { kind: "movie", ids: { imdb: "tt0000001" } }, extra: { rating: 9, rated_at: T2 } },
      { list: "ratings", ref: { kind: "show", ids: { kitsu: 5 } }, extra: { rating: 7, rated_at: T2 } },
      { list: "ratings", remove: true, ref: { kind: "show", ids: { imdb: "tt0000002" } } },
    ], storage);
    expect(await flushSimkl("p", d)).toBe("done");
    expect(sent).toEqual([
      ["/sync/add-to-list", { movies: [{ ids: { imdb: "tt0000001" }, to: "completed" }], shows: [{ ids: { kitsu: 5 }, to: "plantowatch" }] }],
      ["/sync/ratings", { movies: [{ ids: { imdb: "tt0000001" }, rating: 9, rated_at: T2 }], shows: [{ ids: { kitsu: 5 }, rating: 7, rated_at: T2 }] }],
      ["/sync/ratings/remove", { movies: [], shows: [{ ids: { imdb: "tt0000002" } }] }],
    ]);
    sent.length = 0;
    enqueueSimkl("p", [{ list: "watchlist", remove: true, ref: { kind: "movie", ids: { imdb: "tt0000001" } } }], storage);
    expect(await flushSimkl("p", d)).toBe("done");
    expect(sent).toEqual([["/sync/history/remove", { movies: [{ ids: { imdb: "tt0000001" } }], shows: [] }]]);
  });
});

describe("pulling activities, items and ratings from Simkl", () => {
  test("activities, first look, idle look, failed look and low-quota guard", async () => {
    expect(readActivities(acts(T2, { tv_shows: { completed: T1, plantowatch: T0, removed_from_list: T2 } }))).toEqual({
      all: T2, kinds: { shows: { lists: T1, removed: T2, rated: "" }, movies: { lists: "", removed: "", rated: "" }, anime: { lists: "", removed: "", rated: "" } },
    });
    expect(readActivities({})).toBeUndefined();

    const { d, storage, got, imported } = pullDeps((path) =>
      path === "/sync/activities" ? acts(T0)
        : path.endsWith("/shows") ? { shows: [show("tt0000002", 7, "watching")] }
        : path === "/sync/ratings/movies/1,2,3,4,5,6,7,8,9,10" ? { movies: [rated("movie", { imdb: "tt0000001" }, 8)] }
        : path === "/sync/ratings/anime/1,2,3,4,5,6,7,8,9,10" ? { anime: [rated("show", { kitsu: 6 }, 9)] } : {},
    );
    expect(simklRatings("p", storage)).toBeUndefined();
    expect(await pullSimkl("p", link, d)).toBeNull();
    expect(got).toEqual([
      "/sync/activities?", "/sync/all-items/shows?extended=ids_only", "/sync/all-items/movies?extended=ids_only",
      "/sync/all-items/anime?extended=ids_only", "/sync/ratings/shows/1,2,3,4,5,6,7,8,9,10?",
      "/sync/ratings/movies/1,2,3,4,5,6,7,8,9,10?", "/sync/ratings/anime/1,2,3,4,5,6,7,8,9,10?",
    ]);
    expect(simklItems("p", storage)).toEqual({ tt0000002: { kind: "shows", status: "watching", simkl: 7 } });
    expect(simklRatings("p", storage)).toEqual({ tt0000001: 8, "kitsu:6": 9 });
    expect(imported).toEqual([]);
    expect(storage.getItem(simklSeenKey("p"))).toContain(T0);

    got.length = 0;
    expect(await pullSimkl("p", link, d)).toEqual({ watched: 0, listed: 0 });
    expect(got).toEqual(["/sync/activities?"]);

    const failing = pullDeps((path) => { if (path === "/sync/activities") return acts(T1, { movies: { completed: T1 } }); throw new TypeError("offline"); });
    failing.storage.setItem(simklSeenKey("p"), storage.getItem(simklSeenKey("p")) ?? "");
    await expect(pullSimkl("p", link, failing.d)).rejects.toThrow();
    expect(failing.storage.getItem(simklSeenKey("p"))).toContain(T0);

    const low = pullDeps(() => acts(T0), () => true);
    expect(await pullSimkl("p", link, low.d)).toBeNull();
    expect(low.got).toEqual([]);
  });

  test("incremental pulls bring watched items, Plan to Watch (when on), anime episodes and removals", async () => {
    const { d, storage, got, imported } = pullDeps((path, q) => {
      if (path === "/sync/activities") return q.date_from ? {} : acts(T2, { tv_shows: { completed: T2 }, movies: { completed: T2 } });
      if (path === "/sync/all-items/shows") return { shows: [show("tt0000002", 7, "watching", { seasons: [{ number: 1, episodes: [{ number: 1, watched_at: "2026-02-01T00:00:00Z" }, { number: 2, watched_at: T2 }] }] })] };
      if (path === "/sync/all-items/movies") return { movies: [film("tt0000001", 8, "completed", { last_watched_at: T2 }), film("tt0000003", 9, "plantowatch")] };
      return {};
    });
    storage.setItem(simklSeenKey("p"), JSON.stringify({ all: T1, kinds: { shows: { lists: T1, removed: "" }, movies: { lists: T1, removed: "" } } }));
    storage.setItem(simklRatingsKey("p"), "{}");
    expect(await pullSimkl("p", link, d)).toEqual({ watched: 2, listed: 0 });
    expect(got.slice(1)).toEqual([
      `/sync/all-items/shows?date_from=${encodeURIComponent(T1)}&extended=full&episode_watched_at=yes`,
      `/sync/all-items/movies?date_from=${encodeURIComponent(T1)}&extended=full&episode_watched_at=yes`,
    ]);
    const at = Date.parse(T2);
    expect(imported).toEqual([[[], [
      { metaId: "tt0000002", type: "series", name: "The Lantern Keepers", position: 1, duration: 1, videoId: "tt0000002:1:2", updatedAt: at, season: 1, episode: 2 },
      { metaId: "tt0000001", type: "movie", name: "Night Train", position: 1, duration: 1, videoId: "tt0000001", updatedAt: at },
    ]]]);
    expect(simklItems("p", storage).tt0000003).toEqual({ kind: "movies", status: "plantowatch", simkl: 9 });

    const ptwAns = (path: string) => path === "/sync/activities" ? acts(T2, { movies: { plantowatch: T2 } })
      : { movies: [film("tt0000003", 9, "plantowatch", { added_to_watchlist_at: T2 }), film("tt0000004", 10, "plantowatch")] };
    const seenM = JSON.stringify({ all: T1, kinds: { movies: { lists: T1, removed: "" } } });
    const off = pullDeps(ptwAns); off.storage.setItem(simklSeenKey("p"), seenM);
    expect(await pullSimkl("p", link, off.d)).toEqual({ watched: 0, listed: 0 });
    const on = pullDeps(ptwAns); on.storage.setItem(simklSeenKey("p"), seenM);
    on.storage.setItem(simklItemsKey("p"), JSON.stringify({ tt0000004: { kind: "movies", status: "plantowatch", simkl: 10 } }));
    expect(await pullSimkl("p", { ...link, watchlist: true }, on.d)).toEqual({ watched: 0, listed: 1 });
    expect(on.imported[0][0]).toEqual([{ id: "tt0000003", type: "movie", name: "Night Train", addedAt: at }]);

    const eps = { seasons: [{ number: 1, episodes: [{ number: 3, watched_at: T2 }] }] };
    const anime = pullDeps((path) => path === "/sync/activities" ? acts(T2, { anime: { completed: T2 } }) : {
      anime: [
        { status: "watching", anime_type: "tv", show: { title: "Paper Moons", ids: { simkl: 11, kitsu: 5 } }, ...eps },
        { status: "watching", anime_type: "tv", show: { title: "Paper Moons II", ids: { simkl: 12, imdb: "tt0000005" } }, ...eps },
      ],
    });
    anime.storage.setItem(simklSeenKey("p"), JSON.stringify({ all: T1, kinds: { anime: { lists: T1, removed: "" } } }));
    await pullSimkl("p", link, anime.d);
    expect(anime.imported[0][1]).toEqual([{ metaId: "kitsu:5", type: "series", name: "Paper Moons", position: 1, duration: 1, videoId: "kitsu:5:3", updatedAt: at, episode: 3 }]);

    const rem = pullDeps((path, q) => path === "/sync/activities" ? acts(T2, { tv_shows: { removed_from_list: T2 } }) : q.extended === "simkl_ids_only" ? { shows: [{ show: { ids: { simkl: 7 } } }] } : {});
    rem.storage.setItem(simklSeenKey("p"), JSON.stringify({ all: T1, kinds: { shows: { lists: T1, removed: T0 } } }));
    rem.storage.setItem(simklRatingsKey("p"), "{}");
    rem.storage.setItem(simklItemsKey("p"), JSON.stringify({ tt0000002: { kind: "shows", status: "watching", simkl: 7 }, tt0000006: { kind: "shows", status: "completed", simkl: 13 }, tt0000001: { kind: "movies", status: "completed", simkl: 13 } }));
    await pullSimkl("p", link, rem.d);
    expect(rem.got.slice(1)).toEqual(["/sync/all-items/shows?extended=simkl_ids_only"]);
    expect(Object.keys(simklItems("p", rem.storage)).sort()).toEqual(["tt0000001", "tt0000002"]);
    expect(rem.imported).toEqual([]);
  });

  test("ratings rows, incremental rating pulls preserving pending ops, backfill and forget", async () => {
    expect(simklRatingRows({
      movies: [rated("movie", { simkl: 1, imdb: "tt0000001" }, 8), rated("movie", { simkl: 2, imdb: "tt0000004" }, 11)],
      shows: [rated("show", { simkl: 3, imdb: "tt0000002", kitsu: 5 }, null)],
      anime: [rated("show", { simkl: 4, imdb: "tt0000003", kitsu: 6 }, 10), rated("show", { simkl: 5 }, 7)],
    })).toEqual([["tt0000001", 8], ["tt0000002", null], ["kitsu:6", 10], ["tt0000003", 10]]);
    expect(simklRatingRows(null)).toEqual([]);

    const inc = pullDeps((path) =>
      path === "/sync/activities" ? acts(T2, { movies: { rated_at: T2 } })
        : path === "/sync/ratings/movies" ? { movies: [rated("movie", { imdb: "tt0000001" }, null), rated("movie", { imdb: "tt0000004" }, 6)] } : {},
    );
    inc.storage.setItem(simklSeenKey("p"), JSON.stringify({ all: T1, kinds: { movies: { lists: "", removed: "", rated: T0 } } }));
    inc.storage.setItem(simklRatingsKey("p"), JSON.stringify({ tt0000001: 8, tt0000002: 7, tt0000009: 3 }));
    enqueueSimkl("p", [
      { list: "ratings", ref: { kind: "show", ids: { imdb: "tt0000002" } }, extra: { rating: 4, rated_at: T2 } },
      { list: "ratings", remove: true, ref: { kind: "movie", ids: { imdb: "tt0000009" } } },
    ], inc.storage);
    await pullSimkl("p", link, inc.d);
    expect(inc.got.slice(1)).toEqual([`/sync/ratings/movies?date_from=${encodeURIComponent(T1)}`]);
    expect(simklRatings("p", inc.storage)).toEqual({ tt0000002: 4, tt0000004: 6 });

    const bf = pullDeps((path) => (path === "/sync/activities" ? acts(T1) : {}));
    bf.storage.setItem(simklSeenKey("p"), JSON.stringify({ all: T1, kinds: {} }));
    await pullSimkl("p", link, bf.d);
    expect(bf.got.slice(1)).toEqual(["/sync/ratings/shows/1,2,3,4,5,6,7,8,9,10?", "/sync/ratings/movies/1,2,3,4,5,6,7,8,9,10?", "/sync/ratings/anime/1,2,3,4,5,6,7,8,9,10?"]);
    expect(simklRatings("p", bf.storage)).toEqual({});
    forgetSimklSeen("p", bf.storage);
    expect(simklRatings("p", bf.storage)).toBeUndefined();
  });
});

describe("sync hooks, status, ratings and Simkl page URL", () => {
  afterEach(() => setSimklSyncDeps(undefined));

  test("marks made by hand queue and flush only for linked usable profiles", async () => {
    const { storage, calls, set } = syncDeps(link, () => Date.UTC(2026, 10, 7));
    await syncSimkl();
    expect(calls).toEqual(["pull"]);
    calls.length = 0;
    await syncSimkl();
    expect(calls).toEqual([]);
    await noteSimklWatched([{ videoId: "tt0000002:1:1", type: "series" }, { videoId: "kitsu:5:1", type: "series" }, { videoId: "file:///films/a.mkv", type: "movie" }], true);
    expect(pendingSimklOps("p", storage)).toEqual([
      { list: "history", ref: ep(1), extra: AT }, { list: "history", ref: { kind: "episode", ids: { kitsu: 5 }, number: 1 }, extra: AT },
    ]);
    expect(calls).toEqual(["flush"]);
    await noteSimklWatched([{ videoId: "tt0000001", type: "movie" }], false);
    expect(pendingSimklOps("p", storage).at(-1)).toEqual({ list: "history", remove: true, ref: { kind: "movie", ids: { imdb: "tt0000001" } } });
    for (const l of [undefined, { ...link, refused: true as const }]) {
      set(l); storage.m.clear();
      await noteSimklWatched([{ videoId: "tt0000001", type: "movie" }], true);
      expect(pendingSimklOps("p", storage)).toEqual([]);
    }
  });

  test("library Plan to Watch sync, switch persistence, status and rating mutations", async () => {
    const { storage, set } = syncDeps(link, () => Date.parse(T2));
    await noteSimklLibrary({ id: "tt0000001", type: "movie" }, true);
    expect(pendingSimklOps("p", storage)).toEqual([]);
    set({ ...link, watchlist: true });
    storage.setItem(simklItemsKey("p"), JSON.stringify({ tt0000002: { kind: "shows", status: "watching", simkl: 7 } }));
    await noteSimklLibrary({ id: "tt0000001", type: "movie" }, true);
    await noteSimklLibrary({ id: "tt0000002", type: "series" }, true);
    await noteSimklLibrary({ id: "tt0000002", type: "series" }, false);
    await noteSimklLibrary({ id: "kitsu:5", type: "series" }, true);
    expect(simklItems("p", storage)["kitsu:5"]).toEqual({ kind: "anime", status: "plantowatch" });
    await noteSimklLibrary({ id: "tt0000001", type: "movie" }, false);
    expect(pendingSimklOps("p", storage)).toEqual([
      { list: "watchlist", ref: { kind: "show", ids: { kitsu: 5 } }, extra: { to: "plantowatch" } },
      { list: "watchlist", remove: true, ref: { kind: "movie", ids: { imdb: "tt0000001" } } },
    ]);
    expect(simklItems("p", storage).tt0000001).toBeUndefined();
    expect(readSimklOp({ list: "watchlist", ref: { kind: "movie", ids: { imdb: "tt0000001" } }, extra: { to: "seen" } })?.extra).toBeUndefined();
    expect(storage.getItem(simklQueueKey("p"))).not.toContain("TOKEN");

    storage.m.clear();
    await setSimklStatus({ id: "kitsu:5", type: "series" }, "watching");
    await rateSimkl({ id: "tt0000001", type: "movie" }, 9);
    await rateSimkl({ id: "tt0000001", type: "movie" }, 12);
    await rateSimkl({ id: "tt0000001:1:2", type: "series" }, 5);
    expect(simklItems("p", storage)["kitsu:5"]).toEqual({ kind: "anime", status: "watching" });
    expect(simklRatings("p", storage)).toEqual({ tt0000001: 9 });
    expect(pendingSimklOps("p", storage)).toEqual([
      { list: "watchlist", ref: { kind: "show", ids: { kitsu: 5 } }, extra: { to: "watching" } },
      { list: "ratings", ref: { kind: "movie", ids: { imdb: "tt0000001" } }, extra: { rating: 9, rated_at: T2.replace("Z", ".000Z") } },
    ]);

    storage.m.clear();
    storage.setItem(simklItemsKey("p"), JSON.stringify({ tt0000002: { kind: "shows", status: "completed", simkl: 7 }, tt0000003: { kind: "shows", status: "hold" } }));
    storage.setItem(simklRatingsKey("p"), JSON.stringify({ tt0000002: 8 }));
    await setSimklStatus({ id: "tt0000002", type: "series" }, null);
    await setSimklStatus({ id: "tt0000003", type: "series" }, null);
    expect(simklItems("p", storage)).toEqual({});
    expect(simklRatings("p", storage)).toEqual({});
    expect(pendingSimklOps("p", storage)).toEqual([
      { list: "watchlist", remove: true, ref: { kind: "show", ids: { imdb: "tt0000002" } } },
      { list: "ratings", remove: true, ref: { kind: "show", ids: { imdb: "tt0000002" } } },
      { list: "watchlist", remove: true, ref: { kind: "show", ids: { imdb: "tt0000003" } } },
    ]);

    storage.m.clear();
    set({ ...link, refused: true });
    await setSimklStatus({ id: "tt0000001", type: "movie" }, "completed");
    await rateSimkl({ id: "tt0000001", type: "movie" }, 7);
    expect(simklItems("p", storage)).toEqual({});
    expect(simklRatings("p", storage)).toBeUndefined();
    expect(pendingSimklOps("p", storage)).toEqual([]);

    let saved: SimklLink | undefined;
    await setSimklWatchlist("p", true, { getLink: async () => link, saveLink: async (_s, l) => void (saved = l) });
    expect(saved?.watchlist).toBe(true);
    await setSimklWatchlist("p", false, { getLink: async () => ({ ...link, watchlist: true }), saveLink: async (_s, l) => void (saved = l) });
    expect(saved).toEqual(link);
  });

  test("the title's page on Simkl uses direct id or redirect", () => {
    expect(simklPageUrl({ id: "tt0000002", type: "series" }, { kind: "shows", status: "watching", simkl: 7 }, "1.0.0", "CLIENT")).toBe("https://simkl.com/tv/7");
    expect(simklPageUrl({ id: "kitsu:5", type: "series" }, { kind: "anime", status: "watching", simkl: 9 }, "1.0.0", "CLIENT")).toBe("https://simkl.com/anime/9");
    expect(simklPageUrl({ id: "tt0000001", type: "movie" }, { kind: "movies", status: "completed", simkl: 4 }, "1.0.0", "CLIENT")).toBe("https://simkl.com/movies/4");
    const f = new URL(simklPageUrl({ id: "tt0000001", type: "movie" }, undefined, "1.0.0", "CLIENT") ?? "");
    expect(f.origin + f.pathname).toBe("https://api.simkl.com/redirect");
    expect(Object.fromEntries(f.searchParams)).toEqual({ to: "simkl", imdb: "tt0000001", type: "movie", client_id: "CLIENT", "app-name": "polarity", "app-version": "1.0.0" });
    const a = new URL(simklPageUrl({ id: "kitsu:5", type: "series" }, undefined, "1.0.0", "CLIENT") ?? "");
    expect([a.searchParams.get("kitsu"), a.searchParams.get("type")]).toEqual(["5", "anime"]);
    expect(simklPageUrl({ id: "tt0000002:1:2", type: "series" }, undefined, "1.0.0", "CLIENT")).toBeUndefined();
    expect(simklPageUrl({ id: "file:abc", type: "movie" }, undefined, "1.0.0", "CLIENT")).toBeUndefined();
  });
});
