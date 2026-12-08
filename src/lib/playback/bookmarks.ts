import { useSyncExternalStore } from "react";
import { storeLocal } from "../errors";
import { formatTime } from "../format";
import { t as tr } from "../i18n";
import { isRecord, num, str, storedJson } from "../parse";
import { createListeners } from "../store";

export const BOOKMARKS_STORAGE_KEY = "polar.bookmarks.v1";
export const MAX_BOOKMARKS_PER_VIDEO = 50;
export const MAX_BOOKMARK_VIDEOS = 200;
export const MIN_AB_LOOP_SPAN = 0.5;
const MAX_LABEL_LEN = 120;

export interface AbLoopState {
  readonly a: number | null;
  readonly b: number | null;
}

export type AbLoopCycleAction = "set-a" | "set-b" | "clear" | "rejected";

export interface AbLoopCycleResult {
  readonly state: AbLoopState;
  readonly hint: string;
  readonly action: AbLoopCycleAction;
}

export const EMPTY_AB_LOOP: AbLoopState = Object.freeze({ a: null, b: null });

function clampTime(time: number, duration?: number): number {
  if (!Number.isFinite(time) || time < 0) return 0;
  const bounded = duration !== undefined && Number.isFinite(duration) && duration > 0 ? Math.min(time, duration) : time;
  return Math.round(bounded * 1000) / 1000;
}

export function isAbLoopActive(state: AbLoopState | null | undefined): boolean {
  return !!state && state.a != null && state.b != null && state.b - state.a >= MIN_AB_LOOP_SPAN;
}

export function clearLoop(): AbLoopState {
  return EMPTY_AB_LOOP;
}

export function setPointA(state: AbLoopState, time: number, duration?: number): AbLoopState {
  const a = clampTime(time, duration);
  if (state.b == null) return { a, b: null };
  if (Math.abs(state.b - a) < MIN_AB_LOOP_SPAN) return { a, b: null };
  if (a > state.b) {
    // If B was already set without A, swap into a valid A-B range; otherwise start a fresh range at A.
    return state.a == null ? { a: state.b, b: a } : { a, b: null };
  }
  return { a, b: state.b };
}

export function setPointB(state: AbLoopState, time: number, duration?: number): AbLoopState {
  const b = clampTime(time, duration);
  if (state.a == null) return { a: null, b };
  if (Math.abs(b - state.a) < MIN_AB_LOOP_SPAN) return state;
  if (b < state.a) return { a: b, b: state.a };
  return { a: state.a, b };
}

export function cycleAbLoop(state: AbLoopState, currentTime: number, duration?: number): AbLoopCycleResult {
  if (state.a != null && state.b != null) {
    return { state: EMPTY_AB_LOOP, hint: tr("player.bookmarks.loopCleared"), action: "clear" };
  }
  const t = clampTime(currentTime, duration);
  if (state.a == null) {
    const next: AbLoopState = { a: t, b: null };
    return { state: next, hint: tr("player.bookmarks.loopStartSet", { time: formatTime(t) }), action: "set-a" };
  }
  if (Math.abs(t - state.a) < MIN_AB_LOOP_SPAN) {
    return { state, hint: tr("player.bookmarks.loopMinSpan"), action: "rejected" };
  }
  const next: AbLoopState = t < state.a ? { a: t, b: state.a } : { a: state.a, b: t };
  return {
    state: next,
    hint: tr("player.bookmarks.loopingRange", { start: formatTime(next.a!), end: formatTime(next.b!) }),
    action: "set-b",
  };
}

export function shouldLoopBack(state: AbLoopState | null | undefined, currentTime: number): boolean {
  return isAbLoopActive(state) && Number.isFinite(currentTime) && currentTime >= state!.b!;
}

export function abLoopStatusLabel(state: AbLoopState | null | undefined): string {
  if (!state) return "";
  if (state.a != null && state.b != null) return `${formatTime(state.a)} - ${formatTime(state.b)}`;
  if (state.a != null) return `A ${formatTime(state.a)}`;
  if (state.b != null) return `B ${formatTime(state.b)}`;
  return "";
}

// --- Persistent per-video scene timestamp bookmarks ---

export interface VideoBookmark {
  readonly id: string;
  readonly time: number;
  readonly label: string;
  readonly createdAt: number;
}

interface VideoBookmarkBucket {
  used: number;
  items: readonly VideoBookmark[];
}

interface StoredBookmarks {
  v: 1;
  videos: Record<string, VideoBookmarkBucket>;
}

type BookmarkStorage = Pick<Storage, "getItem" | "setItem" | "removeItem">;

const EMPTY_BOOKMARKS: readonly VideoBookmark[] = Object.freeze([]);
let idSeq = 0;

function safeDefaultStorage(): BookmarkStorage | undefined {
  try {
    return typeof localStorage === "undefined" ? undefined : localStorage;
  } catch {
    return undefined;
  }
}

function sanitizeLabel(label: string | undefined): string {
  return (label ?? "").trim().replace(/\s+/g, " ").slice(0, MAX_LABEL_LEN);
}

function sortBookmarks(items: VideoBookmark[]): VideoBookmark[] {
  return items.sort((a, b) => a.time - b.time || a.createdAt - b.createdAt || a.id.localeCompare(b.id));
}

function enforceVideoBookmarkCap(items: VideoBookmark[]): VideoBookmark[] {
  if (items.length <= MAX_BOOKMARKS_PER_VIDEO) return sortBookmarks(items);
  // Keep the most recently created bookmarks, then sort chronologically by playback time.
  const kept = [...items]
    .sort((a, b) => b.createdAt - a.createdAt || b.id.localeCompare(a.id))
    .slice(0, MAX_BOOKMARKS_PER_VIDEO);
  return sortBookmarks(kept);
}

function parseBookmark(raw: unknown): VideoBookmark | undefined {
  if (!isRecord(raw)) return undefined;
  const id = str(raw.id)?.trim();
  const time = num(raw.time);
  const createdAt = num(raw.createdAt);
  if (!id || time === undefined || time < 0) return undefined;
  return {
    id,
    time: clampTime(time),
    label: sanitizeLabel(str(raw.label)),
    createdAt: createdAt !== undefined && createdAt >= 0 ? createdAt : 0,
  };
}

function pruneVideos(videos: Record<string, VideoBookmarkBucket>): Record<string, VideoBookmarkBucket> {
  const entries = Object.entries(videos).filter(([, bucket]) => bucket.items.length > 0);
  if (entries.length <= MAX_BOOKMARK_VIDEOS) return Object.fromEntries(entries);
  entries.sort((a, b) => b[1].used - a[1].used);
  return Object.fromEntries(entries.slice(0, MAX_BOOKMARK_VIDEOS));
}

function readStore(storage: Pick<Storage, "getItem"> | undefined): StoredBookmarks {
  const raw = storedJson(storage, BOOKMARKS_STORAGE_KEY);
  const videos: Record<string, VideoBookmarkBucket> = {};
  if (!isRecord(raw) || !isRecord(raw.videos)) return { v: 1, videos };
  for (const [videoId, bucket] of Object.entries(raw.videos)) {
    if (!videoId || !isRecord(bucket) || !Array.isArray(bucket.items)) continue;
    const seen = new Set<string>();
    const parsed: VideoBookmark[] = [];
    for (const entry of bucket.items) {
      const bm = parseBookmark(entry);
      if (!bm || seen.has(bm.id)) continue;
      seen.add(bm.id);
      parsed.push(bm);
    }
    if (!parsed.length) continue;
    const used = num(bucket.used);
    videos[videoId] = {
      used: used !== undefined && used >= 0 ? used : 0,
      items: enforceVideoBookmarkCap(parsed),
    };
  }
  return { v: 1, videos: pruneVideos(videos) };
}

function nextBookmarkId(now: number): string {
  idSeq = (idSeq + 1) % 1_000_000;
  return `bm_${now.toString(36)}_${idSeq.toString(36)}`;
}

let customStorage: BookmarkStorage | undefined;
let hasCustomStorage = false;
let loaded = false;
let state: StoredBookmarks = { v: 1, videos: {} };
const listeners = createListeners();

function activeStorage(): BookmarkStorage | undefined {
  return hasCustomStorage ? customStorage : safeDefaultStorage();
}

function ensureLoaded(): StoredBookmarks {
  if (!loaded) {
    state = readStore(activeStorage());
    loaded = true;
  }
  return state;
}

function persist(next: StoredBookmarks) {
  state = { v: 1, videos: pruneVideos(next.videos) };
  loaded = true;
  storeLocal(BOOKMARKS_STORAGE_KEY, JSON.stringify(state), activeStorage());
  listeners.emit();
}

export function bookmarksForVideo(videoId: string | null | undefined): readonly VideoBookmark[] {
  const key = videoId?.trim();
  if (!key) return EMPTY_BOOKMARKS;
  return ensureLoaded().videos[key]?.items ?? EMPTY_BOOKMARKS;
}

export function addBookmark(videoId: string, time: number, label?: string, now = Date.now()): VideoBookmark | null {
  const key = videoId.trim();
  if (!key) return null;
  const cur = ensureLoaded();
  const prev = cur.videos[key]?.items ?? [];
  const bookmark: VideoBookmark = {
    id: nextBookmarkId(now),
    time: clampTime(time),
    label: sanitizeLabel(label),
    createdAt: now,
  };
  const nextItems = enforceVideoBookmarkCap([...prev, bookmark]);
  persist({
    v: 1,
    videos: {
      ...cur.videos,
      [key]: { used: now, items: nextItems },
    },
  });
  return bookmark;
}

export function updateBookmarkLabel(videoId: string, id: string, label: string, now = Date.now()): VideoBookmark | null {
  const key = videoId.trim();
  if (!key || !id) return null;
  const cur = ensureLoaded();
  const bucket = cur.videos[key];
  if (!bucket) return null;
  const idx = bucket.items.findIndex((b) => b.id === id);
  if (idx < 0) return null;
  const nextLabel = sanitizeLabel(label);
  const existing = bucket.items[idx];
  if (existing.label === nextLabel) return existing;
  const updated: VideoBookmark = { ...existing, label: nextLabel };
  const nextItems = bucket.items.slice();
  nextItems[idx] = updated;
  persist({
    v: 1,
    videos: {
      ...cur.videos,
      [key]: { used: now, items: nextItems },
    },
  });
  return updated;
}

export const renameBookmark = updateBookmarkLabel;

export function removeBookmark(videoId: string, id: string, now = Date.now()): boolean {
  const key = videoId.trim();
  if (!key || !id) return false;
  const cur = ensureLoaded();
  const bucket = cur.videos[key];
  if (!bucket) return false;
  const nextItems = bucket.items.filter((b) => b.id !== id);
  if (nextItems.length === bucket.items.length) return false;
  const nextVideos = { ...cur.videos };
  if (nextItems.length === 0) {
    delete nextVideos[key];
  } else {
    nextVideos[key] = { used: now, items: nextItems };
  }
  persist({ v: 1, videos: nextVideos });
  return true;
}

export function clearBookmarksForVideo(videoId: string): void {
  const key = videoId.trim();
  if (!key) return;
  const cur = ensureLoaded();
  if (!cur.videos[key]) return;
  const nextVideos = { ...cur.videos };
  delete nextVideos[key];
  persist({ v: 1, videos: nextVideos });
}

export function reloadBookmarks(): void {
  state = readStore(activeStorage());
  loaded = true;
  listeners.emit();
}

export function resetBookmarksStore(storage?: BookmarkStorage): void {
  hasCustomStorage = arguments.length > 0;
  customStorage = storage;
  state = readStore(activeStorage());
  loaded = true;
  listeners.emit();
}

export function subscribeBookmarks(fn: () => void): () => void {
  return listeners.subscribe(fn);
}

export function useVideoBookmarks(videoId: string | null | undefined): readonly VideoBookmark[] {
  return useSyncExternalStore(
    listeners.subscribe,
    () => bookmarksForVideo(videoId),
    () => EMPTY_BOOKMARKS,
  );
}
