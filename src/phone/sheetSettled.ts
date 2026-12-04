import { createContext, useContext, useEffect, useRef, useState, type RefObject } from "react";

/**
 * Whether a title sheet has finished coming in (TitleSheet.tsx). Until then a title builds only what shows at its
 * top; the tab's content (episodes, More Like This: most of the page) comes after. Laid out together, an iPhone's
 * web view took ~90 ms over the page, mid-motion, and held every animation on screen for those frames.
 */
export const SheetSettled = createContext(true);

export const useSheetSettled = () => useContext(SheetSettled);

/**
 * Virtualizes a vertical `<ol>` inside the phone title sheet's `.ps-scroll` container when `count > threshold`.
 * Targets `.ps-scroll` directly (unlike `lib/ui/windowing.ts` which matches `.ps-content`, the non-scrolling wrapper),
 * calibrating average row height once and updating only on `rAF` scroll frames.
 */
export function useSheetVerticalWindow(
  listRef: RefObject<HTMLElement | null>,
  count: number,
  {
    estimateRowHeight = 148,
    overscan = 6,
    threshold = 24,
  }: {
    estimateRowHeight?: number;
    overscan?: number;
    threshold?: number;
  } = {},
) {
  const active = count > threshold;
  const rowHRef = useRef(estimateRowHeight);
  const [range, setRange] = useState(() =>
    active ? { start: 0, end: Math.min(count, overscan * 2 + 8) } : { start: 0, end: count },
  );

  const [prevCount, setPrevCount] = useState(count);
  if (prevCount !== count) {
    setPrevCount(count);
    const nextEnd = active ? Math.min(count, overscan * 2 + 8) : count;
    if (range.start !== 0 || range.end !== nextEnd) setRange({ start: 0, end: nextEnd });
  }

  useEffect(() => {
    if (!active) return;
    const list = listRef.current;
    if (!list) return;
    const scroller = list.closest<HTMLElement>(".ps-scroll, .ph-scroll, .scroll");
    if (!scroller) return;

    const rows = list.querySelectorAll<HTMLElement>(":scope > :not([data-spacer])");
    if (rows.length >= 4) {
      let sum = 0;
      const n = Math.min(rows.length, 10);
      for (let i = 0; i < n; i++) sum += rows[i].offsetHeight;
      const cs = getComputedStyle(list);
      const gap = parseFloat(cs.rowGap || cs.gap) || 0;
      const avg = sum / n + gap;
      if (avg > 40) rowHRef.current = avg;
    }

    let raf = 0;
    const compute = () => {
      raf = 0;
      const listRect = list.getBoundingClientRect();
      const scRect = scroller.getBoundingClientRect();
      const listTopInScroll = listRect.top - scRect.top + scroller.scrollTop;
      const relTop = Math.max(0, scroller.scrollTop - listTopInScroll);
      const rowH = Math.max(40, rowHRef.current);
      const visStart = Math.floor(relTop / rowH);
      const visCount = Math.ceil((scroller.clientHeight || 800) / rowH);
      const nextStart = Math.max(0, visStart - overscan);
      const nextEnd = Math.min(count, visStart + visCount + overscan);
      setRange((prev) => {
        if (prev.start === nextStart && prev.end === nextEnd) return prev;
        if (
          nextStart > 0 &&
          nextEnd < count &&
          Math.abs(prev.start - nextStart) < 2 &&
          Math.abs(prev.end - nextEnd) < 2
        ) {
          return prev;
        }
        return { start: nextStart, end: nextEnd };
      });
    };

    compute();
    const onScroll = () => {
      if (!raf) raf = requestAnimationFrame(compute);
    };
    scroller.addEventListener("scroll", onScroll, { passive: true });
    const ro = new ResizeObserver(onScroll);
    ro.observe(scroller);
    return () => {
      cancelAnimationFrame(raf);
      scroller.removeEventListener("scroll", onScroll);
      ro.disconnect();
    };
  }, [active, count, listRef, overscan]);

  if (!active) {
    return { active: false, start: 0, end: count, topPx: 0, bottomPx: 0 };
  }
  const rowH = rowHRef.current;
  const start = Math.min(range.start, count);
  const end = Math.min(range.end, count);
  return {
    active: true,
    start,
    end,
    topPx: Math.round(start * rowH),
    bottomPx: Math.round((count - end) * rowH),
  };
}
