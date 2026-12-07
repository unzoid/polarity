import { useCallback, useEffect, useLayoutEffect, useRef, useState, type RefObject } from "react";
import { observeResize, SCROLLER_SELECTOR } from "./viewport";

type Range = { start: number; end: number };

function nextRange(prev: Range, start: number, end: number, count: number): Range {
  if (prev.start === start && prev.end === end) return prev;
  if (start > 0 && end < count && Math.abs(prev.start - start) < 2 && Math.abs(prev.end - end) < 2) return prev;
  return { start, end };
}

function initialRange(active: boolean, count: number, initIndex: number, overscan: number): Range {
  if (!active) return { start: 0, end: count };
  const clamped = Math.max(0, Math.min(count - 1, initIndex));
  return { start: Math.max(0, clamped - overscan), end: Math.min(count, Math.max(clamped + overscan + 8, overscan * 2 + 8)) };
}

function useSyncedRange(active: boolean, count: number, initIndex: number, overscan: number) {
  const [range, setRange] = useState(() => initialRange(active, count, initIndex, overscan));
  const prevCount = useRef(count);
  if (prevCount.current !== count) {
    prevCount.current = count;
    const next = initialRange(active, count, initIndex, overscan);
    if (range.start !== next.start || range.end !== next.end) setRange(next);
  }
  return [range, setRange] as const;
}

export function useHorizontalWindow(
  ref: RefObject<HTMLElement | null>, count: number,
  { initialIndex = 0, estimateWidth = 230, estimateGap = 12, overscan = 6, threshold = 24 }: {
    initialIndex?: number; estimateWidth?: number; estimateGap?: number; overscan?: number; threshold?: number;
  } = {},
) {
  const active = count > threshold;
  const [metrics, setMetrics] = useState({ width: estimateWidth, gap: estimateGap });
  const [range, setRange] = useSyncedRange(active, count, initialIndex, overscan);
  const metricsRef = useRef(metrics);
  metricsRef.current = metrics;

  const updateRange = useCallback(() => {
    const el = active ? ref.current : null;
    if (!el) return;
    const stride = Math.max(1, metricsRef.current.width + metricsRef.current.gap);
    const visStart = Math.floor(el.scrollLeft / stride), visCount = Math.ceil((el.clientWidth || 900) / stride);
    setRange((prev) => nextRange(prev, Math.max(0, visStart - overscan), Math.min(count, visStart + visCount + overscan), count));
  }, [active, count, overscan, ref, setRange]);

  useLayoutEffect(() => {
    const el = active ? ref.current : null;
    if (!el) return;
    const sample = el.querySelector<HTMLElement>(":scope > :not([data-spacer])");
    if (sample) {
      const w = sample.offsetWidth, cs = getComputedStyle(el), g = parseFloat(cs.columnGap || cs.gap) || estimateGap;
      if (w > 0 && (Math.abs(w - metricsRef.current.width) > 1 || Math.abs(g - metricsRef.current.gap) > 0.5)) {
        metricsRef.current = { width: w, gap: g };
        setMetrics({ width: w, gap: g });
      }
    }
    updateRange();
  }, [active, estimateGap, ref, updateRange]);

  const rafRef = useRef(0);
  const onScroll = useCallback(() => {
    if (!active || rafRef.current) return;
    rafRef.current = requestAnimationFrame(() => { rafRef.current = 0; updateRange(); });
  }, [active, updateRange]);
  useEffect(() => {
    if (!active) return;
    const el = ref.current;
    if (!el) return;
    return observeResize(el, onScroll);
  }, [active, onScroll, ref]);
  useEffect(() => () => cancelAnimationFrame(rafRef.current), []);

  if (!active) return { active: false, start: 0, end: count, leadPx: 0, trailPx: 0, onScroll };
  const stride = metrics.width + metrics.gap, start = Math.min(range.start, count), end = Math.min(range.end, count);
  return {
    active: true, start, end, onScroll,
    leadPx: start > 0 ? Math.max(0, Math.round(start * stride - metrics.gap)) : 0,
    trailPx: end < count ? Math.max(0, Math.round((count - end) * stride - metrics.gap)) : 0,
  };
}

export function useVerticalWindow(
  listRef: RefObject<HTMLElement | null>, count: number,
  { estimateRowHeight = 132, estimateGap = 0, overscan = 8, threshold = 24 }: {
    estimateRowHeight?: number; estimateGap?: number; overscan?: number; threshold?: number;
  } = {},
) {
  const active = count > threshold;
  const [metrics, setMetrics] = useState({ rowH: estimateRowHeight, gap: estimateGap });
  const metricsRef = useRef(metrics);
  metricsRef.current = metrics;
  const [range, setRange] = useSyncedRange(active, count, 0, overscan);

  useEffect(() => {
    const list = active ? listRef.current : null, scroller = list?.closest<HTMLElement>(SCROLLER_SELECTOR);
    if (!list || !scroller) return;
    const measure = () => {
      const rows = list.querySelectorAll<HTMLElement>(":scope > :not([data-spacer])");
      const cs = getComputedStyle(list);
      const parsedGap = parseFloat(cs.rowGap || cs.gap);
      const gap = Number.isFinite(parsedGap) ? parsedGap : estimateGap;
      let rowH = metricsRef.current.rowH;
      if (rows.length >= 4) {
        const n = Math.min(rows.length, 10);
        let sum = 0;
        for (let i = 0; i < n; i++) sum += rows[i].offsetHeight;
        if (sum / n > 40) rowH = sum / n;
      }
      if (Math.abs(rowH - metricsRef.current.rowH) > 0.5 || Math.abs(gap - metricsRef.current.gap) > 0.5) {
        metricsRef.current = { rowH, gap };
        setMetrics({ rowH, gap });
      }
    };
    measure();

    let raf = 0;
    const compute = () => {
      raf = 0;
      const relTop = Math.max(0, scroller.scrollTop - (list.getBoundingClientRect().top - scroller.getBoundingClientRect().top + scroller.scrollTop));
      const stride = Math.max(40, metricsRef.current.rowH + metricsRef.current.gap);
      const visStart = Math.floor(relTop / stride), visCount = Math.ceil((scroller.clientHeight || 800) / stride);
      setRange((prev) => nextRange(prev, Math.max(0, visStart - overscan), Math.min(count, visStart + visCount + overscan), count));
    };
    compute();
    const onScroll = () => { if (!raf) raf = requestAnimationFrame(compute); };
    const onResize = () => { measure(); onScroll(); };
    scroller.addEventListener("scroll", onScroll, { passive: true });
    const unobserve = observeResize(scroller, onResize);
    return () => { cancelAnimationFrame(raf); scroller.removeEventListener("scroll", onScroll); unobserve(); };
  }, [active, count, estimateGap, listRef, overscan, setRange]);

  if (!active) return { active: false, start: 0, end: count, topPx: 0, bottomPx: 0 };
  const stride = metrics.rowH + metrics.gap, start = Math.min(range.start, count), end = Math.min(range.end, count);
  return {
    active: true, start, end,
    topPx: start > 0 ? Math.max(0, Math.round(start * stride - metrics.gap)) : 0,
    bottomPx: end < count ? Math.max(0, Math.round((count - end) * stride - metrics.gap)) : 0,
  };
}
