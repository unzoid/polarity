import { useCallback, useEffect, useMemo, useRef, useState, type ReactNode, type RefObject } from "react";
import { useSettings } from "../lib/net";
import { useFileTrailer } from "../lib/playback";
import { prefersReducedMotion } from "../lib/ui";

const DELAY_MS = 4000;
const AUDIO_RAMP_MS = 220;

export type BackdropTrailerState = "idle" | "playing" | "paused" | "ended";

export interface BackdropTrailerHandle {
  node: ReactNode;
  visible: boolean;
  state: BackdropTrailerState;
  muted: boolean;
  toggleMute: () => void;
  replay: () => void;
}

export function useBackdropTrailer(
  imdbId: string | undefined,
  { active, paused = false, scroller }: { active: boolean; paused?: boolean; scroller?: RefObject<HTMLElement | null> },
): BackdropTrailerHandle {
  const { data: settings } = useSettings();
  const allowed = (settings?.trailerAutoplay ?? true) && !prefersReducedMotion();
  const fileUrl = useFileTrailer(imdbId, allowed).data?.url;
  const enabled = !!fileUrl && allowed;
  const video = useRef<HTMLVideoElement | null>(null);
  const rampRaf = useRef<number | null>(null);
  const finishTimer = useRef<number | null>(null);
  const [mounted, setMounted] = useState(false);
  const [playing, setPlaying] = useState(false);
  const [finished, setFinished] = useState(false);
  const [errored, setErrored] = useState(false);
  const [scrolledAway, setScrolledAway] = useState(false);
  const [muted, setMuted] = useState(!(settings?.trailerSound ?? false));
  const mutedRef = useRef(muted);
  mutedRef.current = muted;

  const stopTimers = useCallback(() => {
    if (rampRaf.current != null) cancelAnimationFrame(rampRaf.current);
    rampRaf.current = null;
    if (finishTimer.current != null) window.clearTimeout(finishTimer.current);
    finishTimer.current = null;
  }, []);

  useEffect(() => stopTimers, [stopTimers]);

  useEffect(() => {
    stopTimers();
    setFinished(false);
    setErrored(false);
    setPlaying(false);
    setMounted(false);
    setScrolledAway(false);
  }, [fileUrl, stopTimers]);

  useEffect(() => {
    const el = scroller?.current;
    if (!mounted || !el) return;
    let last = el.scrollTop > el.clientHeight * 0.25;
    setScrolledAway(last);
    const onScroll = () => {
      const next = el.scrollTop > el.clientHeight * 0.25;
      if (next !== last) setScrolledAway((last = next));
    };
    el.addEventListener("scroll", onScroll, { passive: true });
    return () => el.removeEventListener("scroll", onScroll);
  }, [mounted, scroller]);

  const effectivePaused = paused || scrolledAway;

  useEffect(() => {
    if (!enabled || !active || errored) { setMounted(false); setPlaying(false); return; }
    if (finished || mounted) return;
    const t = window.setTimeout(() => setMounted(true), DELAY_MS);
    return () => window.clearTimeout(t);
  }, [enabled, active, errored, finished, mounted]);

  useEffect(() => setMuted(!(settings?.trailerSound ?? false)), [settings?.trailerSound]);

  useEffect(() => {
    if (rampRaf.current != null) cancelAnimationFrame(rampRaf.current);
    rampRaf.current = null;
    const v = video.current;
    if (!mounted || !v) return;

    const rampVolume = (target: number, onDone?: () => void) => {
      const from = Math.max(0, Math.min(1, v.muted ? 0 : v.volume));
      const distance = Math.abs(target - from);
      if (distance < 0.01 || prefersReducedMotion()) { v.volume = target; return onDone?.(); }
      const duration = Math.max(40, distance * AUDIO_RAMP_MS);
      const start = performance.now();
      const step = (now: number) => {
        const t = Math.min(1, (now - start) / duration);
        v.volume = Math.max(0, Math.min(1, from + (target - from) * (1 - (1 - t) * (1 - t))));
        if (t < 1) rampRaf.current = requestAnimationFrame(step);
        else { rampRaf.current = null; onDone?.(); }
      };
      rampRaf.current = requestAnimationFrame(step);
    };

    if (effectivePaused) {
      if (v.muted || v.volume === 0 || v.paused) v.pause();
      else rampVolume(0, () => v.pause());
    } else if (muted) {
      void v.play().catch(() => {});
      if (v.muted || v.volume === 0) { v.volume = 0; v.muted = true; }
      else rampVolume(0, () => { v.muted = true; });
    } else {
      if (v.muted) { v.volume = 0; v.muted = false; }
      void v.play().catch(() => {});
      rampVolume(1);
    }
    return () => { if (rampRaf.current != null) cancelAnimationFrame(rampRaf.current); rampRaf.current = null; };
  }, [mounted, muted, effectivePaused]);

  const attachVideo = useCallback((node: HTMLVideoElement | null) => {
    video.current = node;
    if (!node) return;
    const m = mutedRef.current;
    node.defaultMuted = m;
    node.muted = m;
    node.volume = m ? 0 : 1;
  }, []);

  const finish = useCallback(() => {
    stopTimers();
    setPlaying(false);
    setFinished(true);
    finishTimer.current = window.setTimeout(() => { finishTimer.current = null; setMounted(false); }, 900);
  }, [stopTimers]);

  const toggleMute = useCallback(() => setMuted((m) => !m), []);

  const replay = useCallback(() => {
    if (!enabled || !active) return;
    stopTimers();
    const el = scroller?.current;
    if (el && el.scrollTop > 0) el.scrollTo({ top: 0, behavior: prefersReducedMotion() ? "auto" : "smooth" });
    setScrolledAway(false);
    setErrored(false);
    setFinished(false);
    setPlaying(false);
    setMounted(true);
    if (video.current) { video.current.currentTime = 0; void video.current.play().catch(() => {}); }
  }, [enabled, active, scroller, stopTimers]);

  const handlePlaying = useCallback(() => setPlaying(true), []);

  const handleError = useCallback(() => {
    stopTimers();
    setPlaying(false);
    setMounted(false);
    setErrored(true);
  }, [stopTimers]);

  const visible = mounted && playing && !effectivePaused && !finished;
  const state: BackdropTrailerState =
    !enabled || !active || errored
      ? "idle"
      : finished
        ? "ended"
        : mounted && playing
          ? effectivePaused
            ? "paused"
            : "playing"
          : "idle";

  const node = useMemo(
    () =>
      mounted && fileUrl ? (
        <div className="backdrop-trailer" data-visible={visible} aria-hidden>
          <video
            ref={attachVideo}
            src={fileUrl}
            autoPlay
            playsInline
            tabIndex={-1}
            // Only shows once it's actually playing: a slow start never covers the art with black.
            onPlaying={handlePlaying}
            onEnded={finish}
            onError={handleError}
          />
        </div>
      ) : null,
    [mounted, fileUrl, visible, attachVideo, handlePlaying, finish, handleError],
  );

  return useMemo(() => ({ node, visible, state, muted, toggleMute, replay }), [node, visible, state, muted, toggleMute, replay]);
}

export function usePageOnTop(ref: RefObject<HTMLElement | null>) {
  const [onTop, setOnTop] = useState(true);
  useEffect(() => {
    const page = ref.current?.closest<HTMLElement>(".page, .tv-page");
    if (!page) return;
    const read = () => {
      const next = page.dataset.active !== "false";
      setOnTop((prev) => (prev === next ? prev : next));
    };
    read();
    const mo = new MutationObserver(read);
    mo.observe(page, { attributes: true, attributeFilter: ["data-active"] });
    return () => mo.disconnect();
  }, [ref]);
  return onTop;
}
