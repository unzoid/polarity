import { useLayoutEffect, useMemo, useState, type CSSProperties, type RefObject } from "react";
import { LruMap } from "../lru";
import { observeResize } from "./viewport";

let nativeSuperellipseCache: boolean | undefined;

/**
 * True when the engine natively supports CSS `corner-shape: superellipse(...)` (Chromium 139+),
 * allowing `useSmoothCorners` and `useAppleCorners` to short-circuit with zero observers or SVG masks.
 */
export function supportsNativeSuperellipse(): boolean {
  if (nativeSuperellipseCache !== undefined) return nativeSuperellipseCache;
  nativeSuperellipseCache =
    typeof CSS !== "undefined" &&
    typeof CSS.supports === "function" &&
    CSS.supports("corner-shape: superellipse(1)");
  return nativeSuperellipseCache;
}

const clamp = (v: number, min: number, max: number) => Math.min(max, Math.max(min, v));
const rad = (deg: number) => (deg * Math.PI) / 180;

function cornerParams(radius: number, smoothing: number, maxReach: number) {
  let s = clamp(smoothing, 0, 100) / 100;
  const r = clamp(radius, 0, maxReach);
  let p = (1 + s) * r;
  if (p > maxReach) { s = clamp(maxReach / r - 1, 0, s); p = Math.min(p, maxReach); }
  const arcMeasure = 90 * (1 - s), arc = Math.sin(rad(arcMeasure / 2)) * r * Math.SQRT2;
  const p3p4 = r * Math.tan(rad((90 - arcMeasure) / 4)), beta = 45 * s;
  const c = p3p4 * Math.cos(rad(beta)), d = c * Math.tan(rad(beta)), b = (p - arc - c - d) / 3;
  return { r, p, a: 2 * b, b, c, d, arc };
}

function cornerPoints({ r, p, a, b, c, d, arc }: ReturnType<typeof cornerParams>): [number, number][] {
  if (!r) return [[0, 0], [p, p]];
  const out: [number, number][] = [[0, 0]];
  const cubic = (p0: number[], p1: number[], p2: number[], p3: number[]) => {
    for (let i = 1; i <= 10; i++) {
      const t = i / 10, m = 1 - t;
      out.push([
        m * m * m * p0[0] + 3 * m * m * t * p1[0] + 3 * m * t * t * p2[0] + t * t * t * p3[0],
        m * m * m * p0[1] + 3 * m * m * t * p1[1] + 3 * m * t * t * p2[1] + t * t * t * p3[1],
      ]);
    }
  };
  const e1 = [a + b + c, d], e2 = [e1[0] + arc, e1[1] + arc], cx = p - r;
  cubic([0, 0], [a, 0], [a + b, 0], e1);
  const t0 = Math.atan2(e1[1] - r, e1[0] - cx), t1 = Math.atan2(e2[1] - r, e2[0] - cx);
  for (let i = 1; i <= 8; i++) {
    const t = t0 + ((t1 - t0) * i) / 8;
    out.push([cx + r * Math.cos(t), r + r * Math.sin(t)]);
  }
  cubic(e2, [e2[0] + d, e2[1] + c], [e2[0] + d, e2[1] + b + c], [e2[0] + d, e2[1] + a + b + c]);
  return out;
}

function appleCornerPoints(w: number, h: number, radius: number, smoothing: number): [number, number][] {
  const k = cornerParams(radius, smoothing, Math.min(w, h) / 2), local = cornerPoints(k), { p } = k;
  const pts: [number, number][] = [
    ...local.map(([x, y]): [number, number] => [w - p + x, y]),
    ...local.map(([x, y]): [number, number] => [w - y, h - p + x]),
    ...local.map(([x, y]): [number, number] => [p - x, h - y]),
    ...local.map(([x, y]): [number, number] => [y, p - x]),
  ];
  return pts.filter((pt, i, all) => {
    const q = all[(i + all.length - 1) % all.length];
    return Math.abs(pt[0] - q[0]) > 1e-4 || Math.abs(pt[1] - q[1]) > 1e-4;
  });
}

const pathCache = new LruMap<string, string>(256);

export function appleCornerPath({ width, height, radius, smoothing = 60, inset = 0 }: {
  width: number; height: number; radius: number; smoothing?: number; inset?: number;
}): string {
  const w = Math.max(0, width - inset * 2), h = Math.max(0, height - inset * 2);
  if (!w || !h) return "";
  const cacheKey = `${width}x${height}:${radius}:${smoothing}:${inset}`;
  const hit = pathCache.get(cacheKey);
  if (hit !== undefined) return hit;
  const o = inset, { r, p, a, b, c, d, arc } = cornerParams(Math.max(0, radius - inset), smoothing, Math.min(w, h) / 2);
  const f = (n: number) => +n.toFixed(3);
  const result = !r
    ? `M${o} ${o}H${f(o + w)}V${f(o + h)}H${o}Z`
    : (
        `M${f(o + w - p)} ${o}` +
        `c${f(a)} 0 ${f(a + b)} 0 ${f(a + b + c)} ${f(d)}a${f(r)} ${f(r)} 0 0 1 ${f(arc)} ${f(arc)}c${f(d)} ${f(c)} ${f(d)} ${f(b + c)} ${f(d)} ${f(a + b + c)}` +
        `L${f(o + w)} ${f(o + h - p)}` +
        `c0 ${f(a)} 0 ${f(a + b)} ${f(-d)} ${f(a + b + c)}a${f(r)} ${f(r)} 0 0 1 ${f(-arc)} ${f(arc)}c${f(-c)} ${f(d)} ${f(-(b + c))} ${f(d)} ${f(-(a + b + c))} ${f(d)}` +
        `L${f(o + p)} ${f(o + h)}` +
        `c${f(-a)} 0 ${f(-(a + b))} 0 ${f(-(a + b + c))} ${f(-d)}a${f(r)} ${f(r)} 0 0 1 ${f(-arc)} ${f(-arc)}c${f(-d)} ${f(-c)} ${f(-d)} ${f(-(b + c))} ${f(-d)} ${f(-(a + b + c))}` +
        `L${o} ${f(o + p)}` +
        `c0 ${f(-a)} 0 ${f(-(a + b))} ${f(d)} ${f(-(a + b + c))}a${f(r)} ${f(r)} 0 0 1 ${f(arc)} ${f(-arc)}c${f(c)} ${f(-d)} ${f(b + c)} ${f(-d)} ${f(a + b + c)} ${f(-d)}Z`
      );
  pathCache.set(cacheKey, result);
  return result;
}

const offsetPathCache = new LruMap<string, string>(128);

export function appleCornerOffsetPath({ width, height, radius, smoothing = 60, offset, shift = 0 }: {
  width: number; height: number; radius: number; smoothing?: number; offset: number; shift?: number;
}): string {
  if (width <= 0 || height <= 0) return "";
  const cacheKey = `${width}x${height}:${radius}:${smoothing}:${offset}:${shift}`;
  const hit = offsetPathCache.get(cacheKey);
  if (hit !== undefined) return hit;
  const pts = appleCornerPoints(width, height, radius, smoothing), n = pts.length;
  const result = `M${pts.map((p, i) => {
    const a = pts[(i + n - 1) % n], b = pts[(i + 1) % n], tx = b[0] - a[0], ty = b[1] - a[1], len = Math.hypot(tx, ty) || 1;
    return `${(p[0] + (ty / len) * offset + shift).toFixed(3)} ${(p[1] + (-tx / len) * offset + shift).toFixed(3)}`;
  }).join("L")}Z`;
  offsetPathCache.set(cacheKey, result);
  return result;
}

export const pathMask = (d: string, w: number, h: number) =>
  `url("data:image/svg+xml,${encodeURIComponent(`<svg xmlns="http://www.w3.org/2000/svg" width="${w}" height="${h}" viewBox="0 0 ${w} ${h}"><path d="${d}"/></svg>`)}")`;

export const maskStyle = (mask: string | undefined): CSSProperties | undefined =>
  mask ? { maskImage: mask, WebkitMaskImage: mask, maskSize: "100% 100%", WebkitMaskSize: "100% 100%", maskRepeat: "no-repeat", WebkitMaskRepeat: "no-repeat", borderRadius: 0 } : undefined;

function setMask(el: HTMLElement, mask: string) {
  for (const prefix of ["", "-webkit-"]) {
    el.style.setProperty(`${prefix}mask-image`, mask || null);
    el.style.setProperty(`${prefix}mask-size`, mask ? "100% 100%" : null);
    el.style.setProperty(`${prefix}mask-repeat`, mask ? "no-repeat" : null);
  }
}

const maskCache = new LruMap<string, string>(256);
function cachedCornerMask(width: number, height: number, radius: number, smoothing: number): string {
  const key = `${width}x${height}:${radius}:${smoothing}`;
  let mask = maskCache.get(key);
  if (mask === undefined) maskCache.set(key, (mask = pathMask(appleCornerPath({ width, height, radius, smoothing }), width, height)));
  return mask;
}

const RESIZE_SETTLE_MS = 80;

export function useSmoothCorners(ref: RefObject<HTMLElement | null>, selector: string, radius: number, smoothing = 60, active = true) {
  useLayoutEffect(() => {
    const root = ref.current;
    if (!active || !root || supportsNativeSuperellipse() || typeof ResizeObserver === "undefined" || typeof MutationObserver === "undefined") return;
    const unobserveByEl = new Map<HTMLElement, () => void>();
    const applied = new WeakMap<HTMLElement, string>();
    const dirtyResize = new Set<HTMLElement>();
    const pendingAdded = new Set<HTMLElement>();
    let hadRemovals = false;
    let scanRaf = 0;
    let resizeTimer = 0;

    const applyBatch = (els: Iterable<HTMLElement>) => {
      const updates: [HTMLElement, string][] = [];
      for (const el of els) {
        if (!el.isConnected) continue;
        const w = el.offsetWidth, h = el.offsetHeight;
        if (!w || !h) continue;
        const sizeKey = `${w}x${h}`;
        if (applied.get(el) === sizeKey) continue;
        applied.set(el, sizeKey);
        updates.push([el, cachedCornerMask(w, h, radius, smoothing)]);
      }
      for (const [el, mask] of updates) setMask(el, mask);
    };

    const flushResizes = () => {
      resizeTimer = 0;
      if (!dirtyResize.size) return;
      const batch = [...dirtyResize];
      dirtyResize.clear();
      applyBatch(batch);
    };

    const onResize = (el: HTMLElement) => {
      dirtyResize.add(el);
      if (resizeTimer) window.clearTimeout(resizeTimer);
      resizeTimer = window.setTimeout(flushResizes, RESIZE_SETTLE_MS);
    };

    const track = (el: HTMLElement, added: HTMLElement[]) => {
      if (unobserveByEl.has(el)) return;
      unobserveByEl.set(el, observeResize(el, () => onResize(el)));
      added.push(el);
    };

    const initialAdded: HTMLElement[] = [];
    root.querySelectorAll<HTMLElement>(selector).forEach((el) => track(el, initialAdded));
    if (initialAdded.length) applyBatch(initialAdded);

    const flushMutations = () => {
      scanRaf = 0;
      if (hadRemovals) {
        hadRemovals = false;
        for (const [el, unobserve] of unobserveByEl) {
          if (!el.isConnected) {
            unobserve();
            unobserveByEl.delete(el);
            applied.delete(el);
            dirtyResize.delete(el);
          }
        }
      }
      if (pendingAdded.size) {
        const added: HTMLElement[] = [];
        for (const node of pendingAdded) {
          if (!node.isConnected) continue;
          if (node.matches(selector)) track(node, added);
          node.querySelectorAll<HTMLElement>(selector).forEach((el) => track(el, added));
        }
        pendingAdded.clear();
        if (added.length) applyBatch(added);
      }
    };

    const mo = new MutationObserver((records) => {
      let interesting = false;
      for (const rec of records) {
        if (rec.removedNodes.length) { hadRemovals = true; interesting = true; }
        for (const node of rec.addedNodes) {
          if (node.nodeType === 1) { pendingAdded.add(node as HTMLElement); interesting = true; }
        }
      }
      if (interesting && !scanRaf) scanRaf = requestAnimationFrame(flushMutations);
    });
    mo.observe(root, { childList: true, subtree: true });

    return () => {
      cancelAnimationFrame(scanRaf);
      if (resizeTimer) window.clearTimeout(resizeTimer);
      mo.disconnect();
      for (const [el, unobserve] of unobserveByEl) { unobserve(); setMask(el, ""); }
      unobserveByEl.clear();
      dirtyResize.clear();
      pendingAdded.clear();
    };
  }, [ref, selector, radius, smoothing, active]);
}

const EMPTY_STROKE = () => "";
const INACTIVE_CORNERS = {
  active: false, width: 0, height: 0,
  clipPath: undefined as string | undefined, mask: undefined as string | undefined,
  strokePath: EMPTY_STROKE as (inset: number) => string,
};

export function useAppleCorners(ref: RefObject<HTMLElement | null>, radius: number, smoothing = 60, enabled = true) {
  const [size, setSize] = useState<{ w: number; h: number }>({ w: 0, h: 0 });
  useLayoutEffect(() => {
    const el = enabled ? ref.current : null;
    if (!el) return;
    let settleTimer = 0;
    let hasMeasured = false;
    const measure = () => {
      const w = el.offsetWidth, h = el.offsetHeight;
      if (w > 0 && h > 0) hasMeasured = true;
      setSize((prev) => (prev.w === w && prev.h === h ? prev : { w, h }));
    };
    const schedule = () => {
      if (!hasMeasured) { measure(); return; }
      if (settleTimer) window.clearTimeout(settleTimer);
      settleTimer = window.setTimeout(() => { settleTimer = 0; measure(); }, RESIZE_SETTLE_MS);
    };
    measure();
    const unobserve = observeResize(el, schedule);
    return () => { if (settleTimer) window.clearTimeout(settleTimer); unobserve(); };
  }, [ref, enabled]);

  const active = enabled && size.w > 0 && size.h > 0;
  return useMemo(() => {
    if (!active) return INACTIVE_CORNERS;
    const d = appleCornerPath({ width: size.w, height: size.h, radius, smoothing });
    return {
      active: true, width: size.w, height: size.h,
      clipPath: d ? `path("${d}")` : undefined,
      mask: cachedCornerMask(size.w, size.h, radius, smoothing),
      strokePath: (inset: number) => appleCornerPath({ width: size.w, height: size.h, radius, smoothing, inset }),
    };
  }, [active, size.w, size.h, radius, smoothing]);
}
