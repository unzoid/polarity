import { useSyncExternalStore } from "react";
import { createStore } from "../store";
import type { ContentType, LibraryItem, Progress } from "../types";
import type { Playlist, PlaylistItem } from "./playlists";

export type PickSource = "saved" | "unwatched" | "playlist";
export type PickType = "all" | ContentType;

export interface PickFilters {
  source: PickSource;
  playlistId?: string;
  type: PickType;
  maxMinutes?: number | null;
}

export const DEFAULT_PICK_FILTERS: Readonly<PickFilters> = {
  source: "unwatched",
  type: "all",
  maxMinutes: null,
};

export const PICK_LENGTH_OPTIONS: readonly { value: number | null; label: string }[] = [
  { value: null, label: "Any length" },
  { value: 120, label: "Under 2h" },
  { value: 90, label: "Short (<90m)" },
];

export interface PickCandidateLike {
  id: string;
  type: ContentType;
  name?: string;
  poster?: string;
  runtimeMinutes?: number;
  playlistIds?: readonly string[];
}

export interface PickCandidate extends PickCandidateLike {
  name: string;
  background?: string;
  releaseInfo?: string;
  imdbRating?: string;
  year?: number;
  rating?: number;
  addedAt?: number;
}

export type PickRuntimes = ReadonlyMap<string, number> | Readonly<Record<string, number | undefined>>;

export type PickPlaylistScope =
  | ReadonlySet<string>
  | readonly string[]
  | readonly Pick<Playlist, "id" | "items">[];

export interface PickDeck<T extends PickCandidateLike> {
  readonly size: number;
  current(): T | null;
  position(): number;
  remaining(): number;
  cycle(): number;
  skips(): number;
  next(): T | null;
  order(): readonly T[];
}

const EMPTY_SET: ReadonlySet<string> = new Set();
const HR_MIN_RE = /(?:(\d+)\s*(?:hours|hour|hrs|hr|h))\s*(?:(\d+)\s*(?:minutes|minute|mins|min|m))?/i;
const MIN_ONLY_RE = /(\d+)\s*(?:minutes|minute|mins|min|m)\b/i;
const PLAIN_NUM_RE = /^\s*(\d+)\s*$/;

/** Parse a runtime string like `"118 min"`, `"1h 45m"`, `"2 hr 10 min"` or numeric minutes into positive integer minutes. */
export function parseRuntimeMinutes(runtime?: string | number | null): number | undefined {
  if (typeof runtime === "number") {
    return Number.isFinite(runtime) && runtime > 0 ? Math.round(runtime) : undefined;
  }
  if (typeof runtime !== "string") return undefined;
  const trimmed = runtime.trim();
  if (!trimmed) return undefined;

  const hm = HR_MIN_RE.exec(trimmed);
  if (hm) {
    const hours = Number(hm[1]);
    const mins = hm[2] ? Number(hm[2]) : 0;
    const total = hours * 60 + mins;
    return total > 0 ? total : undefined;
  }

  const m = MIN_ONLY_RE.exec(trimmed);
  if (m) {
    const total = Number(m[1]);
    return total > 0 ? total : undefined;
  }

  const plain = PLAIN_NUM_RE.exec(trimmed);
  if (plain) {
    const total = Number(plain[1]);
    return total > 0 ? total : undefined;
  }

  return undefined;
}

/** Format positive minutes compactly for display (`1h 48m`, `2h`, `86m`). */
export function formatPickMinutes(minutes?: number): string | undefined {
  if (typeof minutes !== "number" || !Number.isFinite(minutes) || minutes <= 0) return undefined;
  const rounded = Math.round(minutes);
  const h = Math.floor(rounded / 60);
  const m = rounded % 60;
  if (!h) return `${m}m`;
  return m ? `${h}h ${m}m` : `${h}h`;
}

export type WatchedProgressLike = Pick<Progress, "metaId" | "position" | "duration"> &
  Partial<Pick<Progress, "type" | "videoId">>;

export type WatchedFactsMap = ReadonlyMap<string, { lastEpisode?: string }>;

/**
 * Build the set of watched title ids from watch history using a completion ratio threshold.
 * Series are only marked watched when `facts?.get(p.metaId)?.lastEpisode` exists and equals `p.videoId`.
 */
export function watchedIdSet(
  history?: readonly WatchedProgressLike[],
  thresholdOrFacts: number | WatchedFactsMap = 0.92,
  facts?: WatchedFactsMap,
): Set<string> {
  const out = new Set<string>();
  if (!history?.length) return out;
  const threshold = typeof thresholdOrFacts === "number" ? thresholdOrFacts : 0.92;
  const resolvedFacts = typeof thresholdOrFacts === "number" ? facts : thresholdOrFacts;
  const minRatio = Math.min(1, Math.max(0.5, threshold));
  for (let i = 0; i < history.length; i++) {
    const p = history[i];
    if (!(p.duration > 0 && p.position / p.duration >= minRatio)) continue;
    if (p.type === "series") {
      const lastEp = resolvedFacts?.get(p.metaId)?.lastEpisode;
      if (lastEp && p.videoId && lastEp === p.videoId) out.add(p.metaId);
    } else {
      out.add(p.metaId);
    }
  }
  return out;
}

/** Build a normalized candidate pool from the user's library or selected playlist. */
export function resolvePickPool(opts: {
  source: PickSource;
  playlistId?: string;
  saved?: readonly LibraryItem[];
  playlists?: readonly Playlist[];
}): PickCandidate[] {
  const saved = opts.saved ?? [];
  if (opts.source === "playlist") {
    const playlists = opts.playlists ?? [];
    const target = (opts.playlistId ? playlists.find((p) => p.id === opts.playlistId) : playlists[0]) ?? null;
    if (!target) return [];
    const savedById = new Map<string, LibraryItem>();
    for (let i = 0; i < saved.length; i++) savedById.set(saved[i].id, saved[i]);
    return target.items.map((item: PlaylistItem): PickCandidate => {
      const match = savedById.get(item.id);
      return {
        id: item.id,
        type: item.type,
        name: item.name?.trim() || match?.name || "Untitled",
        poster: item.poster ?? match?.poster,
        addedAt: match?.addedAt,
      };
    });
  }

  return saved.map((item): PickCandidate => ({
    id: item.id,
    type: item.type,
    name: item.name,
    poster: item.poster,
    addedAt: item.addedAt,
  }));
}

function lookupRuntime(item: PickCandidateLike, runtimesById?: PickRuntimes): number | undefined {
  let raw: number | undefined;
  if (runtimesById instanceof Map) {
    raw = runtimesById.get(item.id);
  } else if (runtimesById) {
    raw = (runtimesById as Readonly<Record<string, number | undefined>>)[item.id];
  }
  if (typeof raw === "number" && Number.isFinite(raw) && raw > 0) return raw;
  if (typeof item.runtimeMinutes === "number" && Number.isFinite(item.runtimeMinutes) && item.runtimeMinutes > 0) {
    return item.runtimeMinutes;
  }
  return undefined;
}

function resolvePlaylistIds(
  filters: PickFilters,
  playlistScope?: PickPlaylistScope,
): ReadonlySet<string> | null {
  if (filters.source !== "playlist" || playlistScope === undefined) return null;
  if (!Array.isArray(playlistScope)) return playlistScope as ReadonlySet<string>;
  if (playlistScope.length === 0) return EMPTY_SET;
  if (typeof playlistScope[0] === "string") return new Set(playlistScope as readonly string[]);
  const playlists = playlistScope as readonly Pick<Playlist, "id" | "items">[];
  const chosen = filters.playlistId ? playlists.find((p) => p.id === filters.playlistId) : undefined;
  if (!chosen) return EMPTY_SET;
  return new Set(chosen.items.map((i) => i.id));
}

/**
 * Filter a candidate pool by source (saved / unwatched / playlist), content type,
 * and optional maximum runtime. Unknown runtimes are kept gracefully when `maxMinutes`
 * is null, and only clearly over-limit titles are excluded when `maxMinutes` is set.
 */
export function filterPickCandidates<T extends PickCandidateLike>(
  pool: readonly T[],
  filters: PickFilters,
  watchedIds: ReadonlySet<string> | readonly string[] = EMPTY_SET,
  runtimesById?: PickRuntimes,
  playlistScope?: PickPlaylistScope,
): T[] {
  if (!pool.length) return [];
  const watched = watchedIds instanceof Set ? watchedIds : new Set(watchedIds);
  const playlistIds = resolvePlaylistIds(filters, playlistScope);
  const hasInlinePlaylists =
    filters.source === "playlist" &&
    playlistIds === null &&
    !!filters.playlistId &&
    pool.some((item) => Array.isArray(item.playlistIds));
  const maxMinutes =
    typeof filters.maxMinutes === "number" && Number.isFinite(filters.maxMinutes) && filters.maxMinutes > 0
      ? filters.maxMinutes
      : null;

  const seen = new Set<string>();
  const out: T[] = [];

  for (let i = 0; i < pool.length; i++) {
    const item = pool[i];
    if (seen.has(item.id)) continue;
    seen.add(item.id);

    if (filters.source === "unwatched" && watched.has(item.id)) continue;
    if (filters.source === "playlist") {
      if (playlistIds !== null && !playlistIds.has(item.id)) continue;
      if (hasInlinePlaylists && !item.playlistIds?.includes(filters.playlistId!)) continue;
    }
    if (filters.type !== "all" && item.type !== filters.type) continue;

    if (maxMinutes !== null) {
      const mins = lookupRuntime(item, runtimesById);
      if (mins !== undefined && mins > maxMinutes) continue;
    }

    out.push(item);
  }

  return out;
}

function clampUnit(value: number): number {
  if (!Number.isFinite(value) || value <= 0) return 0;
  if (value >= 1) return 1 - 1e-12;
  return value;
}

function shuffleItems<T extends PickCandidateLike>(
  items: readonly T[],
  rng: () => number,
  weightOf?: (item: T) => number,
): T[] {
  const n = items.length;
  if (n <= 1) return items.slice();

  if (weightOf) {
    const keyed = items.map((item, idx) => {
      const rawWeight = weightOf(item);
      const weight = Number.isFinite(rawWeight) && rawWeight > 0 ? rawWeight : 1;
      const u = Math.max(1e-12, 1 - clampUnit(rng()));
      return { item, idx, key: -Math.log(u) / weight };
    });
    keyed.sort((a, b) => a.key - b.key || a.idx - b.idx);
    return keyed.map((k) => k.item);
  }

  const out = items.slice();
  for (let i = n - 1; i > 0; i--) {
    const j = Math.floor(clampUnit(rng()) * (i + 1));
    const tmp = out[i];
    out[i] = out[j];
    out[j] = tmp;
  }
  return out;
}

/**
 * Create a non-repeating shuffled deck over unique candidates.
 * Every candidate is visited exactly once before wrapping around, and when
 * `candidates.length >= 2`, wrapping never repeats the immediately preceding title.
 */
export function createPickDeck<T extends PickCandidateLike>(
  candidates: readonly T[],
  rng: () => number = Math.random,
  weightOf?: (item: T) => number,
): PickDeck<T> {
  const unique: T[] = [];
  const seen = new Set<string>();
  for (let i = 0; i < candidates.length; i++) {
    const item = candidates[i];
    if (seen.has(item.id)) continue;
    seen.add(item.id);
    unique.push(item);
  }

  let deck = shuffleItems(unique, rng, weightOf);
  let index = 0;
  let cycles = 0;
  let skipCount = 0;

  return {
    get size() {
      return deck.length;
    },
    current() {
      return deck.length ? deck[index] : null;
    },
    position() {
      return deck.length ? index + 1 : 0;
    },
    remaining() {
      return deck.length ? deck.length - index - 1 : 0;
    },
    cycle() {
      return cycles;
    },
    skips() {
      return skipCount;
    },
    next() {
      if (!deck.length) return null;
      skipCount += 1;
      if (deck.length === 1) {
        cycles += 1;
        return deck[0];
      }
      if (index + 1 < deck.length) {
        index += 1;
        return deck[index];
      }
      const prevId = deck[index].id;
      const reshuffled = shuffleItems(unique, rng, weightOf);
      if (reshuffled[0].id === prevId) {
        const swapIdx = 1 + Math.floor(clampUnit(rng()) * (reshuffled.length - 1));
        const tmp = reshuffled[0];
        reshuffled[0] = reshuffled[swapIdx];
        reshuffled[swapIdx] = tmp;
      }
      deck = reshuffled;
      index = 0;
      cycles += 1;
      return deck[0];
    },
    order() {
      return deck.slice();
    },
  };
}

export interface PickDialogState {
  open: boolean;
  preset: Partial<PickFilters> | null;
  session: number;
}

const pickDialogStore = createStore<PickDialogState>({
  open: false,
  preset: null,
  session: 0,
});

export function openPickForMe(preset?: Partial<PickFilters>): void {
  pickDialogStore.set((prev) => ({
    open: true,
    preset: preset ?? null,
    session: prev.session + 1,
  }));
}

export function closePickForMe(): void {
  pickDialogStore.set((prev) => (prev.open ? { ...prev, open: false } : prev));
}

export function isPickForMeOpen(): boolean {
  return pickDialogStore.get().open;
}

const getOpenSnapshot = () => pickDialogStore.get().open;

export function usePickForMeOpen(): boolean {
  return useSyncExternalStore(pickDialogStore.subscribe, getOpenSnapshot, getOpenSnapshot);
}

export function usePickForMeState(): PickDialogState {
  return pickDialogStore.use();
}
