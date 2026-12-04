import { storedJson, strings } from "../parse";
import { createStore } from "../store";
import type { MetaPreview, Video } from "../types";
import { downloadableEpisodes, type Batch, type Hold } from "./batchDownloads";

export type AutoSettings = { keep: number; removeWatched: boolean };
export type AutoRun = { showId: string; name: string; videos: Video[] };
export interface AutoDeps {
  settings(): AutoSettings;
  downloaded(videoId: string): Promise<boolean>;
  run(key: string, item: MetaPreview, videos: Video[]): Promise<Batch>;
  remove(videoId: string): Promise<void>;
  sleep(ms: number): Promise<void>;
}

export const REMOVE_AFTER_MS = 5000;
export const MIN_FREE_BYTES = 2_000_000_000;
export const autoKey = (showId: string) => `auto:${showId}`;

export const autoHold = (mobileData: boolean, free: number | null | undefined): Hold | null =>
  mobileData ? { kind: "wait", reason: "Waiting for Wi-Fi" }
    : free != null && free < MIN_FREE_BYTES ? { kind: "stop", reason: "Stopped: not enough free space" }
    : null;

export function nextEpisodes(videos: Video[], videoId: string, n: number): Video[] {
  const list = n > 0 ? downloadableEpisodes(videos) : [];
  const i = list.findIndex((v) => v.id === videoId);
  return i < 0 ? [] : list.slice(i + 1, i + 1 + n);
}

const [STORE_KEY, STORE_MAX] = ["polar.autoDownloaded", 500];
const safeStorage = () => { try { return globalThis.localStorage; } catch { return undefined; } };

let queuedIds = new Set(strings(storedJson(safeStorage(), STORE_KEY)));
const runs = new Map<string, AutoRun>();
const pending = new Map<string, { item: MetaPreview; videos: Video[] }>();
const toRemove = new Set<string>();
const store = createStore<{ ids: ReadonlySet<string>; runs: AutoRun[] }>({ ids: queuedIds, runs: [] });
const emit = () => store.set({ ids: new Set(queuedIds), runs: [...runs.values()] });

function remember(ids: string[]) {
  const all = [...queuedIds].filter((id) => !ids.includes(id)).concat(ids).slice(-STORE_MAX);
  queuedIds = new Set(all);
  try { safeStorage()?.setItem(STORE_KEY, JSON.stringify(all)); } catch {}
}

export const useAutoDownloads = store.use;
export const autoDownloadsNow = store.get;

async function runShow(item: MetaPreview, videos: Video[], deps: AutoDeps): Promise<void> {
  const key = autoKey(item.id);
  for (let next: { item: MetaPreview; videos: Video[] } | undefined = { item, videos }; next; next = pending.get(item.id)) {
    pending.delete(item.id);
    runs.set(item.id, { showId: item.id, name: next.item.name, videos: next.videos });
    remember(next.videos.map((v) => v.id));
    emit();
    try { await deps.run(key, next.item, next.videos); } catch {}
  }
  runs.delete(item.id);
  emit();
}

export async function episodeWatched(item: MetaPreview, videos: Video[], videoId: string, deps: AutoDeps): Promise<void> {
  const { keep, removeWatched } = deps.settings();
  if (item.type !== "series" || (keep <= 0 && !removeWatched) || !(await deps.downloaded(videoId).catch(() => false))) return;
  if (removeWatched) toRemove.add(videoId);
  const next = nextEpisodes(videos, videoId, keep);
  if (!next.length) return;
  if (runs.has(item.id)) pending.set(item.id, { item, videos: next });
  else await runShow(item, next, deps);
}

export async function episodeClosed(videoId: string, deps: Pick<AutoDeps, "remove" | "sleep" | "settings">): Promise<void> {
  if (!toRemove.delete(videoId)) return;
  await deps.sleep(REMOVE_AFTER_MS);
  if (deps.settings().removeWatched) await deps.remove(videoId);
}

export function resetAutoDownloads() {
  queuedIds = new Set();
  [runs, pending, toRemove].forEach((m) => m.clear());
  emit();
}
