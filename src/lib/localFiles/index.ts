import { useQuery } from "@tanstack/react-query";
import { call, inShell, on, type Unlisten } from "../platform/bridge";
import { onFileDrag as onWindowFileDrag } from "../platform/window";
import { isDesktop } from "../platform/device";
import { shortHash } from "../party/links";
import { FILE_PREFIX, fileId, isFileId } from "./ids";
import { queryClient } from "../net/queryClient";
import { keys } from "../net/queryKeys";
import { createStore } from "../store";
import type { Route } from "../router";
import type { Meta, Stream } from "../types";

export interface LocalFile { path: string; name: string; size: number }
export interface RecentFile extends LocalFile { position: number; duration: number; openedAt: number }
export type DragState = { over: false; dropped?: boolean } | { over: true; videos: number; folders: number; others: number };

export { FILE_PREFIX, fileId, isFileId };
export const canOpenFiles = isDesktop && inShell;

const VIDEO = /\.(mp4|m4v|mkv|webm|mov|avi|wmv|flv|ts|m2ts|mts|mpg|mpeg|ogv|3gp|vob)$/i;
export const fileTitle = (name: string) => name.replace(/\.[^.]+$/, "") || name;
export const fileKind = (name: string) => (/\.([^.]+)$/.exec(name)?.[1] ?? "").toUpperCase().slice(0, 4);

const native = {
  pick: () => call<LocalFile[]>("local_pick"),
  folder: (path: string) => call<LocalFile[]>("local_folder", { path }),
  recent: () => call<RecentFile[]>("local_recent"),
  reopen: (path: string) => call<LocalFile>("local_reopen", { path }),
  seen: (path: string, position: number, duration: number, opened: boolean) => call<void>("local_seen", { path, position, duration, opened }),
  forget: (path: string | null) => call<void>("local_forget", { path }),
};

const recentQuery = { queryKey: keys.recentFiles, queryFn: () => (canOpenFiles ? native.recent() : Promise.resolve([])) };
export const useRecentFiles = () => useQuery(recentQuery);
const refreshRecent = () => void queryClient.invalidateQueries({ queryKey: keys.recentFiles });

export const recentPosition = (videoId: string): Pick<RecentFile, "position" | "duration"> | undefined =>
  queryClient.getQueryData<RecentFile[]>(keys.recentFiles)?.find((r) => fileId(r.path) === videoId);

export function filePlace(r: Pick<RecentFile, "position" | "duration"> | undefined): { length?: number; stopped?: number } {
  if (!r || !(r.duration > 0)) return {};
  return { length: r.duration, stopped: r.position > 0 && r.position < r.duration ? r.position : undefined };
}

const byId = new Map<string, LocalFile>();
export function fileStream(videoId: string): Stream | undefined {
  const f = byId.get(videoId);
  return f && { url: f.path, name: fileTitle(f.name) };
}

const collator = new Intl.Collator(undefined, { numeric: true, sensitivity: "base" });
const folderName = (path: string) => path.split(/[\\/]/).slice(-2, -1)[0] || fileTitle(path);

export function filesMeta(files: LocalFile[]): Meta {
  const series = files.length > 1;
  return {
    id: `${FILE_PREFIX}${shortHash(files.map((f) => f.path).join("\n"))}`,
    type: series ? "series" : "movie",
    name: series ? folderName(files[0].path) : fileTitle(files[0].name),
    videos: files.map((f, i) => ({ id: fileId(f.path), title: fileTitle(f.name), season: 1, episode: i + 1 })),
  };
}

export async function playFiles(files: LocalFile[], start = files[0]): Promise<Route | null> {
  if (!start) return null;
  let queue = [...files].sort((a, b) => collator.compare(a.name, b.name));
  if (files.length === 1) {
    const folder = await native.folder(start.path).catch(() => []);
    if (folder.some((f) => f.path === start.path)) queue = folder;
  }
  await queryClient.fetchQuery({ ...recentQuery, staleTime: 0 }).catch(() => []);
  const meta = filesMeta(queue);
  for (const f of queue) byId.set(fileId(f.path), f);
  queryClient.setQueryData(keys.meta(meta.type, meta.id), meta);
  const videoId = fileId(start.path);
  return { name: "player", type: meta.type, metaId: meta.id, videoId, stream: fileStream(videoId) };
}

export const pickFiles = () => native.pick();
export const playRecent = async (path: string): Promise<Route | null> => playFiles([await native.reopen(path)]);
export const forgetRecent = (path: string | null) => native.forget(path).finally(refreshRecent);
export const noteFile = (path: string, position: number, duration: number, opened = false) =>
  native.seen(path, position, duration, opened).then(refreshRecent, () => {});

export function describeDrag(paths: string[]): DragState {
  let videos = 0, folders = 0, others = 0;
  for (const p of paths) {
    if (VIDEO.test(p)) videos++;
    else if (!/\.[^\\/.]+$/.test(p)) folders++;
    else others++;
  }
  return { over: true, videos, folders, others };
}

export const onFileDrag = (handler: (state: DragState) => void): Promise<Unlisten> =>
  canOpenFiles ? onWindowFileDrag((e) => handler(e.type === "enter" ? describeDrag(e.paths) : { over: false, dropped: e.type === "drop" })) : Promise.resolve(() => {});

export const onFilesDropped = (handler: (files: LocalFile[]) => void): Promise<Unlisten> =>
  canOpenFiles ? on<LocalFile[]>("local-files://dropped", handler) : Promise.resolve(() => {});

const openFilesStore = createStore(false);
export const setOpenFilesOpen = (next: boolean) => void openFilesStore.set(next);
export const useOpenFilesOpen = openFilesStore.use;
