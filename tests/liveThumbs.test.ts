import { describe, expect, test } from "bun:test";
import { createLiveThumbController, quantizeThumb, thumbBucketStep, type LivePreviewState } from "../src/lib/playback/liveThumbs";
import type { ThumbResponse } from "../src/lib/types";

type Deferred<T> = { promise: Promise<T>; resolve: (v: T) => void };
const deferred = <T,>(): Deferred<T> => {
  let resolve!: (v: T) => void;
  return { promise: new Promise<T>((r) => (resolve = r)), resolve };
};
const frame = (pts: number, bucket: number, tag = `FRAME${pts}`): ThumbResponse => ({
  status: "ready", dataUrl: `data:image/jpeg;base64,${tag}`, width: 320, height: 180, pts, bucket,
});
const drain = async () => { await Promise.resolve(); await Promise.resolve(); };

function fakeTimers() {
  let nextId = 1;
  const queue = new Map<number, { fn: () => void; ms: number }>();
  return {
    setTimer: (fn: () => void, ms: number) => (queue.set(nextId, { fn, ms }), (nextId++ as unknown as ReturnType<typeof setTimeout>)),
    clearTimer: (id: ReturnType<typeof setTimeout>) => void queue.delete(id as unknown as number),
    flushAll: () => { const items = [...queue.entries()]; queue.clear(); for (const [, item] of items) item.fn(); },
    pendingCount: () => queue.size,
  };
}

describe("liveThumbs quantization", () => {
  test("bucket steps mirror polar_player::thumbs and quantizeThumb clamps safely", () => {
    expect([120, 1200, 3600, 7200, 0, NaN].map(thumbBucketStep)).toEqual([2, 4, 5, 8, 5, 5]);
    expect(quantizeThumb(10, 0)).toBeNull();
    expect(quantizeThumb(NaN, 1200)).toBeNull();
    expect(quantizeThumb(-5, 1200)).toEqual({ bucket: 0, targetS: 0 });
    expect(quantizeThumb(10.1, 1200)).toEqual({ bucket: 3, targetS: 12 });
    expect(quantizeThumb(1300, 1200)).toEqual({ bucket: 300, targetS: 1199.5 });
  });
});

describe("createLiveThumbController", () => {
  test("debounces hover, serves cached buckets synchronously, and uses nearest cached tile while decoding", async () => {
    const timers = fakeTimers(), calls: number[] = [], inflight: Deferred<ThumbResponse>[] = [], states: LivePreviewState[] = [];
    const ctrl = createLiveThumbController({
      durationS: 1200, setTimer: timers.setTimer, clearTimer: timers.clearTimer,
      fetchThumb: (t) => { calls.push(t); const d = deferred<ThumbResponse>(); inflight.push(d); return d.promise; },
    });
    ctrl.subscribe((s) => states.push(s));
    ctrl.request(40, false); ctrl.request(80, false); ctrl.request(100, false);
    expect(calls).toEqual([]);
    expect(ctrl.getState().loading).toBe(true);
    timers.flushAll();
    expect(calls).toEqual([100]);
    inflight[0]!.resolve(frame(100, 25));
    await drain();
    expect(ctrl.getState()).toEqual({
      frame: { dataUrl: "data:image/jpeg;base64,FRAME100", width: 320, height: 180, pts: 100, bucket: 25 },
      loading: false, unavailable: false,
    });
    ctrl.request(108, true);
    expect(ctrl.getState().frame?.dataUrl).toBe("data:image/jpeg;base64,FRAME100");
    expect(ctrl.getState().loading).toBe(true);
    ctrl.request(100, false);
    expect(timers.pendingCount()).toBe(0);
    expect(ctrl.getState().loading).toBe(false);
    expect(calls).toEqual([100]);
    ctrl.dispose();
  });

  test("coalesces requests while a grab is in flight (latest wins)", async () => {
    const calls: number[] = [], inflight: Deferred<ThumbResponse>[] = [];
    const ctrl = createLiveThumbController({
      durationS: 1200, hoverDebounceMs: 0, scrubDebounceMs: 0,
      fetchThumb: (t) => { calls.push(t); const d = deferred<ThumbResponse>(); inflight.push(d); return d.promise; },
    });
    ctrl.request(20, true);
    expect(calls).toEqual([20]);
    ctrl.request(40, true); ctrl.request(60, true); ctrl.request(80, true);
    expect(calls).toEqual([20]);
    inflight[0]!.resolve(frame(20, 5, "F20"));
    await drain();
    expect(calls).toEqual([20, 80]);
    inflight[1]!.resolve(frame(80, 20, "F80"));
    await drain();
    expect(ctrl.getState().frame?.dataUrl).toBe("data:image/jpeg;base64,F80");
    expect(ctrl.getState().loading).toBe(false);
    ctrl.dispose();
  });

  test("trips cleanly to unavailable and stops further fetches when backend refuses", async () => {
    const calls: number[] = [];
    const ctrl = createLiveThumbController({
      durationS: 1200, hoverDebounceMs: 0,
      fetchThumb: async (t) => (calls.push(t), { status: "unavailable", reason: "not-opened" }),
    });
    ctrl.request(60, false);
    await drain();
    expect(ctrl.getState()).toEqual({ frame: null, loading: false, unavailable: true });
    ctrl.request(120, false); ctrl.request(240, true);
    expect(calls).toEqual([60]);
    ctrl.dispose();
  });

  test("evicts oldest tiles past maxEntries", async () => {
    const calls: number[] = [];
    const ctrl = createLiveThumbController({
      durationS: 1200, hoverDebounceMs: 0, maxEntries: 2,
      fetchThumb: async (t) => (calls.push(t), frame(t, Math.round(t / 4), `T${t}`)),
    });
    ctrl.request(4, false); await drain();
    ctrl.request(8, false); await drain();
    ctrl.request(4, false);
    ctrl.request(12, false); await drain();
    expect(calls).toEqual([4, 8, 12]);
    ctrl.request(4, false);
    expect(calls).toEqual([4, 8, 12]);
    ctrl.request(8, false); await drain();
    expect(calls).toEqual([4, 8, 12, 8]);
    ctrl.dispose();
  });
});
