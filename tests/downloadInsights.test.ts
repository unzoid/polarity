import { describe, expect, test } from "bun:test";
import type { Download } from "../src/lib/library/downloads";
import {
  computeStorageBreakdown,
  DOWNLOAD_SORT_STORAGE_KEY,
  readDownloadSort,
  reclaimableWatched,
  saveDownloadSort,
  sortDownloadTitles,
  summarizeActiveDownloads,
} from "../src/lib/library/downloadInsights";
import type { DownloadTitle } from "../src/lib/library/downloadsView";

const GB = 1_000_000_000;

const dl = (over: Partial<Download> & { id: string; metaId: string; name: string }): Download => ({
  type: "series",
  quality: "1080p",
  file: `/downloads/${over.id}.mkv`,
  received: over.total ?? 1 * GB,
  total: 1 * GB,
  state: "done",
  addedAt: 1000,
  ...over,
});

const titleGroup = (over: Partial<DownloadTitle> & { key: string; name: string; bytes: number; addedAt: number }): DownloadTitle => ({
  metaId: over.key,
  type: "series",
  items: [],
  seasons: [],
  unwatched: 0,
  watchedAt: 0,
  ...over,
});

describe("computeStorageBreakdown", () => {
  test("returns empty breakdown for empty or zero-byte downloads", () => {
    expect(computeStorageBreakdown([])).toEqual({ totalBytes: 0, titleCount: 0, segments: [] });

    const onlyZero = [
      dl({ id: "a:1", metaId: "a", name: "Empty Show", received: 0, total: 0, state: "done" }),
      dl({ id: "b:1", metaId: "b", name: "Failed Movie", type: "movie", received: 0, total: 2 * GB, state: "failed" }),
    ];
    expect(computeStorageBreakdown(onlyZero)).toEqual({ totalBytes: 0, titleCount: 0, segments: [] });
  });

  test("groups completed and partial downloads by metaId, sorts largest-first, and computes exact shares", () => {
    const list: Download[] = [
      dl({ id: "s1:1:1", metaId: "s1", name: "Harbor Watch", total: 1.2 * GB, received: 1.2 * GB, state: "done" }),
      dl({ id: "s1:1:2", metaId: "s1", name: "Harbor Watch", total: 1.8 * GB, received: 0.8 * GB, state: "downloading" }),
      dl({ id: "m1", metaId: "m1", name: "Northbound", type: "movie", total: 3 * GB, received: 3 * GB, state: "done" }),
      dl({ id: "s2:1:1", metaId: "s2", name: "Blue Hour", total: 1 * GB, received: 1 * GB, state: "done" }),
    ];

    const res = computeStorageBreakdown(list);
    expect(res.totalBytes).toBe(6 * GB);
    expect(res.titleCount).toBe(3);
    expect(res.segments.map((s) => ({ name: s.name, bytes: s.bytes, count: s.count, isOther: s.isOther }))).toEqual([
      { name: "Northbound", bytes: 3 * GB, count: 1, isOther: false },
      { name: "Harbor Watch", bytes: 2 * GB, count: 2, isOther: false },
      { name: "Blue Hour", bytes: 1 * GB, count: 1, isOther: false },
    ]);
    expect(res.segments[0].share).toBeCloseTo(0.5, 6);
    expect(res.segments[1].share).toBeCloseTo(2 / 6, 6);
    expect(res.segments[2].share).toBeCloseTo(1 / 6, 6);
    expect(res.segments.reduce((acc, s) => acc + s.share, 0)).toBeCloseTo(1, 6);
  });

  test("keeps top 5 titles and collapses remainder into Other when >5 titles exist", () => {
    const list: Download[] = [
      dl({ id: "t1", metaId: "t1", name: "Alpha", type: "movie", total: 6 * GB }),
      dl({ id: "t2", metaId: "t2", name: "Beta", type: "movie", total: 5 * GB }),
      dl({ id: "t3", metaId: "t3", name: "Gamma", type: "movie", total: 4 * GB }),
      dl({ id: "t4", metaId: "t4", name: "Delta", type: "movie", total: 3 * GB }),
      dl({ id: "t5", metaId: "t5", name: "Epsilon", type: "movie", total: 2 * GB }),
      dl({ id: "t6:1", metaId: "t6", name: "Zeta", total: 0.6 * GB }),
      dl({ id: "t6:2", metaId: "t6", name: "Zeta", total: 0.4 * GB }),
      dl({ id: "t7", metaId: "t7", name: "Eta", type: "movie", total: 1 * GB }),
    ];

    const res = computeStorageBreakdown(list);
    expect(res.totalBytes).toBe(22 * GB);
    expect(res.titleCount).toBe(7);
    expect(res.segments).toHaveLength(6);
    expect(res.segments.slice(0, 5).map((s) => s.name)).toEqual(["Alpha", "Beta", "Gamma", "Delta", "Epsilon"]);

    const other = res.segments[5];
    expect(other).toMatchObject({
      key: "__other__",
      metaId: null,
      name: "Other",
      type: "other",
      bytes: 2 * GB,
      count: 3,
      titleCount: 2,
      isOther: true,
    });
    expect(other.share).toBeCloseTo(2 / 22, 6);
    expect(res.segments.reduce((acc, s) => acc + s.share, 0)).toBeCloseTo(1, 6);
  });

  test("does not create Other segment when exactly 5 titles exist", () => {
    const list = Array.from({ length: 5 }, (_, i) =>
      dl({ id: `m${i}`, metaId: `m${i}`, name: `Movie ${i}`, type: "movie", total: (i + 1) * GB }),
    );
    const res = computeStorageBreakdown(list);
    expect(res.segments).toHaveLength(5);
    expect(res.segments.some((s) => s.isOther)).toBe(false);
  });
});

describe("reclaimableWatched", () => {
  test("counts only completed downloads present in watchedSet and sums exact bytes", () => {
    const list: Download[] = [
      dl({ id: "e1", metaId: "s1", name: "Show A", total: 1.5 * GB, state: "done" }),
      dl({ id: "e2", metaId: "s1", name: "Show A", total: 2.3 * GB, state: "done" }),
      dl({ id: "e3", metaId: "s1", name: "Show A", total: 1.0 * GB, state: "done" }),
      dl({ id: "e4", metaId: "s1", name: "Show A", total: 1.2 * GB, received: 0.6 * GB, state: "downloading" }),
      dl({ id: "e5", metaId: "s1", name: "Show A", total: 1.2 * GB, received: 0.4 * GB, state: "paused" }),
      dl({ id: "e6", metaId: "s1", name: "Show A", total: 1.2 * GB, received: 0, state: "failed" }),
    ];
    const watched = new Set(["e1", "e2", "e4", "e5", "e6"]);

    expect(reclaimableWatched(list, watched)).toEqual({
      ids: ["e1", "e2"],
      bytes: 3.8 * GB,
      count: 2,
    });
  });

  test("returns zero summary when nothing watched matches", () => {
    const list = [dl({ id: "m1", metaId: "m1", name: "Movie", type: "movie", total: 2 * GB })];
    expect(reclaimableWatched(list, new Set())).toEqual({ ids: [], bytes: 0, count: 0 });
  });
});

describe("sortDownloadTitles", () => {
  const sample: DownloadTitle[] = [
    titleGroup({ key: "c", name: "Zeta", bytes: 5 * GB, addedAt: 100 }),
    titleGroup({ key: "a", name: "Alpha 10", bytes: 2 * GB, addedAt: 300 }),
    titleGroup({ key: "b", name: "alpha 2", bytes: 8 * GB, addedAt: 200 }),
  ];

  test("sorts by recent descending without mutating input", () => {
    const sorted = sortDownloadTitles(sample, "recent");
    expect(sorted.map((t) => t.key)).toEqual(["a", "b", "c"]);
    expect(sample.map((t) => t.key)).toEqual(["c", "a", "b"]);
  });

  test("sorts by largest descending", () => {
    expect(sortDownloadTitles(sample, "largest").map((t) => t.key)).toEqual(["b", "c", "a"]);
  });

  test("sorts alphabetically A-Z with numeric natural ordering", () => {
    expect(sortDownloadTitles(sample, "alpha").map((t) => t.name)).toEqual(["alpha 2", "Alpha 10", "Zeta"]);
  });

  test("persists and restores sort mode safely", () => {
    const map = new Map<string, string>();
    const storage = {
      getItem: (k: string) => map.get(k) ?? null,
      setItem: (k: string, v: string) => void map.set(k, v),
    };
    expect(readDownloadSort(storage)).toBe("recent");
    saveDownloadSort("largest", storage);
    expect(map.get(DOWNLOAD_SORT_STORAGE_KEY)).toBe("largest");
    expect(readDownloadSort(storage)).toBe("largest");
    map.set(DOWNLOAD_SORT_STORAGE_KEY, "invalid-mode");
    expect(readDownloadSort(storage)).toBe("recent");
  });
});

describe("summarizeActiveDownloads", () => {
  test("counts downloading, paused, failed items and computes remaining bytes", () => {
    const list: Download[] = [
      dl({ id: "d1", metaId: "m1", name: "M1", type: "movie", state: "downloading", received: 0.8 * GB, total: 2.0 * GB }),
      dl({ id: "d2", metaId: "m2", name: "M2", type: "movie", state: "downloading", received: 0.5 * GB, total: undefined }),
      dl({ id: "p1", metaId: "m3", name: "M3", type: "movie", state: "paused", received: 0.3 * GB, total: 1.3 * GB }),
      dl({ id: "f1", metaId: "m4", name: "M4", type: "movie", state: "failed", received: 0, total: 1.5 * GB, error: "Expired" }),
      dl({ id: "done1", metaId: "m5", name: "M5", type: "movie", state: "done", received: 2 * GB, total: 2 * GB }),
    ];

    expect(summarizeActiveDownloads(list)).toEqual({
      downloading: 2,
      paused: 1,
      failed: 1,
      total: 4,
      remainingBytes: 3.7 * GB,
      downloadingIds: ["d1", "d2"],
      pausedIds: ["p1"],
      failedIds: ["f1"],
    });
  });
});
