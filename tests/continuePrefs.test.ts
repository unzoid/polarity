import "./storageStub";
import { afterEach, beforeEach, describe, expect, spyOn, test } from "bun:test";
import { api } from "../src/lib/api";
import type { ContinueEntry } from "../src/lib/library/continueWatching";
import {
  CONTINUE_PIN_LIMIT,
  CONTINUE_PREFS_KEY,
  clearDismissedContinue,
  getContinuePrefs,
  getDismissedContinue,
  isPinnedContinue,
  orderContinueItems,
  parseContinuePrefs,
  reloadContinuePrefs,
  rememberDismissedContinue,
  resetContinuePrefs,
  setContinueSort,
  togglePinContinue,
  undoLastContinueDismiss,
} from "../src/lib/library/continuePrefs";
import { sync } from "../src/lib/account/sync";
import { keys, queryClient } from "../src/lib/net/queries";
import type { Progress } from "../src/lib/types";

function makeEntry(
  metaId: string,
  name: string,
  opts: Partial<Progress> & { upNext?: boolean } = {},
): ContinueEntry {
  const { upNext, ...rest } = opts;
  return {
    upNext,
    progress: {
      metaId,
      videoId: rest.videoId ?? metaId,
      type: rest.type ?? "movie",
      name,
      position: rest.position ?? 600,
      duration: rest.duration ?? 3600,
      updatedAt: rest.updatedAt ?? 1000,
      ...rest,
    },
  };
}

beforeEach(() => {
  localStorage.removeItem(CONTINUE_PREFS_KEY);
  resetContinuePrefs();
  clearDismissedContinue();
});

afterEach(() => {
  clearDismissedContinue();
  resetContinuePrefs();
  localStorage.removeItem(CONTINUE_PREFS_KEY);
});

describe("continuePrefs store & persistence", () => {
  test("togglePinContinue pins to front, unpins, persists to localStorage, and enforces 20-pin cap", () => {
    expect(isPinnedContinue("tt1")).toBe(false);
    expect(togglePinContinue("tt1")).toBe(true);
    expect(isPinnedContinue("tt1")).toBe(true);
    expect(togglePinContinue("tt2")).toBe(true);
    expect(getContinuePrefs().pinnedIds).toEqual(["tt2", "tt1"]);

    // Persisted cleanly under polar.continue.prefs.v1
    const raw = JSON.parse(localStorage.getItem(CONTINUE_PREFS_KEY) ?? "{}");
    expect(raw).toEqual({ pinnedIds: ["tt2", "tt1"], sort: "recent" });

    // Unpinning removes only the targeted item
    expect(togglePinContinue("tt2")).toBe(false);
    expect(getContinuePrefs().pinnedIds).toEqual(["tt1"]);

    // Blank / whitespace metaId is ignored
    expect(togglePinContinue("   ")).toBe(false);
    expect(getContinuePrefs().pinnedIds).toEqual(["tt1"]);

    // Pin limit capped at 20 (most recent pins kept)
    resetContinuePrefs();
    for (let i = 1; i <= CONTINUE_PIN_LIMIT + 5; i++) {
      togglePinContinue(`tt${i}`);
    }
    const pins = getContinuePrefs().pinnedIds;
    expect(pins).toHaveLength(CONTINUE_PIN_LIMIT);
    expect(pins[0]).toBe(`tt${CONTINUE_PIN_LIMIT + 5}`);
    expect(pins[CONTINUE_PIN_LIMIT - 1]).toBe("tt6");
  });

  test("setContinueSort persists sort choice and recovers cleanly from corrupt localStorage JSON", () => {
    setContinueSort("almost-done");
    expect(getContinuePrefs().sort).toBe("almost-done");
    expect(reloadContinuePrefs().sort).toBe("almost-done");

    // Corrupt JSON
    localStorage.setItem(CONTINUE_PREFS_KEY, "{not valid json");
    expect(reloadContinuePrefs()).toEqual({ pinnedIds: [], sort: "recent" });

    // Non-object JSON
    localStorage.setItem(CONTINUE_PREFS_KEY, JSON.stringify(["bad"]));
    expect(reloadContinuePrefs()).toEqual({ pinnedIds: [], sort: "recent" });

    // Mixed valid/invalid fields + duplicates + overflow pins
    const overflow = Array.from({ length: 30 }, (_, i) => `tt${i}`);
    localStorage.setItem(
      CONTINUE_PREFS_KEY,
      JSON.stringify({
        sort: "bogus",
        pinnedIds: [123, "", "  ", "tt0", "tt0", ...overflow],
      }),
    );
    const recovered = reloadContinuePrefs();
    expect(recovered.sort).toBe("recent");
    expect(recovered.pinnedIds).toHaveLength(CONTINUE_PIN_LIMIT);
    expect(new Set(recovered.pinnedIds).size).toBe(CONTINUE_PIN_LIMIT);

    expect(parseContinuePrefs(null)).toEqual({ pinnedIds: [], sort: "recent" });
  });
});

describe("orderContinueItems", () => {
  const items = [
    makeEntry("tt-zeta", "Zeta Drift", { position: 2700, duration: 3000, updatedAt: 400 }), // 90%
    makeEntry("tt-alpha", "Alpha Dawn", { position: 600, duration: 3000, updatedAt: 900 }), // 20%
    makeEntry("tt-zero", "Beta Zero", { position: 500, duration: 0, updatedAt: 700 }), // 0% (zero duration)
    makeEntry("tt-mid", "Gamma Run", { position: 1800, duration: 3000, updatedAt: 500 }), // 60%
    makeEntry("tt-upnext", "Delta Next", { position: 0, duration: 2400, updatedAt: 800, upNext: true }), // upNext -> 0%
  ];

  test("sorts unpinned items by recent, almost-done (handling zero duration & upNext), and alpha without mutating input", () => {
    const before = items.map((i) => i.progress.metaId);

    // Recent: updatedAt desc
    expect(orderContinueItems(items, [], "recent").map((i) => i.progress.metaId)).toEqual([
      "tt-alpha",
      "tt-upnext",
      "tt-zero",
      "tt-mid",
      "tt-zeta",
    ]);

    // Almost done: highest watched fraction first; zero duration & upNext treat fraction as 0 and tie-break by updatedAt desc
    expect(orderContinueItems(items, [], "almost-done").map((i) => i.progress.metaId)).toEqual([
      "tt-zeta",
      "tt-mid",
      "tt-alpha",
      "tt-upnext",
      "tt-zero",
    ]);

    // Alpha: locale A-Z
    expect(orderContinueItems(items, [], "alpha").map((i) => i.progress.metaId)).toEqual([
      "tt-alpha",
      "tt-zero",
      "tt-upnext",
      "tt-mid",
      "tt-zeta",
    ]);

    // Input array was not mutated
    expect(items.map((i) => i.progress.metaId)).toEqual(before);
  });

  test("pinned items always stay first in pin order across all 3 sort modes", () => {
    const pins = ["tt-mid", "tt-zero", "tt-missing"];

    expect(orderContinueItems(items, pins, "recent").map((i) => i.progress.metaId)).toEqual([
      "tt-mid",
      "tt-zero",
      "tt-alpha",
      "tt-upnext",
      "tt-zeta",
    ]);

    expect(orderContinueItems(items, pins, "almost-done").map((i) => i.progress.metaId)).toEqual([
      "tt-mid",
      "tt-zero",
      "tt-zeta",
      "tt-alpha",
      "tt-upnext",
    ]);

    expect(orderContinueItems(items, pins, "alpha").map((i) => i.progress.metaId)).toEqual([
      "tt-mid",
      "tt-zero",
      "tt-alpha",
      "tt-upnext",
      "tt-zeta",
    ]);
  });

  test("handles almost-done edge cases: NaN, negative duration/position, and overshoot position", () => {
    const weird = [
      makeEntry("tt-neg", "Negative", { position: -10, duration: 1000, updatedAt: 100 }),
      makeEntry("tt-nan", "NaN Dur", { position: 500, duration: Number.NaN, updatedAt: 200 }),
      makeEntry("tt-over", "Overshoot", { position: 5000, duration: 3000, updatedAt: 50 }),
      makeEntry("tt-half", "Halfway", { position: 1500, duration: 3000, updatedAt: 300 }),
    ];
    expect(orderContinueItems(weird, [], "almost-done").map((i) => i.progress.metaId)).toEqual([
      "tt-over",
      "tt-half",
      "tt-nan",
      "tt-neg",
    ]);
  });
});

describe("Undo dismiss state", () => {
  test("rememberDismissedContinue stores progress and undoLastContinueDismiss restores via api.saveProgress, invalidates queries, and schedules sync", async () => {
    const entry: Progress = {
      metaId: "tt-restore",
      videoId: "tt-restore:1:4",
      type: "series",
      name: "Severance",
      season: 1,
      episode: 4,
      position: 1420,
      duration: 2800,
      updatedAt: 55_000,
    };

    const saveSpy = spyOn(api, "saveProgress").mockResolvedValue(undefined);
    const invSpy = spyOn(queryClient, "invalidateQueries").mockResolvedValue(undefined);
    const syncSpy = spyOn(sync, "schedule").mockImplementation(() => {});
    try {
      const remembered = rememberDismissedContinue(entry, 10_000);
      expect(getDismissedContinue()?.entry).toEqual(entry);
      expect(remembered.dismissedAt).toBe(10_000);

      // Undo succeeds whenever the toast is still active (even if hovered past the nominal timeout)
      const restored = await undoLastContinueDismiss();
      expect(restored).toEqual(entry);
      expect(getDismissedContinue()).toBeNull();
      expect(saveSpy).toHaveBeenCalledTimes(1);
      expect(saveSpy).toHaveBeenCalledWith(entry);
      expect(invSpy).toHaveBeenCalledWith({ queryKey: keys.continue });
      expect(invSpy).toHaveBeenCalledWith({ queryKey: keys.progress(entry.metaId) });
      expect(invSpy).toHaveBeenCalledWith({ queryKey: keys.history });
      expect(syncSpy).toHaveBeenCalledTimes(1);

      // Second undo is a no-op
      expect(await undoLastContinueDismiss()).toBeNull();
      expect(saveSpy).toHaveBeenCalledTimes(1);
    } finally {
      saveSpy.mockRestore();
      invSpy.mockRestore();
      syncSpy.mockRestore();
    }
  });

  test("clearDismissedContinue (toast onDismiss) clears state so subsequent undo is a no-op", async () => {
    const entry: Progress = {
      metaId: "tt-dismissed",
      videoId: "tt-dismissed",
      type: "movie",
      name: "Arrival",
      position: 1200,
      duration: 6000,
      updatedAt: 1000,
    };
    const saveSpy = spyOn(api, "saveProgress").mockResolvedValue(undefined);
    try {
      rememberDismissedContinue(entry, 1_000);
      expect(getDismissedContinue()?.entry).toEqual(entry);
      clearDismissedContinue();
      expect(getDismissedContinue()).toBeNull();
      const restored = await undoLastContinueDismiss();
      expect(restored).toBeNull();
      expect(saveSpy).not.toHaveBeenCalled();
    } finally {
      saveSpy.mockRestore();
    }
  });
});
