import "../styles/detail.css";
import { memo, startTransition, useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import type { Entry } from "../lib/router";
import { CLOSE_MS, CLOSE_TAU, easeOutSamples, lerp, lerpRect, OPEN_MS, OPEN_OMEGA, play, ramp, reduced, samples, type Rect } from "./motion";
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
export function TitleSheet({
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
  /** When the open started (performance.now()), for timing the reveal against it. */
  const openedAt = useRef(0);
  // The latest callbacks behind stable ones, so the pages (memo) don't render again when the stack around them does.
  const latest = useRef({ onClose, onBack });
  useLayoutEffect(() => {
    latest.current = { onClose, onBack };
  });
  const close = useCallback(() => latest.current.onClose(), []);
  const back = useCallback(() => latest.current.onBack(), []);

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

  // Opening.
  useLayoutEffect(() => {
    const el = sheet.current;
    if (!el) return;
    const S = rest();
    const from = origin;
    if (reduced()) return;
    const frames = samples(OPEN_OMEGA, OPEN_MS);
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
      // In a transition: React builds the title in slices of a few ms and lets frames through between them. Built in
      // one go it held the page's thread ~100 ms on an iPhone, and iOS's web view holds even the compositor's
      // animations meanwhile: the open froze for six frames, then jumped.
      if (go) startTransition(() => setBuilt(true));
      go = false;
    };
    const list = startAll(plans);
    track(...list);
    openedAt.current = performance.now();
    // The title is built once the motion is on the screen, in the task after the next frame (built in the frame
    // itself, it held that frame back the ~200 ms a title takes to build on a phone).
    frame = requestAnimationFrame(() => {
      frame = 0;
      window.setTimeout(build, 0);
    });
    const fallback = window.setTimeout(build, 200);
    // Done moving: the sheet as CSS draws it, nothing held by a movement. (allSettled: the holds may be cancelled by
    // the reveal meanwhile, and a cancelled one rejects.) The rest of the title (sheetSettled.ts) is built then.
    const moves = list.filter((a) => a.id !== "hold");
    void Promise.allSettled(moves.map((a) => a.finished)).then(() => {
      moves.forEach((a) => a.cancel());
      running.current = running.current.filter((a) => !moves.includes(a));
      startTransition(() => setSettled(true));
    });
    return () => {
      go = false;
      cancelAnimationFrame(frame);
      window.clearTimeout(fallback);
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  // The title, once built, comes in: it fades up over the sheet's grey and the poster fades off it, on the open's own
  // schedule (the title from 190 ms, the poster from 120, the grey from 250) or at once if that's already past, so a
  // slow build shows the poster growing into a grey sheet, never an empty one.
  useLayoutEffect(() => {
    if (!built || reduced() || leaving || !openedAt.current) return;
    const t = performance.now() - openedAt.current;
    const held = running.current.filter((a) => a.id === "hold");
    const fade = (el: Element | null, from: number, to: number, at: number, ms: number) =>
      el?.animate([{ opacity: from }, { opacity: to }], { duration: ms, delay: Math.max(0, at - t), easing: "linear", fill: "both" });
    const list = [
      fade(content.current, 0, 1, origin ? 190 : 0, origin ? 190 : 160),
      origin ? fade(surface.current, 1, 0, 250, 180) : undefined,
      origin?.src ? fade(ghost.current, 1, 0, 120, 120) : undefined,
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
  useLayoutEffect(() => {
    if (!leaving) return;
    const el = sheet.current;
    if (!el) return onGone();
    const S = rest();
    const from = dragged.current ?? S;
    dragged.current = null;
    stop();
    unpose(el, content.current, surface.current, ghost.current, scrim.current);
    // The trailer stops here rather than through a render: the closing frame stays as light as the opening one.
    el.querySelectorAll("video").forEach((v) => v.pause());
    if (reduced()) return onGone();
    const to = liveOrigin(origin);
    // The poster holds still while the sheet goes into it: a finger meanwhile scrolls nothing (phone.css catches it
    // on the leaving layer), and its page or row, if still gliding after a fling, is stopped where it is. Only one
    // that moved over the first frame is stopped: `overflow: hidden` rebuilds a scroller's layers and repaints all
    // it holds, which in the frame that starts the close held the close back.
    const lists: [HTMLElement, number, number][] = [];
    for (let n = to?.el?.parentElement; n; n = n.parentElement) {
      const cs = getComputedStyle(n);
      if (/(auto|scroll)/.test(cs.overflowX + cs.overflowY)) lists.push([n, n.scrollLeft, n.scrollTop]);
    }
    const frozen: HTMLElement[] = [];
    let thawed = false;
    requestAnimationFrame(() => {
      if (thawed) return;
      for (const [n, x, y] of lists) {
        if (n.scrollLeft === x && n.scrollTop === y) continue;
        n.style.overflow = "hidden";
        frozen.push(n);
      }
    });
    const thaw = () => {
      thawed = true;
      frozen.forEach((n) => (n.style.overflow = ""));
    };
    const frames = easeOutSamples(CLOSE_TAU, CLOSE_MS);
    const plans: Plan[] = [];
    if (to) {
      to.el!.style.visibility = "hidden";
      plans.push(
        [el, frames.map(({ offset, p }) => ({ offset, transform: sheetFrame(lerpRect(from, to, p), S).transform })), CLOSE_MS],
        [content.current, frames.map(({ offset, t, p }) => ({ offset, opacity: ramp(t, 0, 150, 1, 0), transform: contentScale(lerpRect(from, to, p), S) })), CLOSE_MS],
        [surface.current, frames.map(({ offset, t }) => ({ offset, opacity: ramp(t, 0, 120, 0, 1) })), CLOSE_MS],
        [scrim.current, frames.map(({ offset, t }) => ({ offset, opacity: ramp(t, 0, 200, DIM, 0) })), CLOSE_MS],
      );
      if (to.src)
        plans.push([ghost.current, frames.map(({ offset, t, p }) => ({ offset, opacity: ramp(t, 40, 170, 0, 1), transform: ghostFrame(lerpRect(from, to, p), S, to) })), CLOSE_MS]);
    } else {
      const lift = from.y - S.y;
      plans.push(
        [el, frames.map(({ offset, p }) => ({ offset, transform: `translateY(${lerp(lift, S.h + 40, p).toFixed(2)}px)` })), CLOSE_MS],
        [scrim.current, frames.map(({ offset, p }) => ({ offset, opacity: DIM * (1 - p) })), CLOSE_MS],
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
    page?.animate([{ opacity: 0 }, { opacity: 0, offset: 0.3 }, { opacity: 1 }], { duration: reduced() ? 1 : 280, easing: "cubic-bezier(0.23, 1, 0.32, 1)" });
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
    /** The last two touch positions, for the speed the finger let go at. */
    let prev = { y: 0, t: 0 };
    let last = { y: 0, t: 0 };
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
      y0 = t.clientY;
      x0 = t.clientX;
      prev = last = { y: t.clientY, t: performance.now() };
      state = "maybe";
      bindMove();
    };
    const apply = () => {
      const s = 1 - 0.2 * Math.min(1, dy / 420);
      // Origin at the top left, as the open and close draw it: shrinking toward the middle of the screen.
      el.style.transform = `translate(${(((1 - s) * el.offsetWidth) / 2).toFixed(1)}px, ${(dy * 0.62).toFixed(1)}px) scale(${s.toFixed(4)})`;
      const away = Math.min(1, dy / 260);
      if (scrim.current) scrim.current.style.opacity = String(DIM * (1 - 0.85 * away));
    };
    const onMove = (e: TouchEvent) => {
      if (state === "idle" || e.touches.length !== 1) return;
      const t = findTouch(e.touches);
      if (!t) return;
      if (state === "maybe") {
        const ddy = t.clientY - y0;
        const ddx = t.clientX - x0;
        // Sideways (a row, the tabs) or upward (scrolling the page): not a pull.
        if ((Math.abs(ddx) > 10 && Math.abs(ddx) > Math.abs(ddy)) || ddy < -6) {
          state = "idle";
          touchId = null;
          unbindMove();
          return;
        }
        if (ddy <= 8) return;
        state = "drag";
        stop();
        y0 = t.clientY;
      }
      e.preventDefault();
      dy = Math.max(0, t.clientY - y0);
      prev = last;
      last = { y: t.clientY, t: performance.now() };
      apply();
    };
    const onEnd = (e: TouchEvent) => {
      if (touchId !== null && findTouch(e.touches)) return;
      unbindMove();
      touchId = null;
      if (state !== "drag") {
        state = "idle";
        return;
      }
      state = "idle";
      const stale = performance.now() - last.t > 90;
      const v = stale ? 0 : (last.y - prev.y) / Math.max(1, last.t - prev.t);
      if (dy > 120 || (v > 0.35 && dy > 24)) {
        const r = el.getBoundingClientRect();
        dragged.current = { x: r.left, y: r.top, w: r.width, h: r.height };
        close();
        return;
      }
      // Not far enough: back up.
      const now = el.style.transform;
      el.style.transform = "";
      el.animate([{ transform: now }, { transform: "none" }], { duration: 280, easing: "cubic-bezier(0.23, 1, 0.32, 1)" });
      if (scrim.current) {
        const o = scrim.current.style.opacity;
        scrim.current.style.opacity = "";
        scrim.current.animate([{ opacity: o }, { opacity: DIM }], { duration: 280, easing: "cubic-bezier(0.23, 1, 0.32, 1)" });
      }
      dy = 0;
    };
    el.addEventListener("touchstart", onStart, { passive: true });
    el.addEventListener("touchend", onEnd, { passive: true });
    el.addEventListener("touchcancel", onEnd, { passive: true });
    return () => {
      unbindMove();
      el.removeEventListener("touchstart", onStart);
      el.removeEventListener("touchend", onEnd);
      el.removeEventListener("touchcancel", onEnd);
    };
  }, [leaving, close]);

  return (
    <div className="ps-layer" ref={layer} style={{ zIndex: z }} data-leaving={leaving || undefined}>
      {/* Leaving, the layer takes every touch, so nothing under it scrolls away from the poster it lands in. */}
      {leaving && <div className="ps-catch" aria-hidden />}
      <div className="ps-scrim" ref={scrim} onClick={close} aria-hidden />
      {/* Not inert while leaving: that restyled the whole title in the frame that starts the close. `.ps-catch` takes
          the touches meanwhile. */}
      <div className="ps-sheet" ref={sheet} role="dialog" aria-modal aria-label={(top.route.name === "detail" && top.route.preview?.name) || "Title"} data-anime={top.route.name === "anime-detail" || undefined}>
        <div className="ps-surface" ref={surface} aria-hidden />
        <div className="ps-content" ref={content}>
          <SheetSettled.Provider value={settled}>
            {built && entries.map((e, i) => <SheetPage key={e.key} entry={e} isTop={e === top} active={e === top && !playing} onClose={close} onBack={i > 0 ? back : undefined} />)}
          </SheetSettled.Provider>
        </div>
        {/* The poster itself is what moves (no wrapper): a plain image on a layer of its own goes to the GPU as it is,
            where a wrapper around it had to be painted at the largest scale the motion reaches, about five times the
            poster, in the frame the tap is answered in. */}
        {origin?.src && <img className="ps-ghost" ref={ghost} src={origin.src} alt="" aria-hidden decoding="sync" style={{ width: origin.w, height: origin.h }} />}
      </div>
    </div>
  );
}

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
