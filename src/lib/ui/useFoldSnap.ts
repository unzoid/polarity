import { useEffect, type RefObject } from "react";
import { prefersReducedMotion } from "./reducedMotion";
import { observeResize } from "./viewport";

const LOCK_MS = 650;
export const GLIDE_MS = 520;

export function glideAt(start: number, target: number, elapsed: number): number {
  const t = Math.min(1, Math.max(0, elapsed / GLIDE_MS));
  return t >= 1 ? target : start + (target - start) * (1 - Math.pow(1 - t, 3));
}

export function useFoldSnap(scroller: RefObject<HTMLElement | null>, ready: boolean, hero = ".detail-hero") {
  useEffect(() => {
    const el = ready ? scroller.current : null;
    if (!el) return;
    let lockedUntil = 0;
    let frame = 0;
    let heading: boolean | null = null;
    let cachedFold = 0;

    const clearance = () => {
      const band = document.querySelector(".navbar-fade")?.getBoundingClientRect();
      return band?.height
        ? band.bottom - el.getBoundingClientRect().top
        : parseFloat(getComputedStyle(document.documentElement).getPropertyValue("--nav-h")) || 76;
    };
    const measureFold = () => {
      const h = el.querySelector<HTMLElement>(hero);
      cachedFold = h ? Math.max(0, Math.min(h.offsetTop + h.offsetHeight - clearance() - 8, el.scrollHeight - el.clientHeight)) : 0;
    };
    measureFold();
    const unobserveEl = observeResize(el, measureFold);
    const heroEl = el.querySelector<HTMLElement>(hero);
    const unobserveHero = heroEl ? observeResize(heroEl, measureFold) : null;

    const go = (down: boolean) => {
      cancelAnimationFrame(frame);
      heading = down;
      measureFold();
      const target = down ? cachedFold : 0;
      if (prefersReducedMotion()) {
        lockedUntil = performance.now() + LOCK_MS;
        el.scrollTop = target;
        return;
      }
      const start = el.scrollTop;
      const began = performance.now();
      lockedUntil = began + GLIDE_MS + LOCK_MS;
      const step = (now: number) => {
        const elapsed = now - began;
        el.scrollTop = glideAt(start, target, elapsed);
        if (elapsed < GLIDE_MS) frame = requestAnimationFrame(step);
      };
      frame = requestAnimationFrame(step);
    };

    const onWheel = (e: WheelEvent) => {
      if (e.ctrlKey || e.defaultPrevented || Math.abs(e.deltaX) > Math.abs(e.deltaY)) return;
      const inner = (e.target as HTMLElement | null)?.closest<HTMLElement>("[data-wheel-own], .sheet");
      if (inner && el.contains(inner)) return;
      const target = cachedFold || (measureFold(), cachedFold);
      if (target < 80) return;
      const now = performance.now();
      const y = el.scrollTop;
      if (e.deltaY > 0 && y < target - 4) {
        e.preventDefault();
        if (now >= lockedUntil || heading === false) go(true);
      } else if (e.deltaY < 0 && y > 0 && y <= target + 4) {
        e.preventDefault();
        if (now >= lockedUntil || heading === true) go(false);
      }
    };

    const stop = () => { cancelAnimationFrame(frame); heading = null; };
    el.addEventListener("wheel", onWheel, { passive: false });
    el.addEventListener("pointerdown", stop);
    el.addEventListener("keydown", stop);
    return () => {
      stop();
      unobserveEl();
      unobserveHero?.();
      el.removeEventListener("wheel", onWheel);
      el.removeEventListener("pointerdown", stop);
      el.removeEventListener("keydown", stop);
    };
  }, [scroller, ready, hero]);
}
