import { createListeners } from "../store";
import type { ThumbResponse } from "../types";

export interface LiveThumbFrame { dataUrl: string; width: number; height: number; pts: number; bucket: number }
export interface LivePreviewState { frame: LiveThumbFrame | null; loading: boolean; unavailable: boolean }
export interface LivePreviewProvider {
  request(seconds: number, scrubbing: boolean): void;
  cancel(): void;
  getState(): LivePreviewState;
  subscribe(listener: (state: LivePreviewState) => void): () => void;
}
export interface LiveThumbController extends LivePreviewProvider { dispose(): void }

export const HOVER_DEBOUNCE_MS = 45;
export const SCRUB_DEBOUNCE_MS = 25;
export const CLIENT_CACHE_MAX = 80;
export const NEAREST_FALLBACK_S = 20;

export const thumbBucketStep = (duration: number): number =>
  !Number.isFinite(duration) || duration <= 0 ? 5 : duration < 300 ? 2 : duration < 1800 ? 4 : duration < 5400 ? 5 : 8;

export function quantizeThumb(timeS: number, duration: number): { bucket: number; targetS: number } | null {
  if (!Number.isFinite(timeS) || !Number.isFinite(duration) || duration <= 0) return null;
  const maxT = Math.max(0, duration - 0.5);
  const step = thumbBucketStep(duration);
  const bucket = Math.max(0, Math.round(Math.min(maxT, Math.max(0, timeS)) / step));
  return { bucket, targetS: Math.min(maxT, bucket * step) };
}

type TimerId = ReturnType<typeof setTimeout>;
interface LiveThumbOptions {
  durationS: number;
  fetchThumb: (timeS: number, durationS: number) => Promise<ThumbResponse>;
  hoverDebounceMs?: number;
  scrubDebounceMs?: number;
  maxEntries?: number;
  setTimer?: (fn: () => void, ms: number) => TimerId;
  clearTimer?: (id: TimerId) => void;
}

export function createLiveThumbController({
  durationS, fetchThumb,
  hoverDebounceMs = HOVER_DEBOUNCE_MS, scrubDebounceMs = SCRUB_DEBOUNCE_MS, maxEntries = CLIENT_CACHE_MAX,
  setTimer = (fn, ms) => globalThis.setTimeout(fn, ms), clearTimer = (id) => globalThis.clearTimeout(id),
}: LiveThumbOptions): LiveThumbController {
  const cache = new Map<number, LiveThumbFrame>();
  const listeners = createListeners<[LivePreviewState]>();
  let state: LivePreviewState = { frame: null, loading: false, unavailable: false };
  let disposed = false;
  let timer: TimerId | null = null;
  let inFlightBucket: number | null = null;
  let pending: { bucket: number; targetS: number } | null = null;
  let wantedBucket: number | null = null;

  const setState = (next: Partial<LivePreviewState>) => {
    const updated: LivePreviewState = { ...state, ...next };
    if (updated.frame === state.frame && updated.loading === state.loading && updated.unavailable === state.unavailable) return;
    state = updated;
    listeners.emit(state);
  };
  const getCached = (bucket: number) => {
    const hit = cache.get(bucket);
    if (hit) { cache.delete(bucket); cache.set(bucket, hit); }
    return hit;
  };
  const putCached = (frame: LiveThumbFrame) => {
    cache.delete(frame.bucket);
    cache.set(frame.bucket, frame);
    while (cache.size > maxEntries) cache.delete(cache.keys().next().value!);
  };
  const nearestCached = (targetS: number): LiveThumbFrame | null => {
    let best: LiveThumbFrame | null = null;
    let bestDelta = NEAREST_FALLBACK_S;
    for (const f of cache.values()) {
      const d = Math.abs(f.pts - targetS);
      if (d <= bestDelta) { bestDelta = d; best = f; }
    }
    return best;
  };
  const clearPendingTimer = () => { if (timer != null) { clearTimer(timer); timer = null; } };
  const clearQueue = () => { clearPendingTimer(); pending = wantedBucket = null; };
  const drainNext = () => {
    const next = pending;
    pending = null;
    if (next && !state.unavailable && !disposed) dispatch(next);
    else setState({ loading: false });
  };

  const dispatch = (job: { bucket: number; targetS: number }) => {
    if (disposed || state.unavailable) return;
    const hit = getCached(job.bucket);
    if (hit) { if (wantedBucket === job.bucket) setState({ frame: hit, loading: false }); return; }
    inFlightBucket = job.bucket;
    setState({ loading: true });
    void fetchThumb(job.targetS, durationS)
      .then((res) => {
        if (disposed) return;
        inFlightBucket = null;
        if (res.status === "ready") {
          const frame: LiveThumbFrame = { dataUrl: res.dataUrl, width: res.width, height: res.height, pts: res.pts, bucket: res.bucket };
          putCached(frame);
          if (res.bucket !== job.bucket) putCached({ ...frame, bucket: job.bucket });
          if (wantedBucket === job.bucket) setState({ frame, loading: pending !== null });
          else if (pending === null) setState({ loading: false });
        } else if (res.status === "unavailable") {
          clearQueue();
          setState({ frame: null, loading: false, unavailable: true });
          return;
        } else if (pending === null) setState({ loading: false });
        drainNext();
      })
      .catch(() => { if (!disposed) { inFlightBucket = null; drainNext(); } });
  };

  return {
    request(seconds, scrubbing) {
      if (disposed || state.unavailable) return;
      const q = quantizeThumb(seconds, durationS);
      if (!q) return;
      wantedBucket = q.bucket;
      const hit = getCached(q.bucket);
      if (hit) { clearPendingTimer(); pending = null; setState({ frame: hit, loading: false }); return; }
      const fallback = nearestCached(q.targetS);
      setState(fallback && state.frame !== fallback ? { frame: fallback, loading: true } : { loading: true });
      if (inFlightBucket === q.bucket) return;
      if (inFlightBucket !== null) { pending = q; return; }
      clearPendingTimer();
      const delay = scrubbing ? scrubDebounceMs : hoverDebounceMs;
      if (delay <= 0) dispatch(q);
      else {
        timer = setTimer(() => {
          timer = null;
          if (!disposed && !state.unavailable) inFlightBucket !== null ? (pending = q) : dispatch(q);
        }, delay);
      }
    },
    cancel() { clearQueue(); setState({ loading: false }); },
    getState: () => state,
    subscribe: listeners.subscribe,
    dispose() { disposed = true; clearQueue(); inFlightBucket = null; cache.clear(); },
  };
}
