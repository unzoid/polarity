import { useQuery } from "@tanstack/react-query";
import { useCallback, useSyncExternalStore } from "react";
import { api } from "../api";
import { errorMessage } from "../errors";
import { queryClient } from "../net/queries";
import { call } from "../platform/bridge";
import { isDesktop } from "../platform/device";
import type { ContentType, MetaPreview, RankedStream, Stream, Video } from "../types";
import { sleep } from "./_shared";
import { isDirectDownloadUrl, runBatch, type BatchDeps } from "./batchDownloads";

export type DownloadState = "downloading" | "paused" | "done" | "failed";
export interface DownloadsStorage { dir: string; free: number | null; custom: boolean; }
export interface Download {
  id: string; metaId: string; type: ContentType; name: string;
  poster?: string; background?: string; logo?: string;
  season?: number; episode?: number; episodeTitle?: string; thumbnail?: string;
  quality: string; file: string; received: number; total?: number;
  state: DownloadState; error?: string; addedAt: number;
}

const downloadsKey = ["downloads"] as const;
const refresh = () => queryClient.invalidateQueries({ queryKey: downloadsKey });

const downloadsQueryOptions = {
  queryKey: downloadsKey,
  queryFn: () => call<Download[]>("downloads_list"),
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

export const useDownloads = () => useQuery(downloadsQueryOptions);

/** Subscribe to a derived slice of downloads so unrelated 1 Hz progress ticks don't re-render. */
export function useDownloadsSelect<T>(select: (data: Download[]) => T, enabled = true) {
  return useQuery({ ...downloadsQueryOptions, select, enabled });
}

export const useDownloadsStorage = () =>
  useQuery({ queryKey: [...downloadsKey, "storage"], queryFn: () => call<DownloadsStorage>("downloads_storage"), staleTime: 30_000 });

type Pending = { kind: "finding" } | { kind: "error"; message: string };
const pending = new Map<string, Pending>();
const leaving = new Set<string>();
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

export const downloadable = (s: Stream) => !!s.url;

export async function startDownload(item: MetaPreview, video: Video | undefined, pick: RankedStream): Promise<string | null> {
  const videoId = video?.id ?? item.id;
  setPending(videoId, { kind: "finding" });
  try {
    if (!downloadable(pick.stream)) throw new Error("This source plays in a browser and can't be downloaded.");
    if (!isDirectDownloadUrl(pick.stream.url)) {
      throw new Error("This source is a segmented stream (HLS/DASH) and can't be saved as a single file. Choose a direct video source.");
    }
    await call("download_start", {
      req: {
        metaId: item.id, type: item.type, videoId, name: item.name,
        poster: item.poster ?? null, background: item.background ?? null, logo: item.logo ?? null,
        season: video?.season ?? null, episode: video?.episode ?? null,
        episodeTitle: video?.title ?? null, thumbnail: video?.thumbnail ?? null,
        quality: pick.label.replace(/ · [\d.]+ [MG]B$/, ""), stream: pick.stream,
      },
    });
    setPending(videoId, null);
    await refresh();
    return null;
  } catch (e) {
    const message = errorMessage(e);
    setPending(videoId, { kind: "error", message });
    await refresh();
    return message;
  }
}

export const batchDeps = (item: MetaPreview): BatchDeps => ({
  sources: (video) => api.streams(item.type, video.id).then((r) => r.streams),
  start: startDownload,
  status: async (id) => {
    const d = (await call<Download[]>("downloads_list")).find((x) => x.id === id);
    return d && { state: d.state, fraction: downloadFraction(d), error: d.error };
  },
  pause: pauseDownload, resume: resumeDownload, remove: removeDownload, sleep,
});

export const downloadBatch = (key: string, item: MetaPreview, videos: Video[]) => runBatch(key, item, videos, batchDeps(item));
const callAndRefresh = async (cmd: string, id: string) => {
  await call(cmd, { id });
  await refresh();
};
export const pauseDownload = (id: string) => callAndRefresh("download_pause", id);
export const resumeDownload = (id: string) => callAndRefresh("download_resume", id);

const subscribeAllLeaving = (l: () => void) => {
  allLeavingListeners.add(l);
  return () => allLeavingListeners.delete(l);
};
function emitLeavingMany(ids: string[]) {
  for (let i = 0; i < ids.length; i++) emitKey(leavingListeners, ids[i]);
  allLeavingListeners.forEach((l) => l());
}

export function useLeaving(id: string) {
  const sub = useCallback((l: () => void) => subscribeKey(leavingListeners, id, l), [id]);
  return useSyncExternalStore(sub, () => leaving.has(id));
}
export function useAllLeaving(ids: string[]) {
  return useSyncExternalStore(subscribeAllLeaving, () => ids.length > 0 && ids.every((id) => leaving.has(id)));
}
export const removeDownload = (id: string) => removeDownloads([id]);

const DEFAULT_REMOVE_DELAY_MS = 220;
let removeDelayMs = DEFAULT_REMOVE_DELAY_MS;

/** Test-only hook: overrides the exit animation delay before `download_remove`, returning a restore callback. */
export function setRemoveDelayForTests(ms: number): () => void {
  const prev = removeDelayMs;
  removeDelayMs = ms;
  return () => { removeDelayMs = prev; };
}

export async function removeDownloads(ids: string[]) {
  if (!ids.length) return;
  for (const id of ids) {
    if (pending.delete(id)) emitKey(pendingListeners, id);
    leaving.add(id);
  }
  emitLeavingMany(ids);
  if (removeDelayMs > 0) await sleep(removeDelayMs);
  try {
    for (const id of ids) await call("download_remove", { id });
  } finally {
    await refresh();
    for (const id of ids) leaving.delete(id);
    emitLeavingMany(ids);
  }
}

export const canRevealDownloads = isDesktop;
export const revealDownload = (id: string) => call("download_reveal", { id });
export const downloadFraction = (d: Download) => (d.total ? Math.min(1, d.received / d.total) : undefined);
export const isLocalFile = (url?: string) => !!url && !url.includes("://") && /^([a-zA-Z]:[\\/]|\/)/.test(url);
export const localStream = (d: Download): Stream => ({ url: d.file, title: d.quality });
export function downloadedStream(downloads: Download[] | undefined, videoId: string): Stream | undefined {
  const d = downloadById(downloads, videoId);
  return d && d.state === "done" ? localStream(d) : undefined;
}
