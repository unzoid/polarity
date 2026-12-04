import { describe, expect, test } from "bun:test";
import { memoryStorage } from "./helpers/stubs";
import {
  activeProgress, bytesOnDisk, downloadsSummary, filterTitles, groupDownloads, keepOpen,
  readDownloadsView, saveDownloadsView, sortTitles, watchedIds, watchedSet,
} from "../src/lib/library/downloadsView";
import type { Download } from "../src/lib/library/downloads";
import type { Progress } from "../src/lib/types";

const GB = 1_000_000_000;
const ep = (show: string, name: string, season: number, episode: number, extra: Partial<Download> = {}): Download => ({
  id: `${show}:${season}:${episode}`, metaId: show, type: "series", name, season, episode,
  quality: "1080p", file: `/downloads/${show}-${season}-${episode}.mkv`, received: GB, total: GB,
  state: "done", addedAt: 1000 + season * 10 + episode, ...extra,
});
const movie = (id: string, name: string, extra: Partial<Download> = {}): Download => ({
  id, metaId: id, type: "movie", name, quality: "1080p", file: `/downloads/${id}.mkv`,
  received: 2 * GB, total: 2 * GB, state: "done", addedAt: 500, ...extra,
});
const list = [
  ep("tt0000001", "The Lantern Keepers", 2, 1),
  ep("tt0000001", "The Lantern Keepers", 1, 2),
  ep("tt0000001", "The Lantern Keepers", 0, 1),
  ep("tt0000001", "The Lantern Keepers", 1, 1),
  ep("tt0000002", "Amélie's Orchard", 1, 1, { addedAt: 9000, total: 3 * GB, received: 3 * GB }),
  movie("tt0000003", "Northbound"),
];

describe("downloads view (#15)", () => {
  test("groups by title with specials last, computes season/title stats, sorts, filters, and deletes watched", () => {
    const watched = new Set(["tt0000001:1:1", "tt0000003"]);
    const titles = groupDownloads(list, watched, new Map([["tt0000003", 7000]]));
    expect(titles.map((t) => t.name)).toEqual(["The Lantern Keepers", "Amélie's Orchard", "Northbound"]);
    expect(titles[0].items.map((d) => d.id)).toEqual(["tt0000001:1:1", "tt0000001:1:2", "tt0000001:2:1", "tt0000001:0:1"]);
    expect(titles[0].seasons.map((s) => [s.season, s.items.length, s.bytes, s.unwatched])).toEqual([[1, 2, 2 * GB, 1], [2, 1, GB, 1], [0, 1, GB, 1]]);
    expect([titles[1].seasons, titles[2].seasons]).toEqual([[], []]);
    expect(titles[0]).toMatchObject({ bytes: 4 * GB, unwatched: 3, addedAt: 1021, watchedAt: 0 });
    expect(titles[2]).toMatchObject({ bytes: 2 * GB, unwatched: 0, watchedAt: 7000 });

    const names = (sort: Parameters<typeof sortTitles>[1]) => sortTitles(titles, sort).map((t) => t.name);
    expect(names("recent")).toEqual(["Amélie's Orchard", "The Lantern Keepers", "Northbound"]);
    expect(names("title")).toEqual(["Amélie's Orchard", "Northbound", "The Lantern Keepers"]);
    expect(names("size")).toEqual(["The Lantern Keepers", "Amélie's Orchard", "Northbound"]);
    expect(names("watched")).toEqual(["Northbound", "Amélie's Orchard", "The Lantern Keepers"]);

    expect(filterTitles(titles, "movie", "").map((t) => t.name)).toEqual(["Northbound"]);
    expect(filterTitles(titles, "series", "").length).toBe(2);
    expect(filterTitles(titles, "all", "AMELIE").map((t) => t.name)).toEqual(["Amélie's Orchard"]);
    expect(filterTitles(groupDownloads([ep("tt0000004", "Small Hours", 1, 1, { episodeTitle: "Low Tide" })], new Set(), new Map()), "all", "low tide").length).toBe(1);
    expect(watchedIds(titles[0].items, watched)).toEqual(["tt0000001:1:1"]);
  });

  test("disk totals, active progress, watchedSet threshold, saved view, and keepOpen", () => {
    const moving = movie("tt0000005", "Copper Sky", { state: "downloading", received: GB / 2, total: 2 * GB });
    expect(bytesOnDisk(moving)).toBe(GB / 2);
    expect(downloadsSummary([...list, moving])).toEqual({ count: 7, bytes: 9.5 * GB });

    const a = movie("a", "A", { state: "downloading", received: GB, total: 2 * GB });
    const b = movie("b", "B", { state: "paused", received: 0, total: 2 * GB });
    const c = movie("c", "C", { state: "downloading", received: 5, total: undefined });
    expect([activeProgress([a, b, c]), activeProgress([c])]).toEqual([0.25, undefined]);
    const p = (videoId: string, position: number, duration: number) => ({ videoId, position, duration }) as Progress;
    expect([...watchedSet([p("a", 90, 100), p("b", 89, 100), p("c", 5, 0)], 0.9)]).toEqual(["a"]);

    const s = memoryStorage();
    expect(readDownloadsView(s)).toEqual({ open: [], sort: "recent", filter: "all" });
    saveDownloadsView({ open: ["tt0000001"], sort: "size", filter: "series" }, s);
    expect(readDownloadsView(s)).toEqual({ open: ["tt0000001"], sort: "size", filter: "series" });
    s.setItem("polar.downloads.view", JSON.stringify({ open: [1, "x"], sort: "nope", filter: 3 }));
    expect(readDownloadsView(s)).toEqual({ open: ["x"], sort: "recent", filter: "all" });
    s.setItem("polar.downloads.view", "{broken");
    expect(readDownloadsView(s).sort).toBe("recent");

    const titles = groupDownloads(list, new Set(), new Map());
    expect(keepOpen(["tt0000001", "tt0000001/2", "tt0000009", "tt0000002/1"], titles)).toEqual(["tt0000001", "tt0000001/2"]);
  });
});
