import { beforeEach, describe, expect, test } from "bun:test";
import {
  abLoopStatusLabel,
  addBookmark,
  BOOKMARKS_STORAGE_KEY,
  bookmarksForVideo,
  clearBookmarksForVideo,
  clearLoop,
  cycleAbLoop,
  EMPTY_AB_LOOP,
  isAbLoopActive,
  MAX_BOOKMARK_VIDEOS,
  MAX_BOOKMARKS_PER_VIDEO,
  reloadBookmarks,
  removeBookmark,
  renameBookmark,
  resetBookmarksStore,
  setPointA,
  setPointB,
  shouldLoopBack,
  updateBookmarkLabel,
} from "../src/lib/playback/bookmarks";

function memoryStorage() {
  const map = new Map<string, string>();
  return {
    map,
    getItem: (k: string) => map.get(k) ?? null,
    setItem: (k: string, v: string) => void map.set(k, v),
    removeItem: (k: string) => void map.delete(k),
  };
}

describe("A-B loop pure state machine", () => {
  test("cycles idle -> A -> A-B -> clear with clean hints", () => {
    const r1 = cycleAbLoop(EMPTY_AB_LOOP, 252, 1200);
    expect(r1.action).toBe("set-a");
    expect(r1.state).toEqual({ a: 252, b: null });
    expect(r1.hint).toBe("Loop start set at 4:12");
    expect(isAbLoopActive(r1.state)).toBe(false);
    expect(abLoopStatusLabel(r1.state)).toBe("A 4:12");

    const r2 = cycleAbLoop(r1.state, 268, 1200);
    expect(r2.action).toBe("set-b");
    expect(r2.state).toEqual({ a: 252, b: 268 });
    expect(r2.hint).toBe("Looping 4:12 - 4:28");
    expect(isAbLoopActive(r2.state)).toBe(true);
    expect(abLoopStatusLabel(r2.state)).toBe("4:12 - 4:28");

    const r3 = cycleAbLoop(r2.state, 260, 1200);
    expect(r3.action).toBe("clear");
    expect(r3.state).toEqual(EMPTY_AB_LOOP);
    expect(r3.hint).toBe("Loop cleared");
    expect(isAbLoopActive(r3.state)).toBe(false);
    expect(abLoopStatusLabel(r3.state)).toBe("");
  });

  test("auto-swaps when point B is set earlier than point A", () => {
    const r1 = cycleAbLoop(EMPTY_AB_LOOP, 252, 1200);
    const r2 = cycleAbLoop(r1.state, 60, 1200);
    expect(r2.action).toBe("set-b");
    expect(r2.state).toEqual({ a: 60, b: 252 });
    expect(r2.hint).toBe("Looping 1:00 - 4:12");
  });

  test("guards against spans shorter than 0.5s in both directions", () => {
    const aOnly = { a: 100, b: null };

    const tooCloseAfter = cycleAbLoop(aOnly, 100.3, 1200);
    expect(tooCloseAfter.action).toBe("rejected");
    expect(tooCloseAfter.state).toBe(aOnly);
    expect(tooCloseAfter.hint).toContain("0.5s");

    const tooCloseBefore = cycleAbLoop(aOnly, 99.6, 1200);
    expect(tooCloseBefore.action).toBe("rejected");
    expect(tooCloseBefore.state).toBe(aOnly);

    const exactMin = cycleAbLoop(aOnly, 100.5, 1200);
    expect(exactMin.action).toBe("set-b");
    expect(exactMin.state).toEqual({ a: 100, b: 100.5 });
  });

  test("clamps invalid, negative, and out-of-range timestamps", () => {
    expect(cycleAbLoop(EMPTY_AB_LOOP, -12, 300).state).toEqual({ a: 0, b: null });
    expect(cycleAbLoop(EMPTY_AB_LOOP, Number.NaN, 300).state).toEqual({ a: 0, b: null });
    expect(cycleAbLoop({ a: 10, b: null }, 999, 300).state).toEqual({ a: 10, b: 300 });
  });

  test("setPointA, setPointB, clearLoop, and shouldLoopBack behave predictably", () => {
    let s = setPointA(EMPTY_AB_LOOP, 40, 200);
    expect(s).toEqual({ a: 40, b: null });

    // Too close B is ignored
    expect(setPointB(s, 40.2, 200)).toBe(s);

    // Reversed B auto-swaps
    s = setPointB(s, 20, 200);
    expect(s).toEqual({ a: 20, b: 40 });

    // Moving A past existing B resets B so a fresh span can be set
    expect(setPointA(s, 55, 200)).toEqual({ a: 55, b: null });

    // shouldLoopBack triggers at and past B
    expect(shouldLoopBack(s, 19.9)).toBe(false);
    expect(shouldLoopBack(s, 39.99)).toBe(false);
    expect(shouldLoopBack(s, 40)).toBe(true);
    expect(shouldLoopBack(s, 40.4)).toBe(true);
    expect(shouldLoopBack(clearLoop(), 50)).toBe(false);
  });
});

describe("persistent scene timestamp bookmarks store", () => {
  let storage: ReturnType<typeof memoryStorage>;

  beforeEach(() => {
    storage = memoryStorage();
    resetBookmarksStore(storage);
  });

  test("supports add, chronological sort, rename, delete, and persistence across reloads", () => {
    const b1 = addBookmark("tt0133093", 320, "Lobby scene", 1000)!;
    const b2 = addBookmark("tt0133093", 45, "Wake up", 2000)!;
    const b3 = addBookmark("tt0133093", 320, "Second note at same second", 3000)!;

    expect(bookmarksForVideo("tt0133093").map((b) => b.id)).toEqual([b2.id, b1.id, b3.id]);

    const renamed = updateBookmarkLabel("tt0133093", b2.id, "  Opening terminal  ", 4000);
    expect(renamed?.label).toBe("Opening terminal");
    expect(renameBookmark("tt0133093", b1.id, "Lobby shootout", 4100)?.label).toBe("Lobby shootout");

    expect(removeBookmark("tt0133093", b3.id, 5000)).toBe(true);
    expect(removeBookmark("tt0133093", "nonexistent", 5001)).toBe(false);
    expect(bookmarksForVideo("tt0133093").map((b) => b.label)).toEqual(["Opening terminal", "Lobby shootout"]);

    // Reload from persisted JSON in storage
    reloadBookmarks();
    expect(bookmarksForVideo("tt0133093").map((b) => ({ time: b.time, label: b.label }))).toEqual([
      { time: 45, label: "Opening terminal" },
      { time: 320, label: "Lobby shootout" },
    ]);

    clearBookmarksForVideo("tt0133093");
    expect(bookmarksForVideo("tt0133093")).toEqual([]);
  });

  test("caps bookmarks per video at 50, preserving newest and sorting chronologically", () => {
    for (let i = 0; i < MAX_BOOKMARKS_PER_VIDEO + 5; i++) {
      // Insert in reverse playback order while createdAt increases monotonically.
      addBookmark("vid-cap", (100 - i) * 10, `Note ${i}`, 10_000 + i);
    }
    const list = bookmarksForVideo("vid-cap");
    expect(list.length).toBe(MAX_BOOKMARKS_PER_VIDEO);
    // Oldest 5 created (Note 0..4) should be evicted; Note 5..54 remain.
    expect(list.some((b) => b.label === "Note 0")).toBe(false);
    expect(list.some((b) => b.label === "Note 4")).toBe(false);
    expect(list.some((b) => b.label === "Note 5")).toBe(true);
    expect(list.some((b) => b.label === "Note 54")).toBe(true);
    // Sorted chronologically by playback time ascending.
    for (let i = 1; i < list.length; i++) {
      expect(list[i].time).toBeGreaterThanOrEqual(list[i - 1].time);
    }
  });

  test("enforces 200-video LRU cap and refreshes recency on edits", () => {
    for (let i = 0; i < MAX_BOOKMARK_VIDEOS; i++) {
      addBookmark(`vid-${i}`, 10, `v${i}`, 1000 + i);
    }
    // Touch vid-0 so it becomes the most recently used video.
    const v0Id = bookmarksForVideo("vid-0")[0].id;
    updateBookmarkLabel("vid-0", v0Id, "Touched", 500_000);

    // Add 3 new videos -> vid-1, vid-2, vid-3 should be evicted while vid-0 survives!
    for (let i = 0; i < 3; i++) {
      addBookmark(`vid-new-${i}`, 15, `new${i}`, 600_000 + i);
    }

    const raw = JSON.parse(storage.getItem(BOOKMARKS_STORAGE_KEY)!) as { videos: Record<string, unknown> };
    expect(Object.keys(raw.videos).length).toBe(MAX_BOOKMARK_VIDEOS);
    expect(bookmarksForVideo("vid-0")[0]?.label).toBe("Touched");
    expect(bookmarksForVideo("vid-1")).toEqual([]);
    expect(bookmarksForVideo("vid-2")).toEqual([]);
    expect(bookmarksForVideo("vid-3")).toEqual([]);
    expect(bookmarksForVideo("vid-4").length).toBe(1);
    expect(bookmarksForVideo("vid-new-2").length).toBe(1);
  });

  test("recovers cleanly from corrupt JSON and malformed entries", () => {
    storage.setItem(BOOKMARKS_STORAGE_KEY, "{not valid json");
    reloadBookmarks();
    expect(bookmarksForVideo("any")).toEqual([]);

    storage.setItem(BOOKMARKS_STORAGE_KEY, JSON.stringify(["wrong", "shape"]));
    reloadBookmarks();
    expect(bookmarksForVideo("any")).toEqual([]);

    storage.setItem(
      BOOKMARKS_STORAGE_KEY,
      JSON.stringify({
        v: 1,
        videos: {
          badBucket: "oops",
          goodVid: {
            used: 999,
            items: [
              null,
              { id: "", time: 10, label: "missing id" },
              { id: "neg", time: -5, label: "negative time" },
              { id: "ok1", time: 80, label: "Valid late", createdAt: 2 },
              { id: "ok1", time: 99, label: "Duplicate id", createdAt: 3 },
              { id: "ok2", time: 15, label: "  Valid   early ", createdAt: 1 },
            ],
          },
        },
      }),
    );
    reloadBookmarks();
    expect(bookmarksForVideo("goodVid")).toEqual([
      { id: "ok2", time: 15, label: "Valid early", createdAt: 1 },
      { id: "ok1", time: 80, label: "Valid late", createdAt: 2 },
    ]);
  });
});
