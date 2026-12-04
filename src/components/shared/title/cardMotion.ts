import { useEffect, useLayoutEffect, useRef, type RefObject } from "react";
import { boxFrame, contentScale, easeOutSamples, ghostFrame, lerp, lerpRect, OPEN_MS, OPEN_OMEGA, play, playSplit, ramp, reduced, samples, type Rect } from "../../../desk/motion";
import type { Origin } from "../../../phone/origin";

export { easeOutSamples, lerp, play, reduced, type Rect };

const SNAP_EASE = "cubic-bezier(0.23, 1, 0.32, 1)";

export const rectOf = (el: Element): Rect => {
  const r = el.getBoundingClientRect();
  return { x: r.left, y: r.top, w: r.width, h: r.height };
};
export const sheetTransform = (r: Rect, S: Rect) => `translate(${(r.x - S.x).toFixed(2)}px, ${(r.y - S.y).toFixed(2)}px) scale(${(r.w / S.w).toFixed(5)}, ${(r.h / S.h).toFixed(5)})`;
export const unpose = (...els: (Element | null | undefined)[]) => {
  for (const el of els) if (el instanceof HTMLElement) { el.style.removeProperty("transform"); el.style.removeProperty("opacity"); }
};

/** Tracks active WAAPI animations so mid-flight opens/closes can cancel cleanly. */
export function useAnimationTracker() {
  const running = useRef<Animation[]>([]);
  const stop = () => { running.current.forEach((a) => a.cancel()); running.current = []; };
  const track = (...list: (Animation | undefined)[]) => { for (const a of list) if (a) running.current.push(a); };
  return { running, stop, track };
}

/** Animates a stacked title entry when navigating deeper or back inside a dialog/sheet. */
export function useStackedEntryTransition(content: RefObject<HTMLDivElement | null>, topKey: string | number, opts: { keyframes: Keyframe[]; duration: number; easing: string; scrollChild?: string }) {
  const shownKey = useRef(topKey);
  useLayoutEffect(() => {
    if (shownKey.current === topKey) return;
    shownKey.current = topKey;
    const pageEl = content.current?.querySelector<HTMLElement>(`[data-entry="${topKey}"]`);
    pageEl?.animate(opts.keyframes, { duration: reduced() ? 1 : opts.duration, easing: opts.easing });
    (opts.scrollChild ? pageEl?.querySelector<HTMLElement>(opts.scrollChild) : content.current)?.scrollTo({ top: 0 });
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [topKey]);
}

export interface CardZoomEls {
  box: HTMLElement; content: HTMLElement | null; surface: HTMLElement | null;
  ghost: HTMLElement | null; scrim: HTMLElement | null; buttons?: HTMLElement | null;
}

/** Plays the card-origin open spring animation for Desk (`desk`) or Phone (`phoneDim`). */
export function playCardOpen(els: CardZoomEls, opts: { from?: Origin; rest: Rect; desk?: { dlgRadius: number; fallbackEase: string }; phoneDim?: number }): Animation[] {
  const { from, rest: S, desk, phoneDim = 0.8 } = opts, frames = samples(OPEN_OMEGA, OPEN_MS);
  const anims: (Animation | undefined)[] = desk
    ? from && from.w > 0 && from.h > 0 && S.w > 0 && S.h > 0
      ? [
          ...playSplit(els.box, frames.map(({ offset, p }) => { const rad = lerp(from.radius, desk.dlgRadius, p); return { offset, ...boxFrame(lerpRect(from, S, p), S, rad, rad) }; }), OPEN_MS),
          play(els.content, frames.map(({ offset, t, p }) => ({ offset, opacity: ramp(t, 70, 220, 0, 1), transform: contentScale(lerpRect(from, S, p), S) })), OPEN_MS),
          play(els.buttons, frames.map(({ offset, t, p }) => ({ offset, opacity: ramp(t, 160, 300, 0, 1), transform: contentScale(lerpRect(from, S, p), S) })), OPEN_MS),
          play(els.surface, frames.map(({ offset, t }) => ({ offset, opacity: ramp(t, 160, 300, 1, 0) })), OPEN_MS),
          from.src ? play(els.ghost, frames.map(({ offset, t, p }) => ({ offset, opacity: ramp(t, 60, 200, 1, 0), filter: `blur(${ramp(t, 20, 160, 0, 10).toFixed(2)}px)`, transform: ghostFrame(lerpRect(from, S, p), S, from) })), OPEN_MS) : undefined,
          play(els.scrim, frames.map(({ offset, p }) => ({ offset, opacity: Math.min(1, p * 1.25) })), OPEN_MS),
        ]
      : [
          els.scrim?.animate([{ opacity: 0 }, { opacity: 1 }], { duration: 280, easing: "ease-out", fill: "forwards" }),
          els.box.animate([{ opacity: 0, transform: "translateY(20px) scale(0.97)" }, { opacity: 1, transform: "translateY(0px) scale(1)" }], { duration: 340, easing: desk.fallbackEase, fill: "forwards" }),
        ]
    : from
      ? [
          play(els.box, frames.map(({ offset, p }) => ({ offset, transform: sheetTransform(lerpRect(from, S, p), S) })), OPEN_MS),
          play(els.content, frames.map(({ offset, p }) => ({ offset, transform: contentScale(lerpRect(from, S, p), S) })), OPEN_MS),
          play(els.content, [{ opacity: 0 }, { opacity: 0 }], OPEN_MS, "hold"),
          play(els.surface, [{ opacity: 1 }, { opacity: 1 }], OPEN_MS, "hold"),
          ...(from.src ? [play(els.ghost, frames.map(({ offset, p }) => ({ offset, transform: ghostFrame(lerpRect(from, S, p), S, from) })), OPEN_MS), play(els.ghost, [{ opacity: 1 }, { opacity: 1 }], OPEN_MS, "hold")] : []),
          play(els.scrim, frames.map(({ offset, p }) => ({ offset, opacity: Math.min(phoneDim, p * 1.3) })), OPEN_MS),
        ]
      : [
          play(els.box, frames.map(({ offset, p }) => ({ offset, transform: `translateY(${((1 - p) * 100).toFixed(3)}%)` })), OPEN_MS),
          play(els.content, [{ opacity: 0 }, { opacity: 0 }], OPEN_MS, "hold"),
          play(els.scrim, frames.map(({ offset, p }) => ({ offset, opacity: p * phoneDim })), OPEN_MS),
        ];
  return anims.filter((a): a is Animation => !!a);
}

/** Plays the card-origin close animation (or fallback close when `to` is absent). */
export function playCardClose(
  els: CardZoomEls,
  opts: {
    fromRect: Rect; to?: Origin; rest: Rect; ms: number; tau: number;
    scrimFrom: number; scrimEndMs: number; contentEndMs: number; surfaceEndMs: number; ghostFade: [number, number];
    desk?: { dlgRadius: number };
  },
): Animation[] {
  const { fromRect, to, rest: S, ms, tau, desk } = opts, frames = easeOutSamples(tau, ms);
  if (!to) {
    if (desk) {
      return [
        els.box.animate([{ opacity: 1, transform: "translateY(0px) scale(1)" }, { opacity: 0, transform: "translateY(16px) scale(0.97)" }], { duration: 220, easing: SNAP_EASE, fill: "forwards" }),
        els.scrim?.animate([{ opacity: opts.scrimFrom }, { opacity: 0 }], { duration: 220, easing: SNAP_EASE, fill: "forwards" }),
      ].filter((a): a is Animation => !!a);
    }
    const lift = fromRect.y - S.y;
    return [
      play(els.box, frames.map(({ offset, p }) => ({ offset, transform: `translateY(${lerp(lift, S.h + 40, p).toFixed(2)}px)` })), ms),
      play(els.scrim, frames.map(({ offset, p }) => ({ offset, opacity: opts.scrimFrom * (1 - p) })), ms),
    ].filter((a): a is Animation => !!a);
  }
  const fromRadius = desk ? lerp(to.radius, desk.dlgRadius, Math.min(1, Math.max(0, (fromRect.w - to.w) / Math.max(1, S.w - to.w)))) : 0;
  return [
    ...(desk
      ? [
          ...playSplit(els.box, frames.map(({ offset, p }) => { const rad = lerp(fromRadius, to.radius, p); return { offset, ...boxFrame(lerpRect(fromRect, to, p), S, rad, rad) }; }), ms),
          play(els.buttons, frames.map(({ offset, t, p }) => ({ offset, opacity: ramp(t, 0, 80, 1, 0), transform: contentScale(lerpRect(fromRect, to, p), S) })), ms),
        ]
      : [play(els.box, frames.map(({ offset, p }) => ({ offset, transform: sheetTransform(lerpRect(fromRect, to, p), S) })), ms)]),
    play(els.content, frames.map(({ offset, t, p }) => ({ offset, opacity: ramp(t, 0, opts.contentEndMs, 1, 0), transform: contentScale(lerpRect(fromRect, to, p), S) })), ms),
    play(els.surface, frames.map(({ offset, t }) => ({ offset, opacity: ramp(t, 0, opts.surfaceEndMs, 0, 1) })), ms),
    play(els.scrim, frames.map(({ offset, t }) => ({ offset, opacity: ramp(t, 0, opts.scrimEndMs, opts.scrimFrom, 0) })), ms),
    to.src ? play(els.ghost, frames.map(({ offset, t, p }) => ({
      offset, opacity: ramp(t, opts.ghostFade[0], opts.ghostFade[1], 0, 1),
      ...(desk ? { filter: `blur(${ramp(t, 80, 260, 10, 0).toFixed(2)}px)` } : {}),
      transform: ghostFrame(lerpRect(fromRect, to, p), S, to),
    })), ms) : undefined,
  ].filter((a): a is Animation => !!a);
}

/** Freezes any ancestor scrollers that are still momentum-gliding on mobile while closing into a card. */
export function freezeMovingScrollers(anchor: Element | null | undefined) {
  const lists: [HTMLElement, number, number][] = [], frozen: HTMLElement[] = [];
  for (let n = anchor?.parentElement; n; n = n.parentElement) {
    const cs = getComputedStyle(n);
    if (/(auto|scroll)/.test(cs.overflowX + cs.overflowY)) lists.push([n, n.scrollLeft, n.scrollTop]);
  }
  let thawed = false;
  requestAnimationFrame(() => {
    if (!thawed) for (const [n, x, y] of lists) if (n.scrollLeft !== x || n.scrollTop !== y) { n.style.overflow = "hidden"; frozen.push(n); }
  });
  return () => { thawed = true; frozen.forEach((n) => (n.style.overflow = "")); };
}

/** Touch pull-to-dismiss gesture for Phone's TitleSheet. */
export function useSheetDragDismiss(sheet: RefObject<HTMLDivElement | null>, scrim: RefObject<HTMLDivElement | null>, leaving: boolean, dragged: RefObject<Rect | null>, stop: () => void, close: () => void, dim: number) {
  useEffect(() => {
    const el = sheet.current;
    if (!el || leaving) return;
    let touchId: number | null = null, y0 = 0, x0 = 0, dy = 0, state: "idle" | "maybe" | "drag" = "idle", moveBound = false;
    let prev = { y: 0, t: 0 }, last = { y: 0, t: 0 };
    const findTouch = (list: TouchList) => (touchId === null ? null : Array.from(list).find((t) => t.identifier === touchId) ?? null);
    const setMove = (on: boolean) => { if (on === moveBound) return; moveBound = on; if (on) el.addEventListener("touchmove", onMove, { passive: false }); else el.removeEventListener("touchmove", onMove); };
    const onStart = (e: TouchEvent) => {
      if (e.touches.length !== 1 || !(e.target instanceof Element)) { if (state === "maybe") { state = "idle"; touchId = null; setMove(false); } return; }
      state = "idle"; setMove(false);
      const page = e.target.closest<HTMLElement>(".ps-scroll");
      if (!e.target.closest(".ps-media") && page && page.scrollTop > 0) return;
      const t = e.touches[0];
      touchId = t.identifier; y0 = t.clientY; x0 = t.clientX; prev = last = { y: t.clientY, t: performance.now() }; state = "maybe"; setMove(true);
    };
    const onMove = (e: TouchEvent) => {
      const t = state !== "idle" && e.touches.length === 1 ? findTouch(e.touches) : null;
      if (!t) return;
      if (state === "maybe") {
        const ddy = t.clientY - y0, ddx = t.clientX - x0;
        if ((Math.abs(ddx) > 10 && Math.abs(ddx) > Math.abs(ddy)) || ddy < -6) { state = "idle"; touchId = null; setMove(false); return; }
        if (ddy <= 8) return;
        state = "drag"; stop(); y0 = t.clientY;
      }
      e.preventDefault();
      dy = Math.max(0, t.clientY - y0); prev = last; last = { y: t.clientY, t: performance.now() };
      const s = 1 - 0.2 * Math.min(1, dy / 420);
      el.style.transform = `translate(${(((1 - s) * el.offsetWidth) / 2).toFixed(1)}px, ${(dy * 0.62).toFixed(1)}px) scale(${s.toFixed(4)})`;
      if (scrim.current) scrim.current.style.opacity = String(dim * (1 - 0.85 * Math.min(1, dy / 260)));
    };
    const onEnd = (e: TouchEvent) => {
      if (touchId !== null && findTouch(e.touches)) return;
      setMove(false); touchId = null;
      if (state !== "drag") { state = "idle"; return; }
      state = "idle";
      const v = performance.now() - last.t > 90 ? 0 : (last.y - prev.y) / Math.max(1, last.t - prev.t);
      if (dy > 120 || (v > 0.35 && dy > 24)) { dragged.current = rectOf(el); close(); return; }
      const now = el.style.transform; el.style.transform = "";
      el.animate([{ transform: now }, { transform: "none" }], { duration: 280, easing: SNAP_EASE });
      if (scrim.current) { const o = scrim.current.style.opacity; scrim.current.style.opacity = ""; scrim.current.animate([{ opacity: o }, { opacity: dim }], { duration: 280, easing: SNAP_EASE }); }
      dy = 0;
    };
    el.addEventListener("touchstart", onStart, { passive: true });
    el.addEventListener("touchend", onEnd, { passive: true });
    el.addEventListener("touchcancel", onEnd, { passive: true });
    return () => { setMove(false); el.removeEventListener("touchstart", onStart); el.removeEventListener("touchend", onEnd); el.removeEventListener("touchcancel", onEnd); };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [leaving, close]);
}
