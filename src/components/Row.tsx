import { memo, useCallback, useEffect, useLayoutEffect, useRef, useState, type ReactNode } from "react";
import { useT } from "../lib/i18n";
import { prefersReducedMotion, useOffscreenMark, useTogether } from "../lib/ui";
import { EdgeBlur } from "./EdgeBlur";
import { ChevronLeft, ChevronRight } from "./icons";
import { useScrollEdges } from "./shared/browseHome";

const TOUCH_EVENTS = ["wheel", "pointerdown", "touchstart", "keydown", "focusin"] as const;

export const Row = memo(function Row({ title, onOpen, action, shape = "poster", order, loading = false, placed = false, children }: {
  title?: string; onOpen?: () => void; action?: ReactNode; shape?: "poster" | "landscape" | "episode";
  order?: string; loading?: boolean; placed?: boolean; children: ReactNode;
}) {
  const t = useT();
  const scroller = useRef<HTMLDivElement>(null);
  const section = useRef<HTMLElement>(null);
  useOffscreenMark(section, loading);
  const together = useTogether();
  const { edges, onScroll } = useScrollEdges(scroller, 3.99, false);
  // Paddles are invisible until the shelf is hovered or holds keyboard focus; keep their EdgeBlur layers unmounted while idle.
  const [engaged, setEngaged] = useState(false);
  const engage = useCallback(() => setEngaged(true), []);
  const touched = useRef(false);
  const mounted = useRef(false);

  useLayoutEffect(() => {
    if (!mounted.current) { mounted.current = true; return; }
    if (placed || touched.current) return;
    const el = scroller.current;
    if (el && el.scrollLeft !== 0) el.scrollLeft = 0;
  }, [children, placed]);

  const shownOrder = useRef(order);
  useLayoutEffect(() => {
    const el = scroller.current;
    if (shownOrder.current === order) return;
    shownOrder.current = order;
    if (!el) return;
    const focused = document.activeElement;
    if (focused instanceof HTMLElement && el.contains(focused)) return focused.scrollIntoView({ block: "nearest", inline: "nearest" });
    touched.current = false;
    el.scrollLeft = 0;
  }, [order]);

  useEffect(() => {
    const el = scroller.current;
    if (!el) return;
    const touch = () => (touched.current = true);
    for (const e of TOUCH_EVENTS) el.addEventListener(e, touch, { passive: true });
    return () => { for (const e of TOUCH_EVENTS) el.removeEventListener(e, touch); };
  }, []);

  const page = useCallback((dir: 1 | -1) => {
    const el = scroller.current;
    touched.current = true;
    if (!el) return;
    const style = getComputedStyle(el);
    const gap = parseFloat(style.columnGap) || 0;
    const cardW = (el.firstElementChild as HTMLElement | null)?.offsetWidth ?? 0;
    const stride = cardW > 0 ? cardW + gap : 0;
    const inner = el.clientWidth - (parseFloat(style.paddingLeft) || 0) - (parseFloat(style.paddingRight) || 0);
    const behavior = prefersReducedMotion() ? "auto" : "smooth";
    if (stride > 0 && inner > 0) {
      const perPage = Math.max(1, Math.floor((inner + gap) / stride));
      const base = dir > 0 ? Math.floor(el.scrollLeft / stride + 0.05) : Math.ceil(el.scrollLeft / stride - 0.05);
      el.scrollTo({ left: Math.max(0, Math.min(Math.max(0, el.scrollWidth - el.clientWidth), (base + dir * perPage) * stride)), behavior });
    } else {
      el.scrollBy({ left: dir * el.clientWidth * 0.85, behavior });
    }
  }, []);

  return (
    <section className="row" data-shape={shape} ref={section}>
      {(title || action) && (
        <header className="row-header">
          {title && (
            <h2 className="t-title2 row-title" title={onOpen ? undefined : title}>
              {onOpen ? (
                <button className="row-title-link" onClick={onOpen} title={t("browse.seeAllTitle", { title })}>
                  <span className="row-title-text">{title}</span>
                  <ChevronRight className="row-title-chevron" size={20} strokeWidth={2.5} aria-hidden />
                </button>
              ) : title}
            </h2>
          )}
          {action}
        </header>
      )}
      <div
        className="row-viewport"
        data-start={edges.start}
        data-end={edges.end}
        onPointerEnter={engaged ? undefined : engage}
        onFocus={engaged ? undefined : engage}
        onKeyDown={engaged ? undefined : engage}
        {...together}
      >
        <RowPaddle dir="prev" visible={!edges.start} engaged={engaged} onPage={page} />
        <div className="row-scroller" ref={scroller} onScroll={onScroll}>{children}</div>
        <RowPaddle dir="next" visible={!edges.end} engaged={engaged} onPage={page} />
      </div>
    </section>
  );
});

export const RowPaddle = memo(function RowPaddle({
  dir,
  visible,
  engaged = true,
  onPage,
}: {
  dir: "prev" | "next";
  visible?: boolean;
  /** False while the shelf hasn't been hovered or focused yet: skips mounting EdgeBlur compositor layers on idle rows. */
  engaged?: boolean;
  onPage: (dir: 1 | -1) => void;
}) {
  const t = useT();
  const prev = dir === "prev";
  const handlePointerDown = useCallback((e: React.PointerEvent<HTMLButtonElement>) => e.preventDefault(), []);
  const handleClick = useCallback(() => onPage(prev ? -1 : 1), [onPage, prev]);
  return (
    <button
      className="row-paddle"
      data-dir={dir}
      data-visible={visible}
      onPointerDown={handlePointerDown}
      onClick={handleClick}
      aria-label={prev ? t("browse.scrollLeft") : t("browse.scrollRight")}
      tabIndex={-1}
    >
      {visible !== false && engaged && <EdgeBlur edge={prev ? "left" : "right"} layers={4} step={1.4} curve={1.6} strength={0.85} />}
      {prev ? <ChevronLeft size={22} /> : <ChevronRight size={22} />}
    </button>
  );
});
