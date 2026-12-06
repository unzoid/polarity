import type { QueryClient } from "@tanstack/react-query";
import { sync } from "../account/sync";
import { api } from "../api";
import { isOpenable, runtimeSeconds } from "../format";
import { keys, queryClient } from "../net/queries";
import { createStore } from "../store";
import { noteSimklWatched } from "../simkl/simklSync";
import { noteTraktWatched } from "../trakt/traktSync";
import type { Meta, Progress, Settings, Video } from "../types";
import type { EpisodeFlags } from "./episodeFlags";

const defaultWatchedFraction = () =>
  Math.min(100, Math.max(50, queryClient.getQueryData<Settings>(keys.settings)?.watchedThreshold ?? 92)) / 100;

const HOURS_RE = /(\d+)\s*(?:hrs?|h)\b/i;
const MINS_RE = /(\d+)\s*(?:mins?|m)\b/i;
const PLAIN_NUM_RE = /^\s*(\d+)\s*$/;

/** Parse an episode runtime string ("24m", "24 min", "1h 30m", "1 hr 20 min", "45") into minutes. */
export function parseRuntimeMinutes(runtime?: string): number {
  if (!runtime) return 0;
  const trimmed = runtime.trim();
  if (!trimmed) return 0;
  const hMatch = trimmed.match(HOURS_RE);
  const mMatch = trimmed.match(MINS_RE);
  if (hMatch || mMatch) {
    const hours = hMatch ? Number(hMatch[1]) : 0;
    const mins = mMatch ? Number(mMatch[1]) : 0;
    const total = hours * 60 + mins;
    return Number.isFinite(total) && total > 0 ? total : 0;
  }
  const plain = trimmed.match(PLAIN_NUM_RE);
  if (plain) {
    const mins = Number(plain[1]);
    return Number.isFinite(mins) && mins > 0 ? mins : 0;
  }
  return 0;
}

export interface BingeEstimateOptions {
  minutesPerEpisode: number;
  hideFiller: boolean;
  flagFor?: (v: Video) => EpisodeFlags | undefined;
  isPlayable?: (v: Video) => boolean;
  watchedThreshold?: number;
}

export interface BingeEstimate {
  remainingEpisodes: number;
  remainingMinutes: number;
  fillerSkippedCount: number;
  fillerMinutesSaved: number;
  totalPlayableCount: number;
}

function episodeRemainingMinutes(progress: Progress | undefined, minsPerEp: number): number {
  if (minsPerEp <= 0) return 0;
  if (progress && progress.duration > 0 && progress.position > 0) {
    if (progress.duration >= 60) {
      return Math.max(0, progress.duration - progress.position) / 60;
    }
    const remainingFrac = Math.max(0, 1 - Math.min(1, progress.position / progress.duration));
    return minsPerEp * remainingFrac;
  }
  return minsPerEp;
}

/**
 * Pure binge estimator for an episode list:
 * - Counts remaining unwatched playable episodes (deducting partial in-progress watch time).
 * - When `hideFiller` is active, excludes unwatched playable filler episodes from remaining time
 *   and reports how many filler episodes and minutes were saved.
 */
export function computeBingeEstimate(
  episodes: readonly Video[],
  progress: ReadonlyMap<string, Progress>,
  options: BingeEstimateOptions,
): BingeEstimate {
  const threshold = options.watchedThreshold ?? defaultWatchedFraction();
  const minsPerEp = Number.isFinite(options.minutesPerEpisode) && options.minutesPerEpisode > 0 ? options.minutesPerEpisode : 0;

  let remainingEpisodes = 0;
  let remainingMinutesRaw = 0;
  let fillerSkippedCount = 0;
  let fillerMinutesSavedRaw = 0;
  let totalPlayableCount = 0;

  for (let i = 0; i < episodes.length; i++) {
    const v = episodes[i];
    const playable = options.isPlayable ? options.isPlayable(v) : isOpenable(v);
    if (!playable) continue;
    totalPlayableCount++;

    const p = progress.get(v.id);
    const frac = p && p.duration > 0 ? p.position / p.duration : 0;
    if (frac >= threshold) continue;

    const epMins = episodeRemainingMinutes(p, minsPerEp);
    const isFiller = !!options.flagFor?.(v)?.filler;

    if (options.hideFiller && isFiller) {
      fillerSkippedCount++;
      fillerMinutesSavedRaw += epMins;
    } else {
      remainingEpisodes++;
      remainingMinutesRaw += epMins;
    }
  }

  return {
    remainingEpisodes,
    remainingMinutes: Math.round(remainingMinutesRaw),
    fillerSkippedCount,
    fillerMinutesSaved: Math.round(fillerMinutesSavedRaw),
    totalPlayableCount,
  };
}

/** Format binge duration compactly for tabular display: e.g. `45m`, `5h 36m`, `2d 4h`. */
export function formatBingeMinutes(mins: number): string {
  if (!Number.isFinite(mins) || mins <= 0) return "0m";
  const total = Math.max(1, Math.round(mins));
  if (total < 60) return `${total}m`;
  if (total < 24 * 60) {
    const h = Math.floor(total / 60);
    const m = total % 60;
    return m > 0 ? `${h}h ${m}m` : `${h}h`;
  }
  const totalHours = Math.round(total / 60);
  const d = Math.floor(totalHours / 24);
  const h = totalHours % 24;
  return h > 0 ? `${d}d ${h}h` : `${d}d`;
}

export interface PriorEpisodeProgress {
  video: Video;
  /** Exact prior Progress entry, or null if the episode previously had no saved progress. */
  prior: Progress | null;
}

export interface EpisodesUpToOptions {
  isPlayable?: (v: Video) => boolean;
  numbers?: ReadonlyMap<string, number>;
  watchedThreshold?: number;
  hideFiller?: boolean;
  flagFor?: (v: Video) => EpisodeFlags | undefined;
}

export interface EpisodesUpToResult {
  /** All playable, not-yet-watched episodes in chronological order up to and including `targetVideoId`. */
  episodes: Video[];
  /** Matching prior progress snapshots for exact Undo restoration. */
  snapshots: PriorEpisodeProgress[];
  /** Display episode number of the first episode in `episodes` slice (for menu copy like "Mark Ep 1–42 as Watched"). */
  firstSliceNumber: number | null;
  /** Display episode number of `targetVideoId`. */
  targetNumber: number | null;
  /** True when at least one playable unwatched episode precedes `targetVideoId` in chronological order. */
  hasEarlierUnwatched: boolean;
}

/**
 * Select all playable, not-yet-watched episodes in chronological order up to and including `targetVideoId`,
 * capturing exact prior `Progress` snapshots so Undo restores previous positions and unwatched states.
 */
export function episodesUpTo(
  episodes: readonly Video[],
  targetVideoId: string,
  progress: ReadonlyMap<string, Progress>,
  options: EpisodesUpToOptions = {},
): EpisodesUpToResult {
  const targetIdx = episodes.findIndex((v) => v.id === targetVideoId);
  if (targetIdx < 0) {
    return {
      episodes: [],
      snapshots: [],
      firstSliceNumber: null,
      targetNumber: null,
      hasEarlierUnwatched: false,
    };
  }

  const threshold = options.watchedThreshold ?? defaultWatchedFraction();
  const displayNum = (v: Video) => options.numbers?.get(v.id) ?? v.episode;
  const selected: Video[] = [];
  const snapshots: PriorEpisodeProgress[] = [];
  let hasEarlierUnwatched = false;

  for (let i = 0; i <= targetIdx; i++) {
    const v = episodes[i];
    const playable = options.isPlayable ? options.isPlayable(v) : isOpenable(v);
    if (!playable) continue;
    if (options.hideFiller && options.flagFor?.(v)?.filler) continue;

    const p = progress.get(v.id);
    const frac = p && p.duration > 0 ? p.position / p.duration : 0;
    if (frac >= threshold) continue;

    selected.push(v);
    snapshots.push({ video: v, prior: p ? { ...p } : null });
    if (i < targetIdx) hasEarlierUnwatched = true;
  }

  return {
    episodes: selected,
    snapshots,
    firstSliceNumber: episodes.length > 0 ? displayNum(episodes[0]) : null,
    targetNumber: displayNum(episodes[targetIdx]),
    hasEarlierUnwatched,
  };
}

/** Format context menu label for bulk "Mark up to here" action. */
export function formatMarkUpToLabel(firstSliceNumber: number | null, targetNumber: number | null): string {
  if (firstSliceNumber != null && targetNumber != null && firstSliceNumber < targetNumber) {
    return `Mark Ep ${firstSliceNumber}–${targetNumber} as Watched`;
  }
  if (targetNumber != null) {
    return `Mark up to Ep ${targetNumber} as Watched`;
  }
  return "Mark Up to Here as Watched";
}

/** Build exact `Progress` rows to send to `api.saveProgressMany()` when undoing a bulk mark-watched action. */
export function buildRestoreRows(meta: Meta, snapshots: readonly PriorEpisodeProgress[]): Progress[] {
  const fallbackDuration = runtimeSeconds(meta.runtime);
  const duration = fallbackDuration > 0 ? fallbackDuration : 1;
  return snapshots.map(({ video, prior }) => {
    if (prior) return { ...prior };
    return {
      metaId: meta.id,
      videoId: video.id,
      type: meta.type,
      name: meta.name,
      background: meta.background,
      poster: meta.poster,
      season: video.season,
      episode: video.episode,
      episodeTitle: video.title,
      position: 0,
      duration,
      updatedAt: 0,
    };
  });
}

// --- Transient Undo snapshot store for bulk "Mark up to Ep N as Watched" ---

export const EPISODE_BATCH_UNDO_TTL_MS = 8_000;

export interface EpisodeBatchUndoRecord {
  key: number;
  metaId: string;
  metaName: string;
  count: number;
  targetEpisodeNumber: number;
  restoreRows: Progress[];
  createdAt: number;
}

const batchUndoStore = createStore<EpisodeBatchUndoRecord | null>(null);
let batchUndoSeq = 0;
let batchUndoRecordedAt = 0;

function isBatchUndoFresh(rec: EpisodeBatchUndoRecord | null): rec is EpisodeBatchUndoRecord {
  return !!rec && Date.now() - batchUndoRecordedAt <= EPISODE_BATCH_UNDO_TTL_MS;
}

export function touchEpisodeBatchUndo(): void {
  if (batchUndoStore.get()) batchUndoRecordedAt = Date.now();
}

export function getEpisodeBatchUndo(): EpisodeBatchUndoRecord | null {
  const rec = batchUndoStore.get();
  if (!rec) return null;
  if (!isBatchUndoFresh(rec)) {
    batchUndoStore.set(null);
    return null;
  }
  return rec;
}

export function useEpisodeBatchUndo(): EpisodeBatchUndoRecord | null {
  const rec = batchUndoStore.use();
  return isBatchUndoFresh(rec) ? rec : null;
}

export function clearEpisodeBatchUndo(): void {
  batchUndoRecordedAt = 0;
  batchUndoStore.set(null);
}

export function rememberEpisodeBatchUndo(
  input: Omit<EpisodeBatchUndoRecord, "key" | "createdAt">,
  now = Date.now(),
): EpisodeBatchUndoRecord {
  const record: EpisodeBatchUndoRecord = {
    ...input,
    restoreRows: input.restoreRows.map((r) => ({ ...r })),
    createdAt: now,
    key: ++batchUndoSeq,
  };
  batchUndoRecordedAt = Date.now();
  batchUndoStore.set(record);
  return record;
}

export async function undoLastEpisodeBatch(
  qc?: QueryClient,
): Promise<EpisodeBatchUndoRecord | null> {
  const current = getEpisodeBatchUndo();
  if (!current) return null;
  clearEpisodeBatchUndo();

  await api.saveProgressMany(current.restoreRows);
  const targets = qc && qc !== queryClient ? [qc, queryClient] : [queryClient];
  for (const client of targets) {
    void client.invalidateQueries({ queryKey: keys.progress(current.metaId) });
    void client.invalidateQueries({ queryKey: keys.continue });
    void client.invalidateQueries({ queryKey: keys.history });
  }
  sync.schedule();
  const threshold = defaultWatchedFraction();
  const unwatchedVideos = current.restoreRows
    .filter((r) => !(r.duration > 0 && r.position / r.duration >= threshold))
    .map(({ videoId, type }) => ({ videoId, type }));
  if (unwatchedVideos.length > 0) {
    void noteTraktWatched(unwatchedVideos, false);
    void noteSimklWatched(unwatchedVideos, false);
  }
  return current;
}
