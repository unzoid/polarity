import { expect, test } from "bun:test";
import {
  formatRating, MIN_RATED, moveInGrid, parseRating, RATING_STEPS, ratingGrid,
  ratingStep, imdbVotes, showImdbId, timeline, trend, showRatingGrid, withImdbRatings,
} from "../src/lib/library/episodeRatings";
import type { Video } from "../src/lib/types";

const ep = (season: number, episode: number, rating?: string, released?: string): Video => ({
  id: `tt0000000:${season}:${episode}`, title: `Episode ${episode}`, season, episode, rating, released,
});
const out = () => true;

test("parseRating, ratingStep, and formatRating", () => {
  expect(["8.4", " 7 ", "6,5", undefined, "", "0", "N/A", "11"].map(parseRating))
    .toEqual([8.4, 7, 6.5, undefined, undefined, undefined, undefined, undefined]);
  expect([1, 4.99, 5, 7.9, 8, 9.6, 9.7, 10].map(ratingStep)).toEqual([0, 0, 1, 3, 4, 5, 6, RATING_STEPS.length - 1]);
  for (let i = 1; i < RATING_STEPS.length; i++) expect(RATING_STEPS[i].min).toBeGreaterThan(RATING_STEPS[i - 1].min);
  expect([formatRating(8), formatRating(7.75)]).toEqual(["8.0", "7.8"]);
});

test("ratingGrid orders seasons/episodes, skips specials, computes averages, votes, dates, and thresholds", () => {
  const grid = ratingGrid([ep(2, 2, "9.0"), ep(1, 2, "8.0"), ep(0, 1, "9.9"), ep(1, 1, "7.0"), ep(2, 1, "8.5"), ep(1, 3), ep(2, 3, "7.75")], out);
  expect(grid.rows.map((r) => r.season)).toEqual([1, 2]);
  expect(grid.rows[0].cells.map((c) => c.video.episode)).toEqual([1, 2, 3]);
  expect(grid.rows[0].cells.map((c) => c.rating)).toEqual([7, 8, undefined]);
  expect([grid.rows[0].average, grid.rows[0].averageStep, grid.rows[1].average]).toEqual([7.5, ratingStep(7.5), 8.4]);
  expect([grid.columns, grid.rated, grid.released]).toEqual([3, 5, 6]);

  const unrated = ratingGrid([ep(1, 1), ep(1, 2)], out);
  expect([unrated.rows[0].average, unrated.rows[0].averageStep]).toEqual([undefined, undefined]);

  const rated = (n: number) => Array.from({ length: n }, (_, i) => ep(1, i + 1, "8"));
  expect(showRatingGrid(ratingGrid(rated(MIN_RATED - 1), out))).toBe(false);
  expect(showRatingGrid(ratingGrid(rated(MIN_RATED), out))).toBe(true);
  const sparse = [...rated(6), ...Array.from({ length: 14 }, (_, i) => ep(2, i + 1))];
  expect(showRatingGrid(ratingGrid(sparse, out))).toBe(false);
  expect(showRatingGrid(ratingGrid(sparse, (v) => v.season === 1))).toBe(true);
  expect(showRatingGrid(ratingGrid([], out))).toBe(false);

  expect(ratingGrid([ep(1, 1, "8", "2000-01-01T00:00:00Z"), ep(1, 2, undefined, "2999-01-01T00:00:00Z")]).rows[0].cells.map((c) => c.released)).toEqual([true, false]);

  const longVideos: Video[] = [];
  for (let s = 1; s <= 24; s++) for (let e = 1; e <= (s === 7 ? 60 : 22); e++) longVideos.push(ep(s, e, "7.9"));
  const longGrid = ratingGrid(longVideos, out);
  expect([longGrid.rows.length, longGrid.columns, showRatingGrid(longGrid)]).toEqual([24, 60, true]);

  const votes = imdbVotes([{ season: 1, episode: 2, rating: 8, votes: 1234 }]);
  expect(ratingGrid([ep(1, 1, "7"), ep(1, 2, "8")], out, votes).rows[0].cells.map((c) => c.votes)).toEqual([undefined, 1234]);
});

test("moveInGrid, withImdbRatings, timeline, and trend", () => {
  const nav = ratingGrid(
    [ep(1, 1, "8"), ep(1, 2, "8"), ep(1, 3, "8"), ep(1, 4, "8"), ep(2, 1, "8"), ep(2, 2, "8"), ep(3, 1, "8"), ep(3, 2), ep(3, 3, "8")],
    (v) => !(v.season === 3 && v.episode === 2),
  );
  for (const [r, c, dir, exp] of [
    [0, 0, "right", [0, 1]], [0, 0, "left", null], [0, 3, "right", null], [0, 1, "end", [0, 3]],
    [0, 3, "home", [0, 0]], [0, 3, "down", [1, 1]], [2, 0, "right", [2, 2]], [2, 2, "up", [1, 1]], [2, 0, "down", null],
  ] as [number, number, Parameters<typeof moveInGrid>[3], [number, number] | null][]) {
    expect(moveInGrid(nav, r, c, dir)).toEqual(exp);
  }

  const videos = [ep(1, 1, "7.7"), ep(1, 2, "7.6"), ep(2, 1, "7.5")];
  expect(showImdbId(videos)).toBe("tt0000000");
  expect(withImdbRatings(videos, [{ season: 1, episode: 1, rating: 9.1 }, { season: 2, episode: 1, rating: 8.64 }]).map((v) => v.rating)).toEqual(["9.1", undefined, "8.6"]);
  const single = [ep(1, 1, "7.7")];
  expect(withImdbRatings(single, undefined)).toBe(single);
  expect(withImdbRatings(single, [])).toBe(single);
  expect(withImdbRatings(single, [{ season: 5, episode: 9, rating: 9 }])).toBe(single);
  expect(showImdbId([{ ...single[0], id: "kitsu:1:1" }])).toBeUndefined();

  const tl = timeline(ratingGrid([ep(1, 1, "7.1"), ep(1, 2), ep(1, 3, "8.0"), ep(2, 1, "9.0"), ep(2, 2, "8.0", "2999-01-01T00:00:00Z")], out));
  expect(tl.points.map((p) => p.rating)).toEqual([7.1, 8, 9, 8]);
  expect(tl.points.map((p) => p.x)).toEqual([0, 1, 2, 3]);
  expect(tl.seasons).toEqual([{ season: 1, from: 0, to: 1 }, { season: 2, from: 2, to: 3 }]);
  expect(trend([1, 2, 3, 4, 5], 1)).toEqual([1.5, 2, 3, 4, 4.5]);
  expect(trend([])).toEqual([]);
});
