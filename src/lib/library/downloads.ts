import { call } from "../platform/bridge";
import { isDesktop } from "../platform/device";
import { useQuery } from "@tanstack/react-query";
import { useCallback, useSyncExternalStore } from "react";
import { queryClient } from "../net/queries";
import { errorMessage } from "../errors";
import type { ContentType, MetaPreview, RankedStream, Stream, Video } from "../types";
import { api } from "../api";
import { isDirectDownloadUrl, runBatch, type BatchDeps } from "./batchDownloads";

/**
 * Downloads (src-tauri/src/downloads.rs): a movie or an episode saved to this
 * device. You pick the source (the download sheet shows the same list as
 * Sources), then the backend copies it down. The list is polled while
 * anything is moving; nothing else needs live updates.
 */

export type DownloadState = "downloading" | "paused" | "done" | "failed";

export interface Download {
  /** The video id: one download per movie or episode. */
  id: string;
  metaId: string;
  type: ContentType;
  name: string;
  poster?: string;
  background?: string;
  logo?: string;
  season?: number;
  episode?: number;
  episodeTitle?: string;
  thumbnail?: string;
  quality: string;
  file: string;
  received: number;
  total?: number;
  state: DownloadState;
  error?: string;
  addedAt: number;
}

const downloadsKey = ["downloads"] as const;

const downloadsQueryOptions = {
  queryKey: downloadsKey,
  queryFn: () => call<Download[]>("downloads_list"),
  // Poll only while a transfer is running.
  refetchInterval: (q: { state: { data?: Download[] } }) => (q.state.data?.some((d) => d.state === "downloading") ? 1000 : false),
  staleTime: Infinity,
};

const downloadsIndexCache = new WeakMap<Download[], Map<string, Download>>();
function downloadById(list: Download[] | undefined, id: string): Download | undefined {
  if (!list || list.length === 0) return undefined;
  let map = downloadsIndexCache.get(list);
  if (!map) {
    map = new Map();
    for (let i = 0; i < list.length; i++) map.set(list[i].id, list[i]);
    downloadsIndexCache.set(list, map);
  }
  return map.get(id);
}

export function useDownloads() {
  return useQuery(downloadsQueryOptions);
}

/** Subscribe to a derived slice of downloads so unrelated 1 Hz progress ticks don't re-render. */
export function useDownloadsSelect<T>(select: (data: Download[]) => T, enabled = true) {
  return useQuery({ ...downloadsQueryOptions, select, enabled });
}

/** Where new downloads go and how much room is left there (`free` null when the system won't say: the page leaves it out). */
export interface DownloadsStorage {
  dir: string;
  free: number | null;
  /** A folder chosen on this device (downloadFolder.ts), not the default. */
  custom: boolean;
}

/** Under the list's key, so every change to the list asks again. */
export function useDownloadsStorage() {
  return useQuery({ queryKey: [...downloadsKey, "storage"], queryFn: () => call<DownloadsStorage>("downloads_storage"), staleTime: 30_000 });
}

const refresh = () => queryClient.invalidateQueries({ queryKey: downloadsKey });

// --- Starting: finding a source takes a moment and can fail; the button shows both.

type Pending = { kind: "finding" } | { kind: "error"; message: string };
const pending = new Map<string, Pending>();
const pendingListeners = new Map<string, Set<() => void>>();
const leavingListeners = new Map<string, Set<() => void>>();
const allLeavingListeners = new Set<() => void>();
const noopUnsub = () => {};

function subscribeKey(map: Map<string, Set<() => void>>, id: string, l: () => void) {
  let set = map.get(id);
  if (!set) {
    set = new Set();
    map.set(id, set);
  }
  set.add(l);
  return () => {
    set.delete(l);
    if (set.size === 0) map.delete(id);
  };
}

function emitKey(map: Map<string, Set<() => void>>, id: string) {
  const set = map.get(id);
  if (set) set.forEach((l) => l());
}

const setPending = (id: string, p: Pending | null) => {
  if (p) pending.set(id, p);
  else pending.delete(id);
  emitKey(pendingListeners, id);
};

/**
 * Where one video stands: its download record, or that it's being started, or why that failed.
 * Uses a granular React Query `select` (with structural sharing) and per-id external store
 * subscription so 1 Hz progress polls on an active download don't re-render every other row.
 */
export function useDownload(videoId: string | undefined) {
  const select = useCallback((list: Download[]) => (videoId ? downloadById(list, videoId) : undefined), [videoId]);
  const { data: download } = useQuery({ ...downloadsQueryOptions, select, enabled: !!videoId });
  const subscribePending = useCallback(
    (l: () => void) => (videoId ? subscribeKey(pendingListeners, videoId, l) : noopUnsub),
    [videoId],
  );
  const p = useSyncExternalStore(subscribePending, () => (videoId ? pending.get(videoId) : undefined));
  return { download, pending: p };
}

/** A source the backend can copy as a file: a link. */
export const downloadable = (s: Stream) => !!s.url;

/** Start downloading `pick`, the source chosen in the download sheet. Resolves with why it couldn't start, or null. */
export async function startDownload(item: MetaPreview, video: Video | undefined, pick: RankedStream): Promise<string | null> {
  const type = item.type;
  const videoId = video?.id ?? item.id;
  setPending(videoId, { kind: "finding" });
  try {
    if (!downloadable(pick.stream)) throw new Error("This source plays in a browser and can't be downloaded.");
    if (!isDirectDownloadUrl(pick.stream.url)) {
      throw new Error("This source is a segmented stream (HLS/DASH) and can't be saved as a single file. Choose a direct video source.");
    }
    await call("download_start", {
      req: {
        metaId: item.id,
        type,
        videoId,
        name: item.name,
        poster: item.poster ?? null,
        background: item.background ?? null,
        logo: item.logo ?? null,
        season: video?.season ?? null,
        episode: video?.episode ?? null,
        episodeTitle: video?.title ?? null,
        thumbnail: video?.thumbnail ?? null,
        quality: pick.label.replace(/ · [\d.]+ [MG]B$/, ""),
        stream: pick.stream,
      },
    });
    setPending(videoId, null);
  } catch (e) {
    const message = errorMessage(e);
    setPending(videoId, { kind: "error", message });
    await refresh();
    return message;
  }
  await refresh();
  return null;
}

/** Downloads `videos` of a show as one batch (batchDownloads.ts), with the app's sources and downloads. */
export function downloadBatch(key: string, item: MetaPreview, videos: Video[]) {
  return runBatch(key, item, videos, batchDeps(item));
}

/** The app's sources and downloads, as the batch runner takes them. */
export function batchDeps(item: MetaPreview): BatchDeps {
  return {
    sources: (video) => api.streams(item.type, video.id).then((r) => r.streams),
    start: startDownload,
    status: async (id) => {
      const d = (await call<Download[]>("downloads_list")).find((x) => x.id === id);
      return d && { state: d.state, fraction: downloadFraction(d), error: d.error };
    },
    pause: pauseDownload,
    resume: resumeDownload,
    remove: removeDownload,
    sleep: (ms) => new Promise((r) => setTimeout(r, ms)),
  };
}

export async function pauseDownload(id: string) {
  await call("download_pause", { id });
  await refresh();
}

export async function resumeDownload(id: string) {
  await call("download_resume", { id });
  await refresh();
}

// --- Leaving: a removed download's row folds away before it's gone from the list.

/** How long the exit takes; matches `.download-row[data-leaving]` in screens.css. */
const LEAVE_MS = 220;
const leaving = new Set<string>();
const subscribeAllLeaving = (l: () => void) => {
  allLeavingListeners.add(l);
  return () => allLeavingListeners.delete(l);
};
function emitLeaving(id: string) {
  emitKey(leavingListeners, id);
  allLeavingListeners.forEach((l) => l());
}
function emitLeavingMany(ids: string[]) {
  for (let i = 0; i < ids.length; i++) emitKey(leavingListeners, ids[i]);
  allLeavingListeners.forEach((l) => l());
}

/** True while `id`'s row is playing its exit. */
export function useLeaving(id: string) {
  const sub = useCallback((l: () => void) => subscribeKey(leavingListeners, id, l), [id]);
  return useSyncExternalStore(sub, () => leaving.has(id));
}

/** True while every one of `ids` is leaving (a title's last rows going: the title goes too). */
export function useAllLeaving(ids: string[]) {
  return useSyncExternalStore(subscribeAllLeaving, () => ids.length > 0 && ids.every((id) => leaving.has(id)));
}

export async function removeDownload(id: string) {
  setPending(id, null);
  leaving.add(id);
  emitLeaving(id);
  await new Promise((r) => setTimeout(r, LEAVE_MS));
  try {
    await call("download_remove", { id });
    await refresh();
  } finally {
    leaving.delete(id);
    emitLeaving(id);
  }
}

/** Several at once (a title, a season, everything watched, a selection): all fold away together, then go. */
export async function removeDownloads(ids: string[]) {
  if (!ids.length) return;
  for (const id of ids) {
    setPending(id, null);
    leaving.add(id);
  }
  emitLeavingMany(ids);
  await new Promise((r) => setTimeout(r, LEAVE_MS));
  try {
    for (const id of ids) await call("download_remove", { id });
  } finally {
    await refresh();
    for (const id of ids) leaving.delete(id);
    emitLeavingMany(ids);
  }
}

/**
 * Whether a download can be shown in a file manager: on desktop only. On Android and iOS downloads live in
 * the app's own storage (app_data_dir/downloads), which no file manager opens, and the player plays them from there.
 */
export const canRevealDownloads = isDesktop;

/** Show the file in Explorer / Finder. */
export const revealDownload = (id: string) => call("download_reveal", { id });

/** 0–1, or undefined while the size is unknown. */
export const downloadFraction = (d: Download) => (d.total ? Math.min(1, d.received / d.total) : undefined);

/** A path on this machine (a download), not a URL. Mirrors `is_local` in downloads.rs. */
export const isLocalFile = (url?: string) => !!url && !url.includes("://") && /^([a-zA-Z]:[\\/]|\/)/.test(url);

/** The stream to hand the player: the file on disk. */
export const localStream = (d: Download): Stream => ({ url: d.file, title: d.quality });

/** The file to play for `videoId` when it's downloaded and complete; a title's Play picks it before any add-on. */
export function downloadedStream(downloads: Download[] | undefined, videoId: string): Stream | undefined {
  const d = downloadById(downloads, videoId);
  return d && d.state === "done" ? localStream(d) : undefined;
}
