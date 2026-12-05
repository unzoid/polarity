import { beforeAll, describe, expect, test } from "bun:test";
import { memoryStorage } from "./helpers/stubs";
import type { MetaPreview } from "../src/lib/types";
import type { PlaylistItem } from "../src/lib/library/playlists";
import {
  computePlaylistProgress,
  formatPlaylistJson,
  formatPlaylistMarkdown,
  formatRemainingMinutes,
  movePlaylistItem,
  playlistFileSlug,
  samePlaylistOrder,
  shufflePlaylistItems,
  shuffleUnwatchedFirst,
  sortPlaylistItems,
} from "../src/lib/library/playlistTools";

const store = memoryStorage();
(globalThis as { localStorage?: unknown }).localStorage = store;

let pl: typeof import("../src/lib/library/playlists");
beforeAll(async () => {
  pl = await import("../src/lib/library/playlists");
  pl.setPlaylistSpace("playlist-tools-unit");
});

const item = (id: string, name?: string, type: PlaylistItem["type"] = "movie", poster?: string): PlaylistItem => ({
  id,
  type,
  ...(name !== undefined ? { name } : {}),
  ...(poster !== undefined ? { poster } : {}),
});

const preview = (id: string, name: string): MetaPreview => ({ id, type: "movie", name });

describe("movePlaylistItem", () => {
  test("moves items forward and backward without mutating input", () => {
    const original = [item("a", "A"), item("b", "B"), item("c", "C"), item("d", "D")];
    const forward = movePlaylistItem(original, 0, 2);
    expect(forward.map((x) => x.id)).toEqual(["b", "c", "a", "d"]);
    expect(original.map((x) => x.id)).toEqual(["a", "b", "c", "d"]);

    const backward = movePlaylistItem(original, 3, 1);
    expect(backward.map((x) => x.id)).toEqual(["a", "d", "b", "c"]);
    expect(backward).not.toBe(original);
  });

  test("safely handles out-of-bounds, same-index, non-integer, and empty inputs", () => {
    const list = [item("a", "A"), item("b", "B")];
    expect(movePlaylistItem([], 0, 0)).toEqual([]);
    expect(movePlaylistItem(list, -1, 1).map((x) => x.id)).toEqual(["a", "b"]);
    expect(movePlaylistItem(list, 0, -1).map((x) => x.id)).toEqual(["a", "b"]);
    expect(movePlaylistItem(list, 2, 0).map((x) => x.id)).toEqual(["a", "b"]);
    expect(movePlaylistItem(list, 0, 5).map((x) => x.id)).toEqual(["a", "b"]);
    expect(movePlaylistItem(list, 0.5, 1).map((x) => x.id)).toEqual(["a", "b"]);
    const same = movePlaylistItem(list, 1, 1);
    expect(same.map((x) => x.id)).toEqual(["a", "b"]);
    expect(same).not.toBe(list);
  });
});

describe("sortPlaylistItems", () => {
  const items = [
    item("tt3", "Zephyr"),
    item("tt1", "Alpha 10"),
    item("tt4", "alpha 2"),
    item("tt2", "Harbour"),
    item("tt5"),
  ];
  const facts = new Map([
    ["tt1", { year: 2021 }],
    ["tt2", { year: 1998 }],
    ["tt3", { year: 2021 }],
    ["tt4", { year: 2024 }],
  ]);
  const watched = new Set(["tt3", "tt4"]);

  test("custom preserves original order without mutating", () => {
    const out = sortPlaylistItems(items, "custom", facts, watched);
    expect(out.map((x) => x.id)).toEqual(["tt3", "tt1", "tt4", "tt2", "tt5"]);
    expect(out).not.toBe(items);
  });

  test("alpha sorts case-insensitively with natural numbers and puts unnamed last", () => {
    const out = sortPlaylistItems(items, "alpha", facts, watched);
    expect(out.map((x) => x.id)).toEqual(["tt4", "tt1", "tt2", "tt3", "tt5"]);
  });

  test("year-desc sorts newest first, ties by title, unknown years last", () => {
    const out = sortPlaylistItems(items, "year-desc", facts, watched);
    expect(out.map((x) => x.id)).toEqual(["tt4", "tt1", "tt3", "tt2", "tt5"]);
  });

  test("year-asc sorts oldest first, ties by title, unknown years last", () => {
    const out = sortPlaylistItems(items, "year-asc", facts, watched);
    expect(out.map((x) => x.id)).toEqual(["tt2", "tt1", "tt3", "tt4", "tt5"]);
  });

  test("unwatched places unwatched titles first while preserving relative order", () => {
    const out = sortPlaylistItems(items, "unwatched", facts, watched);
    expect(out.map((x) => x.id)).toEqual(["tt1", "tt2", "tt5", "tt3", "tt4"]);
  });
});

describe("shufflePlaylistItems & shuffleUnwatchedFirst", () => {
  test("Fisher-Yates shuffle is immutable, deterministic with injectable rng, and unbiased", () => {
    const input = ["a", "b", "c", "d"];
    // Deterministic rng returning 0 rotates cleanly in Fisher-Yates
    const zeroRng = () => 0;
    const out = shufflePlaylistItems(input, zeroRng);
    expect(input).toEqual(["a", "b", "c", "d"]);
    expect(out).not.toBe(input);
    expect(out).toEqual(["b", "c", "d", "a"]);

    // Verify all 6 permutations of 3 elements occur uniformly with a simple LCG
    let seed = 42;
    const lcg = () => {
      seed = (seed * 1664525 + 1013904223) >>> 0;
      return seed / 0x100000000;
    };
    const counts = new Map<string, number>();
    const runs = 6000;
    for (let i = 0; i < runs; i++) {
      const perm = shufflePlaylistItems(["1", "2", "3"], lcg).join("");
      counts.set(perm, (counts.get(perm) ?? 0) + 1);
    }
    expect(counts.size).toBe(6);
    for (const c of counts.values()) {
      expect(c).toBeGreaterThan(750);
      expect(c).toBeLessThan(1250);
    }
  });

  test("shuffleUnwatchedFirst prefers unwatched titles when available and falls back to all when all watched", () => {
    const list = [item("a", "A"), item("b", "B"), item("c", "C"), item("d", "D")];
    const watched = new Set(["a", "c"]);
    const out = shuffleUnwatchedFirst(list, watched, () => 0.99);
    expect(out.slice(0, 2).map((x) => x.id)).toEqual(["b", "d"]);
    expect(out.slice(2).map((x) => x.id)).toEqual(["a", "c"]);

    const allWatched = new Set(["a", "b", "c", "d"]);
    const allOut = shuffleUnwatchedFirst(list, allWatched, () => 0);
    expect(allOut.map((x) => x.id)).toEqual(["b", "c", "d", "a"]);
  });
});

describe("computePlaylistProgress & formatRemainingMinutes", () => {
  test("computes counts, rounded percentage, and unwatched remaining runtime", () => {
    expect(computePlaylistProgress([], new Set())).toEqual({
      total: 0,
      watched: 0,
      percent: 0,
      remainingMinutes: 0,
    });

    const list = [item("a", "A"), item("b", "B"), item("c", "C")];
    const watched = new Set(["a"]);
    const runtimes = new Map<string, number>([
      ["a", 120],
      ["b", 95],
      ["c", 110],
    ]);
    expect(computePlaylistProgress(list, watched, runtimes)).toEqual({
      total: 3,
      watched: 1,
      percent: 33,
      remainingMinutes: 205,
    });

    // Ignores negative, NaN, and Infinity runtimes
    const badRuntimes = new Map<string, number>([
      ["b", -10],
      ["c", Number.NaN],
    ]);
    expect(computePlaylistProgress(list, watched, badRuntimes).remainingMinutes).toBe(0);

    // All watched -> 100% and 0 remaining
    expect(computePlaylistProgress(list, new Set(["a", "b", "c"]), runtimes)).toEqual({
      total: 3,
      watched: 3,
      percent: 100,
      remainingMinutes: 0,
    });
  });

  test("formats remaining minutes cleanly", () => {
    expect(formatRemainingMinutes(0)).toBe("");
    expect(formatRemainingMinutes(-5)).toBe("");
    expect(formatRemainingMinutes(45)).toBe("45m left");
    expect(formatRemainingMinutes(120)).toBe("2h left");
    expect(formatRemainingMinutes(135)).toBe("2h 15m left");
  });
});

describe("formatPlaylistMarkdown & formatPlaylistJson", () => {
  test("formats Markdown checklist with watched ticks, optional years, and zero fluff", () => {
    const playlist = {
      name: "Weekend Queue",
      items: [item("tt1", "Title"), item("tt2", "Title 2"), item("tt3")],
    };
    const facts = new Map([
      ["tt1", { year: 2024 }],
      ["tt2", {}],
    ]);
    const watched = new Set(["tt1"]);
    expect(formatPlaylistMarkdown(playlist, facts, watched)).toBe(
      "# Weekend Queue\n\n- [x] Title (2024)\n- [ ] Title 2\n- [ ] tt3",
    );

    // Also supports watched flag inside facts map directly
    const factsWithWatched = new Map([["tt2", { year: 1999, watched: true }]]);
    expect(formatPlaylistMarkdown(playlist, factsWithWatched)).toBe(
      "# Weekend Queue\n\n- [ ] Title\n- [x] Title 2 (1999)\n- [ ] tt3",
    );

    expect(formatPlaylistMarkdown({ name: "  ", items: [] })).toBe("# Untitled Playlist");
  });

  test("formats portable JSON export with version 1, name, exportedAt, and clean items", () => {
    const playlist = {
      name: "Sci-Fi Classics",
      items: [
        item("tt1", "Solaris", "movie", "https://art.example/solaris.jpg"),
        item("tt2", "Orbit", "series"),
      ],
    };
    const raw = formatPlaylistJson(playlist, "2026-01-01T00:00:00.000Z");
    const parsed = JSON.parse(raw);
    expect(parsed).toEqual({
      version: 1,
      name: "Sci-Fi Classics",
      exportedAt: "2026-01-01T00:00:00.000Z",
      items: [
        { id: "tt1", type: "movie", name: "Solaris", poster: "https://art.example/solaris.jpg" },
        { id: "tt2", type: "series", name: "Orbit" },
      ],
    });
  });

  test("samePlaylistOrder and playlistFileSlug helpers", () => {
    expect(samePlaylistOrder([item("a"), item("b")], [item("a"), item("b")])).toBe(true);
    expect(samePlaylistOrder([item("a"), item("b")], [item("b"), item("a")])).toBe(false);
    expect(samePlaylistOrder([item("a")], [item("a"), item("b")])).toBe(false);
    expect(playlistFileSlug("My Best 90s Films!")).toBe("my-best-90s-films");
    expect(playlistFileSlug("   ")).toBe("playlist");
  });
});

describe("reorderPlaylist persistence", () => {
  const savedSpace = (space: string) => JSON.parse(store.m.get(`polar.playlists.${space}`) ?? "null");

  test("persists reordered items, marks dirty, notifies sync, ignores no-ops, and enforces MAX_PLAYLIST_ITEMS", () => {
    pl.setPlaylistSpace("reorder-test");
    let changes = 0;
    pl.onPlaylistChange(() => changes++);

    const created = pl.createPlaylistOf("Orderable", [preview("tt1", "One"), preview("tt2", "Two"), preview("tt3", "Three")])!;
    const receipt = pl.playlistChanges("reorder-test").receipt;
    pl.markPlaylistsPushed("reorder-test", receipt);
    expect(pl.unpushedPlaylists("reorder-test")).toBe(0);

    const beforeNoop = savedSpace("reorder-test").playlists.find((p: { id: string }) => p.id === created.id).updatedAt;
    const changesBeforeNoop = changes;

    // Identical order is a no-op
    pl.reorderPlaylist(created.id, [item("tt1", "One"), item("tt2", "Two"), item("tt3", "Three")]);
    expect(savedSpace("reorder-test").playlists.find((p: { id: string }) => p.id === created.id).updatedAt).toBe(beforeNoop);
    expect(pl.unpushedPlaylists("reorder-test")).toBe(0);
    expect(changes).toBe(changesBeforeNoop);

    // Actual reorder persists, marks dirty, and triggers onChange
    pl.reorderPlaylist(created.id, [item("tt3", "Three"), item("tt1", "One"), item("tt2", "Two")]);
    const updated = savedSpace("reorder-test").playlists.find((p: { id: string }) => p.id === created.id);
    expect(updated.items.map((i: PlaylistItem) => i.id)).toEqual(["tt3", "tt1", "tt2"]);
    expect(pl.unpushedPlaylists("reorder-test")).toBe(1);
    expect(changes).toBe(changesBeforeNoop + 1);

    // Deduplicates duplicate entries when the underlying ID set matches current items
    pl.reorderPlaylist(created.id, [item("tt2", "Two"), item("tt2", "Two Dup"), item("tt3", "Three"), item("tt1", "One")]);
    const deduped = savedSpace("reorder-test").playlists.find((p: { id: string }) => p.id === created.id);
    expect(deduped.items.map((i: PlaylistItem) => i.id)).toEqual(["tt2", "tt3", "tt1"]);

    // Rejects mismatched ID sets so concurrent remote sync adds/deletes cannot be clobbered during drag
    const beforeReject = savedSpace("reorder-test").playlists.find((p: { id: string }) => p.id === created.id);
    const changesBeforeReject = changes;
    // Missing an item (e.g. concurrent add happened before drop)
    pl.reorderPlaylist(created.id, [item("tt1", "One"), item("tt2", "Two")]);
    // Extra item (e.g. concurrent delete happened before drop, trying to revive tt4)
    pl.reorderPlaylist(created.id, [item("tt1", "One"), item("tt2", "Two"), item("tt3", "Three"), item("tt4", "Four")]);
    // Same length but unknown item ID
    pl.reorderPlaylist(created.id, [item("tt1", "One"), item("tt2", "Two"), item("tt999", "Other")]);
    // Oversized unrelated list
    const oversized = Array.from({ length: pl.MAX_PLAYLIST_ITEMS + 20 }, (_, i) => item(`tt_cap_${i}`, `T${i}`));
    pl.reorderPlaylist(created.id, oversized);
    const afterReject = savedSpace("reorder-test").playlists.find((p: { id: string }) => p.id === created.id);
    expect(afterReject.items.map((i: PlaylistItem) => i.id)).toEqual(["tt2", "tt3", "tt1"]);
    expect(afterReject.updatedAt).toBe(beforeReject.updatedAt);
    expect(changes).toBe(changesBeforeReject);

    // Ignores packed playlists
    pl.applyRemotePlaylists("reorder-test", [{ id: "packed1", name: "Future", items: Uint8Array.from([9, 9, 9]), deleted: false, updatedAt: 50 }], "c1");
    pl.reorderPlaylist("packed1", [item("tt1", "One")]);
    const packed = savedSpace("reorder-test").playlists.find((p: { id: string }) => p.id === "packed1");
    expect(packed.packed).toBe("\\x090909");
    expect(packed.items).toEqual([]);

    pl.forgetPlaylists("reorder-test");
  });
});
