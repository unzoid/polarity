import { useCallback, useEffect, useRef, useState } from "react";
import {
  abLoopStatusLabel,
  clearLoop,
  cycleAbLoop,
  EMPTY_AB_LOOP,
  isAbLoopActive,
  setPointA,
  setPointB,
  shouldLoopBack,
  type AbLoopCycleResult,
  type AbLoopState,
} from "../../lib/playback/bookmarks";
import { bindMediaEvents } from "../shared/player/playerUi";
import { isMpv, type MediaLike, type MpvMedia } from "./mpvMedia";

const LOOP_EVENTS = ["timeupdate", "play", "playing", "pause", "seeking", "seeked", "ended"] as const;

export interface UseAbLoopOptions {
  /** Optional callback receiving human-readable status hints from `cycle()`. */
  onHint?: (hint: string) => void;
}

export interface UseAbLoopResult {
  readonly loop: AbLoopState;
  readonly active: boolean;
  readonly cycle: () => AbLoopCycleResult;
  readonly setA: (time?: number) => AbLoopState;
  readonly setB: (time?: number) => AbLoopState;
  readonly clear: () => void;
  readonly statusLabel: string;
}

interface MpvSyncedLoop {
  media: MpvMedia;
  a: number | "no";
  b: number | "no";
}

function syncMpvLoop(media: MpvMedia, state: AbLoopState, syncedRef: { current: MpvSyncedLoop | null }) {
  const nextA: number | "no" = state.a ?? "no";
  const nextB: number | "no" = state.b ?? "no";
  const prev = syncedRef.current;

  // Avoid sending redundant "no" writes on mount before any A-B loop has ever been set.
  if (!prev || prev.media !== media) {
    if (nextA === "no" && nextB === "no") return;
    syncedRef.current = { media, a: nextA, b: nextB };
    void media.set("ab-loop-a", nextA);
    void media.set("ab-loop-b", nextB);
    return;
  }

  if (prev.a !== nextA) {
    prev.a = nextA;
    void media.set("ab-loop-a", nextA);
  }
  if (prev.b !== nextB) {
    prev.b = nextB;
    void media.set("ab-loop-b", nextB);
  }
}

function clearMpvLoop(syncedRef: { current: MpvSyncedLoop | null }) {
  const prev = syncedRef.current;
  if (!prev) return;
  if (prev.a !== "no") void prev.media.set("ab-loop-a", "no");
  if (prev.b !== "no") void prev.media.set("ab-loop-b", "no");
  syncedRef.current = null;
}

export function useAbLoop(
  media: MediaLike | null,
  videoKey: string | null | undefined,
  options?: UseAbLoopOptions,
): UseAbLoopResult {
  const [loop, setLoop] = useState<AbLoopState>(EMPTY_AB_LOOP);
  const loopRef = useRef<AbLoopState>(EMPTY_AB_LOOP);
  const mediaRef = useRef<MediaLike | null>(media);
  const onHintRef = useRef(options?.onHint);
  const prevVideoKeyRef = useRef(videoKey);
  const mpvSyncedRef = useRef<MpvSyncedLoop | null>(null);
  const prevTRef = useRef(0);

  loopRef.current = loop;
  mediaRef.current = media;
  onHintRef.current = options?.onHint;

  // Automatically reset loop when switching videos / episodes.
  useEffect(() => {
    if (prevVideoKeyRef.current === videoKey) return;
    prevVideoKeyRef.current = videoKey;
    loopRef.current = EMPTY_AB_LOOP;
    setLoop(EMPTY_AB_LOOP);
    clearMpvLoop(mpvSyncedRef);
  }, [videoKey]);

  // Clear mpv native A-B loop on unmount or when switching media instances.
  useEffect(() => {
    return () => {
      clearMpvLoop(mpvSyncedRef);
    };
  }, [media]);

  // Sync native mpv properties when using MpvMedia, or enforce via timeupdate + rAF on HTML5 / MediaLike.
  useEffect(() => {
    if (!media) return;

    if (isMpv(media)) {
      syncMpvLoop(media, loop, mpvSyncedRef);
      return;
    }

    if (!isAbLoopActive(loop)) return;

    const pointA = loop.a!;
    const pointB = loop.b!;
    let raf = 0;
    let isSeeking = false;
    const initialT = Number.isFinite(media.currentTime) ? media.currentTime : 0;
    if (shouldLoopBack(loop, initialT)) {
      media.currentTime = pointA;
      prevTRef.current = pointA;
    } else {
      prevTRef.current = initialT;
    }

    const enforce = (fromEnded = false) => {
      const t = media.currentTime;
      if (!Number.isFinite(t)) return;
      const mediaSeeking = isSeeking || ("seeking" in media && Boolean((media as { seeking?: unknown }).seeking));
      if (mediaSeeking && !fromEnded) {
        prevTRef.current = t;
        return;
      }
      const prevT = prevTRef.current;
      const rate = Number.isFinite(media.playbackRate) && media.playbackRate > 0 ? media.playbackRate : 1;
      const maxDelta = Math.max(2, rate * 2);
      const hitEnd =
        fromEnded && Number.isFinite(media.duration) && media.duration > 0 && pointB >= media.duration - 0.5;
      const crossedB =
        prevT < pointB && shouldLoopBack(loop, t) && !media.paused && t - prevT < maxDelta;
      if (crossedB || hitEnd) {
        const wasEnded = media.ended || fromEnded;
        media.currentTime = pointA;
        prevTRef.current = pointA;
        if (wasEnded) void media.play().catch(() => {});
        return;
      }
      prevTRef.current = t;
    };

    const stopRaf = () => {
      if (raf) {
        cancelAnimationFrame(raf);
        raf = 0;
      }
    };

    const tick = () => {
      raf = 0;
      enforce();
      if (!media.paused && !media.ended) {
        raf = requestAnimationFrame(tick);
      }
    };

    const startRaf = () => {
      if (!raf && !media.paused && !media.ended) {
        raf = requestAnimationFrame(tick);
      }
    };

    const onMediaEvent = (e: Event) => {
      if (e.type === "pause") {
        if (Number.isFinite(media.currentTime)) prevTRef.current = media.currentTime;
        stopRaf();
        return;
      }
      if (e.type === "seeking") {
        isSeeking = true;
        if (Number.isFinite(media.currentTime)) prevTRef.current = media.currentTime;
        return;
      }
      if (e.type === "seeked") {
        isSeeking = false;
        if (Number.isFinite(media.currentTime)) prevTRef.current = media.currentTime;
        startRaf();
        return;
      }
      if (e.type === "ended") {
        isSeeking = false;
        stopRaf();
        enforce(true);
        return;
      }
      if (e.type === "playing") isSeeking = false;
      enforce();
      startRaf();
    };

    startRaf();
    const unbind = bindMediaEvents(media, LOOP_EVENTS, onMediaEvent);
    return () => {
      stopRaf();
      unbind();
    };
  }, [media, loop]);

  const cycle = useCallback((): AbLoopCycleResult => {
    const m = mediaRef.current;
    const t = m?.currentTime ?? 0;
    const dur = m && Number.isFinite(m.duration) && m.duration > 0 ? m.duration : undefined;
    const res = cycleAbLoop(loopRef.current, t, dur);
    if (res.state !== loopRef.current) {
      loopRef.current = res.state;
      setLoop(res.state);
    }
    onHintRef.current?.(res.hint);
    return res;
  }, []);

  const setA = useCallback((time?: number): AbLoopState => {
    const m = mediaRef.current;
    const t = time ?? m?.currentTime ?? 0;
    const dur = m && Number.isFinite(m.duration) && m.duration > 0 ? m.duration : undefined;
    const next = setPointA(loopRef.current, t, dur);
    loopRef.current = next;
    setLoop(next);
    return next;
  }, []);

  const setB = useCallback((time?: number): AbLoopState => {
    const m = mediaRef.current;
    const t = time ?? m?.currentTime ?? 0;
    const dur = m && Number.isFinite(m.duration) && m.duration > 0 ? m.duration : undefined;
    const next = setPointB(loopRef.current, t, dur);
    loopRef.current = next;
    setLoop(next);
    return next;
  }, []);

  const clear = useCallback(() => {
    const next = clearLoop();
    loopRef.current = next;
    setLoop(next);
  }, []);

  return {
    loop,
    active: isAbLoopActive(loop),
    cycle,
    setA,
    setB,
    clear,
    statusLabel: abLoopStatusLabel(loop),
  };
}
