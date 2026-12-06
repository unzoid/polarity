import "./storageStub";
import { afterEach, describe, expect, spyOn, test } from "bun:test";
import type { EpisodeFlags } from "../src/lib/anime";
import {
  buildRestoreRows,
  clearEpisodeBatchUndo,
  computeBingeEstimate,
  episodesUpTo,
  formatBingeMinutes,
  formatMarkUpToLabel,
  getEpisodeBatchUndo,
  parseRuntimeMinutes,
  rememberEpisodeBatchUndo,
  undoLastEpisodeBatch,
} from "../src/lib/anime/bingePlan";
import { api } from "../src/lib/api";
import { pendingSimklOps, simklQueueKey } from "../src/lib/simkl/queue";
import { setSimklSpace, setSimklSyncDeps } from "../src/lib/simkl/simklSync";
import { pendingTraktOps, traktQueueKey } from "../src/lib/trakt/queue";
import { setTraktSpace, setTraktSyncDeps } from "../src/lib/trakt/traktSync";
import type { Meta, Progress, Video } from "../src/lib/types";

function memoryStorage() {
  const m = new Map<string, string>();
  return {
    getItem: (k: string) => m.get(k) ?? null,
    setItem: (k: string, v: string) => void m.set(k, v),
    removeItem: (k: string) => void m.delete(k),
  };
}

const makeVideos = (count: number, unreleasedIndices: number[] = []): Video[] =>
  Array.from({ length: count }, (_, i) => ({
    id: `tt9901200:1:${i + 1}`,
    season: 1,
    episode: i + 1,
    title: `Chapter ${i + 1}`,
    released: unreleasedIndices.includes(i) ? "2099-01-01T00:00:00.000Z" : "2020-01-01T00:00:00.000Z",
  }));

const makeProgress = (videoId: string, position: number, duration: number, updatedAt = 100): Progress => ({
  metaId: "tt9901200",
  videoId,
  type: "series",
  name: "Lanternfield Chronicle",
  position,
  duration,
  updatedAt,
});

afterEach(() => {
  clearEpisodeBatchUndo();
});

describe("parseRuntimeMinutes", () => {
  test("parses common anime and TV runtime strings", () => {
    expect(parseRuntimeMinutes("24m")).toBe(24);
    expect(parseRuntimeMinutes("24 min")).toBe(24);
    expect(parseRuntimeMinutes("1h 30m")).toBe(90);
    expect(parseRuntimeMinutes("1 hr 20 min")).toBe(80);
    expect(parseRuntimeMinutes("2h")).toBe(120);
    expect(parseRuntimeMinutes("45")).toBe(45);
    expect(parseRuntimeMinutes("")).toBe(0);
    expect(parseRuntimeMinutes(undefined)).toBe(0);
    expect(parseRuntimeMinutes("unknown")).toBe(0);
  });
});

describe("formatBingeMinutes", () => {
  test("formats minutes, hours+minutes, and days+hours compactly", () => {
    expect(formatBingeMinutes(0)).toBe("0m");
    expect(formatBingeMinutes(-10)).toBe("0m");
    expect(formatBingeMinutes(45)).toBe("45m");
    expect(formatBingeMinutes(60)).toBe("1h");
    expect(formatBingeMinutes(336)).toBe("5h 36m");
    expect(formatBingeMinutes(1440)).toBe("1d");
    expect(formatBingeMinutes(52 * 60)).toBe("2d 4h");
    expect(formatBingeMinutes(24 * 60 + 50)).toBe("1d 1h");
  });
});

describe("computeBingeEstimate", () => {
  test("computes remaining episodes and minutes with partial progress deduction and unreleased skipping", () => {
    const episodes = makeVideos(6, [5]); // ep 6 is unreleased
    const progress = new Map<string, Progress>([
      ["tt9901200:1:1", makeProgress("tt9901200:1:1", 1400, 1440)], // watched (>= 92%)
      ["tt9901200:1:2", makeProgress("tt9901200:1:2", 720, 1440)], // 12m watched, 12m remaining
    ]);

    const est = computeBingeEstimate(episodes, progress, {
      minutesPerEpisode: 24,
      hideFiller: false,
      watchedThreshold: 0.92,
    });

    // Playable: 1..5 (5 total). Ep 1 watched. Remaining: Ep 2 (12m) + Ep 3,4,5 (3 * 24m = 72m) = 84m.
    expect(est).toEqual({
      remainingEpisodes: 4,
      remainingMinutes: 84,
      fillerSkippedCount: 0,
      fillerMinutesSaved: 0,
      totalPlayableCount: 5,
    });
  });

  test("excludes unwatched filler episodes and computes exact time saved when hideFiller is true", () => {
    const episodes = makeVideos(10);
    const progress = new Map<string, Progress>([
      ["tt9901200:1:1", makeProgress("tt9901200:1:1", 1440, 1440)], // watched canon
      ["tt9901200:1:2", makeProgress("tt9901200:1:2", 1440, 1440)], // watched filler (should NOT count as saved!)
      ["tt9901200:1:3", makeProgress("tt9901200:1:3", 600, 1440)], // in-progress canon: 14m remaining
    ]);
    const flags = new Map<number, EpisodeFlags>([
      [2, { filler: true, recap: false }],
      [4, { filler: true, recap: false }],
      [5, { filler: true, recap: false }],
      [6, { filler: true, recap: false }],
    ]);

    const withFiller = computeBingeEstimate(episodes, progress, {
      minutesPerEpisode: 24,
      hideFiller: false,
      flagFor: (v) => flags.get(v.episode),
      watchedThreshold: 0.92,
    });
    // Remaining: Ep 3 (14m) + Ep 4..10 (7 * 24m = 168m) = 182m across 8 eps
    expect(withFiller.remainingEpisodes).toBe(8);
    expect(withFiller.remainingMinutes).toBe(182);
    expect(withFiller.fillerSkippedCount).toBe(0);
    expect(withFiller.fillerMinutesSaved).toBe(0);

    const canonOnly = computeBingeEstimate(episodes, progress, {
      minutesPerEpisode: 24,
      hideFiller: true,
      flagFor: (v) => flags.get(v.episode),
      watchedThreshold: 0.92,
    });
    // Skips unwatched filler Ep 4, 5, 6 (3 * 24m = 72m saved); Ep 2 was already watched so not counted.
    // Remaining canon: Ep 3 (14m) + Ep 7,8,9,10 (4 * 24m = 96m) = 110m across 5 eps.
    expect(canonOnly.remainingEpisodes).toBe(5);
    expect(canonOnly.remainingMinutes).toBe(110);
    expect(canonOnly.fillerSkippedCount).toBe(3);
    expect(canonOnly.fillerMinutesSaved).toBe(72);
  });

  test("returns zero minutes when minutesPerEpisode is 0 while preserving episode counts", () => {
    const episodes = makeVideos(4);
    const est = computeBingeEstimate(episodes, new Map(), {
      minutesPerEpisode: 0,
      hideFiller: false,
    });
    expect(est.remainingEpisodes).toBe(4);
    expect(est.remainingMinutes).toBe(0);
  });
});

describe("episodesUpTo and Undo snapshots", () => {
  test("selects chronological unwatched playable episodes up to target and captures exact prior snapshots", () => {
    const episodes = makeVideos(8, [2]); // ep 3 is unreleased
    const p1 = makeProgress("tt9901200:1:1", 1400, 1440, 10); // watched
    const p2 = makeProgress("tt9901200:1:2", 520, 1440, 20); // in-progress
    const progress = new Map<string, Progress>([
      [p1.videoId, p1],
      [p2.videoId, p2],
    ]);

    const res = episodesUpTo(episodes, "tt9901200:1:5", progress, { watchedThreshold: 0.92 });
    expect(res.hasEarlierUnwatched).toBe(true);
    expect(res.firstSliceNumber).toBe(1);
    expect(res.targetNumber).toBe(5);
    // Ep 1 is watched, Ep 3 is unreleased -> picks Ep 2, 4, 5 in chronological order
    expect(res.episodes.map((v) => v.episode)).toEqual([2, 4, 5]);
    expect(res.snapshots[0]!.prior).toEqual(p2);
    expect(res.snapshots[0]!.prior).not.toBe(p2); // defensive clone
    expect(res.snapshots[1]!.prior).toBeNull();
    expect(res.snapshots[2]!.prior).toBeNull();
  });

  test("hasEarlierUnwatched is false on first episode or when all earlier episodes are watched", () => {
    const episodes = makeVideos(4);
    const first = episodesUpTo(episodes, "tt9901200:1:1", new Map(), { watchedThreshold: 0.92 });
    expect(first.hasEarlierUnwatched).toBe(false);
    expect(first.episodes.map((v) => v.episode)).toEqual([1]);

    const progress = new Map<string, Progress>([
      ["tt9901200:1:1", makeProgress("tt9901200:1:1", 1440, 1440)],
      ["tt9901200:1:2", makeProgress("tt9901200:1:2", 1440, 1440)],
    ]);
    const third = episodesUpTo(episodes, "tt9901200:1:3", progress, { watchedThreshold: 0.92 });
    expect(third.hasEarlierUnwatched).toBe(false);
    expect(third.episodes.map((v) => v.episode)).toEqual([3]);
  });

  test("respects continuous episode numbers map and formats menu label cleanly", () => {
    const episodes = makeVideos(5);
    const numbers = new Map(episodes.map((v, i) => [v.id, 101 + i]));
    const res = episodesUpTo(episodes, episodes[3]!.id, new Map(), { numbers, watchedThreshold: 0.92 });
    expect(res.firstSliceNumber).toBe(101);
    expect(res.targetNumber).toBe(104);
    expect(formatMarkUpToLabel(res.firstSliceNumber, res.targetNumber)).toBe("Mark Ep 101–104 as Watched");
    expect(formatMarkUpToLabel(1, 42)).toBe("Mark Ep 1–42 as Watched");
    expect(formatMarkUpToLabel(5, 5)).toBe("Mark up to Ep 5 as Watched");
  });

  test("undoLastEpisodeBatch restores exact prior progress, notifies Trakt/Simkl unwatched, and clears only on explicit dismiss or undo", async () => {
    const episodes = makeVideos(4);
    const meta: Meta = {
      id: "tt9901200",
      type: "series",
      name: "Lanternfield Chronicle",
      runtime: "24 min",
      videos: episodes,
    };
    const p2 = makeProgress("tt9901200:1:2", 615, 1440, 999);
    const progress = new Map<string, Progress>([[p2.videoId, p2]]);

    const plan = episodesUpTo(episodes, "tt9901200:1:3", progress, { watchedThreshold: 0.92 });
    const restoreRows = buildRestoreRows(meta, plan.snapshots);
    expect(restoreRows).toHaveLength(3);
    expect(restoreRows[0]!.videoId).toBe("tt9901200:1:1");
    expect(restoreRows[0]!.position).toBe(0);
    expect(restoreRows[0]!.duration).toBe(1440);
    expect(restoreRows[1]).toEqual(p2);
    expect(restoreRows[2]!.videoId).toBe("tt9901200:1:3");
    expect(restoreRows[2]!.position).toBe(0);

    const saved: Progress[][] = [];
    const saveSpy = spyOn(api, "saveProgressMany").mockImplementation(async (rows) => {
      saved.push(rows);
    });

    const traktStorage = memoryStorage();
    const simklStorage = memoryStorage();
    const traktSent: unknown[] = [];
    const simklSent: unknown[] = [];
    const traktLink = { access: "tok", refresh: "ref", expiresAt: Number.MAX_SAFE_INTEGER, user: "u" };
    const simklLink = { access: "tok", user: "u" };
    setTraktSyncDeps({
      storage: traktStorage,
      getLink: async () => traktLink,
      liveLink: async () => traktLink,
      flush: async (space) => {
        traktSent.push(...pendingTraktOps(space, traktStorage));
        traktStorage.removeItem(traktQueueKey(space));
        return "done";
      },
      pull: async () => null,
      now: () => 1_000_000,
    });
    setTraktSpace("p");
    setSimklSyncDeps({
      storage: simklStorage,
      getLink: async () => simklLink,
      liveLink: async () => simklLink,
      flush: async (space) => {
        simklSent.push(...pendingSimklOps(space, simklStorage));
        simklStorage.removeItem(simklQueueKey(space));
        return "done";
      },
      pull: async () => null,
      now: () => 1_000_000,
    });
    setSimklSpace("p");

    try {
      const t0 = 1_000_000;
      rememberEpisodeBatchUndo(
        {
          metaId: meta.id,
          metaName: meta.name,
          count: 3,
          targetEpisodeNumber: 3,
          restoreRows,
        },
        t0,
      );
      expect(getEpisodeBatchUndo()?.count).toBe(3);

      const undone = await undoLastEpisodeBatch();
      expect(undone?.count).toBe(3);
      expect(getEpisodeBatchUndo()).toBeNull();
      expect(saveSpy).toHaveBeenCalledTimes(1);
      expect(saved[0]).toEqual(restoreRows);

      // Wait for fire-and-forget tracker notifications to enqueue and flush
      await new Promise((r) => setTimeout(r, 0));
      expect(traktSent).toEqual([
        { list: "history", remove: true, ref: { kind: "episode", imdb: "tt9901200", season: 1, number: 1 } },
        { list: "history", remove: true, ref: { kind: "episode", imdb: "tt9901200", season: 1, number: 2 } },
        { list: "history", remove: true, ref: { kind: "episode", imdb: "tt9901200", season: 1, number: 3 } },
      ]);
      expect(simklSent).toEqual([
        { list: "history", remove: true, ref: { kind: "episode", ids: { imdb: "tt9901200" }, season: 1, number: 1 } },
        { list: "history", remove: true, ref: { kind: "episode", ids: { imdb: "tt9901200" }, season: 1, number: 2 } },
        { list: "history", remove: true, ref: { kind: "episode", ids: { imdb: "tt9901200" }, season: 1, number: 3 } },
      ]);

      // Explicit toast dismissal clears pending undo so undoLastEpisodeBatch becomes a no-op
      rememberEpisodeBatchUndo(
        {
          metaId: meta.id,
          metaName: meta.name,
          count: 3,
          targetEpisodeNumber: 3,
          restoreRows,
        },
        t0,
      );
      clearEpisodeBatchUndo();
      expect(getEpisodeBatchUndo()).toBeNull();
      expect(await undoLastEpisodeBatch()).toBeNull();
      expect(saveSpy).toHaveBeenCalledTimes(1);
    } finally {
      setTraktSyncDeps(undefined);
      setSimklSyncDeps(undefined);
      saveSpy.mockRestore();
    }
  });
});
