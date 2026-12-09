import { memo, useCallback, useEffect, useMemo, useRef, useState, type CSSProperties } from "react";
import logo from "../assets/polarity-white.png";
import { ContinueRow } from "../components/ContinueRow";
import { useIntent } from "../components/PosterCard";
import { HeroBrand, HeroPlayMyList, HeroSlideArt, HomeChips, SurfaceHomeRows, useHomeController, type HomeView } from "../components/shared/browseHome";
import { genreLabel } from "../lib/catalog";
import { useT } from "../lib/i18n";
import { useNavigation } from "../lib/router";
import type { MetaPreview } from "../lib/types";
import { heroBackdropUrl, prefersReducedMotion, sizedArt } from "../lib/ui";
import { TabHeader } from "./Header";
import { Row } from "./Rows";
import { categories } from "./store";
import { createTintSource, warmArtTint, type TintSource } from "./tint";
import { TintLayers } from "./TintLayers";

export type { HomeView };

const WORDMARK = <img className="ph-wordmark" src={logo} alt="Polarity" draggable={false} />;
const BLOCKER = ".ps-layer, .sheet, .ph-pushed, .ph-list-overlay, .ph-sources-overlay, .player-layer, .ph-play-pending";
const ADVANCE_MS = 8000;

/**
 * Home: Polarity's wordmark in the bar, a row of chips that scrolls away with the page (Shows, Movies, Categories),
 * the featured titles as tall cards that turn by themselves or under a finger, then the rows. The page glows with
 * the featured art's colour via `tintSource`, so 8s carousel turns re-render ONLY `TintLayers` and `.ph-head-bg`,
 * never Home's rows or Continue Watching.
 */
export const PhoneHome = memo(function PhoneHome({ view, onView, active = true }: { view: HomeView; onView: (v: HomeView) => void; active?: boolean }) {
  const t = useT();
  const scroller = useRef<HTMLDivElement>(null);
  const tintSource = useMemo(() => createTintSource(), []);
  const { items, typed, featured, rows, settings, addonRows, heroKey } = useHomeController(view, { requireBackdrop: false, alternatingShapes: false });

  useEffect(() => {
    if (!featured.length) tintSource.set(undefined);
  }, [featured.length, tintSource]);

  const onCategories = useCallback((scope: "all" | "movie" | "series") => categories.set(scope), []);
  const continueRow = useMemo(() => <ContinueRow />, []);
  const sub = view.kind !== "all" ? (view.kind === "type" ? (view.type === "movie" ? t("nav.movies") : t("browse.shows")) : genreLabel(view.genre, t)) : null;

  return (
    <div className="ph-tab-page ph-home">
      <TabHeader scroller={scroller} tintSource={tintSource} lead={WORDMARK}>
        {sub && <span className="ph-head-sub">{sub}</span>}
      </TabHeader>
      <div className="ph-scroll" ref={scroller}>
        <TintLayers source={tintSource} />
        <HomeChips view={view} onView={onView} prefix="ph" onCategories={onCategories} />
        {featured.length ? (
          <Carousel key={heroKey} items={featured} tintSource={tintSource} active={active} />
        ) : items === undefined ? (
          <div className="ph-carousel">
            <div className="ph-hero ph-skeleton" aria-hidden />
          </div>
        ) : null}
        <SurfaceHomeRows
          prefix="ph"
          RowComp={Row}
          continueRow={continueRow}
          showContinue={view.kind === "all" && (settings?.showContinueWatching ?? true)}
          showAddons={view.kind !== "genre"}
          typed={typed}
          addonRows={addonRows}
          rows={rows}
        />
      </div>
    </div>
  );
});

/**
 * The featured titles in one card: every few seconds (while Home is in view and nobody's touching it) the card turns
 * to the next title, its art easing in over the last one's and its logo, genres and buttons coming up after it. A
 * sideways swipe turns it by hand via Pointer Events (`touch-action: pan-y` keeps vertical scrolling 100% on the
 * compositor with zero non-passive `touchmove` listeners).
 */
export const Carousel = memo(function Carousel({
  items,
  onShown,
  tintSource,
  active = true,
  wide,
  kicker,
}: {
  items: MetaPreview[];
  onShown?: (i: number) => void;
  tintSource?: TintSource;
  active?: boolean;
  /** A section's: the card across the screen (16:10), its words to the left, two lines of what it's about. */
  wide?: boolean;
  /** A line over the title ("#1 in Popular"), for the title at `index`. */
  kicker?: (index: number) => string | undefined;
}) {
  const t = useT();
  const card = useRef<HTMLDivElement>(null);
  const suppressClickUntil = useRef(0);
  const [{ index, prev, dir }, setState] = useState({ index: 0, prev: -1, dir: 1 });
  const safeIndex = Math.min(index, Math.max(0, items.length - 1));
  const item = items[safeIndex];
  const go = useCallback(
    (step: 1 | -1) => setState((s) => ({ index: (s.index + step + items.length) % items.length, prev: s.index, dir: step })),
    [items.length],
  );

  useEffect(() => {
    onShown?.(safeIndex);
    if (tintSource) tintSource.set(item ? sizedArt(item.background ?? item.poster, "w300") : undefined);
  }, [safeIndex, item, onShown, tintSource]);

  // Preload the next title's hero backdrop AND pre-extract its tint so slide turns hit cache synchronously.
  useEffect(() => {
    if (!items.length) return;
    const next = items[(safeIndex + 1) % items.length];
    if (!next) return;
    const url = heroBackdropUrl(next.background ?? next.poster);
    if (url) new Image().src = url;
    void warmArtTint(sizedArt(next.background ?? next.poster, "w300"));
  }, [safeIndex, items]);

  // Turning by itself: paused cleanly when `!active`, resets on every slide turn (including manual swipes).
  const touching = useRef(false);
  useEffect(() => {
    if (!active || items.length < 2 || prefersReducedMotion()) return;
    let timer = 0;
    const schedule = () => {
      timer = window.setTimeout(() => {
        const page = card.current?.closest<HTMLElement>(".ph-tab");
        const onScreen = !page || page.dataset.active === "true";
        const free = !touching.current && !document.hidden && onScreen && !document.querySelector(BLOCKER);
        if (free) go(1);
        else schedule();
      }, ADVANCE_MS);
    };
    schedule();
    return () => window.clearTimeout(timer);
  }, [active, items.length, safeIndex, go]);

  // Pointer Events horizontal swipe (`.ph-hero` has `touch-action: pan-y`, so native vertical scroll never blocks).
  useEffect(() => {
    const el = card.current;
    if (!el || items.length < 2) return;
    let pointerId: number | null = null;
    let x0 = 0;
    let y0 = 0;
    let dx = 0;
    let lastX = 0;
    let lastT = 0;
    let vx = 0;
    let state: "idle" | "maybe" | "drag" = "idle";
    let dragWidth = 360;
    let dragArts: NodeListOf<HTMLElement> | null = null;
    let raf = 0;
    let pendingShift: number | null = null;
    let windowEndBound = false;

    const bindWindowEnd = () => {
      if (windowEndBound) return;
      windowEndBound = true;
      window.addEventListener("pointerup", onEnd, { passive: true });
      window.addEventListener("pointercancel", onEnd, { passive: true });
    };
    const unbindWindowEnd = () => {
      if (!windowEndBound) return;
      windowEndBound = false;
      window.removeEventListener("pointerup", onEnd);
      window.removeEventListener("pointercancel", onEnd);
    };

    const flushShift = () => {
      raf = 0;
      const arts = dragArts ?? el.querySelectorAll<HTMLElement>(".ph-hero-art");
      const val = pendingShift === null ? "" : `${pendingShift.toFixed(1)}px 0`;
      for (const art of arts) art.style.translate = val;
    };
    const scheduleShift = (v: number | null) => {
      pendingShift = v;
      if (v === null) {
        if (raf) {
          cancelAnimationFrame(raf);
          raf = 0;
        }
        flushShift();
        return;
      }
      if (!raf) raf = requestAnimationFrame(flushShift);
    };
    const resetDrag = () => {
      unbindWindowEnd();
      if (raf) {
        cancelAnimationFrame(raf);
        raf = 0;
      }
      if (state === "drag") {
        delete el.dataset.dragging;
        scheduleShift(null);
      }
      if (pointerId !== null && el.hasPointerCapture?.(pointerId)) {
        try {
          el.releasePointerCapture(pointerId);
        } catch {
          // Pointer already released.
        }
      }
      dragArts = null;
      pointerId = null;
      touching.current = false;
      state = "idle";
    };

    const onDown = (e: PointerEvent) => {
      if (e.pointerType === "mouse" && e.button !== 0) return;
      if (pointerId !== null) {
        // Multi-touch: cancel active drag cleanly so a second finger never jumps the art.
        resetDrag();
        return;
      }
      touching.current = true;
      pointerId = e.pointerId;
      x0 = lastX = e.clientX;
      y0 = e.clientY;
      lastT = performance.now();
      dx = 0;
      vx = 0;
      state = "maybe";
      bindWindowEnd();
    };
    const onMove = (e: PointerEvent) => {
      if (state === "idle" || e.pointerId !== pointerId) return;
      const mx = e.clientX - x0;
      const my = e.clientY - y0;
      if (state === "maybe") {
        if (Math.abs(my) > 10 && Math.abs(my) > Math.abs(mx)) {
          resetDrag();
          return;
        }
        if (Math.abs(mx) < 10) return;
        state = "drag";
        dragWidth = el.offsetWidth || 360;
        dragArts = el.querySelectorAll<HTMLElement>(".ph-hero-art");
        el.dataset.dragging = "";
        try {
          el.setPointerCapture(e.pointerId);
        } catch {
          // Synthetic or already-cancelled pointer.
        }
      }
      const now = performance.now();
      const dt = now - lastT;
      if (dt > 0) {
        const inst = (e.clientX - lastX) / dt;
        vx = vx === 0 ? inst : inst * 0.65 + vx * 0.35;
        lastX = e.clientX;
        lastT = now;
      }
      dx = mx;
      const w = dragWidth;
      const damp = (mx * w * 0.35) / (w + 0.35 * Math.abs(mx));
      scheduleShift(damp);
    };
    const onEnd = (e: PointerEvent) => {
      if (e.pointerId !== pointerId) return;
      const wasDrag = state === "drag";
      const finalDx = dx;
      const finalVx = vx;
      const finalT = lastT;
      resetDrag();
      if (wasDrag) {
        suppressClickUntil.current = performance.now() + 300;
        if (e.type === "pointerup") {
          const stale = performance.now() - finalT > 80;
          const speed = stale ? 0 : Math.abs(finalVx);
          const reversed = !stale && finalVx !== 0 && Math.sign(finalVx) !== Math.sign(finalDx) && speed > 0.11;
          if (!reversed && (Math.abs(finalDx) > 48 || (Math.abs(finalDx) > 16 && speed > 0.11))) go(finalDx < 0 ? 1 : -1);
        }
      }
    };

    el.addEventListener("pointerdown", onDown, { passive: true });
    el.addEventListener("pointermove", onMove, { passive: true });
    return () => {
      resetDrag();
      el.removeEventListener("pointerdown", onDown);
      el.removeEventListener("pointermove", onMove);
    };
  }, [items.length, go]);

  const { navigate } = useNavigation();
  const intent = useIntent(item);
  const open = useCallback(() => navigate({ name: "detail", type: item.type, id: item.id, preview: item }), [navigate, item]);
  const kText = kicker?.(safeIndex);

  return (
    <div className="ph-carousel" data-wide={wide || undefined}>
      <div
        ref={card}
        className="ph-hero scheme-dark"
        data-origin="16"
        role="button"
        tabIndex={0}
        aria-label={item.name}
        aria-roledescription="carousel"
        // Only taps on the card: the sources sheet Play opens is portalled, but its clicks still bubble here.
        onClick={(e) => {
          if (performance.now() < suppressClickUntil.current) {
            e.preventDefault();
            e.stopPropagation();
            return;
          }
          if (e.currentTarget.contains(e.target as Node)) open();
        }}
        onKeyDown={(e) => {
          if (e.target !== e.currentTarget) return;
          if (e.key === "Enter") open();
          if (e.key === "ArrowRight") go(1);
          if (e.key === "ArrowLeft") go(-1);
        }}
        style={{ "--dir": dir } as CSSProperties}
        {...intent}
      >
        <div className="ph-hero-window">
          {/* The title coming in, over the one it replaces (first in the tree: the card's picture for the sheet). */}
          <HeroSlideArt className="ph-hero-art" key={`${safeIndex}:${item.id}`} item={item} entering={prev >= 0} />
          {prev >= 0 && items[prev] && <HeroSlideArt className="ph-hero-art" key={`${prev}:${items[prev].id}`} item={items[prev]} under />}
        </div>
        <div className="ph-hero-shade" aria-hidden />
        <div className="ph-hero-body" key={item.id}>
          {kText && <span className="ph-hero-kicker">{kText}</span>}
          <HeroBrand logo={item.logo} name={item.name} logoClass="ph-hero-logo" nameClass="ph-hero-name" />
          <p className="ph-hero-tags">
            <b>{item.type === "series" ? t("browse.show") : t("media.movie")}</b>
            {(item.genres ?? []).slice(0, 3).map((g) => (
              <span key={g}>
                <i aria-hidden>✦</i>
                {genreLabel(g, t)}
              </span>
            ))}
          </p>
          {wide && item.description && <p className="ph-hero-desc">{item.description}</p>}
          <HeroPlayMyList item={item} prefix="ph" />
        </div>
      </div>
    </div>
  );
});
