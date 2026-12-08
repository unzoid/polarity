import { describe, expect, test } from "bun:test";
import type { Download } from "../src/lib/library/downloads";
import { computeWatchStats, formatWatchDuration, HEATMAP_DAYS } from "../src/lib/library/watchStats";
import type { LibraryItem, Progress } from "../src/lib/types";

const NOW = new Date(2026, 4, 15, 18, 30, 0).getTime(); // May 15, 2026 18:30 local

function daysAgo(days: number, hour = 20, minute = 0): number {
  return new Date(2026, 4, 15 - days, hour, minute, 0).getTime();
}

function makeProgress(over: Partial<Progress> & { metaId: string; videoId?: string }): Progress {
  return {
    videoId: over.videoId ?? over.metaId,
    type: "movie",
    name: "Untitled",
    position: 3600,
    duration: 3600,
    updatedAt: daysAgo(1),
    ...over,
  };
}

function makeSaved(id: string, type: "movie" | "series" = "movie"): LibraryItem {
  return { id, type, name: `Saved ${id}`, addedAt: daysAgo(10) };
}

function makeDownload(over: Partial<Download> & { id: string }): Download {
  return {
    metaId: over.id,
    type: "movie",
    name: "Offline Film",
    quality: "1080p",
    file: `/downloads/${over.id}.mkv`,
    received: 1_500_000_000,
    total: 1_500_000_000,
    state: "done",
    addedAt: daysAgo(2),
    ...over,
  };
}

describe("computeWatchStats", () => {
  test("handles empty input gracefully with 84 zeroed heatmap days", () => {
    const stats = computeWatchStats({ now: NOW });
    expect(stats.hasActivity).toBe(false);
    expect(stats.trackedEntries).toBe(0);
    expect(stats.totalSeconds).toBe(0);
    expect(stats.moviesCompleted).toBe(0);
    expect(stats.episodesCompleted).toBe(0);
    expect(stats.showsStarted).toBe(0);
    expect(stats.savedCount).toBe(0);
    expect(stats.backlogCount).toBe(0);
    expect(stats.savedCompletionPct).toBe(0);
    expect(stats.downloadedCount).toBe(0);
    expect(stats.downloadedBytes).toBe(0);
    expect(stats.activeDaysLast30).toBe(0);
    expect(stats.activeWeeksStreak).toBe(0);
    expect(stats.longestWeeksStreak).toBe(0);
    expect(stats.currentDayStreak).toBe(0);
    expect(stats.longestDayStreak).toBe(0);
    expect(stats.topShows).toEqual([]);
    expect(stats.movieVsSeriesSplit).toEqual({ movieSeconds: 0, seriesSeconds: 0, moviePct: 0, seriesPct: 0 });
    expect(stats.heatmap).toHaveLength(HEATMAP_DAYS);
    expect(stats.heatmap.every((d) => d.count === 0 && d.level === 0)).toBe(true);
    expect(stats.heatmap[HEATMAP_DAYS - 1].dateKey).toBe("2026-05-15");
    expect(stats.heatmap[0].dateKey).toBe("2026-02-21");
  });

  test("handles corrupted, zero, negative, sentinel, and huge durations without NaN", () => {
    const history: Progress[] = [
      // Zero duration, positive position: tracked, excluded from time sum
      makeProgress({ metaId: "m1", position: 1200, duration: 0, updatedAt: daysAgo(0) }),
      // NaN / negative values
      makeProgress({ metaId: "m2", position: Number.NaN, duration: Number.NaN, updatedAt: daysAgo(1) }),
      makeProgress({ metaId: "m3", position: -50, duration: 3600, updatedAt: daysAgo(1) }),
      // Unstarted blank entry (position 0) -> ignored completely
      makeProgress({ metaId: "m4", position: 0, duration: 5400, updatedAt: daysAgo(1) }),
      // Position exceeding duration -> capped at duration (4000s)
      makeProgress({ metaId: "m5", position: 5000, duration: 4000, updatedAt: daysAgo(1) }),
      // Mark-as-watched 1s sentinel with updatedAt === 0 -> counted as completed movie, 0s time, excluded from heatmap
      makeProgress({ metaId: "m6", position: 1, duration: 1, updatedAt: 0 }),
      // Huge corrupted duration (1e12s) -> capped at 24h (86400s)
      makeProgress({ metaId: "m7", position: 1e12, duration: 1e12, updatedAt: daysAgo(2) }),
    ];

    const stats = computeWatchStats({ history, now: NOW });
    expect(Number.isNaN(stats.totalSeconds)).toBe(false);
    expect(stats.hasActivity).toBe(true);
    // m1 (pos>0, dur=0), m5 (completed), m6 (sentinel completed), m7 (completed) => 4 tracked
    expect(stats.trackedEntries).toBe(4);
    expect(stats.moviesCompleted).toBe(3); // m5, m6, m7
    expect(stats.totalSeconds).toBe(4000 + 86_400);
    // Only m1 (today), m5 (1 day ago), m7 (2 days ago) have updatedAt > 0 -> 3 heatmap items total
    const heatSum = stats.heatmap.reduce((acc, d) => acc + d.count, 0);
    expect(heatSum).toBe(3);
  });

  test("deduplicates overlapping entries across history and watching", () => {
    const older = makeProgress({
      metaId: "s1",
      videoId: "s1:1:1",
      type: "series",
      name: "Blue Hour",
      poster: "https://art.example/blue.jpg",
      position: 1200,
      duration: 3000,
      updatedAt: daysAgo(2, 10),
    });
    const newer = makeProgress({
      metaId: "s1",
      videoId: "s1:1:1",
      type: "series",
      name: "Blue Hour",
      poster: undefined,
      position: 2900,
      duration: 3000,
      updatedAt: daysAgo(1, 22),
    });

    const stats = computeWatchStats({ history: [older], watching: [newer], now: NOW });
    expect(stats.trackedEntries).toBe(1);
    expect(stats.episodesCompleted).toBe(1);
    expect(stats.totalSeconds).toBe(2900);
    // Poster preserved from older record when newer omitted it
    expect(stats.topShows[0].poster).toBe("https://art.example/blue.jpg");
    // Only counted on newer's day (1 day ago)
    const todayMinus1 = stats.heatmap[HEATMAP_DAYS - 2];
    const todayMinus2 = stats.heatmap[HEATMAP_DAYS - 3];
    expect(todayMinus1.count).toBe(1);
    expect(todayMinus2.count).toBe(0);
  });

  test("buckets local calendar days into 84-day heatmap with accurate intensity levels", () => {
    const history: Progress[] = [
      // Today: 2 items (morning and late night same local date)
      makeProgress({ metaId: "m1", updatedAt: daysAgo(0, 0, 15), position: 1800, duration: 1800 }),
      makeProgress({ metaId: "m2", updatedAt: daysAgo(0, 23, 45), position: 1800, duration: 1800 }),
      // 3 days ago: 6 items (triggers proportional scaling since maxCount > 4)
      ...Array.from({ length: 6 }, (_, i) =>
        makeProgress({ metaId: "s1", videoId: `s1:1:${i + 1}`, type: "series", name: "Show", updatedAt: daysAgo(3, 12 + i) }),
      ),
      // 83 days ago (first cell in heatmap): 1 item
      makeProgress({ metaId: "m3", updatedAt: daysAgo(83, 15) }),
      // 84 days ago (just outside 84-day heatmap): still counted in totals, not heatmap
      makeProgress({ metaId: "m4", updatedAt: daysAgo(84, 15) }),
    ];

    const stats = computeWatchStats({ history, now: NOW });
    expect(stats.heatmap).toHaveLength(84);
    expect(stats.heatmap[83].count).toBe(2); // today
    expect(stats.heatmap[83].level).toBe(2); // ceil(2/6 * 4) = 2
    expect(stats.heatmap[80].count).toBe(6); // 3 days ago
    expect(stats.heatmap[80].level).toBe(4); // max
    expect(stats.heatmap[0].count).toBe(1); // 83 days ago
    expect(stats.heatmap[0].level).toBe(1); // ceil(1/6 * 4) = 1
    // Total movies: m1, m2, m3, m4 = 4
    expect(stats.moviesCompleted).toBe(4);
    expect(stats.heatmap.reduce((s, d) => s + d.count, 0)).toBe(9);
  });

  test("calculates 30-day active days, weekly streaks, and day streaks accurately", () => {
    const history: Progress[] = [
      // Day streak: yesterday, 2 days ago, 3 days ago (3-day current streak even if nothing yet today)
      makeProgress({ metaId: "a1", updatedAt: daysAgo(1) }),
      makeProgress({ metaId: "a2", updatedAt: daysAgo(2) }),
      makeProgress({ metaId: "a3", updatedAt: daysAgo(3) }),
      // Week 1 (days 7..13 ago) and Week 2 (days 14..20 ago) -> 3 consecutive rolling weeks (0, 1, 2)
      makeProgress({ metaId: "w1", updatedAt: daysAgo(10) }),
      makeProgress({ metaId: "w2", updatedAt: daysAgo(17) }),
      // Gap in Week 3 (days 21..27 ago), then active in Week 4 (day 29 is still inside last 30d!)
      makeProgress({ metaId: "w4", updatedAt: daysAgo(29) }),
      // Day 30 is outside last 30 days (offsets 0..29)
      makeProgress({ metaId: "old1", updatedAt: daysAgo(30) }),
      // Older 4-day streak (days 50..53 ago)
      makeProgress({ metaId: "s1", updatedAt: daysAgo(50) }),
      makeProgress({ metaId: "s2", updatedAt: daysAgo(51) }),
      makeProgress({ metaId: "s3", updatedAt: daysAgo(52) }),
      makeProgress({ metaId: "s4", updatedAt: daysAgo(53) }),
    ];

    const stats = computeWatchStats({ history, now: NOW });
    expect(stats.activeDaysLast30).toBe(6); // days 1, 2, 3, 10, 17, 29
    expect(stats.activeWeeksStreak).toBe(3); // weeks 0, 1, 2
    expect(stats.longestWeeksStreak).toBe(3);
    expect(stats.currentDayStreak).toBe(3); // days 1, 2, 3
    expect(stats.longestDayStreak).toBe(4); // days 50..53
  });

  test("ranks top 6 shows by watch time then completed episodes, and computes movie/series split", () => {
    const history: Progress[] = [
      // 2 movies = 4h total (14400s)
      makeProgress({ metaId: "mv1", type: "movie", name: "Film One", position: 7200, duration: 7200 }),
      makeProgress({ metaId: "mv2", type: "movie", name: "Film Two", position: 7200, duration: 7200 }),
      // 7 distinct series to test top-6 limit and ranking tiebreakers
      // Show A: 3 episodes, 9000s
      ...Array.from({ length: 3 }, (_, i) =>
        makeProgress({ metaId: "shA", videoId: `shA:1:${i + 1}`, type: "series", name: "Show Alpha", poster: "pA", position: 3000, duration: 3000 }),
      ),
      // Show B: 3 episodes, 12000s (beats Show A on watch time)
      ...Array.from({ length: 3 }, (_, i) =>
        makeProgress({ metaId: "shB", videoId: `shB:1:${i + 1}`, type: "series", name: "Show Beta", poster: "pB", position: 4000, duration: 4000 }),
      ),
      // Show C: 5 episodes, 5000s (most episodes, least time of the three)
      ...Array.from({ length: 5 }, (_, i) =>
        makeProgress({ metaId: "shC", videoId: `shC:1:${i + 1}`, type: "series", name: "Show Gamma", poster: "pC", position: 1000, duration: 1000 }),
      ),
      // Show D, E, F, G: 1 completed ep each with varying durations
      makeProgress({ metaId: "shD", videoId: "shD:1:1", type: "series", name: "Show Delta", position: 3600, duration: 3600 }),
      makeProgress({ metaId: "shE", videoId: "shE:1:1", type: "series", name: "Show Epsilon", position: 2400, duration: 2400 }),
      makeProgress({ metaId: "shF", videoId: "shF:1:1", type: "series", name: "Show Zeta", position: 1800, duration: 1800 }),
      makeProgress({ metaId: "shG", videoId: "shG:1:1", type: "series", name: "Show Eta", position: 600, duration: 600 }),
    ];

    const stats = computeWatchStats({ history, now: NOW });
    expect(stats.showsStarted).toBe(7);
    expect(stats.episodesCompleted).toBe(15);
    expect(stats.topShows).toHaveLength(6);
    expect(stats.topShows.map((s) => s.metaId)).toEqual(["shB", "shA", "shC", "shD", "shE", "shF"]);
    expect(stats.topShows[0]).toMatchObject({ metaId: "shB", name: "Show Beta", episodes: 3, episodesWatched: 3, seconds: 12_000, poster: "pB" });
    expect(stats.topShows[2]).toMatchObject({ metaId: "shC", episodes: 5, seconds: 5000 });

    // Movie seconds = 14400; Series seconds = 9000 + 12000 + 5000 + 3600 + 2400 + 1800 + 600 = 34400
    // Total = 48800; Movie % = round(14400/48800 * 100) = 30; Series % = 70
    expect(stats.movieVsSeriesSplit).toEqual({
      movieSeconds: 14_400,
      seriesSeconds: 34_400,
      moviePct: 30,
      seriesPct: 70,
    });
  });

  test("computes saved backlog ratio and offline downloads footprint", () => {
    const history: Progress[] = [
      makeProgress({ metaId: "mv1", type: "movie", position: 5400, duration: 5400 }),
      makeProgress({ metaId: "sh1", videoId: "sh1:1:1", type: "series", name: "Kingsbridge", position: 3000, duration: 3000 }),
    ];
    const saved: LibraryItem[] = [
      makeSaved("mv1", "movie"), // completed
      makeSaved("sh1", "series"), // completed episode
      makeSaved("mv2", "movie"), // backlog
      makeSaved("mv3", "movie"), // backlog
      makeSaved("mv2", "movie"), // duplicate id ignored
    ];
    const downloads: Download[] = [
      makeDownload({ id: "d1", state: "done", total: 2_000_000_000 }),
      makeDownload({ id: "d2", state: "done", total: undefined, received: 500_000_000 }),
      makeDownload({ id: "d3", state: "downloading", total: 4_000_000_000, received: 1_000_000_000 }),
      makeDownload({ id: "d4", state: "failed", total: 1_000_000_000, received: 0 }),
    ];

    const stats = computeWatchStats({ history, saved, downloads, now: NOW });
    expect(stats.savedCount).toBe(4);
    expect(stats.savedCompletedCount).toBe(2);
    expect(stats.backlogCount).toBe(2);
    expect(stats.savedCompletionPct).toBe(50);
    expect(stats.downloadedCount).toBe(2);
    expect(stats.downloadedBytes).toBe(2_500_000_000);
  });
});

describe("watch insights", () => {
  test("lays watch time back over the hours it happened, and counts a late night to the evening it started", () => {
    const history: Progress[] = [
      // A 2h film stopped at 1:30am on Saturday May 9: Friday 11:30pm to Saturday 1:30am.
      makeProgress({ metaId: "late", position: 7200, duration: 7200, updatedAt: daysAgo(6, 1, 30) }),
      // A 1h episode stopped at 9pm on Wednesday May 13.
      makeProgress({ metaId: "ev", videoId: "ev:1:1", type: "series", position: 3600, duration: 3600, updatedAt: daysAgo(2, 21, 0) }),
    ];
    const { rhythm } = computeWatchStats({ history, now: NOW });
    expect([rhythm.grid[5][23], rhythm.grid[6][0], rhythm.grid[6][1], rhythm.grid[3][20]]).toEqual([1800, 3600, 1800, 3600]);
    expect(rhythm.totalSeconds).toBe(10_800);
    expect(rhythm.dayparts.late).toBeCloseTo(2 / 3);
    expect(rhythm.dayparts.evening).toBeCloseTo(1 / 3);
    expect(rhythm.dayparts.morning + rhythm.dayparts.afternoon).toBe(0);
    expect(rhythm.topWeekday).toBe(5);
    expect(rhythm.topWeekdayShare).toBeCloseTo(2 / 3);
  });

  test("tells shows that were tried from shows that kept going, and finds the longest run in one day", () => {
    const history: Progress[] = [
      ...[1, 2, 3, 4].map((e) =>
        makeProgress({ metaId: "K", videoId: `K:1:${e}`, type: "series", name: "Kept", position: 1500, duration: 1500, updatedAt: daysAgo(3, 19 + e) }),
      ),
      makeProgress({ metaId: "K", videoId: "K:1:5", type: "series", name: "Kept", season: 1, episode: 5, position: 1500, duration: 1500, updatedAt: daysAgo(1) }),
      makeProgress({ metaId: "T", videoId: "T:1:1", type: "series", name: "Tried", position: 900, duration: 2400, updatedAt: daysAgo(20) }),
      // Twenty seconds in is a peek, not a start.
      makeProgress({ metaId: "P", videoId: "P:1:1", type: "series", name: "Peek", position: 20, duration: 2400, updatedAt: daysAgo(5) }),
    ];
    const { showHabits, topShows } = computeWatchStats({ history, now: NOW });
    expect(showHabits).toMatchObject({ started: 2, keptGoing: 1 });
    expect(showHabits.longestRun).toMatchObject({ metaId: "K", episodes: 4, seconds: 6000, dateKey: "2026-05-12" });
    expect(topShows[0]).toMatchObject({ metaId: "K", episodesWatched: 5, lastSeason: 1, lastEpisode: 5, lastWatchedAt: daysAgo(1) });
  });

  test("follows each movie to where it was left: finished, stopped, or still being watched", () => {
    const history: Progress[] = [
      makeProgress({ metaId: "f1", name: "Finished", position: 6000, duration: 6000, updatedAt: daysAgo(30) }),
      makeProgress({ metaId: "s1", name: "Stopped Early", position: 1200, duration: 6000, updatedAt: daysAgo(40) }),
      makeProgress({ metaId: "s2", name: "Stopped Halfway", position: 3000, duration: 6000, updatedAt: daysAgo(20) }),
      makeProgress({ metaId: "w1", name: "Watching", position: 600, duration: 6000, updatedAt: daysAgo(2) }),
      makeProgress({ metaId: "pk", name: "Peek", position: 30, duration: 6000, updatedAt: daysAgo(1) }),
    ];
    const { movieHabits } = computeWatchStats({ history, now: NOW });
    expect(movieHabits).toMatchObject({ finished: 1, stopped: 2, watching: 1, medianStopSeconds: 2100 });
    expect(movieHabits.movies.map((m) => m.metaId)).toEqual(["w1", "s2", "f1", "s1"]);
    expect(movieHabits.movies[1]).toMatchObject({ state: "stopped", fraction: 0.5, position: 3000 });
  });

  test("lists My List titles nothing has been watched of, longest waiting first, and paces watching per week", () => {
    const saved: LibraryItem[] = [
      { id: "a", type: "movie", name: "Newer", addedAt: daysAgo(3) },
      { id: "b", type: "series", name: "Older", addedAt: daysAgo(90) },
      { id: "c", type: "movie", name: "Started", addedAt: daysAgo(50) },
    ];
    const history: Progress[] = [
      makeProgress({ metaId: "c", position: 600, duration: 6000, updatedAt: daysAgo(27) }),
      makeProgress({ metaId: "x", position: 3600, duration: 3600, updatedAt: daysAgo(0, 12) }),
    ];
    const stats = computeWatchStats({ history, saved, now: NOW });
    expect(stats.waiting.map((w) => w.id)).toEqual(["b", "a"]);
    expect(stats.firstWatchedAt).toBe(daysAgo(27));
    // 28 days since the first dated watch is 4 weeks: 70 minutes over 4 weeks.
    expect(stats.averageWeekSeconds).toBe(4200 / 4);
    expect(stats.weeks).toHaveLength(12);
    expect(stats.weeks[11]).toMatchObject({ label: "May 9–15", seconds: 3600, count: 1 });
    expect(stats.weeks[8].seconds).toBe(600);
    expect(computeWatchStats({ history: history.slice(1), now: NOW }).averageWeekSeconds).toBe(0);
  });
});

describe("formatWatchDuration", () => {
  test("formats edge cases and standard durations cleanly", () => {
    expect(formatWatchDuration(0)).toBe("0m");
    expect(formatWatchDuration(-100)).toBe("0m");
    expect(formatWatchDuration(Number.NaN)).toBe("0m");
    expect(formatWatchDuration(20)).toBe("<1m");
    expect(formatWatchDuration(60)).toBe("1m");
    expect(formatWatchDuration(45 * 60)).toBe("45m");
    expect(formatWatchDuration(3600)).toBe("1h");
    expect(formatWatchDuration(42 * 3600 + 15 * 60)).toBe("42h 15m");
  });
});
