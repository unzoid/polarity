import { storeLocal } from "../errors";
import type { ContentType } from "../types";
import type { Download } from "./downloads";
import { bytesOnDisk, type DownloadTitle } from "./downloadsView";
import { titleCollator } from "./libraryView";

export type DownloadSortMode = "recent" | "largest" | "alpha";

export const DOWNLOAD_SORT_STORAGE_KEY = "polar.downloads.sort";

export const DOWNLOAD_SORT_MODES: readonly { value: DownloadSortMode; label: string }[] = [
  { value: "recent", label: "Recent" },
  { value: "largest", label: "Largest" },
  { value: "alpha", label: "A-Z" },
];

export interface StorageSegment {
  key: string;
  metaId: string | null;
  name: string;
  type: ContentType | "other";
  bytes: number;
  share: number;
  count: number;
  titleCount: number;
  isOther: boolean;
}

export interface StorageBreakdown {
  totalBytes: number;
  titleCount: number;
  segments: StorageSegment[];
}

export interface ReclaimableWatched {
  ids: string[];
  bytes: number;
  count: number;
}

export interface ActiveDownloadsSummary {
  downloading: number;
  paused: number;
  failed: number;
  total: number;
  remainingBytes: number;
  downloadingIds: string[];
  pausedIds: string[];
  failedIds: string[];
}

const safeBytes = (n: number | undefined): number => (typeof n === "number" && Number.isFinite(n) && n > 0 ? n : 0);

const isSortMode = (v: unknown): v is DownloadSortMode => v === "recent" || v === "largest" || v === "alpha";

export function readDownloadSort(storage: Pick<Storage, "getItem"> | undefined = globalThis.localStorage): DownloadSortMode {
  try {
    const raw = storage?.getItem(DOWNLOAD_SORT_STORAGE_KEY);
    return isSortMode(raw) ? raw : "recent";
  } catch {
    return "recent";
  }
}

export function saveDownloadSort(sort: DownloadSortMode, storage?: Pick<Storage, "setItem">): void {
  storeLocal(DOWNLOAD_SORT_STORAGE_KEY, sort, storage);
}

/**
 * Computes a largest-first storage breakdown grouped by title (`metaId`).
 * Keeps up to `maxTitles` (default 5) largest titles and collapses any remainder into `"Other"`.
 */
export function computeStorageBreakdown(downloads: readonly Download[], maxTitles = 5): StorageBreakdown {
  const limit = Math.max(1, Math.floor(maxTitles));
  const byTitle = new Map<string, { metaId: string; name: string; type: ContentType; bytes: number; count: number }>();

  for (let i = 0; i < downloads.length; i++) {
    const d = downloads[i];
    const bytes = safeBytes(bytesOnDisk(d));
    if (bytes <= 0) continue;
    const existing = byTitle.get(d.metaId);
    if (existing) {
      existing.bytes += bytes;
      existing.count += 1;
    } else {
      byTitle.set(d.metaId, {
        metaId: d.metaId,
        name: d.name,
        type: d.type,
        bytes,
        count: 1,
      });
    }
  }

  const groups = [...byTitle.values()].sort(
    (a, b) => b.bytes - a.bytes || titleCollator.compare(a.name, b.name) || a.metaId.localeCompare(b.metaId),
  );

  if (groups.length === 0) {
    return { totalBytes: 0, titleCount: 0, segments: [] };
  }

  let totalBytes = 0;
  for (let i = 0; i < groups.length; i++) totalBytes += groups[i].bytes;

  const head = groups.length > limit ? groups.slice(0, limit) : groups;
  const segments: StorageSegment[] = head.map((g) => ({
    key: g.metaId,
    metaId: g.metaId,
    name: g.name,
    type: g.type,
    bytes: g.bytes,
    share: g.bytes / totalBytes,
    count: g.count,
    titleCount: 1,
    isOther: false,
  }));

  if (groups.length > limit) {
    let restBytes = 0;
    let restCount = 0;
    for (let i = limit; i < groups.length; i++) {
      restBytes += groups[i].bytes;
      restCount += groups[i].count;
    }
    segments.push({
      key: "__other__",
      metaId: null,
      name: "Other",
      type: "other",
      bytes: restBytes,
      share: restBytes / totalBytes,
      count: restCount,
      titleCount: groups.length - limit,
      isOther: true,
    });
  }

  return { totalBytes, titleCount: groups.length, segments };
}

/**
 * Estimates exact space reclaimable from completed downloads that are already watched.
 */
export function reclaimableWatched(downloads: readonly Download[], watchedSet: ReadonlySet<string>): ReclaimableWatched {
  const ids: string[] = [];
  let bytes = 0;
  for (let i = 0; i < downloads.length; i++) {
    const d = downloads[i];
    if (d.state !== "done" || !watchedSet.has(d.id)) continue;
    ids.push(d.id);
    bytes += safeBytes(bytesOnDisk(d));
  }
  return { ids, bytes, count: ids.length };
}

/**
 * Deterministically sorts download title groups by recency, size descending, or title A-Z.
 */
export function sortDownloadTitles(titles: readonly DownloadTitle[], sort: DownloadSortMode): DownloadTitle[] {
  return [...titles].sort((a, b) => {
    if (sort === "largest") {
      return b.bytes - a.bytes || b.addedAt - a.addedAt || titleCollator.compare(a.name, b.name) || a.key.localeCompare(b.key);
    }
    if (sort === "alpha") {
      return titleCollator.compare(a.name, b.name) || b.addedAt - a.addedAt || a.key.localeCompare(b.key);
    }
    return b.addedAt - a.addedAt || titleCollator.compare(a.name, b.name) || a.key.localeCompare(b.key);
  });
}

/**
 * Summarizes in-progress downloads into downloading / paused / failed buckets and remaining bytes.
 */
export function summarizeActiveDownloads(list: readonly Download[]): ActiveDownloadsSummary {
  const downloadingIds: string[] = [];
  const pausedIds: string[] = [];
  const failedIds: string[] = [];
  let remainingBytes = 0;

  for (let i = 0; i < list.length; i++) {
    const d = list[i];
    if (d.state === "done") continue;
    if (d.state === "downloading") downloadingIds.push(d.id);
    else if (d.state === "paused") pausedIds.push(d.id);
    else if (d.state === "failed") failedIds.push(d.id);

    const total = safeBytes(d.total);
    if (total > 0) {
      remainingBytes += Math.max(0, total - safeBytes(d.received));
    }
  }

  return {
    downloading: downloadingIds.length,
    paused: pausedIds.length,
    failed: failedIds.length,
    total: downloadingIds.length + pausedIds.length + failedIds.length,
    remainingBytes,
    downloadingIds,
    pausedIds,
    failedIds,
  };
}
