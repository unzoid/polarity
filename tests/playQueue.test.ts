import { afterEach, beforeEach, describe, expect, test } from "bun:test";
import {
  MAX_QUEUE_ITEMS,
  addToQueue,
  clearQueue,
  consumeNextQueuedItem,
  forgetPlayQueue,
  getPlayQueue,
  hasInQueue,
  moveQueueItem,
  onPlayQueueToast,
  playNext,
  queueEpisodeBadge,
  queueItemFromCard,
  readQueue,
  reloadPlayQueue,
  removeFromQueue,
  removeFromQueueByKey,
  reorderQueue,
  setPlayQueueSpace,
  shiftQueue,
  type PlayQueueToast,
} from "../src/lib/playback/playQueue";
import type { MetaPreview, Progress } from "../src/lib/types";

function makeMemoryStorage(): Storage {
  const map = new Map<string, string>();
  return {
    get length() {
      return map.size;
    },
    clear: () => map.clear(),
    getItem: (key: string) => map.get(key) ?? null,
    key: (index: number) => [...map.keys()][index] ?? null,
    removeItem: (key: string) => void map.delete(key),
    setItem: (key: string, value: string) => void map.set(key, String(value)),
  };
}

let prevStorage: Storage | undefined;
let storage: Storage;

beforeEach(() => {
  prevStorage = (globalThis as { localStorage?: Storage }).localStorage;
  storage = makeMemoryStorage();
  Object.defineProperty(globalThis, "localStorage", { value: storage, configurable: true, writable: true });
  setPlayQueueSpace("unit-test-a");
  clearQueue();
});

afterEach(() => {
  forgetPlayQueue("unit-test-a");
  forgetPlayQueue("unit-test-b");
  setPlayQueueSpace(null);
  clearQueue();
  if (prevStorage === undefined) {
    delete (globalThis as { localStorage?: Storage }).localStorage;
  } else {
    Object.defineProperty(globalThis, "localStorage", { value: prevStorage, configurable: true, writable: true });
  }
});

describe("playQueue store & pure operations", () => {
  test("addToQueue appends items, deduplicates by videoId ?? metaId, and emits toast", () => {
    const toasts: PlayQueueToast[] = [];
    const off = onPlayQueueToast((t) => toasts.push(t));
    try {
      const m1 = addToQueue({ metaId: "tt001", type: "movie", name: "Arrival" });
      const ep1 = addToQueue({
        metaId: "tt002",
        type: "series",
        name: "Severance",
        videoId: "tt002:1:1",
        season: 1,
        episode: 1,
        episodeTitle: "Good News About Hell",
      });
      const ep2 = addToQueue({
        metaId: "tt002",
        type: "series",
        name: "Severance",
        videoId: "tt002:1:2",
        season: 1,
        episode: 2,
        episodeTitle: "Half Loop",
      });
      // Duplicate movie should not create a 4th item or re-toast.
      const dup = addToQueue({ metaId: "tt001", type: "movie", name: "Arrival", poster: "https://art/arrival.jpg" });
      // Duplicate episode should not create a 4th item.
      const dupEp = addToQueue({ metaId: "tt002", type: "series", name: "Severance", videoId: "tt002:1:1", season: 1, episode: 1 });

      expect(m1?.uid).toBeTruthy();
      expect(dup?.uid).toBe(m1?.uid);
      expect(dupEp?.uid).toBe(ep1?.uid);
      expect(getPlayQueue().map((q) => q.videoId ?? q.metaId)).toEqual(["tt001", "tt002:1:1", "tt002:1:2"]);
      expect(getPlayQueue()[0].poster).toBe("https://art/arrival.jpg");
      expect(ep2?.episodeTitle).toBe("Half Loop");
      expect(toasts.map((t) => t.message)).toEqual(["Added to Queue", "Added to Queue", "Added to Queue"]);
      expect(hasInQueue("tt001")).toBe(true);
      expect(hasInQueue("tt002", "tt002:1:1")).toBe(true);
      expect(hasInQueue("tt002", "tt002:1:3")).toBe(false);
    } finally {
      off();
    }
  });

  test("playNext inserts at index 0 and moves existing matching item to top instead of duplicating", () => {
    const toasts: PlayQueueToast[] = [];
    const off = onPlayQueueToast((t) => toasts.push(t));
    try {
      const a = addToQueue({ metaId: "tt101", type: "movie", name: "Dune" }, { silent: true })!;
      const b = addToQueue({ metaId: "tt102", type: "movie", name: "Blade Runner" }, { silent: true })!;
      const c = playNext({ metaId: "tt103", type: "movie", name: "Interstellar" })!;
      expect(getPlayQueue().map((q) => q.metaId)).toEqual(["tt103", "tt101", "tt102"]);
      expect(c.uid).toBeTruthy();

      // Calling playNext on existing item 'b' moves it to index 0, keeping its uid.
      const bumped = playNext({ metaId: "tt102", type: "movie", name: "Blade Runner" })!;
      expect(bumped.uid).toBe(b.uid);
      expect(getPlayQueue().map((q) => q.uid)).toEqual([b.uid, c.uid, a.uid]);
      expect(toasts.map((t) => t.message)).toEqual(["Added to Play Next", "Added to Play Next"]);
    } finally {
      off();
    }
  });

  test("shiftQueue and consumeNextQueuedItem pop items in FIFO order", () => {
    addToQueue({ metaId: "tt201", type: "movie", name: "First" }, { silent: true });
    addToQueue({ metaId: "tt202", type: "movie", name: "Second" }, { silent: true });

    expect(shiftQueue()?.metaId).toBe("tt201");
    expect(getPlayQueue().map((q) => q.metaId)).toEqual(["tt202"]);
    expect(consumeNextQueuedItem()?.metaId).toBe("tt202");
    expect(getPlayQueue()).toEqual([]);
    expect(consumeNextQueuedItem()).toBeNull();
  });

  test("removeFromQueue, removeFromQueueByKey, and clearQueue", () => {
    const a = addToQueue({ metaId: "tt301", type: "movie", name: "One" }, { silent: true })!;
    addToQueue({ metaId: "tt302", type: "series", name: "Two", videoId: "tt302:1:4", season: 1, episode: 4 }, { silent: true });
    addToQueue({ metaId: "tt303", type: "movie", name: "Three" }, { silent: true });

    expect(removeFromQueue("non-existent")).toBe(false);
    expect(removeFromQueue(a.uid)).toBe(true);
    expect(getPlayQueue().map((q) => q.metaId)).toEqual(["tt302", "tt303"]);

    expect(removeFromQueueByKey("tt302", "tt302:1:4")).toBe(true);
    expect(getPlayQueue().map((q) => q.metaId)).toEqual(["tt303"]);

    clearQueue();
    expect(getPlayQueue()).toEqual([]);
  });

  test("moveQueueItem respects bounds and reorders accurately", () => {
    addToQueue({ metaId: "tt401", type: "movie", name: "A" }, { silent: true });
    addToQueue({ metaId: "tt402", type: "movie", name: "B" }, { silent: true });
    addToQueue({ metaId: "tt403", type: "movie", name: "C" }, { silent: true });

    expect(moveQueueItem(-1, 1)).toBe(false);
    expect(moveQueueItem(0, 3)).toBe(false);
    expect(moveQueueItem(1, 1)).toBe(false);
    expect(moveQueueItem(0.5, 1)).toBe(false);

    expect(moveQueueItem(2, 0)).toBe(true);
    expect(getPlayQueue().map((q) => q.name)).toEqual(["C", "A", "B"]);

    expect(moveQueueItem(0, 1)).toBe(true);
    expect(getPlayQueue().map((q) => q.name)).toEqual(["A", "C", "B"]);
  });

  test("reorderQueue applies uid ordering and preserves unlisted items", () => {
    const a = addToQueue({ metaId: "tt501", type: "movie", name: "A" }, { silent: true })!;
    const b = addToQueue({ metaId: "tt502", type: "movie", name: "B" }, { silent: true })!;
    const c = addToQueue({ metaId: "tt503", type: "movie", name: "C" }, { silent: true })!;

    reorderQueue([c.uid, "missing", c.uid, a.uid]);
    expect(getPlayQueue().map((q) => q.uid)).toEqual([c.uid, a.uid, b.uid]);
  });

  test("enforces 100-item cap on addToQueue, playNext, and readQueue", () => {
    for (let i = 0; i < MAX_QUEUE_ITEMS; i++) {
      expect(addToQueue({ metaId: `tt${i}`, type: "movie", name: `Movie ${i}` }, { silent: true })).not.toBeNull();
    }
    expect(getPlayQueue()).toHaveLength(MAX_QUEUE_ITEMS);
    // Adding beyond cap returns null and preserves length.
    expect(addToQueue({ metaId: "tt999", type: "movie", name: "Overflow" }, { silent: true })).toBeNull();
    expect(getPlayQueue()).toHaveLength(MAX_QUEUE_ITEMS);

    // playNext refuses a new item when full (without dropping the 100th item),
    // while still moving an already-queued item to index 0.
    expect(playNext({ metaId: "tt-top", type: "movie", name: "Urgent Pick" }, { silent: true })).toBeNull();
    expect(getPlayQueue()).toHaveLength(MAX_QUEUE_ITEMS);
    expect(getPlayQueue()[0].metaId).toBe("tt0");
    expect(getPlayQueue()[MAX_QUEUE_ITEMS - 1].metaId).toBe("tt99");

    const moved = playNext({ metaId: "tt99", type: "movie", name: "Movie 99" }, { silent: true });
    expect(moved?.metaId).toBe("tt99");
    expect(getPlayQueue()).toHaveLength(MAX_QUEUE_ITEMS);
    expect(getPlayQueue()[0].metaId).toBe("tt99");
    expect(getPlayQueue()[MAX_QUEUE_ITEMS - 1].metaId).toBe("tt98");

    // readQueue caps raw payloads at 100 too.
    const raw = Array.from({ length: 130 }, (_, i) => ({
      uid: `u-${i}`,
      metaId: `m-${i}`,
      type: "movie",
      name: `Title ${i}`,
      addedAt: i,
    }));
    expect(readQueue(raw)).toHaveLength(MAX_QUEUE_ITEMS);
  });

  test("persists per-profile space to localStorage and recovers cleanly from corrupted JSON", () => {
    addToQueue({ metaId: "tt601", type: "movie", name: "Profile A Movie" }, { silent: true });
    expect(JSON.parse(storage.getItem("polar.playQueue.unit-test-a") ?? "[]")).toHaveLength(1);

    // Switching to another space isolates state.
    setPlayQueueSpace("unit-test-b");
    expect(getPlayQueue()).toEqual([]);
    addToQueue({ metaId: "tt602", type: "series", name: "Profile B Show" }, { silent: true });

    // Switching back reloads Profile A's persisted queue.
    setPlayQueueSpace("unit-test-a");
    expect(getPlayQueue().map((q) => q.metaId)).toEqual(["tt601"]);

    // Corrupted JSON recovers to empty list without throwing.
    storage.setItem("polar.playQueue.unit-test-a", "{corrupt json");
    expect(reloadPlayQueue()).toEqual([]);

    // Non-array JSON recovers to empty list.
    storage.setItem("polar.playQueue.unit-test-a", JSON.stringify({ unexpected: true }));
    expect(reloadPlayQueue()).toEqual([]);

    // Mixed valid + malformed entries keeps only valid deduplicated rows.
    storage.setItem(
      "polar.playQueue.unit-test-a",
      JSON.stringify([
        null,
        { metaId: "", type: "movie", name: "Missing ID" },
        { metaId: "tt701", type: "podcast", name: "Bad Type" },
        { uid: "ok-1", metaId: "tt702", type: "series", name: "Andor", videoId: "tt702:1:3", season: 1, episode: 3, episodeTitle: "Reckoning", addedAt: 42 },
        { uid: "dup-1", metaId: "tt702", type: "series", name: "Andor Dup", videoId: "tt702:1:3", season: 1, episode: 3, addedAt: 99 },
      ]),
    );
    const loaded = reloadPlayQueue();
    expect(loaded).toHaveLength(1);
    expect(loaded[0]).toMatchObject({
      uid: "ok-1",
      metaId: "tt702",
      type: "series",
      name: "Andor",
      videoId: "tt702:1:3",
      season: 1,
      episode: 3,
      episodeTitle: "Reckoning",
      addedAt: 42,
    });
  });

  test("queueItemFromCard and queueEpisodeBadge preserve movie, series, and episode details", () => {
    const movie: MetaPreview = { id: "tt801", type: "movie", name: "Heat", poster: "p.jpg", background: "b.jpg" };
    expect(queueItemFromCard(movie)).toEqual({
      metaId: "tt801",
      type: "movie",
      name: "Heat",
      poster: "p.jpg",
      background: "b.jpg",
      videoId: "tt801",
    });

    const show: MetaPreview = { id: "tt802", type: "series", name: "The Bear", poster: "bear.jpg" };
    expect(queueItemFromCard(show)).toEqual({
      metaId: "tt802",
      type: "series",
      name: "The Bear",
      poster: "bear.jpg",
    });

    const ep: Progress = {
      metaId: "tt802",
      videoId: "tt802:2:7",
      type: "series",
      name: "The Bear",
      season: 2,
      episode: 7,
      episodeTitle: "Forks",
      position: 0,
      duration: 1800,
      updatedAt: 0,
    };
    const fromEp = queueItemFromCard(show, ep);
    expect(fromEp).toEqual({
      metaId: "tt802",
      type: "series",
      name: "The Bear",
      poster: "bear.jpg",
      videoId: "tt802:2:7",
      season: 2,
      episode: 7,
      episodeTitle: "Forks",
    });
    expect(queueEpisodeBadge(fromEp)).toBe("S2:E7 · Forks");
    expect(queueEpisodeBadge({ season: 1, episode: 2 })).toBe("S1:E2");
    expect(queueEpisodeBadge({})).toBeUndefined();
  });
});
