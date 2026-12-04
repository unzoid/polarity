import { useQueryClient } from "@tanstack/react-query";
import { useMemo } from "react";
import { storeLocal } from "../errors";
import { useHiddenIds } from "../library/hiddenTitles";
import { isWatched } from "../library/watched";
import { useLibrary, useWatchHistory } from "../net/queries";
import { isRecord, storedJson } from "../parse";
import type { ContentType, LibraryItem, Meta, MetaPreview, Progress } from "../types";

export interface TasteProfile { genres: ReadonlyMap<string, number>; typeBias: Record<ContentType, number>; sampleSize: number; confidence: number }
export const EMPTY_TASTE: TasteProfile = { genres: new Map(), typeBias: { movie: 0, series: 0 }, sampleSize: 0, confidence: 0 };
export interface SessionIntent { mode?: "continue" | "discover"; genre?: string; mediaType?: ContentType; era?: [number, number] }
export interface ImpressionEntry { count: number; lastAt: number }

const DAY_MS = 86_400_000;
const IMPRESSION_KEY = "polar.taste.impressions";
const normGenre = (g: string) => g.trim().toLowerCase();

const wallClockDecay = (updatedAt: number, now: number, halfLifeDays: number, floor: number) =>
  !Number.isFinite(updatedAt) || updatedAt <= 0 ? 0.7 : Math.max(floor, 0.5 ** (Math.max(0, (now - updatedAt) / DAY_MS) / halfLifeDays));

export function buildTasteProfile(input: {
  history: readonly Progress[]; library: readonly LibraryItem[]; hidden?: ReadonlySet<string>;
  genresOf: (id: string) => readonly string[] | undefined; now?: number;
}): TasteProfile {
  const now = input.now ?? Date.now();
  const raw = new Map<string, number>(), seen = new Set<string>();
  let sampleSize = 0, movieWeight = 0, seriesWeight = 0;

  const addGenres = (id: string, delta: number) => {
    const gs = input.genresOf(id);
    if (!gs?.length) return;
    sampleSize++;
    for (const g of gs) { const k = normGenre(g); raw.set(k, (raw.get(k) ?? 0) + delta); }
  };
  const addItem = (id: string, type: ContentType, w: number) => {
    if (seen.has(id)) return;
    seen.add(id);
    if (type === "movie") movieWeight += w; else seriesWeight += w;
    addGenres(id, w);
  };

  const byTitle = new Map<string, { latest: Progress; episodes: number; anyFinished: boolean }>();
  for (const p of input.history) {
    const finished = isWatched(p.position, p.duration), cur = byTitle.get(p.metaId);
    if (!cur) byTitle.set(p.metaId, { latest: p, episodes: 1, anyFinished: finished });
    else {
      cur.episodes++;
      if (finished) cur.anyFinished = true;
      if (p.updatedAt > cur.latest.updatedAt) cur.latest = p;
    }
  }

  for (const { latest: p, episodes, anyFinished } of [...byTitle.values()].sort((a, b) => b.latest.updatedAt - a.latest.updatedAt)) {
    const frac = p.duration > 0 ? p.position / p.duration : 0;
    const ageDays = Math.max(0, (now - p.updatedAt) / DAY_MS);
    const base = anyFinished || episodes > 1 ? 3 + Math.log(Math.max(1, episodes)) : frac < 0.15 ? (ageDays <= 14 ? 0.75 : 0.2) : 2;
    addItem(p.metaId, p.type, base * wallClockDecay(p.updatedAt, now, 45, 0.25));
  }
  for (const l of [...input.library].sort((a, b) => b.addedAt - a.addedAt)) {
    addItem(l.id, l.type, 1.25 * wallClockDecay(l.addedAt, now, 67.5, 0.35));
  }
  if (input.hidden?.size) for (const id of input.hidden) addGenres(id, -1.75);

  const maxAbs = Math.max(0, ...[...raw.values()].map(Math.abs));
  const genres = new Map<string, number>();
  if (maxAbs > 0) for (const [k, v] of raw) genres.set(k, v / maxAbs);
  const totalType = movieWeight + seriesWeight;
  const movieShare = totalType > 0 ? (movieWeight / totalType - 0.5) * 0.5 : 0;
  return { genres, typeBias: { movie: movieShare, series: -movieShare }, sampleSize, confidence: sampleSize / (sampleSize + 5) };
}

export function loadImpressions(storage: Pick<Storage, "getItem"> | undefined = globalThis.localStorage): Map<string, ImpressionEntry> {
  const out = new Map<string, ImpressionEntry>();
  const raw = storage ? storedJson(storage, IMPRESSION_KEY) : undefined;
  if (!isRecord(raw)) return out;
  for (const [id, v] of Object.entries(raw)) {
    if (isRecord(v) && typeof v.count === "number" && typeof v.lastAt === "number") out.set(id, { count: v.count, lastAt: v.lastAt });
  }
  return out;
}

export function recordImpressions(
  ids: readonly string[], now = Date.now(),
  storage: Pick<Storage, "getItem" | "setItem"> | undefined = globalThis.localStorage,
) {
  if (!ids.length) return;
  const map = loadImpressions(storage);
  for (const id of ids) {
    const prev = map.get(id);
    const decayed = prev ? prev.count * wallClockDecay(prev.lastAt, now, 21, 0) : 0;
    map.set(id, { count: Math.min(20, decayed + 1), lastAt: now });
  }
  const trimmed = [...map.entries()].sort((a, b) => b[1].lastAt - a[1].lastAt).slice(0, 200);
  if (storage) storeLocal(IMPRESSION_KEY, JSON.stringify(Object.fromEntries(trimmed)), storage);
}

export function impressionPenalty(id: string, impressions?: ReadonlyMap<string, ImpressionEntry>, now = Date.now()): number {
  const entry = impressions?.get(id);
  if (!entry) return 0;
  const eff = entry.count * wallClockDecay(entry.lastAt, now, 21, 0);
  return eff < 1.5 ? 0 : Math.min(0.45, (eff - 1) * 0.08);
}

export function serendipityScore(candidate: MetaPreview, recentGenreSets: readonly (readonly string[])[]): number {
  const cand = new Set((candidate.genres ?? []).map(normGenre));
  if (!cand.size || !recentGenreSets.length) return 0.5;
  let maxSim = 0;
  for (const recent of recentGenreSets) {
    if (!recent.length) continue;
    let inter = 0;
    const union = new Set(cand);
    for (const g of recent) { const k = normGenre(g); if (cand.has(k)) inter++; union.add(k); }
    maxSim = Math.max(maxSim, union.size ? inter / union.size : 0);
  }
  return 1 - maxSim;
}

function sessionBonus(item: MetaPreview, session?: SessionIntent): number {
  if (!session) return 0;
  let score = (session.mediaType && item.type === session.mediaType ? 0.25 : 0) +
    (session.genre && item.genres?.some((g) => normGenre(g) === normGenre(session.genre!)) ? 0.45 : 0);
  if (session.era) {
    const y = Number(item.releaseInfo?.match(/\b(19\d{2}|20\d{2})\b/)?.[1]);
    if (Number.isFinite(y) && y >= session.era[0] && y <= session.era[1]) score += 0.3;
  }
  return Math.min(1, score);
}

export function tasteGenreRank(type: ContentType, genre: string, taste: TasteProfile | undefined, noise: number, session?: SessionIntent): number {
  const lift = session ? (session.genre && normGenre(session.genre) === normGenre(genre) ? 0.35 : 0) + (session.mediaType === type ? 0.1 : 0) : 0;
  if (!taste || taste.sampleSize === 0) return noise - lift;
  const g = taste.genres.get(normGenre(genre)) ?? 0;
  return -(g < 0 ? g * 1.4 : g + taste.typeBias[type]) * 0.65 + noise * 0.35 - lift;
}

export function scoreCandidate(
  item: MetaPreview, taste?: TasteProfile, session?: SessionIntent, impressions?: ReadonlyMap<string, ImpressionEntry>, now = Date.now(),
): number {
  const rating = Number.parseFloat(item.imdbRating ?? "");
  const ratingScore = Number.isFinite(rating) ? Math.max(0, (rating - 5.5) / 4.5) : 0.35;
  const artBonus = (item.background ? 0.15 : 0) + (item.poster ? 0.1 : 0);
  const fatigue = impressionPenalty(item.id, impressions, now);
  const sess = sessionBonus(item, session);
  if (!taste || taste.sampleSize === 0 || !item.genres?.length) return ratingScore + artBonus + sess * 0.35 - fatigue;
  const genreAvg = item.genres.reduce((acc, g) => acc + (taste.genres.get(normGenre(g)) ?? 0), 0) / item.genres.length;
  const longTerm = ratingScore * 0.55 + (genreAvg + taste.typeBias[item.type]) * 0.45;
  return (session ? longTerm * 0.65 + sess * 0.35 : longTerm) + artBonus - fatigue;
}

export function pickForMe(
  candidates: readonly MetaPreview[], exclude: ReadonlySet<string>, taste?: TasteProfile,
  rand: () => number = Math.random, opts?: { session?: SessionIntent; impressions?: ReadonlyMap<string, ImpressionEntry>; now?: number },
): MetaPreview | undefined {
  const seen = new Set<string>();
  const fresh = candidates.filter((m) => !exclude.has(m.id) && !seen.has(m.id) && seen.add(m.id));
  const pool = fresh.length ? fresh : candidates.filter((m) => !seen.has(m.id) && seen.add(m.id));
  if (!pool.length) return undefined;
  const ranked = [...pool].sort(
    (a, b) => scoreCandidate(b, taste, opts?.session, opts?.impressions, opts?.now) - scoreCandidate(a, taste, opts?.session, opts?.impressions, opts?.now),
  );
  const topN = Math.min(ranked.length, Math.max(3, Math.ceil(ranked.length * 0.35)));
  return ranked[Math.min(topN - 1, Math.floor(rand() * topN))];
}

export function useTasteProfile(): TasteProfile {
  const qc = useQueryClient();
  const { data: history } = useWatchHistory();
  const { data: library } = useLibrary();
  const hidden = useHiddenIds();

  return useMemo(() => {
    if (!history?.length && !library?.length && !hidden.size) return EMPTY_TASTE;
    const byId = new Map<string, string[]>();
    const record = (m?: { id?: string; genres?: string[] }) => {
      if (m?.id && m.genres?.length && !byId.has(m.id)) byId.set(m.id, m.genres);
    };
    for (const q of qc.getQueryCache().getAll()) {
      const [root] = q.queryKey;
      const data = q.state.data;
      if (!data) continue;
      if (root === "meta") record(data as Meta);
      else if ((root === "catalog" || root === "featured" || root === "recommend") && Array.isArray(data)) {
        for (const item of data as MetaPreview[]) record(item);
      }
    }
    return buildTasteProfile({ history: history ?? [], library: library ?? [], hidden, genresOf: (id) => byId.get(id) });
  }, [qc, history, library, hidden]);
}
