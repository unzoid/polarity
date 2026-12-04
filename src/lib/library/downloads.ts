import { useQuery } from "@tanstack/react-query";
import { useSyncExternalStore } from "react";
import { api } from "../api";
import { errorMessage } from "../errors";
import { queryClient } from "../net/queries";
import { call } from "../platform/bridge";
import { isDesktop } from "../platform/device";
import { createListeners } from "../store";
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

export const useDownloads = () =>
  useQuery({
    queryKey: downloadsKey,
    queryFn: () => call<Download[]>("downloads_list"),
    refetchInterval: (q) => (q.state.data?.some((d) => d.state === "downloading") ? 1000 : false),
    staleTime: Infinity,
  });

export const useDownloadsStorage = () =>
  useQuery({ queryKey: [...downloadsKey, "storage"], queryFn: () => call<DownloadsStorage>("downloads_storage"), staleTime: 30_000 });

type Pending = { kind: "finding" } | { kind: "error"; message: string };
const pending = new Map<string, Pending>();
const leaving = new Set<string>();
const listeners = createListeners();
const setPending = (id: string, p: Pending | null) => {
  if (p) pending.set(id, p);
  else pending.delete(id);
  listeners.emit();
};

export function useDownload(videoId: string | undefined) {
  const { data } = useDownloads();
  return {
    download: videoId ? data?.find((d) => d.id === videoId) : undefined,
    pending: useSyncExternalStore(listeners.subscribe, () => (videoId ? pending.get(videoId) : undefined)),
  };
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
export const useLeaving = (id: string) => useSyncExternalStore(listeners.subscribe, () => leaving.has(id));
export const useAllLeaving = (ids: string[]) => useSyncExternalStore(listeners.subscribe, () => ids.length > 0 && ids.every((id) => leaving.has(id)));
export const removeDownload = (id: string) => removeDownloads([id]);

export async function removeDownloads(ids: string[]) {
  if (!ids.length) return;
  for (const id of ids) {
    pending.delete(id);
    leaving.add(id);
  }
  listeners.emit();
  await sleep(220);
  try {
    for (const id of ids) await call("download_remove", { id });
  } finally {
    await refresh();
    for (const id of ids) leaving.delete(id);
    listeners.emit();
  }
}

export const canRevealDownloads = isDesktop;
export const revealDownload = (id: string) => call("download_reveal", { id });
export const downloadFraction = (d: Download) => (d.total ? Math.min(1, d.received / d.total) : undefined);
export const isLocalFile = (url?: string) => !!url && !url.includes("://") && /^([a-zA-Z]:[\\/]|\/)/.test(url);
export const localStream = (d: Download): Stream => ({ url: d.file, title: d.quality });
export const downloadedStream = (downloads: Download[] | undefined, videoId: string): Stream | undefined => {
  const d = downloads?.find((x) => x.id === videoId && x.state === "done");
  return d && localStream(d);
};
