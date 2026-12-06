/** How quickly the view catches up with focus: the time to close about two thirds of the gap. */
const TAU_MS = 85;

let reducedQuery: MediaQueryList | null | undefined;
let systemReduced = false;

function isReducedMotion(): boolean {
  const setting = typeof document !== "undefined" ? document.documentElement?.dataset?.reduceMotion : undefined;
  if (setting === "on") return true;
  if (setting === "off") return false;
  if (reducedQuery === undefined) {
    if (typeof window !== "undefined" && typeof window.matchMedia === "function") {
      reducedQuery = window.matchMedia("(prefers-reduced-motion: reduce)");
      systemReduced = reducedQuery.matches;
      reducedQuery.addEventListener?.("change", (e) => {
        systemReduced = e.matches;
      });
    } else {
      reducedQuery = null;
    }
  }
  return systemReduced;
}

/**
 * One frame of the view following focus: closes part of the gap (more the longer the frame), lands
 * exactly once within half a pixel. A new target while gliding (a held direction reaching the next
 * row) just changes where it heads, so held movement is one continuous glide instead of a jump or a
 * restarted smooth scroll per row (re-test 20).
 */
export function followStep(pos: number, target: number, dtMs: number): number {
  const next = pos + (target - pos) * (1 - Math.exp(-dtMs / TAU_MS));
  return Math.abs(target - next) < 0.5 ? target : next;
}

/** `pos` is the glide's own position: read back, a scroll offset snapped to whole pixels could stop short of the target. */
type Glide = { el: HTMLElement; axis: "x" | "y"; prop: "scrollLeft" | "scrollTop"; state: GlideState; target: number; pos: number; last: number };
type GlideState = { x?: Glide; y?: Glide };
const glides = new WeakMap<HTMLElement, GlideState>();
const activeGlides = new Set<Glide>();
let sharedFrame = 0;

function tickGlides(now: number) {
  sharedFrame = 0;
  for (const g of activeGlides) {
    const dt = Math.min(64, Math.max(0, now - g.last));
    g.last = now;
    g.pos = followStep(g.pos, g.target, dt);
    if (Math.abs(g.target - g.pos) < 1) {
      g.el[g.prop] = g.target;
      g.state[g.axis] = undefined;
      activeGlides.delete(g);
    } else {
      g.el[g.prop] = g.pos;
    }
  }
  if (activeGlides.size > 0) {
    sharedFrame = requestAnimationFrame(tickGlides);
  }
}

function scheduleSharedFrame() {
  if (!sharedFrame && activeGlides.size > 0) {
    sharedFrame = requestAnimationFrame(tickGlides);
  }
}

/** Where `el`'s running glide on `axis` is heading, if one is running: a held key adds to that, not to where it is now. */
export function glideTarget(el: HTMLElement, axis: "x" | "y"): number | undefined {
  return glides.get(el)?.[axis]?.target;
}

/** Cancels any running glide on `el` along `axis` so an instant scroll jump isn't overwritten on the next frame. */
export function stopGlide(el: HTMLElement, axis: "x" | "y") {
  const state = glides.get(el);
  const running = state?.[axis];
  if (!running) return;
  activeGlides.delete(running);
  state[axis] = undefined;
  if (activeGlides.size === 0 && sharedFrame) {
    if (typeof cancelAnimationFrame === "function") cancelAnimationFrame(sharedFrame);
    sharedFrame = 0;
  }
}

/**
 * Glides `el`'s scroll position on one axis to `target` (instant with reduced motion).
 * Passing `knownFrom` (read before `el.focus()`) avoids a forced synchronous layout after focus dirties styles.
 */
export function glideScroll(el: HTMLElement, axis: "x" | "y", target: number, knownMax?: number, knownFrom?: number) {
  const prop = axis === "x" ? "scrollLeft" : "scrollTop";
  const max = knownMax ?? (axis === "x" ? el.scrollWidth - el.clientWidth : el.scrollHeight - el.clientHeight);
  const to = Math.max(0, Math.min(target, max));
  if (isReducedMotion()) {
    stopGlide(el, axis);
    el[prop] = to;
    return;
  }
  let state = glides.get(el);
  if (!state) {
    state = {};
    glides.set(el, state);
  }
  const running = state[axis];
  if (running) {
    running.target = to;
    return;
  }
  const from = knownFrom ?? el[prop];
  if (Math.abs(to - from) < 0.5) {
    if (from !== to) el[prop] = to;
    return;
  }
  const g: Glide = { el, axis, prop, state, target: to, pos: from, last: performance.now() };
  state[axis] = g;
  // Our own glide: the browser's smooth scroll would fight it.
  if (el.style.scrollBehavior !== "auto") el.style.scrollBehavior = "auto";
  activeGlides.add(g);
  scheduleSharedFrame();
}
