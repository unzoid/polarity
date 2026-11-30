import { describe, expect, test } from "bun:test";
import { createLiveThumbController, quantizeThumb, thumbBucketStep, type LivePreviewState } from "../src/lib/playback/liveThumbs";
import type { ThumbResponse } from "../src/lib/types";

interface Deferred<T> {
  promise: Promise<T>;
  resolve: (v: T) => void;
}

function deferred<T>(): Deferred<T> {
  let resolve!: (v: T) => void;
  const promise = new Promise<T>((r) => {
    resolve = r;
  });
  return { promise, resolve };
}

function fakeTimers() {
  let nextId = 1;
  const queue = new Map<number, { fn: () => void; ms: number }>();
  return {
    setTimer: (fn: () => void, ms: number) => {
      const id = nextId++;
      queue.set(id, { fn, ms });
      return id as unknown as ReturnType<typeof setTimeout>;
    },
    clearTimer: (id: ReturnType<typeof setTimeout>) => {
      queue.delete(id as unknown as number);
    },
    flushAll() {
      const items = [...queue.entries()];
      queue.clear();
      for (const [, item] of items) item.fn();
    },
    pendingCount: () => queue.size,
  };
}

describe("liveThumbs quantization", () => {
  test("bucket steps mirror polar_player::thumbs", () => {
    expect(thumbBucketStep(120)).toBe(2);
    expect(thumbBucketStep(1200)).toBe(4);
    expect(thumbBucketStep(3600)).toBe(5);
    expect(thumbBucketStep(7200)).toBe(8);
    expect(thumbBucketStep(0)).toBe(5);
    expect(thumbBucketStep(NaN)).toBe(5);
  });

  test("quantizeThumb clamps to valid range and rejects live/non-finite", () => {
    expect(quantizeThumb(10, 0)).toBeNull();
    expect(quantizeThumb(NaN, 1200)).toBeNull();
    expect(quantizeThumb(-5, 1200)).toEqual({ bucket: 0, targetS: 0 });
    expect(quantizeThumb(10.1, 1200)).toEqual({ bucket: 3, targetS: 12 });
    expect(quantizeThumb(1300, 1200)).toEqual({ bucket: 300, targetS: 1199.5 });
  });
});

describe("createLiveThumbController", () => {
  test("debounces hover, serves cached buckets synchronously, and uses nearest cached tile while decoding", async () => {
    const timers = fakeTimers();
    const calls: number[] = [];
    const inflight: Deferred<ThumbResponse>[] = [];

    const ctrl = createLiveThumbController({
      durationS: 1200,
      fetchThumb: (t) => {
        calls.push(t);
        const d = deferred<ThumbResponse>();
        inflight.push(d);
        return d.promise;
      },
      setTimer: timers.setTimer,
      clearTimer: timers.clearTimer,
    });

    const states: LivePreviewState[] = [];
    ctrl.subscribe((s) => states.push(s));

    // Rapid hover across three buckets before debounce fires: only latest dispatches.
    ctrl.request(40, false);
    ctrl.request(80, false);
    ctrl.request(100, false);
    expect(calls).toEqual([]);
    expect(ctrl.getState().loading).toBe(true);

    timers.flushAll();
    expect(calls).toEqual([100]);

    inflight[0]!.resolve({
      status: "ready",
      dataUrl: "data:image/jpeg;base64,FRAME100",
      width: 320,
      height: 180,
      pts: 100,
      bucket: 25,
    });
    await Promise.resolve();
    await Promise.resolve();

    expect(ctrl.getState()).toEqual({
      frame: { dataUrl: "data:image/jpeg;base64,FRAME100", width: 320, height: 180, pts: 100, bucket: 25 },
      loading: false,
      unavailable: false,
    });

    // Hovering a nearby uncached bucket (108s, within 20s) keeps FRAME100 visible while loading.
    ctrl.request(108, true);
    expect(ctrl.getState().frame?.dataUrl).toBe("data:image/jpeg;base64,FRAME100");
    expect(ctrl.getState().loading).toBe(true);

    // Returning to bucket 25 (100s) before debounce fires cancels the pending fetch and hits cache in 0ms.
    ctrl.request(100, false);
    expect(timers.pendingCount()).toBe(0);
    expect(ctrl.getState().loading).toBe(false);
    expect(calls).toEqual([100]);

    ctrl.dispose();
  });

  test("coalesces requests while a grab is in flight (latest wins)", async () => {
    const calls: number[] = [];
    const inflight: Deferred<ThumbResponse>[] = [];

    const ctrl = createLiveThumbController({
      durationS: 1200,
      hoverDebounceMs: 0,
      scrubDebounceMs: 0,
      fetchThumb: (t) => {
        calls.push(t);
        const d = deferred<ThumbResponse>();
        inflight.push(d);
        return d.promise;
      },
    });

    ctrl.request(20, true);
    expect(calls).toEqual([20]);

    // While bucket at 20s is in flight, sweep 40s -> 60s -> 80s: only 80s runs next.
    ctrl.request(40, true);
    ctrl.request(60, true);
    ctrl.request(80, true);
    expect(calls).toEqual([20]);

    inflight[0]!.resolve({
      status: "ready",
      dataUrl: "data:image/jpeg;base64,F20",
      width: 320,
      height: 180,
      pts: 20,
      bucket: 5,
    });
    await Promise.resolve();
    await Promise.resolve();

    expect(calls).toEqual([20, 80]);

    inflight[1]!.resolve({
      status: "ready",
      dataUrl: "data:image/jpeg;base64,F80",
      width: 320,
      height: 180,
      pts: 80,
      bucket: 20,
    });
    await Promise.resolve();
    await Promise.resolve();

    expect(ctrl.getState().frame?.dataUrl).toBe("data:image/jpeg;base64,F80");
    expect(ctrl.getState().loading).toBe(false);
    ctrl.dispose();
  });

  test("trips cleanly to unavailable and stops further fetches when backend refuses", async () => {
    const calls: number[] = [];
    const ctrl = createLiveThumbController({
      durationS: 1200,
      hoverDebounceMs: 0,
      fetchThumb: async (t) => {
        calls.push(t);
        return { status: "unavailable", reason: "not-opened" };
      },
    });

    ctrl.request(60, false);
    await Promise.resolve();
    await Promise.resolve();

    expect(ctrl.getState()).toEqual({ frame: null, loading: false, unavailable: true });

    // Further hovers do nothing.
    ctrl.request(120, false);
    ctrl.request(240, true);
    expect(calls).toEqual([60]);
    ctrl.dispose();
  });

  test("evicts oldest tiles past maxEntries", async () => {
    const calls: number[] = [];
    const ctrl = createLiveThumbController({
      durationS: 1200,
      hoverDebounceMs: 0,
      maxEntries: 2,
      fetchThumb: async (t) => {
        calls.push(t);
        return {
          status: "ready",
          dataUrl: `data:image/jpeg;base64,T${t}`,
          width: 320,
          height: 180,
          pts: t,
          bucket: Math.round(t / 4),
        };
      },
    });

    ctrl.request(4, false);
    await Promise.resolve();
    await Promise.resolve();
    ctrl.request(8, false);
    await Promise.resolve();
    await Promise.resolve();
    // Touch 4s so 8s is evicted when 12s arrives.
    ctrl.request(4, false);
    ctrl.request(12, false);
    await Promise.resolve();
    await Promise.resolve();
    expect(calls).toEqual([4, 8, 12]);

    // 4s is still cached; 8s must re-fetch.
    ctrl.request(4, false);
    expect(calls).toEqual([4, 8, 12]);
    ctrl.request(8, false);
    await Promise.resolve();
    await Promise.resolve();
    expect(calls).toEqual([4, 8, 12, 8]);
    ctrl.dispose();
  });
});
