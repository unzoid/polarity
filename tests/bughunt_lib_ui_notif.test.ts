import "./storageStub";
import { afterEach, describe, expect, test } from "bun:test";
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { runCheck, type CheckDeps } from "../src/lib/notifications/check";
import { loadMemory } from "../src/lib/notifications/store";
import { createLiveThumbController } from "../src/lib/playback/liveThumbs";
import { askAndroidNotePermission, type PlannedNote } from "../src/lib/platform/notifications";
import { chainSettled, imageBroken, imageLoaded, markImageBroken, markImageLoaded } from "../src/lib/ui/artGate";
import { observeIntersection, observeResize } from "../src/lib/ui/viewport";
import { useVerticalWindow } from "../src/lib/ui/windowing";
import { createWhatsNewTaker } from "../src/lib/updater";
import type { Meta, ThumbResponse, Video } from "../src/lib/types";

const DAY = 86_400_000;

describe("LIB-26: liveThumbs stale in-flight decode does not overwrite cached hover or cancelled state", () => {
  test("moving back to a cached bucket prevents an earlier uncached decode from overwriting frame, and cancel ignores late frames", async () => {
    const pendingResolvers = new Map<number, (res: ThumbResponse) => void>();
    const ctrl = createLiveThumbController({
      durationS: 600, // step = 4s
      hoverDebounceMs: 0,
      scrubDebounceMs: 0,
      fetchThumb: (targetS) => new Promise<ThumbResponse>((r) => void pendingResolvers.set(targetS, r)),
    });

    // 1. Fetch & cache bucket at 100s (bucket 25).
    ctrl.request(100, false);
    pendingResolvers.get(100)!({ status: "ready", dataUrl: "data:image/jpeg;base64,F100", width: 160, height: 90, pts: 100, bucket: 25 });
    await Promise.resolve();
    expect(ctrl.getState().frame?.dataUrl).toBe("data:image/jpeg;base64,F100");

    // 2. Scrub to uncached 200s (bucket 50), then move back to cached 100s BEFORE 200s resolves.
    ctrl.request(200, false);
    expect(pendingResolvers.has(200)).toBe(true);
    ctrl.request(100, false);
    expect(ctrl.getState()).toMatchObject({ frame: { dataUrl: "data:image/jpeg;base64,F100" }, loading: false });

    // 3. Stale 200s decode finishes -> MUST NOT overwrite the hovered 100s cached frame!
    pendingResolvers.get(200)!({ status: "ready", dataUrl: "data:image/jpeg;base64,F200", width: 160, height: 90, pts: 200, bucket: 50 });
    await Promise.resolve();
    expect(ctrl.getState().frame?.dataUrl).toBe("data:image/jpeg;base64,F100");
    expect(ctrl.getState().loading).toBe(false);

    // 4. Request uncached 300s, cancel() while in flight, then resolve -> frame must stay F100 and loading false!
    ctrl.request(300, false);
    expect(ctrl.getState().loading).toBe(true);
    ctrl.cancel();
    expect(ctrl.getState().loading).toBe(false);
    pendingResolvers.get(300)!({ status: "ready", dataUrl: "data:image/jpeg;base64,F300", width: 160, height: 90, pts: 300, bucket: 75 });
    await Promise.resolve();
    expect(ctrl.getState().frame?.dataUrl).toBe("data:image/jpeg;base64,F100");
    expect(ctrl.getState().loading).toBe(false);

    ctrl.dispose();
  });
});

describe("LIB-28 & LIB-29: Notifications cancellation and paced mobile plannedNotes", () => {
  const PROFILES = ["bughunt-p-cancel", "bughunt-p-pace"];
  afterEach(() => {
    for (const p of PROFILES) localStorage.removeItem(`polar.notifications.${p}`);
  });

  test("LIB-28: cancelling runCheck mid-flight prevents saveMemory, show, and plan from leaking across profile switches", async () => {
    let cancelled = false;
    let releaseMeta!: () => void;
    const shown: unknown[] = [];
    const planned: PlannedNote[][] = [];
    const now = Date.UTC(2026, 10, 10, 12, 0);
    const deps: CheckDeps = {
      library: async () => [{ id: "tt0000101", type: "series", name: "Harbor", addedAt: now - 5 * DAY }],
      started: async () => [],
      meta: async (_type, id) => {
        await new Promise<void>((r) => (releaseMeta = r));
        return {
          id, type: "series", name: "Harbor",
          videos: [
            { id: `${id}:1:1`, title: "Ep 1", season: 1, episode: 1, released: "2026-11-01" },
            { id: `${id}:1:2`, title: "Ep 2", season: 1, episode: 2, released: "2026-11-12" },
          ],
        } as Meta;
      },
      show: async (n) => void shown.push(n),
      plan: async (n) => void planned.push(n),
      isCancelled: () => cancelled,
    };

    const p = runCheck("bughunt-p-cancel", { episodes: true, seasons: true, scope: "library", pacing: "all" }, deps, now);
    await Bun.sleep(5);
    cancelled = true;
    releaseMeta();
    const nextAt = await p;

    expect(nextAt).toBeUndefined();
    expect(shown).toEqual([]);
    expect(planned).toEqual([]);
    expect(loadMemory("bughunt-p-cancel").shows).toEqual({});
  });

  test("LIB-29: quiet pacing enforces 1/day and 3/week budgets on mobile plannedNotes and only records scheduled items", async () => {
    const base = new Date(2026, 10, 1, 12, 0).getTime(); // Nov 1 12:00 local
    const fmt = (d: number) => `2026-11-${String(d).padStart(2, "0")}`;
    // 6 distinct shows, each airing 1 new episode on Nov 2..Nov 7 (6 days within 1 week).
    const showIds = ["tt201", "tt202", "tt203", "tt204", "tt205", "tt206"];
    const makeVideos = (id: string, day: number): Video[] => [
      { id: `${id}:1:1`, title: "Ep 1", season: 1, episode: 1, released: "2026-10-15" },
      { id: `${id}:1:2`, title: "Ep 2", season: 1, episode: 2, released: fmt(day) },
    ];
    let scheduled: PlannedNote[] = [];
    const deps: CheckDeps = {
      library: async () => showIds.map((id, i) => ({ id, type: "series", name: `Show ${i + 1}`, addedAt: base - 10 * DAY })),
      started: async () => [],
      meta: async (_t, id) => {
        const idx = showIds.indexOf(id);
        return { id, type: "series", name: `Show ${idx + 1}`, videos: makeVideos(id, idx + 2) } as Meta;
      },
      show: async () => {},
      plan: async (notes) => void (scheduled = notes),
    };

    // First run establishes memory AND schedules upcoming episodes under "quiet" (max 1/day, 3/week).
    await runCheck("bughunt-p-pace", { episodes: true, seasons: true, scope: "library", pacing: "quiet" }, deps, base);

    // Within the 7-day window, quiet pacing MUST cap scheduled notifications at 3/week (NOT all 6!).
    expect(scheduled).toHaveLength(3);
    const mem = loadMemory("bughunt-p-pace");
    // Only the 3 scheduled shows should have entries in memory.planned; the 3 unscheduled shows must NOT be silently skipped by caughtUp().
    expect(Object.keys(mem.planned).length).toBe(3);
    expect(mem.planned["tt204"]).toBeUndefined();
    expect(mem.planned["tt205"]).toBeUndefined();
    expect(mem.planned["tt206"]).toBeUndefined();
  });
});

describe("LIB-30: Android askAndroidNotePermission non-prompt guard, immediate listener attach, and timeout cleanup", () => {
  function fakeTarget() {
    const listeners = new Map<string, Set<EventListener>>();
    return {
      visibilityState: "visible" as DocumentVisibilityState,
      addEventListener(type: string, fn: EventListener) {
        let s = listeners.get(type);
        if (!s) listeners.set(type, (s = new Set()));
        s.add(fn);
      },
      removeEventListener(type: string, fn: EventListener) {
        listeners.get(type)?.delete(fn);
      },
      dispatch(type: string) {
        listeners.get(type)?.forEach((fn) => fn(new Event(type)));
      },
      count: (type: string) => listeners.get(type)?.size ?? 0,
    };
  }

  test("returns immediately for non-prompt state without invoking request or attaching listeners", async () => {
    const doc = fakeTarget();
    const win = fakeTarget();
    let requested = 0;
    const res = await askAndroidNotePermission(() => "denied", () => requested++, { doc: doc as never, win: win as never });
    expect(res).toBe("denied");
    expect(requested).toBe(0);
    expect([doc.count("visibilitychange"), win.count("focus"), win.count("blur")]).toEqual([0, 0, 0]);
  });

  test("resolves when dialog closes immediately (<300ms) and cleans up all listeners", async () => {
    const doc = fakeTarget();
    const win = fakeTarget();
    let perm = "prompt";
    const res = await askAndroidNotePermission(
      () => perm,
      () => {
        // Listeners MUST already be attached before request() runs!
        expect(win.count("blur")).toBe(1);
        expect(win.count("focus")).toBe(1);
        expect(doc.count("visibilitychange")).toBe(1);
        win.dispatch("blur");
        perm = "granted";
        win.dispatch("focus");
      },
      { doc: doc as never, win: win as never, noDialogMs: 50, maxWaitMs: 200 },
    );
    expect(res).toBe("granted");
    expect([doc.count("visibilitychange"), win.count("focus"), win.count("blur")]).toEqual([0, 0, 0]);
  });

  test("resolves via noDialogMs fallback and cleans up listeners when OS shows no prompt", async () => {
    const doc = fakeTarget();
    const win = fakeTarget();
    const res = await askAndroidNotePermission(
      () => "prompt",
      () => { /* Android < 13 no-op */ },
      { doc: doc as never, win: win as never, noDialogMs: 15, maxWaitMs: 200 },
    );
    expect(res).toBe("prompt");
    expect([doc.count("visibilitychange"), win.count("focus"), win.count("blur")]).toEqual([0, 0, 0]);
  });
});

describe("LIB-32: useVerticalWindow includes rowGap in stride and subtracts gap from spacers", () => {
  test("spacer calculations include estimateGap in stride and subtract gap on non-zero bottomPx", () => {
    let out!: ReturnType<typeof useVerticalWindow>;
    function Probe() {
      out = useVerticalWindow({ current: null }, 50, { estimateRowHeight: 100, estimateGap: 24, overscan: 4, threshold: 24 });
      return null;
    }
    renderToStaticMarkup(createElement(Probe));
    expect(out.active).toBe(true);
    expect(out.start).toBe(0);
    expect(out.topPx).toBe(0);
    const expectedStride = 100 + 24;
    const expectedBottom = Math.round((50 - out.end) * expectedStride - 24);
    expect(out.bottomPx).toBe(expectedBottom);
  });
});

describe("LIB-33: artGate reciprocal loaded/broken clearing", () => {
  test("markImageLoaded clears broken state and markImageBroken clears loaded state", () => {
    const url = "https://art.example/bughunt-lib33-poster.jpg";
    markImageBroken(url);
    expect(imageBroken(url)).toBe(true);
    expect(imageLoaded(url)).toBe(false);
    expect(chainSettled([url, "https://art.example/other-unloaded.jpg"])).toBe(false);

    // Transient offline error recovers and image loads -> broken MUST be cleared!
    markImageLoaded(url);
    expect(imageLoaded(url)).toBe(true);
    expect(imageBroken(url)).toBe(false);
    expect(chainSettled([url, "https://art.example/other-unloaded.jpg"])).toBe(true);

    // Marking broken again clears loaded.
    markImageBroken(url);
    expect(imageBroken(url)).toBe(true);
    expect(imageLoaded(url)).toBe(false);
  });
});

describe("LIB-34: createWhatsNewTaker memoizes session promise and defers storage mutation until fetch resolves", () => {
  test("concurrent / StrictMode double calls share one result and do not lose What's new before fetch resolves", async () => {
    const map = new Map<string, string>([["polar.lastVersion", "0.22.0"]]);
    const storage = {
      getItem: (k: string) => map.get(k) ?? null,
      setItem: (k: string, v: string) => void map.set(k, v),
      removeItem: (k: string) => void map.delete(k),
    };
    let fetchCalls = 0;
    let releaseFetch!: () => void;
    const take = createWhatsNewTaker({
      inShell: true,
      channel: "release",
      version: async () => "0.23.0",
      storage,
      fetchNotes: async () => {
        fetchCalls++;
        await new Promise<void>((r) => (releaseFetch = r));
        return new Response(JSON.stringify({ body: "## What's new\n- Faster playback" }), { status: 200 });
      },
    });

    const p1 = take();
    const p2 = take();
    await Bun.sleep(5);

    // While async fetch is still in flight, LAST_VERSION MUST NOT have been prematurely overwritten!
    expect(map.get("polar.lastVersion")).toBe("0.22.0");
    expect(fetchCalls).toBe(1);

    releaseFetch();
    const [r1, r2] = await Promise.all([p1, p2]);
    expect(r1).toEqual({ version: "0.23.0", previous: "0.22.0", notes: "- Faster playback" });
    expect(r2).toEqual(r1);
    expect(map.get("polar.lastVersion")).toBe("0.23.0");
    // Subsequent call in same session returns the memoized WhatsNew rather than null.
    expect(await take()).toEqual(r1);
  });
});

describe("LIB-35 (viewport): pooled observeIntersection & observeResize replay cached entry to 2nd subscribers", () => {
  const g = globalThis as { IntersectionObserver?: unknown; ResizeObserver?: unknown };
  let prevIO: unknown;
  let prevRO: unknown;
  afterEach(() => {
    if (prevIO === undefined) delete g.IntersectionObserver;
    else g.IntersectionObserver = prevIO;
    if (prevRO === undefined) delete g.ResizeObserver;
    else g.ResizeObserver = prevRO;
  });

  test("2nd subscriber on an already-observed element receives microtask replay, and unsubscribing before microtask skips replay", async () => {
    prevIO = g.IntersectionObserver;
    prevRO = g.ResizeObserver;

    let ioCb!: (entries: IntersectionObserverEntry[]) => void;
    let roCb!: (entries: ResizeObserverEntry[]) => void;
    g.IntersectionObserver = class FakeIO {
      constructor(cb: (entries: IntersectionObserverEntry[]) => void) { ioCb = cb; }
      observe() {}
      unobserve() {}
      disconnect() {}
    };
    g.ResizeObserver = class FakeRO {
      constructor(cb: (entries: ResizeObserverEntry[]) => void) { roCb = cb; }
      observe() {}
      unobserve() {}
      disconnect() {}
    };

    const el = {} as Element;
    const ioSeen1: boolean[] = [];
    const ioSeen2: boolean[] = [];
    const ioSeenCancelled: boolean[] = [];

    const off1 = observeIntersection(el, null, "10px", (e) => ioSeen1.push(e.isIntersecting));
    ioCb([{ target: el, isIntersecting: true } as IntersectionObserverEntry]);
    expect(ioSeen1).toEqual([true]);

    // 2nd subscriber joins AFTER initial callback -> gets microtask replay.
    const off2 = observeIntersection(el, null, "10px", (e) => ioSeen2.push(e.isIntersecting));
    // 3rd subscriber unsubscribes before microtask -> must NOT fire.
    const off3 = observeIntersection(el, null, "10px", (e) => ioSeenCancelled.push(e.isIntersecting));
    off3();

    await Promise.resolve();
    expect(ioSeen2).toEqual([true]);
    expect(ioSeenCancelled).toEqual([]);
    off1();
    off2();

    // Same for observeResize!
    const roSeen1: number[] = [];
    const roSeen2: number[] = [];
    const rOff1 = observeResize(el, (e) => roSeen1.push(e.contentRect.width));
    roCb([{ target: el, contentRect: { width: 640 } } as ResizeObserverEntry]);
    expect(roSeen1).toEqual([640]);

    const rOff2 = observeResize(el, (e) => roSeen2.push(e.contentRect.width));
    await Promise.resolve();
    expect(roSeen2).toEqual([640]);
    rOff1();
    rOff2();
  });
});
