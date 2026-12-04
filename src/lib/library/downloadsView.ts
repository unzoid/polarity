import { storeLocal } from "../errors";
import { isRecord, storedJson, strings } from "../parse";
import type { ContentType, Progress } from "../types";
import { groupBy } from "./_shared";
import type { Download } from "./downloads";
import { foldText, titleCollator } from "./libraryView";

export type DownloadFilter = "all" | "movie" | "series" | "active";
export type DownloadSort = "recent" | "title" | "size" | "watched";

export const DOWNLOAD_FILTERS: { value: DownloadFilter; label: string }[] = [
  { value: "all", label: "All" }, { value: "movie", label: "Movies" },
  { value: "series", label: "Shows" }, { value: "active", label: "In Progress" },
];
export const DOWNLOAD_SORTS: { value: DownloadSort; label: string }[] = [
  { value: "recent", label: "Recently Downloaded" }, { value: "title", label: "Title" },
  { value: "size", label: "Size" }, { value: "watched", label: "Recently Watched" },
];
export const SEARCH_FROM = 10;

export interface DownloadSeason { key: string; season: number; items: Download[]; bytes: number; unwatched: number; }
export interface DownloadsSummary { count: number; bytes: number; }
export interface DownloadsView { open: string[]; sort: DownloadSort; filter: DownloadFilter; }
export interface DownloadTitle {
  key: string; metaId: string; type: ContentType; name: string;
  poster?: string; background?: string; logo?: string;
  items: Download[]; seasons: DownloadSeason[];
  bytes: number; unwatched: number; addedAt: number; watchedAt: number;
}

export const bytesOnDisk = (d: Download) => (d.state === "done" ? (d.total ?? d.received) : d.received);
export const isActive = (d: Download) => d.state !== "done";
export const watchedIds = (list: Download[], watched: Set<string>) => list.filter((d) => watched.has(d.id)).map((d) => d.id);
export const downloadsSummary = (list: Download[]): DownloadsSummary => ({ count: list.length, bytes: list.reduce((n, d) => n + bytesOnDisk(d), 0) });
export const watchedSet = (progress: Progress[], threshold: number): Set<string> =>
  new Set(progress.filter((p) => p.duration > 0 && p.position / p.duration >= threshold).map((p) => p.videoId));

const byEpisode = (a: Download, b: Download) =>
  (a.season === 0 ? 1 : 0) - (b.season === 0 ? 1 : 0) || (a.season ?? 0) - (b.season ?? 0) || (a.episode ?? 0) - (b.episode ?? 0);

export function groupDownloads(list: Download[], watched: Set<string>, lastWatched: Map<string, number>): DownloadTitle[] {
  const stats = (ds: Download[]) => ({
    items: ds,
    bytes: ds.reduce((n, d) => n + bytesOnDisk(d), 0),
    unwatched: ds.filter((d) => !watched.has(d.id)).length,
  });
  return [...groupBy(list, (d) => d.metaId)].map(([metaId, items]): DownloadTitle => {
    items.sort(byEpisode);
    const first = items[0];
    const bySeason = first.type === "series" ? groupBy(items, (d) => d.season ?? 0) : undefined;
    const seasons: DownloadSeason[] =
      bySeason && bySeason.size > 1 ? [...bySeason].map(([season, ds]) => ({ key: `${metaId}/${season}`, season, ...stats(ds) })) : [];
    return {
      key: metaId, metaId, type: first.type, name: first.name,
      poster: items.find((d) => d.poster)?.poster,
      background: items.find((d) => d.background)?.background,
      logo: items.find((d) => d.logo)?.logo,
      ...stats(items),
      seasons,
      addedAt: items.length ? Math.max(...items.map((d) => d.addedAt)) : 0,
      watchedAt: lastWatched.get(metaId) ?? 0,
    };
  });
}

const SORT_KEY: Record<DownloadSort, (t: DownloadTitle) => number> = {
  recent: (t) => t.addedAt, size: (t) => t.bytes, watched: (t) => t.watchedAt, title: () => 0,
};

export const sortTitles = (titles: DownloadTitle[], sort: DownloadSort): DownloadTitle[] =>
  [...titles].sort((a, b) => SORT_KEY[sort](b) - SORT_KEY[sort](a) || titleCollator.compare(a.name, b.name));

export function filterTitles(titles: DownloadTitle[], filter: DownloadFilter, query: string): DownloadTitle[] {
  const q = foldText(query.trim());
  return titles.filter(
    (t) =>
      (filter === "all" || filter === "active" || t.type === filter) &&
      (!q || foldText(t.name).includes(q) || t.items.some((d) => d.episodeTitle && foldText(d.episodeTitle).includes(q))),
  );
}

export function activeProgress(list: Download[]): number | undefined {
  let total = 0;
  let received = 0;
  let count = 0;
  for (let i = 0; i < list.length; i++) {
    const d = list[i];
    if (d.total) {
      total += d.total;
      received += d.received;
      count++;
    }
  }
  return count ? Math.min(1, received / total) : undefined;
}

const VIEW_KEY = "polar.downloads.view";
const DEFAULT_VIEW: DownloadsView = { open: [], sort: "recent", filter: "all" };

export function readDownloadsView(storage: Pick<Storage, "getItem"> | undefined = globalThis.localStorage): DownloadsView {
  const v = storedJson(storage, VIEW_KEY);
  if (!isRecord(v)) return DEFAULT_VIEW;
  return {
    open: strings(v.open).slice(0, 500),
    sort: DOWNLOAD_SORTS.some((s) => s.value === v.sort) ? (v.sort as DownloadSort) : DEFAULT_VIEW.sort,
    filter: DOWNLOAD_FILTERS.some((f) => f.value === v.filter) ? (v.filter as DownloadFilter) : DEFAULT_VIEW.filter,
  };
}

export const saveDownloadsView = (view: DownloadsView, storage?: Pick<Storage, "setItem">) =>
  storeLocal(VIEW_KEY, JSON.stringify(view), storage);

export const keepOpen = (open: string[], titles: DownloadTitle[]) => {
  const live = new Set(titles.flatMap((t) => [t.key, ...t.seasons.map((s) => s.key)]));
  return open.filter((k) => live.has(k));
};
