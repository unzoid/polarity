import { isReleased } from "../format";
import type { EpisodeRating, Video } from "../types";
import { groupBy } from "./_shared";

export const MIN_RATED = 6;
export const MIN_SHARE = 0.5;
export const RATING_STEPS: readonly { min: number; label: string }[] = [
  { min: 0, label: "Bad" }, { min: 5, label: "Poor" }, { min: 6, label: "Mixed" },
  { min: 7, label: "Good" }, { min: 8, label: "Great" }, { min: 9, label: "Excellent" }, { min: 9.7, label: "Masterpiece" },
];

export interface RatingCell { video: Video; rating?: number; step?: number; released: boolean; votes?: number; }
export interface RatingRow { season: number; cells: RatingCell[]; average?: number; averageStep?: number; }
export interface RatingGrid { rows: RatingRow[]; columns: number; rated: number; released: number; }
export type GridMove = "up" | "down" | "left" | "right" | "home" | "end";
export interface TimelinePoint { x: number; rating: number; step: number; row: number; col: number; }

export function stepRange(i: number): string {
  const [s, next] = [RATING_STEPS[i], RATING_STEPS[i + 1]];
  return !next ? `${s.min}+` : s.min === 0 ? `under ${next.min}` : `${s.min}–${next.min}`;
}

export function parseRating(value: string | undefined): number | undefined {
  const trimmed = value?.trim();
  const n = trimmed ? Number(trimmed.replace(",", ".")) : NaN;
  return Number.isFinite(n) && n > 0 && n <= 10 ? n : undefined;
}

export const ratingStep = (rating: number): number =>
  RATING_STEPS.reduce((step, s, i) => (rating >= s.min ? i : step), 0);

const IMDB_EP = /^(tt\d+):(\d+):(\d+)$/;
const imdbPlace = (v: Video) => {
  const m = IMDB_EP.exec(v.id);
  return m ? `${Number(m[2])}:${Number(m[3])}` : undefined;
};
export const showImdbId = (videos: readonly Video[]): string | undefined => videos.map((v) => IMDB_EP.exec(v.id)?.[1]).find(Boolean);

export function withImdbRatings(videos: readonly Video[], imdb: readonly EpisodeRating[] | undefined): readonly Video[] {
  if (!imdb?.length) return videos;
  const byId = new Map(imdb.map((r) => [`${r.season}:${r.episode}`, r.rating]));
  let matched = false;
  const out = videos.map((v) => {
    const place = imdbPlace(v);
    const rating = place ? byId.get(place) : undefined;
    if (rating !== undefined) matched = true;
    return { ...v, rating: rating === undefined ? undefined : rating.toFixed(1) };
  });
  return matched ? out : videos;
}

const tenth = (n: number) => Math.round(n * 10) / 10;
export const imdbVotes = (imdb: readonly EpisodeRating[] | undefined): ReadonlyMap<string, number> =>
  new Map((imdb ?? []).filter((r) => r.votes).map((r) => [`${r.season}:${r.episode}`, r.votes!]));

export function ratingGrid(
  videos: readonly Video[],
  released: (v: Video) => boolean = isReleased,
  votes: ReadonlyMap<string, number> = new Map(),
): RatingGrid {
  const bySeason = groupBy(videos.filter((v) => v.season > 0), (v) => v.season);
  let [rated, out] = [0, 0];
  const rows = [...bySeason]
    .sort(([a], [b]) => a - b)
    .map(([season, list]): RatingRow => {
      const cells = [...list]
        .sort((a, b) => a.episode - b.episode)
        .map((video): RatingCell => {
          const [rating, isOut, place] = [parseRating(video.rating), released(video), imdbPlace(video)];
          if (isOut) out++;
          if (rating !== undefined) rated++;
          return { video, rating, step: rating === undefined ? undefined : ratingStep(rating), released: isOut, votes: place ? votes.get(place) : undefined };
        });
      const scores = cells.flatMap((c) => (c.rating === undefined ? [] : [c.rating]));
      const average = scores.length ? tenth(scores.reduce((a, b) => a + b, 0) / scores.length) : undefined;
      return { season, cells, average, averageStep: average === undefined ? undefined : ratingStep(average) };
    });
  return { rows, columns: Math.max(0, ...rows.map((r) => r.cells.length)), rated, released: out };
}

export const showRatingGrid = (grid: RatingGrid): boolean => grid.rated >= MIN_RATED && grid.rated >= grid.released * MIN_SHARE;
export const formatRating = (rating: number): string => tenth(rating).toFixed(1);

export function moveInGrid(
  grid: RatingGrid,
  row: number,
  col: number,
  move: GridMove,
  open: (cell: RatingCell) => boolean = (c) => c.released,
): [number, number] | null {
  const ok = (r: number, c: number) => !!grid.rows[r]?.cells[c] && open(grid.rows[r].cells[c]);
  const len = (r: number) => grid.rows[r]?.cells.length ?? 0;
  const horiz: Partial<Record<GridMove, [number, number, number]>> = {
    left: [col - 1, -1, -1], right: [col + 1, len(row), 1], home: [0, col, 1], end: [len(row) - 1, col, -1],
  };
  const h = horiz[move];
  if (h) {
    for (let c = h[0]; h[2] > 0 ? c < h[1] : c > h[1]; c += h[2]) if (ok(row, c)) return [row, c];
    return null;
  }
  const step = move === "up" ? -1 : 1;
  for (let r = row + step; r >= 0 && r < grid.rows.length; r += step) {
    let best: number | null = null;
    for (let c = 0; c < len(r); c++) if (ok(r, c) && (best === null || Math.abs(c - col) < Math.abs(best - col))) best = c;
    if (best !== null) return [r, best];
  }
  return null;
}

export function timeline(grid: RatingGrid): { points: TimelinePoint[]; seasons: { season: number; from: number; to: number }[] } {
  const points: TimelinePoint[] = [];
  const seasons: { season: number; from: number; to: number }[] = [];
  grid.rows.forEach((row, r) => {
    const from = points.length;
    row.cells.forEach((cell, c) => {
      if (cell.released && cell.rating !== undefined && cell.step !== undefined) points.push({ x: points.length, rating: cell.rating, step: cell.step, row: r, col: c });
    });
    if (points.length > from) seasons.push({ season: row.season, from, to: points.length - 1 });
  });
  return { points, seasons };
}

export const trend = (values: readonly number[], half = Math.max(2, Math.round(values.length / 20))): number[] =>
  values.map((_, i) => {
    const [lo, hi] = [Math.max(0, i - half), Math.min(values.length - 1, i + half)];
    return values.slice(lo, hi + 1).reduce((a, b) => a + b, 0) / (hi - lo + 1);
  });
