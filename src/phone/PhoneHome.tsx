import { memo, useEffect, useRef, type CSSProperties } from "react";
import logo from "../assets/polarity-white.png";
import { ContinueRow } from "../components/ContinueRow";
import { useIntent } from "../components/PosterCard";
import { HeroBrand, HeroPlayMyList, HeroSlideArt, HomeChips, SurfaceHomeRows, useHeroCarousel, useHomeController, type HomeView } from "../components/shared/browseHome";
import { useNavigation } from "../lib/router";
import type { MetaPreview } from "../lib/types";
import { TabHeader } from "./Header";
import { Row } from "./Rows";
import { categories } from "./store";
import { TintLayers } from "./TintLayers";

export type { HomeView };

const BLOCKER = ".ps-layer, .sheet, .ph-pushed, .ph-list-overlay, .ph-sources-overlay, .player-layer";

export const PhoneHome = memo(function PhoneHome({ view, onView }: { view: HomeView; onView: (v: HomeView) => void }) {
  const scroller = useRef<HTMLDivElement>(null);
  const { items, typed, featured, setShown, rows, tint, tintStyle, settings, addonRows, heroKey } = useHomeController(view, { requireBackdrop: false, alternatingShapes: false });

  return (
    <div className="ph-tab-page ph-home">
      <TabHeader scroller={scroller} tint={tintStyle} lead={<img className="ph-wordmark" src={logo} alt="Polarity" draggable={false} />}>
        {view.kind !== "all" && <span className="ph-head-sub">{view.kind === "type" ? (view.type === "movie" ? "Movies" : "Shows") : view.genre}</span>}
      </TabHeader>
      <div className="ph-scroll" ref={scroller}>
        <TintLayers tint={tint} />
        <HomeChips view={view} onView={onView} prefix="ph" onCategories={(scope) => categories.set(scope)} />
        {featured.length ? <Carousel key={heroKey} items={featured} onShown={setShown} /> : items === undefined ? <div className="ph-carousel"><div className="ph-hero ph-skeleton" aria-hidden /></div> : null}
        <SurfaceHomeRows
          prefix="ph"
          RowComp={Row}
          continueRow={<ContinueRow />}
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

export function Carousel({ items, onShown, wide, kicker }: { items: MetaPreview[]; onShown: (i: number) => void; wide?: boolean; kicker?: (index: number) => string | undefined }) {
  const card = useRef<HTMLDivElement>(null);
  const touching = useRef(false);
  const { index, prev, dir, go } = useHeroCarousel(items, onShown, card, touching, { pageSelector: ".ph-tab", blockerSelector: BLOCKER, ms: 8000 });

  useEffect(() => {
    const el = card.current;
    if (!el || items.length < 2) return;
    let touchId: number | null = null, x0 = 0, y0 = 0, dx = 0, lastX = 0, lastT = 0, vx = 0, moveBound = false, dragWidth = 360;
    let state: "idle" | "maybe" | "drag" = "idle";
    let dragArts: NodeListOf<HTMLElement> | null = null;
    const setArtShift = (v: number | null) => {
      const val = v === null ? "" : `${v.toFixed(1)}px 0`;
      for (const art of dragArts ?? el.querySelectorAll<HTMLElement>(".ph-hero-art")) art.style.translate = val;
    };
    const findTouch = (list: TouchList) => (touchId === null ? null : Array.from(list).find((t) => t.identifier === touchId) ?? null);
    const setMove = (on: boolean) => {
      if (moveBound === on) return;
      moveBound = on;
      if (on) el.addEventListener("touchmove", move, { passive: false });
      else el.removeEventListener("touchmove", move);
    };
    const start = (e: TouchEvent) => {
      touching.current = true;
      if (e.touches.length !== 1) {
        if (state === "drag") { delete el.dataset.dragging; setArtShift(null); }
        touchId = null; state = "idle"; setMove(false); return;
      }
      setMove(false);
      const t = e.touches[0];
      touchId = t.identifier; x0 = lastX = t.clientX; y0 = t.clientY; lastT = performance.now(); dx = vx = 0; state = "maybe";
      setMove(true);
    };
    const move = (e: TouchEvent) => {
      if (state === "idle" || e.touches.length !== 1) return;
      const t = findTouch(e.touches);
      if (!t) return;
      const mx = t.clientX - x0, my = t.clientY - y0;
      if (state === "maybe") {
        if (Math.abs(my) > 10 && Math.abs(my) > Math.abs(mx)) { state = "idle"; touchId = null; setMove(false); return; }
        if (Math.abs(mx) < 10) return;
        state = "drag"; dragWidth = el.offsetWidth || 360; dragArts = el.querySelectorAll<HTMLElement>(".ph-hero-art"); el.dataset.dragging = "";
      }
      e.preventDefault();
      const now = performance.now(), dt = now - lastT;
      if (dt > 0) { const inst = (t.clientX - lastX) / dt; vx = vx === 0 ? inst : inst * 0.65 + vx * 0.35; lastX = t.clientX; lastT = now; }
      dx = mx;
      setArtShift((mx * dragWidth * 0.35) / (dragWidth + 0.35 * Math.abs(mx)));
    };
    const end = (e: TouchEvent) => {
      if (touchId !== null && findTouch(e.touches)) return;
      setMove(false); touching.current = false; touchId = null;
      if (state === "drag") {
        delete el.dataset.dragging; setArtShift(null); dragArts = null;
        const stale = performance.now() - lastT > 80, speed = stale ? 0 : Math.abs(vx);
        const reversed = !stale && vx !== 0 && Math.sign(vx) !== Math.sign(dx) && speed > 0.11;
        if (!reversed && (Math.abs(dx) > 48 || (Math.abs(dx) > 16 && speed > 0.11))) go(dx < 0 ? 1 : -1);
      }
      state = "idle";
    };
    el.addEventListener("touchstart", start, { passive: true });
    el.addEventListener("touchend", end, { passive: true });
    el.addEventListener("touchcancel", end, { passive: true });
    return () => { setMove(false); el.removeEventListener("touchstart", start); el.removeEventListener("touchend", end); el.removeEventListener("touchcancel", end); };
  }, [items.length, go]);

  const item = items[index];
  const { navigate } = useNavigation();
  const intent = useIntent(item);
  const open = () => navigate({ name: "detail", type: item.type, id: item.id, preview: item });
  const kText = kicker?.(index);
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
        onClick={(e) => e.currentTarget.contains(e.target as Node) && open()}
        onKeyDown={(e) => { if (e.key === "Enter") open(); if (e.key === "ArrowRight") go(1); if (e.key === "ArrowLeft") go(-1); }}
        style={{ "--dir": dir } as CSSProperties}
        {...intent}
      >
        <div className="ph-hero-window">
          <HeroSlideArt className="ph-hero-art" key={`${index}:${item.id}`} item={item} entering={prev >= 0} />
          {prev >= 0 && items[prev] && <HeroSlideArt className="ph-hero-art" key={`${prev}:${items[prev].id}`} item={items[prev]} under />}
        </div>
        <div className="ph-hero-shade" aria-hidden />
        <div className="ph-hero-body" key={item.id}>
          {kText && <span className="ph-hero-kicker">{kText}</span>}
          <HeroBrand logo={item.logo} name={item.name} logoClass="ph-hero-logo" nameClass="ph-hero-name" />
          <p className="ph-hero-tags">
            <b>{item.type === "series" ? "Show" : "Movie"}</b>
            {(item.genres ?? []).slice(0, 3).map((t) => <span key={t}><i aria-hidden>✦</i>{t}</span>)}
          </p>
          {wide && item.description && <p className="ph-hero-desc">{item.description}</p>}
          <HeroPlayMyList item={item} prefix="ph" />
        </div>
      </div>
    </div>
  );
}
