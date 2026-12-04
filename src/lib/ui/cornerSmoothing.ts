import { useLayoutEffect, useState, type CSSProperties, type RefObject } from "react";
import { LruMap } from "../lru";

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

export function appleCornerPath({ width, height, radius, smoothing = 60, inset = 0 }: {
  width: number; height: number; radius: number; smoothing?: number; inset?: number;
}): string {
  const w = Math.max(0, width - inset * 2), h = Math.max(0, height - inset * 2);
  if (!w || !h) return "";
  const o = inset, { r, p, a, b, c, d, arc } = cornerParams(Math.max(0, radius - inset), smoothing, Math.min(w, h) / 2);
  const f = (n: number) => +n.toFixed(3);
  if (!r) return `M${o} ${o}H${f(o + w)}V${f(o + h)}H${o}Z`;
  return (
    `M${f(o + w - p)} ${o}` +
    `c${f(a)} 0 ${f(a + b)} 0 ${f(a + b + c)} ${f(d)}a${f(r)} ${f(r)} 0 0 1 ${f(arc)} ${f(arc)}c${f(d)} ${f(c)} ${f(d)} ${f(b + c)} ${f(d)} ${f(a + b + c)}` +
    `L${f(o + w)} ${f(o + h - p)}` +
    `c0 ${f(a)} 0 ${f(a + b)} ${f(-d)} ${f(a + b + c)}a${f(r)} ${f(r)} 0 0 1 ${f(-arc)} ${f(arc)}c${f(-c)} ${f(d)} ${f(-(b + c))} ${f(d)} ${f(-(a + b + c))} ${f(d)}` +
    `L${f(o + p)} ${f(o + h)}` +
    `c${f(-a)} 0 ${f(-(a + b))} 0 ${f(-(a + b + c))} ${f(-d)}a${f(r)} ${f(r)} 0 0 1 ${f(-arc)} ${f(-arc)}c${f(-d)} ${f(-c)} ${f(-d)} ${f(-(b + c))} ${f(-d)} ${f(-(a + b + c))}` +
    `L${o} ${f(o + p)}` +
    `c0 ${f(-a)} 0 ${f(-(a + b))} ${f(d)} ${f(-(a + b + c))}a${f(r)} ${f(r)} 0 0 1 ${f(arc)} ${f(-arc)}c${f(c)} ${f(-d)} ${f(b + c)} ${f(-d)} ${f(a + b + c)} ${f(-d)}Z`
  );
}

export function appleCornerOffsetPath({ width, height, radius, smoothing = 60, offset, shift = 0 }: {
  width: number; height: number; radius: number; smoothing?: number; offset: number; shift?: number;
}): string {
  if (width <= 0 || height <= 0) return "";
  const pts = appleCornerPoints(width, height, radius, smoothing), n = pts.length;
  return `M${pts.map((p, i) => {
    const a = pts[(i + n - 1) % n], b = pts[(i + 1) % n], tx = b[0] - a[0], ty = b[1] - a[1], len = Math.hypot(tx, ty) || 1;
    return `${(p[0] + (ty / len) * offset + shift).toFixed(3)} ${(p[1] + (-tx / len) * offset + shift).toFixed(3)}`;
  }).join("L")}Z`;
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

export function useSmoothCorners(ref: RefObject<HTMLElement | null>, selector: string, radius: number, smoothing = 60, active = true) {
  useLayoutEffect(() => {
    const root = ref.current;
    if (!active || !root || typeof ResizeObserver === "undefined" || typeof MutationObserver === "undefined") return;
    const seen = new Set<HTMLElement>(), applied = new WeakMap<HTMLElement, string>();
    let scanRaf = 0;

    const applyBatch = (els: Iterable<HTMLElement>) => {
      const updates: [HTMLElement, string][] = [];
      for (const el of els) {
        const w = el.offsetWidth, h = el.offsetHeight, sizeKey = `${w}x${h}`;
        if (!w || !h || applied.get(el) === sizeKey) continue;
        applied.set(el, sizeKey);
        updates.push([el, cachedCornerMask(w, h, radius, smoothing)]);
      }
      for (const [el, mask] of updates) setMask(el, mask);
    };

    const ro = new ResizeObserver((entries) => applyBatch(entries.map((e) => e.target as HTMLElement)));
    const scan = () => {
      for (const el of seen) if (!el.isConnected) { ro.unobserve(el); seen.delete(el); applied.delete(el); }
      const added: HTMLElement[] = [];
      root.querySelectorAll<HTMLElement>(selector).forEach((el) => {
        if (seen.has(el)) return;
        seen.add(el); ro.observe(el); added.push(el);
      });
      if (added.length) applyBatch(added);
    };
    const scheduleScan = () => { if (!scanRaf) scanRaf = requestAnimationFrame(() => { scanRaf = 0; scan(); }); };
    scan();
    const mo = new MutationObserver(scheduleScan);
    mo.observe(root, { childList: true, subtree: true });
    return () => { cancelAnimationFrame(scanRaf); mo.disconnect(); ro.disconnect(); seen.forEach((el) => setMask(el, "")); };
  }, [ref, selector, radius, smoothing, active]);
}

export function useAppleCorners(ref: RefObject<HTMLElement | null>, radius: number, smoothing = 60, enabled = true) {
  const [size, setSize] = useState({ w: 0, h: 0 });
  useLayoutEffect(() => {
    const el = enabled ? ref.current : null;
    if (!el) return;
    let raf = 0;
    const measure = () => {
      const w = el.offsetWidth, h = el.offsetHeight;
      setSize((prev) => (prev.w === w && prev.h === h ? prev : { w, h }));
    };
    measure();
    if (typeof ResizeObserver === "undefined") return;
    const ro = new ResizeObserver(() => { if (!raf) raf = requestAnimationFrame(() => { raf = 0; measure(); }); });
    ro.observe(el);
    return () => { cancelAnimationFrame(raf); ro.disconnect(); };
  }, [ref, enabled]);

  const active = enabled && size.w > 0 && size.h > 0;
  const d = active ? appleCornerPath({ width: size.w, height: size.h, radius, smoothing }) : "";
  return {
    active, width: size.w, height: size.h,
    clipPath: d ? `path("${d}")` : undefined,
    mask: active ? cachedCornerMask(size.w, size.h, radius, smoothing) : undefined,
    strokePath: (inset: number) => (active ? appleCornerPath({ width: size.w, height: size.h, radius, smoothing, inset }) : ""),
  };
}
