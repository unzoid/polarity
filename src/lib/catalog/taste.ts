import { type QueryClient, useQueryClient } from "@tanstack/react-query";
import { useMemo } from "react";
import { storeLocal } from "../errors";
import { useHiddenIds } from "../library/hiddenTitles";
import { isWatched } from "../library/watched";
import { useLibrary, useWatchHistory } from "../net/queries";
import { isRecord, storedJson } from "../parse";
import type { ContentType, LibraryItem, Meta, MetaPreview, Progress } from "../types";

export interface TasteProfile {
  /** Normalized genre affinity (-1..+1): positive for genres you watch/save, negative for hidden titles. */
  genres: ReadonlyMap<string, number>;
  /** Subtle preference between movies and series (-0.25..+0.25). */
  typeBias: Record<ContentType, number>;
  /** Number of titles with known genres that informed this profile (0 = cold start). */
  sampleSize: number;
  /** Smooth cold-start ramp `sampleSize / (sampleSize + 5)` in [0, 1). */
  confidence: number;
}

export const EMPTY_TASTE: TasteProfile = {
  genres: new Map(),
  typeBias: { movie: 0, series: 0 },
  sampleSize: 0,
  confidence: 0,
};

/**
 * Ephemeral 4-axis session intent (Netflix #588): captures what the user is leaning toward
 * right now without mutating long-term taste, blended ~35% into live rankings.
 */
export interface SessionIntent {
  /** "continue" when returning to started shows, "discover" when browsing fresh catalogs. */
  mode?: "continue" | "discover";
  /** Genre recently opened or searched in this session. */
  genre?: string;
  /** Movie vs. series leaning in this session. */
  mediaType?: ContentType;
  /** Preferred release decade/era (e.g. [1990, 1999]). */
  era?: [number, number];
}

const DAY_MS = 86_400_000;
/** Wall-clock half-life for watch history decay (45 days, Netflix #561/#582). */
const HISTORY_HALF_LIFE_DAYS = 45;
/** Grace window for <15% starts before counting them as stale abandonments (14 days). */
const ABANDON_GRACE_DAYS = 14;
const IMPRESSION_KEY = "polar.taste.impressions";
const IMPRESSION_MAX = 200;
const IMPRESSION_HALF_LIFE_DAYS = 21;

const GENRE_NORM_CACHE = new Map<string, string>();
function normGenre(g: string): string {
  const cached = GENRE_NORM_CACHE.get(g);
  if (cached !== undefined) return cached;
  const norm = g.trim().toLowerCase();
  if (GENRE_NORM_CACHE.size < 256) GENRE_NORM_CACHE.set(g, norm);
  return norm;
}

const RELEASE_YEAR_RE = /\b(19\d{2}|20\d{2})\b/;
function parseReleaseYear(releaseInfo: string | undefined): number {
  if (!releaseInfo) return Number.NaN;
  // Fast path: 99% of releaseInfo starts with a 4-digit year ("2024", "2020-2024").
  if (releaseInfo.length >= 4) {
    const c0 = releaseInfo.charCodeAt(0);
    const c1 = releaseInfo.charCodeAt(1);
    const c2 = releaseInfo.charCodeAt(2);
    const c3 = releaseInfo.charCodeAt(3);
    if (
      ((c0 === 49 && c1 === 57) || (c0 === 50 && c1 === 48)) &&
      c2 >= 48 &&
      c2 <= 57 &&
      c3 >= 48 &&
      c3 <= 57 &&
      (releaseInfo.length === 4 || releaseInfo.charCodeAt(4) < 48 || releaseInfo.charCodeAt(4) > 57)
    ) {
      return (c0 - 48) * 1000 + (c1 - 48) * 100 + (c2 - 48) * 10 + (c3 - 48);
    }
  }
  const m = RELEASE_YEAR_RE.exec(releaseInfo);
  return m ? Number(m[1]) : Number.NaN;
}

function wallClockDecay(updatedAt: number, now: number, halfLifeDays: number, floor: number): number {
  if (!Number.isFinite(updatedAt) || updatedAt <= 0) return 0.7;
  const ageDays = Math.max(0, (now - updatedAt) / DAY_MS);
  return Math.max(floor, Math.pow(0.5, ageDays / halfLifeDays));
}

/**
 * Pure local taste model built from watch history, library saves, hidden titles, and any known genres
 * for those titles (from cached metas/catalogs). Zero network calls, fully deterministic.
 *
 * Uses wall-clock exponential decay (45-day half-life), a 14-day grace window for <15% starts,
 * logarithmic multi-episode binge compression (`3 + ln(eps)`), and smooth cold-start confidence.
 */
export function buildTasteProfile(input: {
  history: readonly Progress[];
  library: readonly LibraryItem[];
  hidden?: ReadonlySet<string>;
  genresOf: (id: string) => readonly string[] | undefined;
  now?: number;
}): TasteProfile {
  const now = input.now ?? Date.now();
  const raw = new Map<string, number>();
  const seen = new Set<string>();
  let sampleSize = 0;
  let movieWeight = 0;
  let seriesWeight = 0;

  const addType = (type: ContentType, w: number) => {
    if (type === "movie") movieWeight += w;
    else seriesWeight += w;
  };

  // Group multi-episode progress per title so a 100-episode binge scales logarithmically (`3 + ln(eps)`).
  const byTitle = new Map<string, { latest: Progress; episodes: number; anyFinished: boolean }>();
  for (const p of input.history) {
    const finished = isWatched(p.position, p.duration);
    const cur = byTitle.get(p.metaId);
    if (!cur) {
      byTitle.set(p.metaId, { latest: p, episodes: 1, anyFinished: finished });
    } else {
      cur.episodes++;
      if (finished) cur.anyFinished = true;
      if (p.updatedAt > cur.latest.updatedAt) cur.latest = p;
    }
  }

  for (const { latest: p, episodes, anyFinished } of byTitle.values()) {
    seen.add(p.metaId);
    const decay = wallClockDecay(p.updatedAt, now, HISTORY_HALF_LIFE_DAYS, 0.25);
    const frac = p.duration > 0 ? p.position / p.duration : 0;
    const ageDays = Math.max(0, (now - p.updatedAt) / DAY_MS);

    let baseWeight: number;
    if (anyFinished || episodes > 1) {
      // Logarithmic binge compression: 1 finished watch = 3.0; 20 episodes ≈ 6.0 (never 60x a film).
      baseWeight = 3 + Math.log(Math.max(1, episodes));
    } else if (frac < 0.15) {
      // 14-day grace window for quick samples; stale <15% starts are downweighted as abandonments.
      baseWeight = ageDays <= ABANDON_GRACE_DAYS ? 0.75 : 0.2;
    } else {
      baseWeight = 2;
    }

    const w = baseWeight * decay;
    addType(p.type, w);
    const gs = input.genresOf(p.metaId);
    if (!gs?.length) continue;
    sampleSize++;
    for (let i = 0; i < gs.length; i++) {
      const k = normGenre(gs[i]);
      raw.set(k, (raw.get(k) ?? 0) + w);
    }
  }

  // Saved titles not yet in watch history: softer positive signal with wall-clock decay.
  // Deduplicate by id keeping the newest addedAt in O(N) without sorting.
  const libById = new Map<string, LibraryItem>();
  for (let i = 0; i < input.library.length; i++) {
    const l = input.library[i];
    if (seen.has(l.id)) continue;
    const prev = libById.get(l.id);
    if (!prev || l.addedAt > prev.addedAt) libById.set(l.id, l);
  }
  for (const l of libById.values()) {
    seen.add(l.id);
    const decay = wallClockDecay(l.addedAt, now, HISTORY_HALF_LIFE_DAYS * 1.5, 0.35);
    const w = 1.25 * decay;
    addType(l.type, w);
    const gs = input.genresOf(l.id);
    if (!gs?.length) continue;
    sampleSize++;
    for (let i = 0; i < gs.length; i++) {
      const k = normGenre(gs[i]);
      raw.set(k, (raw.get(k) ?? 0) + w);
    }
  }

  // Hidden titles: negative signal so dismissed genres sink naturally.
  if (input.hidden?.size) {
    for (const id of input.hidden) {
      const gs = input.genresOf(id);
      if (!gs?.length) continue;
      sampleSize++;
      for (const g of gs) {
        const k = normGenre(g);
        raw.set(k, (raw.get(k) ?? 0) - 1.75);
      }
    }
  }

  let maxAbs = 0;
  for (const v of raw.values()) maxAbs = Math.max(maxAbs, Math.abs(v));
  const genres = new Map<string, number>();
  if (maxAbs > 0) {
    for (const [k, v] of raw) genres.set(k, v / maxAbs);
  }

  const totalType = movieWeight + seriesWeight;
  const movieShare = totalType > 0 ? (movieWeight / totalType - 0.5) * 0.5 : 0;
  return {
    genres,
    typeBias: { movie: movieShare, series: -movieShare },
    sampleSize,
    confidence: sampleSize / (sampleSize + 5),
  };
}

// --- Passive impression frequency capping (Netflix #580) & Serendipity (#626) ---

export interface ImpressionEntry {
  count: number;
  lastAt: number;
}

export function loadImpressions(storage: Pick<Storage, "getItem"> | undefined = globalThis.localStorage): Map<string, ImpressionEntry> {
  const out = new Map<string, ImpressionEntry>();
  if (!storage) return out;
  const raw = storedJson(storage, IMPRESSION_KEY);
  if (!isRecord(raw)) return out;
  for (const [id, v] of Object.entries(raw)) {
    if (isRecord(v) && typeof v.count === "number" && typeof v.lastAt === "number") {
      out.set(id, { count: v.count, lastAt: v.lastAt });
    }
  }
  return out;
}

/** Record passive impressions (Hero / Pick for Me) in a bounded 200-ID LRU. */
export function recordImpressions(
  ids: readonly string[],
  now = Date.now(),
  storage: Pick<Storage, "getItem" | "setItem"> | undefined = globalThis.localStorage,
) {
  if (!ids.length) return;
  const map = loadImpressions(storage);
  for (const id of ids) {
    const prev = map.get(id);
    const decayed = prev ? prev.count * wallClockDecay(prev.lastAt, now, IMPRESSION_HALF_LIFE_DAYS, 0) : 0;
    map.set(id, { count: Math.min(20, decayed + 1), lastAt: now });
  }
  const trimmed = [...map.entries()].sort((a, b) => b[1].lastAt - a[1].lastAt).slice(0, IMPRESSION_MAX);
  if (storage) storeLocal(IMPRESSION_KEY, JSON.stringify(Object.fromEntries(trimmed)), storage);
}

/** Fatigue penalty in [0, 0.45] for titles repeatedly surfaced and ignored without being clicked. */
export function impressionPenalty(
  id: string,
  impressions?: ReadonlyMap<string, ImpressionEntry>,
  now = Date.now(),
): number {
  const entry = impressions?.get(id);
  if (!entry) return 0;
  const eff = entry.count * wallClockDecay(entry.lastAt, now, IMPRESSION_HALF_LIFE_DAYS, 0);
  if (eff < 1.5) return 0;
  return Math.min(0.45, (eff - 1) * 0.08);
}

/** Serendipity in [0, 1]: `1 - maxJaccard(candidate, recentGenreSets)` so discovery rows stay varied. */
export function serendipityScore(candidate: MetaPreview, recentGenreSets: readonly (readonly string[])[]): number {
  const cand = new Set((candidate.genres ?? []).map(normGenre));
  if (!cand.size || !recentGenreSets.length) return 0.5;
  let maxSim = 0;
  for (const recent of recentGenreSets) {
    if (!recent.length) continue;
    let inter = 0;
    const union = new Set(cand);
    for (const g of recent) {
      const k = normGenre(g);
      if (cand.has(k)) inter++;
      union.add(k);
    }
    maxSim = Math.max(maxSim, union.size ? inter / union.size : 0);
  }
  return 1 - maxSim;
}

// --- Ephemeral session intent store ---

let currentSession: SessionIntent = {};
export const getSessionIntent = (): SessionIntent => currentSession;
export const updateSessionIntent = (patch: Partial<SessionIntent>) => {
  currentSession = { ...currentSession, ...patch };
};
export const resetSessionIntent = () => {
  currentSession = {};
};

function sessionBonus(item: MetaPreview, session?: SessionIntent, sessionGenreNorm?: string): number {
  if (!session) return 0;
  let score = 0;
  if (session.mediaType && item.type === session.mediaType) score += 0.25;
  if (sessionGenreNorm && item.genres?.length) {
    for (let i = 0; i < item.genres.length; i++) {
      if (normGenre(item.genres[i]) === sessionGenreNorm) {
        score += 0.45;
        break;
      }
    }
  }
  if (session.era) {
    const y = parseReleaseYear(item.releaseInfo);
    if (y >= session.era[0] && y <= session.era[1]) score += 0.3;
  }
  return score > 1 ? 1 : score;
}

/** Genre affinity score for a shelf (`type`, `genre`), combining personal taste with daily variety and session intent. */
export function tasteGenreRank(
  type: ContentType,
  genre: string,
  taste: TasteProfile | undefined,
  noise: number,
  session?: SessionIntent,
): number {
  const sessionLift = session
    ? (session.genre && normGenre(session.genre) === normGenre(genre) ? 0.35 : 0) +
      (session.mediaType === type ? 0.1 : 0)
    : 0;
  if (!taste || taste.sampleSize === 0) return noise - sessionLift;
  const g = taste.genres.get(normGenre(genre)) ?? 0;
  // Never let media-type bias cancel out an explicitly hidden (negative-affinity) genre.
  const affinity = g < 0 ? g * 1.4 : g + taste.typeBias[type];
  // Higher affinity → lower sort key; keep 0.35 weight on daily noise so Home still feels fresh each day.
  return -affinity * 0.65 + noise * 0.35 - sessionLift;
}

function scoreCandidateFast(
  item: MetaPreview,
  taste: TasteProfile | undefined,
  session: SessionIntent | undefined,
  sessionGenreNorm: string | undefined,
  impressions: ReadonlyMap<string, ImpressionEntry> | undefined,
  now: number,
): number {
  const rating = item.imdbRating ? Number.parseFloat(item.imdbRating) : Number.NaN;
  const ratingScore = Number.isFinite(rating) ? Math.max(0, (rating - 5.5) / 4.5) : 0.35;
  const artBonus = (item.background ? 0.15 : 0) + (item.poster ? 0.1 : 0);
  const fatigue = impressions?.size ? impressionPenalty(item.id, impressions, now) : 0;
  const sess = session ? sessionBonus(item, session, sessionGenreNorm) : 0;
  const genres = item.genres;
  if (!taste || taste.sampleSize === 0 || !genres?.length) {
    return ratingScore + artBonus + sess * 0.35 - fatigue;
  }
  let genreSum = 0;
  for (let i = 0; i < genres.length; i++) genreSum += taste.genres.get(normGenre(genres[i])) ?? 0;
  const genreAvg = genreSum / genres.length;
  const longTerm = ratingScore * 0.55 + (genreAvg + taste.typeBias[item.type]) * 0.45;
  const blended = session ? longTerm * 0.65 + sess * 0.35 : longTerm;
  return blended + artBonus - fatigue;
}

/** Score a candidate title for "Surprise Me / Pick for Me" and Steerable Discover. */
export function scoreCandidate(
  item: MetaPreview,
  taste?: TasteProfile,
  session?: SessionIntent,
  impressions?: ReadonlyMap<string, ImpressionEntry>,
  now = Date.now(),
): number {
  return scoreCandidateFast(item, taste, session, session?.genre ? normGenre(session.genre) : undefined, impressions, now);
}

/**
 * Pick an unwatched, high-affinity title to solve decision paralysis ("Surprise Me").
 * Picks randomly from the top slice of scored candidates so repeated clicks stay surprising.
 */
export function pickForMe(
  candidates: readonly MetaPreview[],
  exclude: ReadonlySet<string>,
  taste?: TasteProfile,
  rand: () => number = Math.random,
  opts?: { session?: SessionIntent; impressions?: ReadonlyMap<string, ImpressionEntry>; now?: number },
): MetaPreview | undefined {
  const seen = new Set<string>();
  const fresh: MetaPreview[] = [];
  for (let i = 0; i < candidates.length; i++) {
    const m = candidates[i];
    if (!exclude.has(m.id) && !seen.has(m.id)) {
      seen.add(m.id);
      fresh.push(m);
    }
  }
  let pool = fresh;
  if (!pool.length) {
    pool = [];
    for (let i = 0; i < candidates.length; i++) {
      const m = candidates[i];
      if (!seen.has(m.id)) {
        seen.add(m.id);
        pool.push(m);
      }
    }
  }
  if (!pool.length) return undefined;
  const now = opts?.now ?? Date.now();
  const session = opts?.session;
  const sessionGenreNorm = session?.genre ? normGenre(session.genre) : undefined;
  const impressions = opts?.impressions;
  // Schwartzian transform: score each candidate once O(N) instead of O(N log N) comparator recomputes.
  const scored = new Array<{ item: MetaPreview; score: number }>(pool.length);
  for (let i = 0; i < pool.length; i++) {
    const item = pool[i];
    scored[i] = { item, score: scoreCandidateFast(item, taste, session, sessionGenreNorm, impressions, now) };
  }
  scored.sort((a, b) => b.score - a.score);
  const topN = Math.min(scored.length, Math.max(3, Math.ceil(scored.length * 0.35)));
  const idx = Math.min(topN - 1, Math.floor(rand() * topN));
  return scored[idx].item;
}

interface TasteMemo {
  byId: Map<string, string[]>;
  version: number;
  history: readonly Progress[] | undefined;
  library: readonly LibraryItem[] | undefined;
  hidden: ReadonlySet<string> | undefined;
  builtVersion: number;
  profile: TasteProfile;
}

const tasteCache = new WeakMap<QueryClient, TasteMemo>();

function recordGenres(byId: Map<string, string[]>, root: unknown, data: unknown): boolean {
  let added = false;
  const add = (m?: { id?: string; genres?: string[] }) => {
    if (m?.id && m.genres?.length && !byId.has(m.id)) {
      byId.set(m.id, m.genres);
      added = true;
    }
  };
  if (root === "meta") add(data as Meta);
  else if (root === "catalog" || root === "featured" || root === "recommend") {
    if (Array.isArray(data)) for (let i = 0; i < data.length; i++) add(data[i] as MetaPreview);
  }
  return added;
}

function getTasteMemo(qc: QueryClient): TasteMemo {
  let memo = tasteCache.get(qc);
  if (memo) return memo;
  const byId = new Map<string, string[]>();
  for (const q of qc.getQueryCache().getAll()) {
    if (q.state.data) recordGenres(byId, q.queryKey[0], q.state.data);
  }
  memo = { byId, version: 0, history: undefined, library: undefined, hidden: undefined, builtVersion: -1, profile: EMPTY_TASTE };
  tasteCache.set(qc, memo);
  qc.getQueryCache().subscribe((e) => {
    if ((e.type === "added" || (e.type === "updated" && e.action.type === "success")) && e.query.state.data) {
      if (recordGenres(memo!.byId, e.query.queryKey[0], e.query.state.data)) memo!.version++;
    }
  });
  return memo;
}

/**
 * Builds the profile's local taste model from watch history, saved titles, hidden titles, and any
 * genres already in the React Query cache (metas, catalogs, featured, recommendations).
 * Shares an incrementally maintained genre index + memoized TasteProfile per QueryClient across Home and Discover.
 */
export function useTasteProfile(): TasteProfile {
  const qc = useQueryClient();
  const { data: history } = useWatchHistory();
  const { data: library } = useLibrary();
  const hidden = useHiddenIds();

  return useMemo(() => {
    if (!history?.length && !library?.length && !hidden.size) return EMPTY_TASTE;
    const memo = getTasteMemo(qc);
    if (
      memo.history === history &&
      memo.library === library &&
      memo.hidden === hidden &&
      memo.builtVersion === memo.version
    ) {
      return memo.profile;
    }
    const profile = buildTasteProfile({
      history: history ?? [],
      library: library ?? [],
      hidden,
      genresOf: (id) => memo.byId.get(id),
    });
    memo.history = history;
    memo.library = library;
    memo.hidden = hidden;
    memo.builtVersion = memo.version;
    memo.profile = profile;
    return profile;
  }, [qc, history, library, hidden]);
}
