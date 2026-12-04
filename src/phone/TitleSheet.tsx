import "../styles/detail.css";
import { memo, startTransition, useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import { api } from "../lib/api";
import { keys, prefetchMeta, prefetchStreams, preloadImage, queryClient } from "../lib/net";
import type { Entry } from "../lib/router";
import { detailBackdropUrl } from "../lib/ui";
import { CLOSE_MS, CLOSE_TAU, closeDuration, easeOutSamples, lerp, lerpRect, OPEN_MS, OPEN_TAU, play, ramp, reduced, type Rect } from "./motion";
import { liveOrigin, type Origin } from "./origin";
import { SheetSettled } from "./sheetSettled";
import { AnimeBody, TitleBody } from "./TitleBody";

/**
 * How dark the page behind gets. It stays where it is: scaling it back under the sheet, as Netflix's Home does, made
 * an iPhone's web view redraw every poster on it at the new scale as the motion started and again as it ended,
 * ~105 ms each time, and every animation on the screen stood still meanwhile.
 */
const DIM = 0.8;

/**
 * A run of titles in one sheet (a title, and those opened from its More Like This): the top one shows, the ones
 * under it keep their place for Back. It grows out of the poster that opened it and goes back into it
 * (motion.ts, measured off Netflix's), or slides up and down when there's no poster to go to. Pulled down by
 * its picture (or by its page at the top), it follows the finger and closes past a point, as Netflix's does.
 */
export const TitleSheet = memo(function TitleSheet({
  entries,
  leaving,
  playing = false,
  origin,
  z,
  onGone,
  onClose,
  onBack,
}: {
  entries: Entry[];
  leaving: boolean;
  playing?: boolean;
  origin?: Origin;
  z: number;
  onGone: () => void;
  onClose: () => void;
  onBack: () => void;
}) {
  const layer = useRef<HTMLDivElement>(null);
  const scrim = useRef<HTMLDivElement>(null);
  const sheet = useRef<HTMLDivElement>(null);
  const ghost = useRef<HTMLImageElement>(null);
  const content = useRef<HTMLDivElement>(null);
  const surface = useRef<HTMLDivElement>(null);
  /** Where the sheet is drawn now, when a finger has moved it (the close starts from there). */
  const dragged = useRef<Rect | null>(null);
  /** Downward flick velocity (px/ms) when dismissed via drag, to scale the close duration. */
  const dragVelocity = useRef(0);
  const running = useRef<Animation[]>([]);
  const top = entries[entries.length - 1];
  /**
   * Whether the pages are in the sheet yet. The frame that starts the open carries only the sheet, its surface and
   * the poster, so it reaches the screen at once and the motion runs from its first frame on the compositor; the
   * pages are built a frame later, while it runs. (Built in the same frame, laying out and drawing a whole title
   * held that frame back ~150 ms on an iPhone, and the zoom, timed from the tap, first showed most of the way done.)
   */
  const [built, setBuilt] = useState(() => reduced());
  /** The open's motion is over: the title builds the rest of itself (sheetSettled.ts). */
  const [settled, setSettled] = useState(() => reduced());
  /** Whether the sheet's open motion is active (gates `will-change` & `.ps-ghost` mount so GPU layers drop at rest). */
  const [opening, setOpening] = useState(() => !reduced());
  const isAnimating = opening || leaving;
  const leavingRef = useRef(leaving);
  leavingRef.current = leaving;
  /** When the open started (performance.now()), for timing the reveal against it. */
  const openedAt = useRef(0);
  // The latest callbacks behind stable ones, so the pages (memo) don't render again when the stack around them does.
  const latest = useRef({ onClose, onBack });
  latest.current = { onClose, onBack };
  const close = useCallback(() => latest.current.onClose(), []);
  const back = useCallback(() => latest.current.onBack(), []);

  const setMotionHint = useCallback((on: boolean) => {
    if (layer.current) layer.current.toggleAttribute("data-animating", on);
    const tVal = on ? "transform" : "auto";
    const oVal = on ? "opacity" : "auto";
    if (sheet.current) sheet.current.style.willChange = tVal;
    if (content.current) content.current.style.willChange = tVal;
    if (ghost.current) ghost.current.style.willChange = tVal;
    if (scrim.current) scrim.current.style.willChange = oVal;
    if (surface.current) surface.current.style.willChange = oVal;
  }, []);

  const stop = () => {
    running.current.forEach((a) => a.cancel());
    running.current = [];
  };
  const track = (...list: (Animation | undefined)[]) => {
    for (const a of list) if (a) running.current.push(a);
  };
  const rest = (): Rect => {
    const el = sheet.current!;
    return { x: 0, y: el.offsetTop, w: el.offsetWidth, h: el.offsetHeight };
  };

  // Frame-0 data prefetch: runs immediately on tap before `built` and `settled` flip so meta, progress,
  // backdrop art, and (for movies) recommendations + streams arrive in parallel with the open animation.
  useEffect(() => {
    const r = top.route;
    if (r.name !== "detail") return;
    void prefetchMeta(r.type, r.id).catch(() => {});
    void queryClient
      .prefetchQuery({ queryKey: keys.progress(r.id), queryFn: () => api.progressFor(r.id), staleTime: 0 })
      .catch(() => {});
    if (r.type === "movie") {
      void prefetchStreams("movie", r.id).catch(() => {});
      void queryClient
        .prefetchQuery({
          queryKey: keys.recommend(r.type, r.id),
          queryFn: () => api.recommend(r.type, r.id),
          staleTime: 60 * 60_000,
        })
        .catch(() => {});
    }
    const art = detailBackdropUrl(r.preview?.background ?? r.preview?.poster);
    if (art) preloadImage(art);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [top.key]);

  // Opening: immediate-launch exponential ease-out (zero ~45ms dead startup).
  useLayoutEffect(() => {
    const el = sheet.current;
    if (!el) return;
    const S = rest();
    const from = origin;
    if (reduced()) return;
    const frames = easeOutSamples(OPEN_TAU, OPEN_MS, 32);
    const plans: Plan[] = from
      ? [
          [el, frames.map(({ offset, p }) => ({ offset, transform: sheetFrame(lerpRect(from, S, p), S).transform })), OPEN_MS],
          // The movement only: the title fading in, and the poster and the sheet's grey giving way to it, wait for
          // the title to be built (`reveal`), which on a phone can come after their moment.
          [content.current, frames.map(({ offset, p }) => ({ offset, transform: contentScale(lerpRect(from, S, p), S) })), OPEN_MS],
          [content.current, [{ opacity: 0 }, { opacity: 0 }], OPEN_MS, "hold"],
          [surface.current, [{ opacity: 1 }, { opacity: 1 }], OPEN_MS, "hold"],
          ...(from.src
            ? ([
                [ghost.current, frames.map(({ offset, p }) => ({ offset, transform: ghostFrame(lerpRect(from, S, p), S, from) })), OPEN_MS],
                [ghost.current, [{ opacity: 1 }, { opacity: 1 }], OPEN_MS, "hold"],
              ] as Plan[])
            : []),
          [scrim.current, frames.map(({ offset, p }) => ({ offset, opacity: Math.min(DIM, p * 1.3) })), OPEN_MS],
        ]
      : [
          [el, frames.map(({ offset, p }) => ({ offset, transform: `translateY(${((1 - p) * 100).toFixed(3)}%)` })), OPEN_MS],
          [content.current, [{ opacity: 0 }, { opacity: 0 }], OPEN_MS, "hold"],
          [scrim.current, frames.map(({ offset, p }) => ({ offset, opacity: p * DIM })), OPEN_MS],
        ];
    let go = true;
    let frame = 0;
    const build = () => {
      // In a transition: React builds the title in slices of a few ms and lets frames through between them.
      if (go) startTransition(() => setBuilt(true));
      go = false;
    };
    const list = startAll(plans);
    track(...list);
    openedAt.current = performance.now();
    // Build the title in the task right after the first animated frame commits.
    frame = requestAnimationFrame(() => {
      frame = 0;
      window.setTimeout(build, 0);
    });
    const fallback = window.setTimeout(build, 150);
    // Done moving: release compositing layers and build the deferred tab body (sheetSettled.ts).
    // Use Promise.all + disposed/leaving guard so cancelling open animations on an early close never mounts deferred tabs.
    let disposed = false;
    const moves = list.filter((a) => a.id !== "hold");
    void Promise.all(moves.map((a) => a.finished))
      .then(() => {
        if (disposed || leavingRef.current) return;
        moves.forEach((a) => a.cancel());
        running.current = running.current.filter((a) => !moves.includes(a));
        setOpening(false);
        startTransition(() => setSettled(true));
      })
      .catch(() => {});
    return () => {
      disposed = true;
      go = false;
      cancelAnimationFrame(frame);
      window.clearTimeout(fallback);
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  // The title, once built, fades up over the sheet's grey and the poster fades off it on the open's schedule.
  useLayoutEffect(() => {
    if (!built || reduced() || leaving || !openedAt.current) return;
    const t = performance.now() - openedAt.current;
    const held = running.current.filter((a) => a.id === "hold");
    const fade = (el: Element | null, from: number, to: number, at: number, ms: number) =>
      el?.animate([{ opacity: from }, { opacity: to }], { duration: ms, delay: Math.max(0, at - t), easing: "linear", fill: "both" });
    const list = [
      fade(content.current, 0, 1, origin ? 110 : 0, origin ? 150 : 130),
      origin ? fade(surface.current, 1, 0, 155, 130) : undefined,
      origin?.src ? fade(ghost.current, 1, 0, 75, 95) : undefined,
    ].filter((a): a is Animation => !!a);
    held.forEach((a) => a.cancel());
    running.current = running.current.filter((a) => !held.includes(a)).concat(list);
    // Settled: what CSS draws (the content shown, the grey and the poster gone) is where these end.
    for (const a of list)
      void a.finished
        .then(() => {
          a.cancel();
          running.current = running.current.filter((x) => x !== a);
        })
        .catch(() => {});
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [built]);

  // Closing: into the poster where it is now, or down off the screen.
  // All DOM reads happen BEFORE any style mutations to prevent synchronous forced layout on frame 0.
  useLayoutEffect(() => {
    if (!leaving) return;
    const el = sheet.current;
    if (!el) return onGone();

    // --- Phase 1: Pure DOM reads (before unpose / visibility mutations) ---
    const S = rest();
    const draggedRect = dragged.current;
    const dragV = dragVelocity.current;
    const from = draggedRect ?? S;
    const isReduced = reduced();
    const to = isReduced ? undefined : liveOrigin(origin);
    // Find scrolling ancestors by known container classes (stops at `.ph-main`, zero getComputedStyle calls).
    const lists: [HTMLElement, number, number][] = [];
    if (to?.el) {
      for (let n = to.el.parentElement; n && !n.classList.contains("ph-main"); n = n.parentElement) {
        if (n.matches(".ph-scroll, .ph-strip, .ps-scroll, .ps-ep-strip, .scroll, .row-strip")) {
          lists.push([n, n.scrollLeft, n.scrollTop]);
        }
      }
    }

    // --- Phase 2: DOM writes & animations ---
    dragged.current = null;
    dragVelocity.current = 0;
    stop();
    unpose(el, content.current, surface.current, ghost.current, scrim.current);
    // The trailer stops here rather than through a render: the closing frame stays as light as the opening one.
    el.querySelectorAll("video").forEach((v) => v.pause());
    if (isReduced) return onGone();

    const frozen: HTMLElement[] = [];
    let thawed = false;
    if (lists.length > 0) {
      requestAnimationFrame(() => {
        if (thawed) return;
        for (const [n, x, y] of lists) {
          if (n.scrollLeft === x && n.scrollTop === y) continue;
          n.style.overflow = "hidden";
          frozen.push(n);
        }
      });
    }
    const thaw = () => {
      thawed = true;
      frozen.forEach((n) => (n.style.overflow = ""));
    };

    const remain = draggedRect ? 1 - Math.max(0, (from.y - S.y) / Math.max(1, S.h * 0.6)) : 1;
    const ms = draggedRect ? closeDuration(remain, dragV) : CLOSE_MS;
    const tau = CLOSE_TAU * (ms / CLOSE_MS);
    const scale = ms / CLOSE_MS;
    const frames = easeOutSamples(tau, ms, 28);
    const plans: Plan[] = [];
    if (to) {
      to.el!.style.visibility = "hidden";
      plans.push(
        [el, frames.map(({ offset, p }) => ({ offset, transform: sheetFrame(lerpRect(from, to, p), S).transform })), ms],
        [
          content.current,
          frames.map(({ offset, t, p }) => ({ offset, opacity: ramp(t, 0, 95 * scale, 1, 0), transform: contentScale(lerpRect(from, to, p), S) })),
          ms,
        ],
        [surface.current, frames.map(({ offset, t }) => ({ offset, opacity: ramp(t, 0, 75 * scale, 0, 1) })), ms],
        [scrim.current, frames.map(({ offset, t }) => ({ offset, opacity: ramp(t, 0, 130 * scale, DIM, 0) })), ms],
      );
      if (to.src)
        plans.push([
          ghost.current,
          frames.map(({ offset, t, p }) => ({
            offset,
            opacity: ramp(t, 25 * scale, 110 * scale, 0, 1),
            transform: ghostFrame(lerpRect(from, to, p), S, to),
          })),
          ms,
        ]);
    } else {
      const lift = from.y - S.y;
      plans.push(
        [el, frames.map(({ offset, p }) => ({ offset, transform: `translateY(${lerp(lift, S.h + 40, p).toFixed(2)}px)` })), ms],
        [scrim.current, frames.map(({ offset, p }) => ({ offset, opacity: DIM * (1 - p) })), ms],
      );
    }
    const list = startAll(plans);
    track(...list);
    void Promise.allSettled(list.map((a) => a.finished)).then(() => {
      if (to?.el) to.el.style.visibility = "";
      thaw();
      onGone();
    });
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [leaving]);

  // A title opened from another, or Back to it: the sheet goes black and the title fades in, as Netflix's does.
  const shownKey = useRef(top.key);
  useLayoutEffect(() => {
    if (shownKey.current === top.key) return;
    shownKey.current = top.key;
    const page = content.current?.querySelector<HTMLElement>(`[data-entry="${top.key}"]`);
    page?.animate([{ opacity: 0 }, { opacity: 0, offset: 0.3 }, { opacity: 1 }], { duration: reduced() ? 1 : 220, easing: "cubic-bezier(0.23, 1, 0.32, 1)" });
    page?.querySelector<HTMLElement>(".ps-scroll")?.scrollTo({ top: 0 });
  }, [top.key]);

  // Pulled down: from the picture anywhere, from the page when it's at its top.
  useEffect(() => {
    const el = sheet.current;
    if (!el || leaving) return;
    let touchId: number | null = null;
    let y0 = 0;
    let x0 = 0;
    let dy = 0;
    let dragWidth = 390;
    let lastY = 0;
    let lastT = 0;
    /** Smoothed vertical velocity (px/ms, downward positive) via EMA to avoid single-frame jitter. */
    let vy = 0;
    let rafId = 0;
    let state: "idle" | "maybe" | "drag" = "idle";
    let moveBound = false;
    const findTouch = (list: TouchList) => {
      if (touchId === null) return null;
      for (let i = 0; i < list.length; i++) {
        if (list[i].identifier === touchId) return list[i];
      }
      return null;
    };
    const bindMove = () => {
      if (moveBound) return;
      moveBound = true;
      el.addEventListener("touchmove", onMove, { passive: false });
    };
    const unbindMove = () => {
      if (!moveBound) return;
      moveBound = false;
      el.removeEventListener("touchmove", onMove);
    };
    const cancelRaf = () => {
      if (rafId) {
        cancelAnimationFrame(rafId);
        rafId = 0;
      }
    };
    const apply = () => {
      rafId = 0;
      const s = 1 - 0.2 * Math.min(1, dy / 420);
      // Uses cached dragWidth (never reads el.offsetWidth during touchmove — zero forced synchronous layout).
      el.style.transform = `translate3d(${(((1 - s) * dragWidth) / 2).toFixed(1)}px, ${(dy * 0.62).toFixed(1)}px, 0) scale(${s.toFixed(4)})`;
      const away = Math.min(1, dy / 260);
      if (scrim.current) scrim.current.style.opacity = String(DIM * (1 - 0.85 * away));
    };
    const onStart = (e: TouchEvent) => {
      if (e.touches.length !== 1 || !(e.target instanceof Element)) {
        // Ignore extra touch points so a second finger never jumps the sheet mid-drag.
        if (state === "maybe") {
          state = "idle";
          touchId = null;
          unbindMove();
        }
        return;
      }
      state = "idle";
      unbindMove();
      const page = e.target.closest<HTMLElement>(".ps-scroll");
      // The page scrolled down scrolls; only at its top (or on the picture) does a pull take the sheet.
      // Attach the non-passive touchmove only while a pull is possible so normal scrolling stays off the main thread.
      if (!e.target.closest(".ps-media") && page && page.scrollTop > 0) return;
      const t = e.touches[0];
      touchId = t.identifier;
      y0 = lastY = t.clientY;
      x0 = t.clientX;
      lastT = performance.now();
      vy = 0;
      dy = 0;
      state = "maybe";
      bindMove();
    };
    const onMove = (e: TouchEvent) => {
      if (state === "idle" || e.touches.length !== 1) return;
      const t = findTouch(e.touches);
      if (!t) return;
      if (state === "maybe") {
        const ddy = t.clientY - y0;
        const ddx = t.clientX - x0;
        // Sideways (a row, the tabs) or upward (scrolling the page): release immediately to compositor scroll.
        if ((Math.abs(ddx) > 8 && Math.abs(ddx) > Math.abs(ddy)) || ddy < -4) {
          state = "idle";
          touchId = null;
          unbindMove();
          return;
        }
        if (ddy <= 8) return;
        state = "drag";
        dragWidth = el.offsetWidth || window.innerWidth || 390;
        setMotionHint(true);
        stop();
        // Pause any active backdrop trailer while dragging to keep GPU load minimal.
        el.querySelectorAll("video").forEach((v) => !v.paused && v.pause());
        y0 = lastY = t.clientY;
        lastT = performance.now();
        vy = 0;
      }
      e.preventDefault();
      dy = Math.max(0, t.clientY - y0);
      const now = performance.now();
      const dt = now - lastT;
      if (dt > 0) {
        const inst = (t.clientY - lastY) / dt;
        vy = vy === 0 ? inst : inst * 0.65 + vy * 0.35;
        lastY = t.clientY;
        lastT = now;
      }
      if (!rafId) rafId = requestAnimationFrame(apply);
    };
    const onEnd = (e: TouchEvent) => {
      if (touchId !== null && findTouch(e.touches)) return;
      unbindMove();
      cancelRaf();
      touchId = null;
      if (state !== "drag") {
        state = "idle";
        return;
      }
      state = "idle";
      // Commit final drag pose if a rAF was pending before measuring or bouncing back.
      apply();
      const stale = performance.now() - lastT > 90;
      const v = stale ? 0 : vy;
      if (dy > 110 || (v > 0.32 && dy > 22)) {
        const r = el.getBoundingClientRect();
        dragged.current = { x: r.left, y: r.top, w: r.width, h: r.height };
        dragVelocity.current = Math.max(0, v);
        close();
        return;
      }
      // Not far enough: bounce back with tracked, interruptible animations.
      const now = el.style.transform;
      el.style.transform = "";
      const bounceOpts = { duration: 240, easing: "cubic-bezier(0.23, 1, 0.32, 1)" } as const;
      const aSheet = el.animate([{ transform: now }, { transform: "none" }], bounceOpts);
      let aScrim: Animation | undefined;
      if (scrim.current) {
        const o = scrim.current.style.opacity;
        scrim.current.style.opacity = "";
        aScrim = scrim.current.animate([{ opacity: o }, { opacity: DIM }], bounceOpts);
      }
      track(aSheet, aScrim);
      void aSheet.finished
        .then(() => {
          running.current = running.current.filter((a) => a !== aSheet && a !== aScrim);
          if (running.current.length === 0) setMotionHint(false);
        })
        .catch(() => {});
      dy = 0;
    };
    el.addEventListener("touchstart", onStart, { passive: true });
    el.addEventListener("touchend", onEnd, { passive: true });
    el.addEventListener("touchcancel", onEnd, { passive: true });
    return () => {
      unbindMove();
      cancelRaf();
      el.removeEventListener("touchstart", onStart);
      el.removeEventListener("touchend", onEnd);
      el.removeEventListener("touchcancel", onEnd);
    };
  }, [leaving, close, setMotionHint]);

  return (
    <div className="ps-layer" ref={layer} style={{ zIndex: z }} data-leaving={leaving || undefined} data-animating={isAnimating || undefined}>
      {/* Leaving, the layer takes every touch, so nothing under it scrolls away from the poster it lands in. */}
      {leaving && <div className="ps-catch" aria-hidden />}
      <div className="ps-scrim" ref={scrim} style={{ willChange: isAnimating ? "opacity" : "auto" }} onClick={close} aria-hidden />
      {/* Not inert while leaving: that restyled the whole title in the frame that starts the close. `.ps-catch` takes
          the touches meanwhile. */}
      <div
        className="ps-sheet"
        ref={sheet}
        style={{ willChange: isAnimating ? "transform" : "auto" }}
        role="dialog"
        aria-modal
        aria-label={(top.route.name === "detail" && top.route.preview?.name) || "Title"}
        data-anime={top.route.name === "anime-detail" || undefined}
      >
        <div className="ps-surface" ref={surface} style={{ willChange: isAnimating ? "opacity" : "auto" }} aria-hidden />
        <div className="ps-content" ref={content} style={{ willChange: isAnimating ? "transform" : "auto" }}>
          <SheetSettled.Provider value={settled}>
            {built && entries.map((e, i) => <SheetPage key={e.key} entry={e} isTop={e === top} active={e === top && !playing} onClose={close} onBack={i > 0 ? back : undefined} />)}
          </SheetSettled.Provider>
        </div>
        {/* Mounted only while opening/closing so no dormant full-viewport GPU texture stays promoted at rest. */}
        {origin?.src && isAnimating && (
          <img
            className="ps-ghost"
            ref={ghost}
            src={origin.src}
            alt=""
            aria-hidden
            decoding="async"
            style={{ width: origin.w, height: origin.h, willChange: "transform" }}
          />
        )}
      </div>
    </div>
  );
});

/**
 * One title in the sheet. Memoised, and `active` doesn't follow `leaving`, so starting the close renders nothing:
 * the frame that starts it stays light (the close pauses the trailer itself).
 */
const SheetPage = memo(function SheetPage({ entry, isTop, active, onClose, onBack }: { entry: Entry; isTop: boolean; active: boolean; onClose: () => void; onBack?: () => void }) {
  const r = entry.route;
  return (
    <div className="ps-page" data-entry={entry.key} data-top={isTop || undefined} inert={!isTop || undefined}>
      {r.name === "detail" && <TitleBody type={r.type} id={r.id} preview={r.preview} episode={r.episode} season={r.season} top={active} onClose={onClose} onBack={onBack} />}
      {r.name === "anime-detail" && <AnimeBody id={r.id} preview={r.preview} top={active} onClose={onClose} onBack={onBack} />}
    </div>
  );
});

/** One animation to start: the element, its keyframes, how long, and an id. */
type Plan = [Element | null | undefined, Keyframe[], number, string?];

/** Takes off what a finger left drawn on these elements (the pull down sets their transform and opacity). */
function unpose(...els: (Element | null | undefined)[]) {
  for (const el of els) if (el instanceof HTMLElement) for (const k of ["transform", "opacity"]) el.style.removeProperty(k);
}

/** Starts the animations at once (they're timed from the tap, so they must not be held back). */
function startAll(plans: Plan[]): Animation[] {
  return plans.map(([el, frames, ms, id]) => play(el, frames, ms, id)).filter((a): a is Animation => !!a);
}

/** The sheet's own transform drawing it at `r` (it's laid out at `S`). */
function sheetFrame(r: Rect, S: Rect) {
  const sx = r.w / S.w;
  const sy = r.h / S.h;
  return { transform: `translate(${(r.x - S.x).toFixed(2)}px, ${(r.y - S.y).toFixed(2)}px) scale(${sx.toFixed(5)}, ${sy.toFixed(5)})` };
}

/** The content inside the scaled sheet at one uniform scale (the width's), its top at the sheet's top. */
function contentScale(r: Rect, S: Rect) {
  const sx = r.w / S.w;
  const sy = r.h / S.h;
  return `scale(1, ${(sx / sy).toFixed(5)})`;
}

/** The poster inside the scaled sheet: uniformly covering the sheet's box at `r`, centred, never squashed. */
function ghostFrame(r: Rect, S: Rect, p: Rect) {
  const sx = r.w / S.w;
  const sy = r.h / S.h;
  const g = Math.max(r.w / p.w, r.h / p.h);
  const tx = (r.w - p.w * g) / (2 * sx);
  const ty = (r.h - p.h * g) / (2 * sy);
  return `translate(${tx.toFixed(2)}px, ${ty.toFixed(2)}px) scale(${(g / sx).toFixed(5)}, ${(g / sy).toFixed(5)})`;
}
