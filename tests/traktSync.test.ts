import "./storageStub";
import { afterEach, describe, expect, test } from "bun:test";
import { TraktError, TraktSignedOut } from "../src/lib/trakt/api";
import { readTraktItem, scrobbleBody, syncBody, traktRefOf, videoIdOf } from "../src/lib/trakt/items";
import type { TraktLink } from "../src/lib/trakt/link";
import { historyRow, pullTrakt, readActivities, traktSeenKey, watchlistItem, type PullDeps } from "../src/lib/trakt/pull";
import { enqueueTrakt, flushTrakt, pendingTraktOps, readTraktOp, traktQueueKey, type TraktQueueDeps } from "../src/lib/trakt/queue";
import { forgetTraktRatings, ratingRow, readRatings, traktRatings, traktRatingsKey } from "../src/lib/trakt/ratings";
import { scrobble } from "../src/lib/trakt/scrobble";
import { noteTraktLibrary, noteTraktWatched, rateTrakt, setTraktSpace, setTraktSyncDeps, setTraktWatchlist, syncTrakt, type TraktSyncDeps } from "../src/lib/trakt/traktSync";
import { memoryStorage } from "./helpers/stubs";

const link: TraktLink = { token: "TOKEN", refreshToken: "REFRESH", expiresAt: 2e12, slug: "someone", name: "Someone" };
const ep = (n: number) => ({ kind: "episode" as const, imdb: "tt0000002", season: 1, number: n });
const AT = { watched_at: "2026-11-07T00:00:00.000Z" };

describe("titles, scrobbles and queue on Trakt", () => {
  test("refs, scrobble bodies, sync batches and reading Trakt items", () => {
    for (const [id, type, out] of [
      ["tt0000001", "movie", { kind: "movie", imdb: "tt0000001" }],
      ["tt0000002", "series", { kind: "show", imdb: "tt0000002" }],
      ["tt0000002:3:4", "series", { kind: "episode", imdb: "tt0000002", season: 3, number: 4 }],
      ["tt0000002:0:1", "series", { kind: "episode", imdb: "tt0000002", season: 0, number: 1 }],
      ["kitsu:5:2", "series", undefined], ["file:abc", "movie", undefined],
    ] as const) expect(traktRefOf(id, type)).toEqual(out as never);
    expect(videoIdOf({ kind: "episode", imdb: "tt0000002", season: 3, number: 4 })).toBe("tt0000002:3:4");
    expect(scrobbleBody({ kind: "movie", imdb: "tt0000001" })).toEqual({ movie: { ids: { imdb: "tt0000001" } } });
    expect(scrobbleBody(ep(2))).toEqual({ show: { ids: { imdb: "tt0000002" } }, episode: { season: 1, number: 2 } });
    expect(syncBody([
      { ref: { kind: "movie", imdb: "tt0000001" }, extra: AT }, { ref: ep(1), extra: AT }, { ref: ep(2), extra: AT },
      { ref: { kind: "episode", imdb: "tt0000002", season: 2, number: 1 } }, { ref: { kind: "show", imdb: "tt0000003" }, extra: { rating: 8 } },
    ])).toEqual({
      movies: [{ ids: { imdb: "tt0000001" }, ...AT }],
      shows: [
        { ids: { imdb: "tt0000002" }, seasons: [{ number: 1, episodes: [{ number: 1, ...AT }, { number: 2, ...AT }] }, { number: 2, episodes: [{ number: 1 }] }] },
        { ids: { imdb: "tt0000003" }, rating: 8 },
      ],
    });
    expect(readTraktItem({ type: "movie", movie: { ids: { imdb: "tt0000001", trakt: 1 } } })).toEqual({ kind: "movie", imdb: "tt0000001" });
    expect(readTraktItem({ type: "episode", episode: { season: 1, number: 2 }, show: { ids: { imdb: "tt0000002" } } })).toEqual(ep(2));
    for (const bad of [
      { type: "show", show: { ids: { imdb: null, tmdb: 5 } } },
      { type: "movie", movie: { ids: { imdb: "javascript:x" } } },
      { type: "episode", episode: { season: 1 }, show: { ids: { imdb: "tt0000002" } } },
    ]) expect(readTraktItem(bad)).toBeUndefined();
  });

  test("scrobbling sends progress, counts >=80% and 409, handles offline and renews once", async () => {
    const ref = ep(2), sent: [string, unknown][] = [];
    const deps = { liveLink: async () => link, send: async (p: string, b: unknown) => void sent.push([p, b]) };
    expect(await scrobble("start", ref, 12.3456, deps)).toBe("sent");
    expect(await scrobble("stop", ref, 79.9, deps)).toBe("sent");
    expect(await scrobble("stop", ref, 95, deps)).toBe("watched");
    expect(sent[0]).toEqual(["/scrobble/start", { show: { ids: { imdb: "tt0000002" } }, episode: { season: 1, number: 2 }, progress: 12.35 }]);
    expect(sent.map(([p]) => p)).toEqual(["/scrobble/start", "/scrobble/stop", "/scrobble/stop"]);
    expect(await scrobble("stop", ref, 90, { liveLink: async () => link, send: async () => Promise.reject(new TraktError("dup", 409)) })).toBe("watched");
    expect(await scrobble("start", ref, 1, { liveLink: async () => undefined, send: async () => {} })).toBe("none");
    expect(await scrobble("stop", ref, 90, { liveLink: async () => link, send: async () => Promise.reject(new TypeError("net")) })).toBe("none");
    const renews: boolean[] = [];
    let calls = 0;
    expect(await scrobble("pause", ref, 50, { liveLink: async (r) => (renews.push(r), link), send: async () => { if (calls++ === 0) throw new TraktSignedOut(); } })).toBe("sent");
    expect(renews).toEqual([false, true]);
  });

  test("queue deduplicates, batches, handles offline/full/refused/unlinked", async () => {
    const qDeps = (send: TraktQueueDeps["send"], over: Partial<TraktQueueDeps> = {}) => {
      const storage = memoryStorage(), saved: TraktLink[] = [], full: string[] = [];
      const d: TraktQueueDeps = { storage, liveLink: async () => link, saveLink: async (_s, l) => void saved.push(l), send, full: (list) => void full.push(list), ...over };
      return { d, storage, saved, full };
    };
    const s = memoryStorage();
    enqueueTrakt("p", [{ list: "history", ref: ep(1), extra: AT }, { list: "watchlist", ref: ep(1) }], s);
    enqueueTrakt("p", [{ list: "history", remove: true, ref: ep(1) }], s);
    expect(pendingTraktOps("p", s)).toEqual([{ list: "watchlist", ref: ep(1) }, { list: "history", remove: true, ref: ep(1) }]);
    expect(readTraktOp({ list: "history", ref: { kind: "movie", imdb: "nope" } })).toBeUndefined();
    expect(readTraktOp({ list: "other", ref: { kind: "movie", imdb: "tt1" } })).toBeUndefined();
    expect(readTraktOp({ list: "ratings", ref: { kind: "movie", imdb: "tt1" }, extra: { rating: 8, token: "x" } })).toEqual({ list: "ratings", ref: { kind: "movie", imdb: "tt1" }, extra: { rating: 8 } });

    const sent: [string, unknown][] = [];
    const batch = qDeps(async (p, b) => void sent.push([p, b]));
    enqueueTrakt("p", [
      { list: "history", ref: ep(1), extra: AT }, { list: "history", ref: ep(2), extra: AT },
      { list: "history", remove: true, ref: ep(3) }, { list: "ratings", ref: { kind: "movie", imdb: "tt0000001" }, extra: { rating: 9 } },
    ], batch.storage);
    expect(await flushTrakt("p", batch.d)).toBe("done");
    expect(sent.map(([p]) => p)).toEqual(["/sync/history", "/sync/history/remove", "/sync/ratings"]);
    expect(sent[0][1]).toEqual({ movies: [], shows: [{ ids: { imdb: "tt0000002" }, seasons: [{ number: 1, episodes: [{ number: 1, ...AT }, { number: 2, ...AT }] }] }] });
    expect(sent[1][1]).toEqual({ movies: [], shows: [{ ids: { imdb: "tt0000002" }, seasons: [{ number: 1, episodes: [{ number: 3 }] }] }] });
    expect(batch.storage.m.has(traktQueueKey("p"))).toBe(false);
    expect(await flushTrakt("p", batch.d)).toBe("empty");

    const off = qDeps(async () => Promise.reject(new TraktError("busy", 429)));
    enqueueTrakt("p", [{ list: "history", ref: ep(1), extra: AT }], off.storage);
    expect(await flushTrakt("p", off.d)).toBe("offline");
    expect(pendingTraktOps("p", off.storage)).toHaveLength(1);

    const full = qDeps(async (p) => { if (p === "/sync/watchlist") throw new TraktError("limit", 420); });
    enqueueTrakt("p", [{ list: "watchlist", ref: ep(1) }, { list: "history", ref: ep(1), extra: AT }], full.storage);
    expect(await flushTrakt("p", full.d)).toBe("done");
    expect(full.full).toEqual(["watchlist"]);
    expect(pendingTraktOps("p", full.storage)).toEqual([]);

    let calls = 0;
    const renewed = qDeps(async () => { if (calls++ === 0) throw new TraktSignedOut(); });
    enqueueTrakt("p", [{ list: "history", ref: ep(1), extra: AT }], renewed.storage);
    expect(await flushTrakt("p", renewed.d)).toBe("done");
    expect(calls).toBe(2);

    const refused = qDeps(async () => Promise.reject(new TraktSignedOut()), { liveLink: async (_s, r) => (r ? undefined : link) });
    enqueueTrakt("p", [{ list: "history", ref: ep(1), extra: AT }], refused.storage);
    expect(await flushTrakt("p", refused.d)).toBe("signed-out");
    expect(refused.saved).toEqual([{ ...link, refused: true }]);
    expect(pendingTraktOps("p", refused.storage)).toHaveLength(1);

    const none = qDeps(async () => {}, { liveLink: async () => undefined });
    enqueueTrakt("p", [{ list: "history", ref: ep(1), extra: AT }], none.storage);
    expect(await flushTrakt("p", none.d)).toBe("signed-out");
  });
});

describe("pulling activities, history, watchlist and ratings from Trakt", () => {
  const acts = (watched: string, watchlist = "2026-01-01T00:00:00.000Z", rated = "2026-01-01T00:00:00.000Z") => ({
    all: watched,
    movies: { watched_at: "2026-01-01T00:00:00.000Z", watchlisted_at: watchlist, rated_at: "2025-06-01T00:00:00.000Z" },
    episodes: { watched_at: watched, watchlisted_at: "2026-01-01T00:00:00.000Z", rated_at: "2026-12-01T00:00:00.000Z" },
    shows: { watchlisted_at: "2026-01-01T00:00:00.000Z", rated_at: rated },
  });
  const episode = (n: number, at: string) => ({ watched_at: at, type: "episode", episode: { season: 1, number: n, title: `Part ${n}` }, show: { title: "The Lighthouse Keepers", ids: { imdb: "tt0000002" } } });
  const pullDeps = (answers: Record<string, unknown>) => {
    const storage = memoryStorage(), got: string[] = [], imported: [unknown[], unknown[]][] = [];
    const d: PullDeps = {
      storage,
      get: async (path) => (got.push(path), answers[Object.keys(answers).find((k) => path.startsWith(k)) ?? ""] ?? []),
      importLibrary: async (l, p) => void imported.push([l, p]),
    };
    return { d, storage, got, imported };
  };

  test("activities, historyRow and watchlistItem parsing", () => {
    expect(readActivities(acts("2026-03-01T00:00:00.000Z", "2026-02-01T00:00:00.000Z"))).toEqual({
      watched: "2026-03-01T00:00:00.000Z", watchlist: "2026-02-01T00:00:00.000Z", rated: "2026-01-01T00:00:00.000Z",
    });
    expect(readActivities(null)).toBeUndefined();
    expect(historyRow(episode(2, "2026-03-01T00:00:00.000Z"))).toEqual({
      metaId: "tt0000002", videoId: "tt0000002:1:2", type: "series", name: "The Lighthouse Keepers",
      season: 1, episode: 2, episodeTitle: "Part 2", position: 1, duration: 1, updatedAt: Date.parse("2026-03-01T00:00:00.000Z"),
    });
    expect(historyRow({ watched_at: "x", type: "movie", movie: { ids: { imdb: "tt0000001" } } })).toBeUndefined();
    expect(watchlistItem({ listed_at: "2026-03-01T00:00:00.000Z", type: "episode", episode: { season: 1, number: 1 }, show: { title: "Keepers", ids: { imdb: "tt0000002" } } })).toEqual({
      id: "tt0000002", type: "series", name: "Keepers", addedAt: Date.parse("2026-03-01T00:00:00.000Z"),
    });
    expect(watchlistItem({ listed_at: "2026-03-01T00:00:00.000Z", type: "movie", movie: { title: "Night Train", ids: { imdb: "tt0000001" } } })?.type).toBe("movie");
  });

  test("first look, incremental history, watchlist toggle and ratings pull", async () => {
    const first = pullDeps({ "/sync/last_activities": acts("2026-03-01T00:00:00.000Z") });
    expect(await pullTrakt("p", link, first.d)).toBeNull();
    expect(first.got).toEqual(["/sync/last_activities", "/sync/ratings/movies", "/sync/ratings/shows"]);
    expect(traktRatings("p", first.storage)).toEqual({});
    expect(first.imported).toEqual([]);
    expect(JSON.parse(first.storage.m.get(traktSeenKey("p"))!).watched).toBe("2026-03-01T00:00:00.000Z");

    const hist = pullDeps({ "/sync/last_activities": acts("2026-03-02T00:00:00.000Z"), "/sync/history": [episode(3, "2026-03-02T00:00:00.000Z")] });
    hist.storage.setItem(traktSeenKey("p"), JSON.stringify({ watched: "2026-03-01T00:00:00.000Z", watchlist: "2026-01-01T00:00:00.000Z", rated: "2026-01-01T00:00:00.000Z" }));
    hist.storage.setItem(traktRatingsKey("p"), "{}");
    expect(await pullTrakt("p", link, hist.d)).toEqual({ watched: 1, listed: 0 });
    expect(hist.got[1]).toBe("/sync/history?start_at=2026-03-01T00%3A00%3A00.000Z&page=1&limit=100");
    expect(hist.imported[0][1]).toMatchObject([{ videoId: "tt0000002:1:3" }]);
    expect(await pullTrakt("p", link, hist.d)).toEqual({ watched: 0, listed: 0 });
    expect(hist.got.filter((g) => g.startsWith("/sync/history"))).toHaveLength(1);

    const wlAns = {
      "/sync/last_activities": acts("2026-01-01T00:00:00.000Z", "2026-03-05T00:00:00.000Z"),
      "/sync/watchlist": [
        { listed_at: "2026-03-05T00:00:00.000Z", type: "movie", movie: { title: "Night Train", ids: { imdb: "tt0000001" } } },
        { listed_at: "2025-12-01T00:00:00.000Z", type: "show", show: { title: "Old", ids: { imdb: "tt0000009" } } },
      ],
    };
    const seen = JSON.stringify({ watched: "2026-01-01T00:00:00.000Z", watchlist: "2026-02-01T00:00:00.000Z" });
    const off = pullDeps(wlAns); off.storage.setItem(traktSeenKey("p"), seen);
    expect(await pullTrakt("p", link, off.d)).toEqual({ watched: 0, listed: 0 });
    expect(off.got.some((g) => g.startsWith("/sync/watchlist"))).toBe(false);
    const on = pullDeps(wlAns); on.storage.setItem(traktSeenKey("p"), seen);
    expect(await pullTrakt("p", { ...link, watchlist: true }, on.d)).toEqual({ watched: 0, listed: 1 });
    expect(on.imported[0][0]).toMatchObject([{ id: "tt0000001", type: "movie" }]);

    expect(ratingRow({ rating: 8, type: "movie", movie: { ids: { imdb: "tt0000001" } } })).toEqual(["tt0000001", 8]);
    expect(ratingRow({ rating: 11, type: "movie", movie: { ids: { imdb: "tt0000001" } } })).toBeUndefined();
    expect(ratingRow({ rating: 7, type: "episode", episode: { season: 1, number: 1 }, show: { ids: { imdb: "tt0000002" } } })).toBeUndefined();
    expect(readRatings({ tt0000001: 3, tt0000002: 0, "kitsu:5": 9, tt0000003: 7.5 })).toEqual({ tt0000001: 3 });

    const r = pullDeps({
      "/sync/last_activities": acts("2026-01-01T00:00:00.000Z", "2026-01-01T00:00:00.000Z", "2026-03-01T00:00:00.000Z"),
      "/sync/ratings/movies": [{ rating: 9, type: "movie", movie: { ids: { imdb: "tt0000001" } } }, { rating: 4, type: "movie", movie: { ids: { imdb: "tt0000004" } } }],
      "/sync/ratings/shows": [{ rating: 6, type: "show", show: { ids: { imdb: "tt0000002" } } }],
    });
    r.storage.setItem(traktSeenKey("p"), JSON.stringify({ watched: "2026-01-01T00:00:00.000Z", watchlist: "2026-01-01T00:00:00.000Z", rated: "2026-02-01T00:00:00.000Z" }));
    r.storage.setItem(traktRatingsKey("p"), JSON.stringify({ tt0000009: 5 }));
    enqueueTrakt("p", [
      { list: "ratings", ref: { kind: "show", imdb: "tt0000003" }, extra: { rating: 10, rated_at: "2026-03-02T00:00:00.000Z" } },
      { list: "ratings", remove: true, ref: { kind: "movie", imdb: "tt0000004" } },
    ], r.storage);
    await pullTrakt("p", link, r.d);
    expect(traktRatings("p", r.storage)).toEqual({ tt0000001: 9, tt0000002: 6, tt0000003: 10 });
    expect(JSON.parse(r.storage.m.get(traktSeenKey("p"))!).rated).toBe("2026-03-01T00:00:00.000Z");
    await pullTrakt("p", link, r.d);
    expect(r.got.filter((g) => g.startsWith("/sync/ratings"))).toHaveLength(2);
    forgetTraktRatings("p", r.storage);
    expect(traktRatings("p", r.storage)).toBeUndefined();
  });
});

describe("sync hooks, watched marks, watchlist and ratings", () => {
  afterEach(() => setTraktSyncDeps(undefined));

  function syncDeps(l: TraktLink | undefined, now = () => 0) {
    const storage = memoryStorage(), calls: string[] = [], sent: unknown[] = [];
    let current = l;
    const d: TraktSyncDeps = {
      storage, getLink: async () => current, liveLink: async () => current,
      flush: async (space) => (calls.push("flush"), sent.push(...pendingTraktOps(space, storage)), storage.removeItem(traktQueueKey(space)), "done"),
      pull: async () => (calls.push("pull"), null), now,
    };
    setTraktSyncDeps(d);
    setTraktSpace("p");
    return { storage, calls, sent, set: (x: TraktLink | undefined) => (current = x) };
  }

  test("profile start, manual watched marks, library watchlist, ratings and switch persistence", async () => {
    const { storage, calls, sent, set } = syncDeps(link, () => Date.UTC(2026, 10, 7));
    enqueueTrakt("p", [{ list: "history", ref: { kind: "movie", imdb: "tt0000001" } }], storage);
    await syncTrakt();
    expect(calls).toEqual(["flush", "pull"]);
    sent.length = 0;

    await noteTraktWatched([{ videoId: "tt0000002:1:1", type: "series" }, { videoId: "kitsu:5:1", type: "series" }, { videoId: "tt0000001", type: "movie" }], true);
    await noteTraktWatched([{ videoId: "tt0000001", type: "movie" }], false);
    expect(sent).toEqual([
      { list: "history", ref: ep(1), extra: AT },
      { list: "history", ref: { kind: "movie", imdb: "tt0000001" }, extra: AT },
      { list: "history", remove: true, ref: { kind: "movie", imdb: "tt0000001" } },
    ]);

    sent.length = 0;
    await noteTraktLibrary({ id: "tt0000001", type: "movie" }, true);
    expect(sent).toEqual([]);
    set({ ...link, watchlist: true });
    await noteTraktLibrary({ id: "tt0000001", type: "movie" }, true);
    await noteTraktLibrary({ id: "kitsu:5", type: "series" }, true);
    await noteTraktLibrary({ id: "tt0000002", type: "series" }, false);
    expect(sent).toEqual([
      { list: "watchlist", ref: { kind: "movie", imdb: "tt0000001" } },
      { list: "watchlist", remove: true, ref: { kind: "show", imdb: "tt0000002" } },
    ]);

    const r = syncDeps(link);
    await rateTrakt({ id: "tt0000001", type: "movie" }, 8);
    expect(traktRatings("p", r.storage)).toEqual({ tt0000001: 8 });
    await rateTrakt({ id: "tt0000001", type: "movie" }, null);
    await rateTrakt({ id: "tt0000002", type: "series" }, 0);
    await rateTrakt({ id: "tt0000002:1:1", type: "series" }, 5);
    await rateTrakt({ id: "kitsu:5", type: "series" }, 5);
    expect(traktRatings("p", r.storage)).toEqual({});
    expect(r.sent).toEqual([
      { list: "ratings", ref: { kind: "movie", imdb: "tt0000001" }, extra: { rating: 8, rated_at: "1970-01-01T00:00:00.000Z" } },
      { list: "ratings", remove: true, ref: { kind: "movie", imdb: "tt0000001" } },
    ]);
    r.set(undefined);
    await rateTrakt({ id: "tt0000003", type: "movie" }, 7);
    await noteTraktWatched([{ videoId: "tt0000001", type: "movie" }], true);
    expect(traktRatings("p", r.storage)?.tt0000003).toBeUndefined();
    expect(pendingTraktOps("p", r.storage)).toEqual([]);

    let saved: TraktLink | undefined;
    await setTraktWatchlist("p", true, { getLink: async () => link, saveLink: async (_s, l) => void (saved = l) });
    expect(saved?.watchlist).toBe(true);
    await setTraktWatchlist("p", false, { getLink: async () => ({ ...link, watchlist: true }), saveLink: async (_s, l) => void (saved = l) });
    expect(saved).toEqual(link);
  });
});
