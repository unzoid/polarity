import type { ThumbResponse } from "../types";

/**
 * Client-side controller for keyless native scrub thumbnails (`thumbfast`-style
 * fallback when Seekr has no sprite track).
 *
 * Pure and timer-injectable so rapid pointer sweeps, LRU caching, nearest-tile
 * fallback, latest-wins coalescing and unavailable circuit-breaking are all
 * directly unit-tested.
 */

export interface LiveThumbFrame {
  dataUrl: string;
  width: number;
  height: number;
  pts: number;
  bucket: number;
}

export interface LivePreviewState {
  /** The frame currently displayed in the preview box (may be a nearby cached tile while decoding). */
  frame: LiveThumbFrame | null;
  /** True while an uncached bucket is actively queued or decoding. */
  loading: boolean;
  /** True once the backend reports this source cannot provide native thumbnails. */
  unavailable: boolean;
}

/** Interface consumed by `Scrubber` for keyless live thumbnails. */
export interface LivePreviewProvider {
  request(seconds: number, scrubbing: boolean): void;
  cancel(): void;
  getState(): LivePreviewState;
  subscribe(listener: (state: LivePreviewState) => void): () => void;
}

export const HOVER_DEBOUNCE_MS = 45;
export const SCRUB_DEBOUNCE_MS = 25;
export const CLIENT_CACHE_MAX = 80;
/** Show the closest already-cached tile within this window while a new bucket decodes. */
export const NEAREST_FALLBACK_S = 20;

/** Mirrors `polar_player::thumbs::bucket_step` so client and backend quantize identically. */
export function thumbBucketStep(duration: number): number {
  if (!Number.isFinite(duration) || duration <= 0) return 5;
  if (duration < 300) return 2;
  if (duration < 1800) return 4;
  if (duration < 5400) return 5;
  return 8;
}

/** Mirrors `polar_player::thumbs::quantize`. */
export function quantizeThumb(timeS: number, duration: number): { bucket: number; targetS: number } | null {
  if (!Number.isFinite(timeS) || !Number.isFinite(duration) || duration <= 0) return null;
  const maxT = Math.max(0, duration - 0.5);
  const clamped = Math.min(maxT, Math.max(0, timeS));
  const step = thumbBucketStep(duration);
  const bucket = Math.max(0, Math.round(clamped / step));
  const targetS = Math.min(maxT, bucket * step);
  return { bucket, targetS };
}

export interface LiveThumbController extends LivePreviewProvider {
  dispose(): void;
}

export function createLiveThumbController({
  durationS,
  fetchThumb,
  hoverDebounceMs = HOVER_DEBOUNCE_MS,
  scrubDebounceMs = SCRUB_DEBOUNCE_MS,
  maxEntries = CLIENT_CACHE_MAX,
  setTimer = (fn, ms) => globalThis.setTimeout(fn, ms),
  clearTimer = (id) => globalThis.clearTimeout(id),
}: {
  durationS: number;
  fetchThumb: (timeS: number, durationS: number) => Promise<ThumbResponse>;
  hoverDebounceMs?: number;
  scrubDebounceMs?: number;
  maxEntries?: number;
  setTimer?: (fn: () => void, ms: number) => ReturnType<typeof setTimeout>;
  clearTimer?: (id: ReturnType<typeof setTimeout>) => void;
}): LiveThumbController {
  // Insertion-ordered Map used as an LRU (delete + set promotes to newest).
  const cache = new Map<number, LiveThumbFrame>();
  const listeners = new Set<(state: LivePreviewState) => void>();

  let state: LivePreviewState = { frame: null, loading: false, unavailable: false };
  let disposed = false;
  let timer: ReturnType<typeof setTimeout> | null = null;
  let inFlightBucket: number | null = null;
  let pending: { bucket: number; targetS: number } | null = null;
  let wantedBucket: number | null = null;

  const emit = () => {
    for (const l of listeners) l(state);
  };

  const setState = (next: Partial<LivePreviewState>) => {
    const updated: LivePreviewState = {
      frame: next.frame !== undefined ? next.frame : state.frame,
      loading: next.loading !== undefined ? next.loading : state.loading,
      unavailable: next.unavailable !== undefined ? next.unavailable : state.unavailable,
    };
    if (updated.frame === state.frame && updated.loading === state.loading && updated.unavailable === state.unavailable) {
      return;
    }
    state = updated;
    emit();
  };

  const getCached = (bucket: number): LiveThumbFrame | undefined => {
    const hit = cache.get(bucket);
    if (!hit) return undefined;
    cache.delete(bucket);
    cache.set(bucket, hit);
    return hit;
  };

  const putCached = (frame: LiveThumbFrame) => {
    if (cache.has(frame.bucket)) cache.delete(frame.bucket);
    cache.set(frame.bucket, frame);
    while (cache.size > maxEntries) {
      const oldest = cache.keys().next().value;
      if (oldest === undefined) break;
      cache.delete(oldest);
    }
  };

  const nearestCached = (targetS: number): LiveThumbFrame | null => {
    let best: LiveThumbFrame | null = null;
    let bestDelta = NEAREST_FALLBACK_S;
    for (const f of cache.values()) {
      const d = Math.abs(f.pts - targetS);
      if (d <= bestDelta) {
        bestDelta = d;
        best = f;
      }
    }
    return best;
  };

  const clearPendingTimer = () => {
    if (timer != null) {
      clearTimer(timer);
      timer = null;
    }
  };

  const dispatch = (job: { bucket: number; targetS: number }) => {
    if (disposed || state.unavailable) return;
    const hit = getCached(job.bucket);
    if (hit) {
      if (wantedBucket === job.bucket) setState({ frame: hit, loading: false });
      return;
    }
    inFlightBucket = job.bucket;
    setState({ loading: true });

    void fetchThumb(job.targetS, durationS)
      .then((res) => {
        if (disposed) return;
        inFlightBucket = null;

        if (res.status === "ready") {
          const frame: LiveThumbFrame = {
            dataUrl: res.dataUrl,
            width: res.width,
            height: res.height,
            pts: res.pts,
            bucket: res.bucket,
          };
          putCached(frame);
          // Also index under the requested bucket if quantization landed one keyframe away.
          if (res.bucket !== job.bucket) {
            putCached({ ...frame, bucket: job.bucket });
          }
          if (wantedBucket === job.bucket || pending === null) {
            setState({ frame, loading: pending !== null });
          }
        } else if (res.status === "unavailable") {
          clearPendingTimer();
          pending = null;
          wantedBucket = null;
          setState({ frame: null, loading: false, unavailable: true });
          return;
        } else {
          // Superseded: stop spinning if nothing else is waiting.
          if (pending === null) setState({ loading: false });
        }

        const next = pending;
        pending = null;
        if (next && !state.unavailable && !disposed) {
          dispatch(next);
        } else {
          setState({ loading: false });
        }
      })
      .catch(() => {
        if (disposed) return;
        inFlightBucket = null;
        const next = pending;
        pending = null;
        if (next && !state.unavailable) dispatch(next);
        else setState({ loading: false });
      });
  };

  return {
    request(seconds: number, scrubbing: boolean) {
      if (disposed || state.unavailable) return;
      const q = quantizeThumb(seconds, durationS);
      if (!q) return;
      wantedBucket = q.bucket;

      const hit = getCached(q.bucket);
      if (hit) {
        clearPendingTimer();
        pending = null;
        setState({ frame: hit, loading: false });
        return;
      }

      // Show the closest cached frame while decoding so sweeping feels fluid and never flashes empty.
      const fallback = nearestCached(q.targetS);
      if (fallback && state.frame !== fallback) {
        setState({ frame: fallback, loading: true });
      } else {
        setState({ loading: true });
      }

      if (inFlightBucket === q.bucket) return;

      if (inFlightBucket !== null) {
        // Coalesce while a request is already active: latest target wins as soon as it returns.
        pending = q;
        return;
      }

      clearPendingTimer();
      const delay = scrubbing ? scrubDebounceMs : hoverDebounceMs;
      if (delay <= 0) {
        dispatch(q);
      } else {
        timer = setTimer(() => {
          timer = null;
          if (disposed || state.unavailable) return;
          if (inFlightBucket !== null) {
            pending = q;
          } else {
            dispatch(q);
          }
        }, delay);
      }
    },

    cancel() {
      clearPendingTimer();
      pending = null;
      wantedBucket = null;
      if (inFlightBucket === null) setState({ loading: false });
    },

    getState() {
      return state;
    },

    subscribe(listener) {
      listeners.add(listener);
      return () => {
        listeners.delete(listener);
      };
    },

    dispose() {
      disposed = true;
      clearPendingTimer();
      pending = null;
      wantedBucket = null;
      inFlightBucket = null;
      cache.clear();
      listeners.clear();
    },
  };
}
