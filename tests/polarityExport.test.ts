import { beforeAll, describe, expect, test } from "bun:test";
import { memoryStorage } from "./helpers/stubs";
import type { AnimeLink } from "../src/lib/library/identity";
import type { LibraryItem, Progress } from "../src/lib/types";

const store = memoryStorage();
(globalThis as { localStorage?: unknown }).localStorage = store;

let ex: typeof import("../src/lib/library/polarityExport");
let pl: typeof import("../src/lib/library/playlists");
beforeAll(async () => {
  [ex, pl] = await Promise.all([import("../src/lib/library/polarityExport"), import("../src/lib/library/playlists")]);
  pl.setPlaylistSpace("reset");
  pl.setPlaylistSpace(null);
});

const doc = (over: Record<string, unknown> = {}) => JSON.stringify({
  app: "polarity", version: 1, exportedAt: 1000,
  library: [{ id: "tt0000001", type: "series", name: "Made-up Show", addedAt: 100 }],
  progress: [{ metaId: "tt0000001", videoId: "tt0000001:1:2", type: "series", name: "Made-up Show", season: 1, episode: 2, episodeTitle: "Two", position: 600, duration: 1200, updatedAt: 300, stream: { url: "https://media.example.com/film.mkv" } }],
  animeLinks: [{ canonical: "tt0000001", anilist: 7, kitsu: 70, updatedAt: 50 }],
  playlists: [{ id: "p1", name: "Weekend", updatedAt: 5, items: [{ id: "tt0000002", type: "movie", name: "Film" }] }],
  ...over,
});

describe("Polarity export & import", () => {
  test("reads valid exports, strips streams, rejects bad versions/shapes, and counts unreadable entries", () => {
    const read = ex.readPolarityExport(doc());
    expect([read.version, read.library.length, read.unreadable]).toEqual([1, 1, 0]);
    expect(read.progress[0]).toMatchObject({ videoId: "tt0000001:1:2", season: 1, episode: 2, updatedAt: 300 });
    expect(read.progress[0]).not.toHaveProperty("stream");
    expect(read.animeLinks).toEqual([{ canonical: "tt0000001", anilist: 7, kitsu: 70, updatedAt: 50 }]);
    expect(read.playlists[0].items).toEqual([{ id: "tt0000002", type: "movie", name: "Film" }]);

    for (const [raw, msg] of [
      ["not json", "isn't JSON"], ["[]", "isn't a Polarity export"], [doc({ app: "other" }), "isn't a Polarity export"],
      [doc({ version: 2 }), "newer version"], [doc({ version: undefined }), "no version"], [doc({ version: -1 }), "no version"],
      [doc({ library: undefined }), "incomplete"], [doc({ progress: {} }), "incomplete"],
    ]) expect(() => ex.readPolarityExport(raw)).toThrow(msg);

    const partial = ex.readPolarityExport(doc({
      library: [{ id: "tt0000001", type: "series", name: "A", addedAt: 1 }, { id: "tt0000002", type: "game", name: "B", addedAt: 1 }, "x"],
      progress: [{ metaId: "tt0000001", videoId: "tt0000001", type: "movie", name: "A", position: "1", duration: 2, updatedAt: 3 }],
      animeLinks: undefined, playlists: undefined,
    }));
    expect([partial.library.map((i) => i.id), partial.progress, partial.animeLinks, partial.playlists, partial.unreadable]).toEqual([["tt0000001"], [], [], [], 3]);
  });

  test("imports in order idempotently, preserves newer local playlists, and exports live playlists only", async () => {
    const calls: string[] = [];
    const links = new Map<number, AnimeLink>(), progress = new Map<string, Progress>(), library = new Map<string, LibraryItem>();
    const deps = {
      importAnimeLinks: async (ls: AnimeLink[]) => {
        calls.push("links");
        const fresh = ls.filter((l) => (links.get(l.anilist)?.updatedAt ?? -1) < l.updatedAt);
        fresh.forEach((l) => links.set(l.anilist, l));
        return fresh.length;
      },
      importLibrary: async (items: LibraryItem[], rows: Progress[]) => {
        calls.push("library");
        const newItems = items.filter((i) => !library.has(i.id));
        newItems.forEach((i) => library.set(i.id, i));
        const newRows = rows.filter((p) => (progress.get(p.videoId)?.updatedAt ?? -1) < p.updatedAt);
        newRows.forEach((p) => progress.set(p.videoId, p));
        return { library: newItems.length, progress: newRows.length };
      },
      importPlaylists: (p: Parameters<typeof pl.importPlaylists>[0]) => (calls.push("playlists"), pl.importPlaylists(p)),
    };
    const read = ex.readPolarityExport(doc());
    const added = await ex.importPolarityExport(read, deps);
    expect([calls, added]).toEqual([["links", "library", "playlists"], { library: 1, progress: 1, links: 1, playlists: 1 }]);
    expect(ex.describeImport(added)).toBe("Added 1 library title, 1 history entry, 1 playlist and 1 anime link.");
    const again = await ex.importPolarityExport(read, deps);
    expect(again).toEqual({ library: 0, progress: 0, links: 0, playlists: 0 });
    expect(ex.describeImport(again, 2)).toBe("Nothing new: everything in the file is already here, or newer here. 2 entries couldn't be read.");

    pl.setPlaylistSpace("p-newer");
    const mine = pl.createPlaylist("Mine")!;
    expect(pl.importPlaylists([{ id: mine.id, name: "Older", updatedAt: mine.updatedAt - 1, items: [] }])).toBe(0);
    expect(pl.importPlaylists([{ id: mine.id, name: "Newer", updatedAt: mine.updatedAt + 1, items: [] }])).toBe(1);
    const saved = JSON.parse(store.m.get("polar.playlists.p-newer") ?? "null");
    expect([saved.playlists[0].name, saved.dirty]).toEqual(["Newer", [mine.id]]);

    expect(ex.exportablePlaylists([
      { id: "a", name: "A", updatedAt: 1, items: [{ id: "tt0000001", type: "movie", name: "X" }] },
      { id: "b", name: "B", updatedAt: 1, items: [], deleted: true },
      { id: "c", name: "C", updatedAt: 1, items: [], packed: "\\x01" },
    ]).map((p) => p.id)).toEqual(["a"]);
  });
});
