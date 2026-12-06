import type { QueryClient } from "@tanstack/react-query";
import { sync } from "../account/sync";
import { api } from "../api";
import { keys, queryClient } from "../net/queries";
import { isRecord } from "../parse";
import { createStore, createStoredState } from "../store";
import { noteSimklWatched } from "../simkl/simklSync";
import { noteTraktWatched } from "../trakt/traktSync";
import type { Progress } from "../types";
import { isWatched } from "./watched";

export type ContinueSort = "recent" | "almost-done" | "alpha";

export interface ContinuePrefs {
  pinnedIds: string[];
  sort: ContinueSort;
}

export interface DismissedContinue {
  entry: Progress;
  dismissedAt: number;
  key: number;
}

export const CONTINUE_PREFS_KEY = "polar.continue.prefs.v1";
export const CONTINUE_PIN_LIMIT = 20;
export const CONTINUE_SORT_THRESHOLD = 4;
export const CONTINUE_UNDO_TTL_MS = 7_000;

const VALID_SORTS = new Set<ContinueSort>(["recent", "almost-done", "alpha"]);

const defaultPrefs = (): ContinuePrefs => ({ pinnedIds: [], sort: "recent" });

function sanitizePinnedIds(raw: unknown): string[] {
  if (!Array.isArray(raw)) return [];
  const seen = new Set<string>();
  const out: string[] = [];
  for (const id of raw) {
    if (typeof id !== "string") continue;
    const trimmed = id.trim();
    if (!trimmed || seen.has(trimmed)) continue;
    seen.add(trimmed);
    out.push(trimmed);
    if (out.length >= CONTINUE_PIN_LIMIT) break;
  }
  return out;
}

export function parseContinuePrefs(raw: unknown): ContinuePrefs {
  if (!isRecord(raw)) return defaultPrefs();
  const sort = typeof raw.sort === "string" && VALID_SORTS.has(raw.sort as ContinueSort)
    ? (raw.sort as ContinueSort)
    : "recent";
  return {
    pinnedIds: sanitizePinnedIds(raw.pinnedIds),
    sort,
  };
}

const prefsStore = createStoredState<ContinuePrefs>(CONTINUE_PREFS_KEY, {
  parse: parseContinuePrefs,
  fallback: defaultPrefs,
  silent: true,
  lazy: true,
});

export const getContinuePrefs = (): ContinuePrefs => prefsStore.get();
export const useContinuePrefs = (): ContinuePrefs => prefsStore.use();
export const resetContinuePrefs = (): void => prefsStore.reset();
export const reloadContinuePrefs = (): ContinuePrefs => prefsStore.reload();

export function isPinnedContinue(metaId: string): boolean {
  return prefsStore.get().pinnedIds.includes(metaId);
}

/** Pin a Continue Watching title to the front, or unpin it if already pinned. Returns the new pinned state. */
export function togglePinContinue(metaId: string): boolean {
  const id = metaId.trim();
  if (!id) return false;
  let nowPinned = false;
  prefsStore.set((prev) => {
    if (prev.pinnedIds.includes(id)) {
      nowPinned = false;
      return { ...prev, pinnedIds: prev.pinnedIds.filter((p) => p !== id) };
    }
    nowPinned = true;
    return {
      ...prev,
      pinnedIds: [id, ...prev.pinnedIds].slice(0, CONTINUE_PIN_LIMIT),
    };
  });
  return nowPinned;
}

export function setContinueSort(sort: ContinueSort): void {
  if (!VALID_SORTS.has(sort)) return;
  prefsStore.set((prev) => (prev.sort === sort ? prev : { ...prev, sort }));
}

function watchedFractionOf(progress: Progress, upNext?: boolean): number {
  if (upNext) return 0;
  const { position, duration } = progress;
  if (!Number.isFinite(position) || !Number.isFinite(duration) || duration <= 0 || position <= 0) return 0;
  return Math.min(1, Math.max(0, position / duration));
}

/**
 * Pure ordering for Continue Watching items:
 * 1. Pinned items always come first, ordered by pin order (`pinnedIds` index).
 * 2. Unpinned items follow, sorted by `sort`:
 *    - `"recent"`: most recently updated first (`updatedAt` desc), preserving input order on ties.
 *    - `"almost-done"`: highest watched fraction (`position / duration`) first; zero/invalid duration sorts last.
 *    - `"alpha"`: locale-aware A-Z by title name.
 */
export function orderContinueItems<T extends { progress: Progress; upNext?: boolean }>(
  items: readonly T[],
  pinnedIds: readonly string[],
  sort: ContinueSort,
): T[] {
  if (items.length <= 1) return [...items];

  const pinRank = new Map<string, number>();
  for (let i = 0; i < pinnedIds.length; i++) {
    const id = pinnedIds[i];
    if (!pinRank.has(id)) pinRank.set(id, i);
  }

  const indexed = items.map((item, index) => ({ item, index }));
  const pinned: typeof indexed = [];
  const unpinned: typeof indexed = [];

  for (const entry of indexed) {
    if (pinRank.has(entry.item.progress.metaId)) pinned.push(entry);
    else unpinned.push(entry);
  }

  pinned.sort((a, b) => {
    const rankDiff = (pinRank.get(a.item.progress.metaId) ?? 0) - (pinRank.get(b.item.progress.metaId) ?? 0);
    return rankDiff || a.index - b.index;
  });

  if (sort === "recent") {
    unpinned.sort((a, b) => (b.item.progress.updatedAt - a.item.progress.updatedAt) || (a.index - b.index));
  } else if (sort === "almost-done") {
    unpinned.sort((a, b) => {
      const fracDiff =
        watchedFractionOf(b.item.progress, b.item.upNext) -
        watchedFractionOf(a.item.progress, a.item.upNext);
      if (fracDiff !== 0) return fracDiff;
      return (b.item.progress.updatedAt - a.item.progress.updatedAt) || (a.index - b.index);
    });
  } else if (sort === "alpha") {
    unpinned.sort((a, b) => {
      const nameDiff = a.item.progress.name.localeCompare(b.item.progress.name, undefined, {
        sensitivity: "base",
        numeric: true,
      });
      return nameDiff || (b.item.progress.updatedAt - a.item.progress.updatedAt) || (a.index - b.index);
    });
  }

  return [...pinned, ...unpinned].map((e) => e.item);
}

// --- Transient Undo-dismiss state (cleared by ContinueUndoToast onDismiss, respecting pauseOnHover) ---

const dismissedStore = createStore<DismissedContinue | null>(null);
let dismissSeq = 0;
let dismissedRecordedAt = 0;

function isDismissedFresh(rec: DismissedContinue | null): rec is DismissedContinue {
  return !!rec && Date.now() - dismissedRecordedAt <= CONTINUE_UNDO_TTL_MS;
}

export function touchDismissedContinue(): void {
  if (dismissedStore.get()) dismissedRecordedAt = Date.now();
}

export function getDismissedContinue(): DismissedContinue | null {
  const rec = dismissedStore.get();
  if (!rec) return null;
  if (!isDismissedFresh(rec)) {
    dismissedStore.set(null);
    return null;
  }
  return rec;
}

export function useDismissedContinue(): DismissedContinue | null {
  const rec = dismissedStore.use();
  return isDismissedFresh(rec) ? rec : null;
}

export function clearDismissedContinue(): void {
  dismissedRecordedAt = 0;
  dismissedStore.set(null);
}

export function rememberDismissedContinue(entry: Progress, now = Date.now()): DismissedContinue {
  const record: DismissedContinue = {
    entry: { ...entry },
    dismissedAt: now,
    key: ++dismissSeq,
  };
  dismissedRecordedAt = Date.now();
  dismissedStore.set(record);
  return record;
}

export async function undoLastContinueDismiss(qc?: QueryClient): Promise<Progress | null> {
  const current = getDismissedContinue();
  if (!current) return null;
  clearDismissedContinue();

  await api.saveProgress(current.entry);
  const targets = qc && qc !== queryClient ? [qc, queryClient] : [queryClient];
  for (const client of targets) {
    void client.invalidateQueries({ queryKey: keys.progress(current.entry.metaId) });
    void client.invalidateQueries({ queryKey: keys.continue });
    void client.invalidateQueries({ queryKey: keys.history });
  }
  sync.schedule();
  if (isWatched(current.entry.position, current.entry.duration)) {
    const videos = [{ videoId: current.entry.videoId, type: current.entry.type }];
    void noteTraktWatched(videos, true);
    void noteSimklWatched(videos, true);
  }
  return current.entry;
}
