import { useSyncExternalStore } from "react";
import { storeLocal } from "../errors";
import { contentType, count, isRecord, num, str, storedJson } from "../parse";
import { createListeners } from "../store";
import type { ContentType, MetaPreview, Progress } from "../types";

export interface QueueItem {
  uid: string;
  metaId: string;
  type: ContentType;
  name: string;
  poster?: string;
  background?: string;
  videoId?: string;
  season?: number;
  episode?: number;
  episodeTitle?: string;
  addedAt: number;
}

export type QueueItemInput = Omit<QueueItem, "uid" | "addedAt"> & Partial<Pick<QueueItem, "uid" | "addedAt">>;

export interface PlayQueueToast {
  id: number;
  message: string;
  detail?: string;
  /** Poster of the title the toast is about, shown in place of the queue glyph. */
  poster?: string;
  /** Set only when the item was newly added, so Undo removes exactly what this action put in. */
  undoUid?: string;
}

export const MAX_QUEUE_ITEMS = 100;
const LOCAL = "local";
const storageKey = (space: string) => `polar.playQueue.${space}`;

function safeLocalStorage(): Storage | undefined {
  try {
    return typeof localStorage === "undefined" ? undefined : localStorage;
  } catch {
    return undefined;
  }
}

let uidCounter = 0;
function makeUid(): string {
  try {
    if (typeof crypto !== "undefined" && typeof crypto.randomUUID === "function") return crypto.randomUUID();
  } catch {
    // Fallback below.
  }
  return `q-${Date.now().toString(36)}-${++uidCounter}`;
}

/** Stable deduplication key for a queued item (`videoId ?? metaId`). */
export const queueKeyOf = (item: Pick<QueueItem, "metaId" | "videoId">): string => item.videoId ?? item.metaId;

/** Format a compact episode label (`S1:E4` or `S1:E4 · Title`) when season & episode are present. */
export function queueEpisodeBadge(item: Pick<QueueItem, "season" | "episode" | "episodeTitle">): string | undefined {
  if (item.season == null || item.episode == null) return undefined;
  const code = `S${item.season}:E${item.episode}`;
  const title = item.episodeTitle?.trim();
  return title ? `${code} · ${title}` : code;
}

/** Build a `QueueItemInput` from a card's `MetaPreview` and optional episode/continue `Progress`. */
export function queueItemFromCard(item: MetaPreview, entry?: Progress): QueueItemInput {
  const isEpisode = item.type === "series" && entry?.season != null && entry.episode != null;
  const videoId = entry?.videoId ?? (item.type === "movie" ? item.id : undefined);
  return {
    metaId: entry?.metaId || item.id,
    type: entry?.type || item.type,
    name: item.name || entry?.name || "",
    ...(item.poster || entry?.poster ? { poster: item.poster ?? entry?.poster } : {}),
    ...(item.background || entry?.background ? { background: item.background ?? entry?.background } : {}),
    ...(videoId ? { videoId } : {}),
    ...(isEpisode ? { season: entry.season, episode: entry.episode } : {}),
    ...(isEpisode && entry.episodeTitle?.trim() ? { episodeTitle: entry.episodeTitle.trim() } : {}),
  };
}

/** Convert a `QueueItem` back into a `MetaPreview` (e.g. for detail navigation or `createPlaylistOf`). */
export function queueItemToPreview(item: QueueItem): MetaPreview {
  return {
    id: item.metaId,
    type: item.type,
    name: item.name,
    ...(item.poster ? { poster: item.poster } : {}),
    ...(item.background ? { background: item.background } : {}),
  };
}

export function readQueueItem(v: unknown): QueueItem | undefined {
  if (!isRecord(v)) return undefined;
  const metaId = str(v.metaId)?.trim();
  const type = contentType(v.type);
  const name = str(v.name)?.trim();
  if (!metaId || !type || !name) return undefined;
  const uid = str(v.uid)?.trim() || makeUid();
  const poster = str(v.poster);
  const background = str(v.background);
  const videoId = str(v.videoId)?.trim();
  const season = count(v.season);
  const episode = count(v.episode);
  const episodeTitle = str(v.episodeTitle)?.trim();
  const addedAt = num(v.addedAt) ?? 0;
  return {
    uid,
    metaId,
    type,
    name,
    ...(poster ? { poster } : {}),
    ...(background ? { background } : {}),
    ...(videoId ? { videoId } : {}),
    ...(season !== undefined ? { season } : {}),
    ...(episode !== undefined ? { episode } : {}),
    ...(episodeTitle ? { episodeTitle } : {}),
    addedAt,
  };
}

/** Parse, deduplicate, and cap a persisted queue payload; resilient to corrupted or non-array data. */
export function readQueue(raw: unknown): QueueItem[] {
  if (!Array.isArray(raw)) return [];
  const seen = new Set<string>();
  const out: QueueItem[] = [];
  for (let i = 0; i < raw.length && out.length < MAX_QUEUE_ITEMS; i++) {
    const item = readQueueItem(raw[i]);
    if (!item) continue;
    const key = queueKeyOf(item);
    if (seen.has(key)) continue;
    seen.add(key);
    out.push(item);
  }
  return out;
}

function normalizeInput(input: QueueItemInput, existing?: QueueItem): QueueItem {
  const poster = input.poster ?? existing?.poster;
  const background = input.background ?? existing?.background;
  const videoId = input.videoId ?? existing?.videoId;
  const season = input.season ?? existing?.season;
  const episode = input.episode ?? existing?.episode;
  const episodeTitle = input.episodeTitle?.trim() || existing?.episodeTitle;
  return {
    uid: existing?.uid ?? input.uid ?? makeUid(),
    metaId: input.metaId,
    type: input.type,
    name: input.name,
    ...(poster ? { poster } : {}),
    ...(background ? { background } : {}),
    ...(videoId ? { videoId } : {}),
    ...(season !== undefined ? { season } : {}),
    ...(episode !== undefined ? { episode } : {}),
    ...(episodeTitle ? { episodeTitle } : {}),
    addedAt: input.addedAt ?? existing?.addedAt ?? Date.now(),
  };
}

// --- Pure queue transforms --------------------------------------------------

export function playNextInList(
  items: readonly QueueItem[],
  input: QueueItemInput,
): { items: QueueItem[]; item: QueueItem | null; added: boolean } {
  const key = queueKeyOf(input);
  const existingIdx = items.findIndex((it) => queueKeyOf(it) === key);
  if (existingIdx < 0 && items.length >= MAX_QUEUE_ITEMS) {
    return { items: items.slice(0, MAX_QUEUE_ITEMS), item: null, added: false };
  }
  const existing = existingIdx >= 0 ? items[existingIdx] : undefined;
  const item = normalizeInput(input, existing);
  const rest = existingIdx >= 0 ? items.filter((_, i) => i !== existingIdx) : items;
  return { items: [item, ...rest].slice(0, MAX_QUEUE_ITEMS), item, added: existingIdx < 0 };
}

export function addToQueueList(items: readonly QueueItem[], input: QueueItemInput): { items: QueueItem[]; item: QueueItem | null; added: boolean } {
  const key = queueKeyOf(input);
  const existingIdx = items.findIndex((it) => queueKeyOf(it) === key);
  if (existingIdx >= 0) {
    const merged = normalizeInput(input, items[existingIdx]);
    const next = items.slice();
    next[existingIdx] = merged;
    return { items: next, item: merged, added: false };
  }
  if (items.length >= MAX_QUEUE_ITEMS) return { items: items.slice(0, MAX_QUEUE_ITEMS), item: null, added: false };
  const item = normalizeInput(input);
  return { items: [...items, item], item, added: true };
}

export function shiftQueueList(items: readonly QueueItem[]): { items: QueueItem[]; next: QueueItem | null } {
  if (!items.length) return { items: [], next: null };
  return { items: items.slice(1), next: items[0] };
}

export function removeFromQueueList(items: readonly QueueItem[], uid: string): { items: QueueItem[]; removed: boolean } {
  const next = items.filter((it) => it.uid !== uid);
  return { items: next, removed: next.length !== items.length };
}

export function moveQueueItemInList(items: readonly QueueItem[], fromIndex: number, toIndex: number): { items: QueueItem[]; moved: boolean } {
  if (
    !Number.isInteger(fromIndex) ||
    !Number.isInteger(toIndex) ||
    fromIndex < 0 ||
    toIndex < 0 ||
    fromIndex >= items.length ||
    toIndex >= items.length ||
    fromIndex === toIndex
  ) {
    return { items: items.slice(), moved: false };
  }
  const next = items.slice();
  const [moved] = next.splice(fromIndex, 1);
  next.splice(toIndex, 0, moved);
  return { items: next, moved: true };
}

export function reorderQueueList(items: readonly QueueItem[], uids: readonly string[]): QueueItem[] {
  if (!items.length) return [];
  const byUid = new Map(items.map((it) => [it.uid, it]));
  const picked = new Set<string>();
  const out: QueueItem[] = [];
  for (const uid of uids) {
    if (picked.has(uid)) continue;
    const item = byUid.get(uid);
    if (!item) continue;
    picked.add(uid);
    out.push(item);
  }
  for (const item of items) {
    if (!picked.has(item.uid)) out.push(item);
  }
  return out;
}

// --- Persistent per-profile store ------------------------------------------

const load = (space: string): QueueItem[] => readQueue(storedJson(safeLocalStorage(), storageKey(space)));

let spaceId = LOCAL;
let queue: QueueItem[] = load(spaceId);
const listeners = createListeners();
const toastListeners = createListeners<[PlayQueueToast]>();
let toastSeq = 0;

function persist(next: QueueItem[]) {
  queue = next;
  const storage = safeLocalStorage();
  if (storage) storeLocal(storageKey(spaceId), JSON.stringify(next), storage);
  listeners.emit();
}

export function emitPlayQueueToast(message: string, detail?: string, extra?: Pick<PlayQueueToast, "poster" | "undoUid">): void {
  toastListeners.emit({ id: ++toastSeq, message, ...(detail ? { detail } : {}), ...extra });
}

function emitItemToast(message: string, item: QueueItem, fresh: boolean) {
  emitPlayQueueToast(message, toastDetailFor(item), {
    ...(item.poster ? { poster: item.poster } : {}),
    ...(fresh ? { undoUid: item.uid } : {}),
  });
}

export const onPlayQueueToast = (cb: (event: PlayQueueToast) => void) => toastListeners.subscribe(cb);

export const getPlayQueue = (): readonly QueueItem[] => queue;

export const usePlayQueue = (): readonly QueueItem[] => useSyncExternalStore(listeners.subscribe, getPlayQueue, getPlayQueue);

export function setPlayQueueSpace(space: string | null): void {
  const id = space ?? LOCAL;
  if (id === spaceId) return;
  spaceId = id;
  queue = load(spaceId);
  listeners.emit();
}

export function reloadPlayQueue(): readonly QueueItem[] {
  queue = load(spaceId);
  listeners.emit();
  return queue;
}

export function forgetPlayQueue(space: string): void {
  if (space === LOCAL) return;
  try {
    safeLocalStorage()?.removeItem(storageKey(space));
  } catch {
    // ignore
  }
  if (space === spaceId) setPlayQueueSpace(null);
}

export function hasInQueue(metaId: string, videoId?: string): boolean {
  const key = videoId ?? metaId;
  return queue.some((it) => queueKeyOf(it) === key);
}

export function findInQueue(metaId: string, videoId?: string): QueueItem | undefined {
  const key = videoId ?? metaId;
  return queue.find((it) => queueKeyOf(it) === key);
}

function toastDetailFor(item: QueueItem): string {
  const ep = queueEpisodeBadge(item);
  return ep ? `${item.name} · ${ep}` : item.name;
}

export function playNext(input: QueueItemInput, opts?: { silent?: boolean }): QueueItem | null {
  const { items, item, added } = playNextInList(queue, input);
  if (!item) {
    if (!opts?.silent) emitPlayQueueToast("Queue is full", `Limit of ${MAX_QUEUE_ITEMS} items reached`);
    return null;
  }
  persist(items);
  if (!opts?.silent) emitItemToast("Added to Play Next", item, added);
  return item;
}

export function addToQueue(input: QueueItemInput, opts?: { silent?: boolean }): QueueItem | null {
  const { items, item, added } = addToQueueList(queue, input);
  if (!item) {
    if (!opts?.silent) emitPlayQueueToast("Queue is full", `Limit of ${MAX_QUEUE_ITEMS} items reached`);
    return null;
  }
  persist(items);
  if (!opts?.silent && added) emitItemToast("Added to Queue", item, true);
  return item;
}

export function shiftQueue(): QueueItem | null {
  const { items, next } = shiftQueueList(queue);
  if (!next) return null;
  persist(items);
  return next;
}

/** Pops and returns the next queued item for player auto-advance handoff. */
export const consumeNextQueuedItem = (): QueueItem | null => shiftQueue();

export function removeFromQueue(uid: string): boolean {
  const { items, removed } = removeFromQueueList(queue, uid);
  if (!removed) return false;
  persist(items);
  return true;
}

export function removeFromQueueByKey(metaId: string, videoId?: string): boolean {
  const key = videoId ?? metaId;
  const next = queue.filter((it) => queueKeyOf(it) !== key && !(videoId && !it.videoId && it.metaId === metaId));
  if (next.length === queue.length) return false;
  persist(next);
  return true;
}

export function moveQueueItem(fromIndex: number, toIndex: number): boolean {
  const { items, moved } = moveQueueItemInList(queue, fromIndex, toIndex);
  if (!moved) return false;
  persist(items);
  return true;
}

export function reorderQueue(uids: readonly string[]): void {
  const next = reorderQueueList(queue, uids);
  if (next.length === queue.length && next.every((it, i) => it.uid === queue[i].uid)) return;
  persist(next);
}

export function clearQueue(): void {
  if (!queue.length) return;
  persist([]);
}
