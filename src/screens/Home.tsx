import "../styles/detail.css";
import { Fragment, useCallback, useEffect, useMemo, useRef, useState, type CSSProperties, type ReactNode } from "react";
import { cardMenu } from "../components/CardMenu";
import { ContinueRow } from "../components/ContinueRow";
import { HeroGlow } from "../components/HeroGlow";
import { ChevronLeft, ChevronRight, Shuffle } from "../components/icons";
import { Img } from "../components/Img";
import { LandscapeCard, PosterCard, useIntent } from "../components/PosterCard";
import { RatingRing } from "../components/RatingRing";
import { ClassicHeroContent, useSurfaceAddonRow, useSurfaceShelfRow } from "../components/shared/browseHome";
import { useMediaQuery } from "../components/shared/browseSection";
import { Shelf } from "../components/title/Shelf";
import { AgeRatingBadge, ScoreRow } from "../components/title/TitleDetails";
import { IconButton } from "../components/ui/Button";
import { Skeleton } from "../components/ui/Skeleton";
import { catalogKey, shelfKey, type AddonCatalog, type Shelf as HomeShelf } from "../lib/catalog";
import { joinFacts, kindFacts } from "../lib/format";
import { preloadImage, useRatings, useSettings } from "../lib/net";
import { useNavigation } from "../lib/router";
import type { MetaPreview } from "../lib/types";
import { heroBackdropUrl, prefersReducedMotion, rubberband, useArtGate, useFormFactor, type Rgb } from "../lib/ui";
import { useHomeFeed, useShelfItems } from "./homeFeed";

export { ContinueRow, useHomeFeed, useShelfItems };

const ADVANCE_MS = 9000, SWIPE_MIN_PX = 12, SWIPE_DISTANCE_PX = 56, SWIPE_VELOCITY = 0.3;

export function Home() {
  const { items, shelves, excludes, settings, addonRows, surpriseMe } = useHomeFeed();
  return (
    <div className="scroll home">
      {items?.length !== 0 && <HeroCarousel items={items} onSurprise={surpriseMe} />}
      <div className="rows home-rows">
        {(settings?.showContinueWatching ?? true) && <ContinueRow />}
        {addonRows.map((c) => <AddonShelf key={catalogKey(c)} catalog={c} />)}
        {shelves.map((shelf, i) => <LazyShelf key={shelfKey(shelf).join("/")} shelf={shelf} eager={i < 2} exclude={excludes[i]} />)}
      </div>
    </div>
  );
}

export function HeroCarousel({ items, index: controlledIndex, setIndex: controlledSetIndex, content, handlers, onSurprise }: {
  items?: MetaPreview[]; index?: number; setIndex?: (i: number | ((i: number) => number)) => void;
  content?: (item: MetaPreview) => ReactNode;
  handlers?: (item: MetaPreview) => { onClick: () => void; onContextMenu: (e: React.MouseEvent<HTMLElement>) => void };
  onSurprise?: () => void;
}) {
  const { navigate } = useNavigation();
  const phone = useFormFactor().form === "phone";
  const ultrawide = useMediaQuery("(min-aspect-ratio: 2/1)");
  const osReduced = useMediaQuery("(prefers-reduced-motion: reduce)");
  const [picked, setPicked] = useState(0);
  const count = items?.length ?? 0;
  const wrap = (n: number) => (count ? ((n % count) + count) % count : 0);
  const index = wrap(controlledIndex ?? picked);
  const setIndex = useCallback(
    (next: number | ((i: number) => number)) => (controlledSetIndex ? controlledSetIndex(next) : setPicked((p) => (typeof next === "function" ? next(wrap(p)) : next))),
    [controlledSetIndex, count], // eslint-disable-line react-hooks/exhaustive-deps
  );

  const [hovered, setHovered] = useState(false), [focused, setFocused] = useState(false);
  const [windowInactive, setWindowInactive] = useState(() => typeof document !== "undefined" && document.hidden);
  useEffect(() => {
    const onVis = () => setWindowInactive(document.hidden), onBlur = () => setWindowInactive(true);
    document.addEventListener("visibilitychange", onVis); window.addEventListener("blur", onBlur); window.addEventListener("focus", onVis);
    return () => { document.removeEventListener("visibilitychange", onVis); window.removeEventListener("blur", onBlur); window.removeEventListener("focus", onVis); };
  }, []);

  const hero = useRef<HTMLDivElement>(null);
  const bgOf = useCallback((u?: string) => heroBackdropUrl(u, phone), [phone]);
  const rawItem = items?.[index];
  const item = useMemo(() => (rawItem ? { ...rawItem, background: bgOf(rawItem.background) } : undefined), [rawItem, bgOf]);
  const gate = useArtGate(item?.background);
  const gateReady = gate["data-art"] === "ready";
  const heroRef = useCallback((node: HTMLDivElement | null) => { hero.current = node; gate.ref(node); }, [gate.ref]);

  const [warmed, setWarmed] = useState<ReadonlySet<number>>(() => new Set([index]));
  useEffect(() => setWarmed((prev) => (prev.has(index) ? prev : new Set(prev).add(index))), [index]);

  const { data: settings } = useSettings();
  const reducedMotion = settings?.reduceMotion === "on" ? true : settings?.reduceMotion === "off" ? false : osReduced || prefersReducedMotion();
  const canRotate = (settings?.heroAutoplay ?? true) && !reducedMotion && count > 1;
  const [nextWarmed, setNextWarmed] = useState(false);
  useEffect(() => setNextWarmed(false), [index]);
  useEffect(() => {
    if (!items || count < 2 || !gateReady) return;
    const nextIdx = (index + 1) % count;
    const t = window.setTimeout(() => {
      preloadImage(bgOf(items[nextIdx]?.background));
      setNextWarmed(true);
      setWarmed((prev) => (prev.has(nextIdx) ? prev : new Set(prev).add(nextIdx)));
    }, 1500);
    return () => window.clearTimeout(t);
  }, [items, index, count, gateReady, bgOf]);

  const swiped = useRef(false);
  const swipeHandlers = useHeroSwipe(count > 1, (dir) => setIndex(wrap(index + dir)), swiped);
  const [scrim, setScrim] = useState<Rgb | null>(null);

  if (!items || !item) return <section className="hero"><Skeleton className="hero-card hero-placeholder" /></section>;

  const h = handlers?.(item) ?? { onClick: () => navigate({ name: "detail", type: item.type, id: item.id, preview: item }), onContextMenu: cardMenu(item).onContextMenu };
  const prevItem = items[wrap(index - 1)], nextItem = items[wrap(index + 1)];
  const pager = (
    <div className="hero-pager">
      <div className="hero-dots" role="tablist" aria-label="Featured">
        {items.map((it, i) => (
          <button key={it.id} role="tab" aria-selected={i === index} aria-label={it.name} className="hero-dot" onClick={() => setIndex(i)}>
            {i === index && canRotate && (
              <span key={index} className="hero-dot-clip">
                <span
                  className="hero-dot-fill" data-paused={(hovered || focused || windowInactive) || undefined} style={{ animationDuration: `${ADVANCE_MS}ms` }}
                  onAnimationEnd={(e) => { if (e.target === e.currentTarget && hero.current?.checkVisibility({ visibilityProperty: true }) !== false) setIndex((p) => (p + 1) % count); }}
                />
              </span>
            )}
          </button>
        ))}
      </div>
    </div>
  );

  return (
    <section className="hero" aria-roledescription="carousel">
      <HeroGlow src={item.background} next={nextWarmed ? bgOf(nextItem?.background) : undefined} area={phone ? "middle" : "whole"} onColor={setScrim} />
      <div className="hero-stage">
        {ultrawide && count > 1 && prevItem && <HeroPeek item={{ ...prevItem, background: bgOf(prevItem.background) }} side="prev" onClick={() => setIndex(wrap(index - 1))} />}
        <div
          className="hero-card" ref={heroRef} data-art={gate["data-art"]}
          onPointerEnter={(e) => e.pointerType !== "touch" && setHovered(true)}
          onPointerLeave={(e) => e.pointerType !== "touch" && setHovered(false)}
          onFocusCapture={() => setFocused(true)}
          onBlurCapture={(e) => !e.currentTarget.contains(e.relatedTarget as Node | null) && setFocused(false)}
          {...swipeHandlers}
          onClick={(e) => !swiped.current && !(e.target as Element).closest("button, a") && h.onClick()}
          onKeyDown={(e) => {
            if (count < 2 || e.defaultPrevented || e.altKey || e.ctrlKey || e.metaKey || (e.key !== "ArrowLeft" && e.key !== "ArrowRight")) return;
            e.preventDefault(); setIndex(wrap(index + (e.key === "ArrowLeft" ? -1 : 1)));
          }}
          onContextMenu={h.onContextMenu}
        >
          <div className="hero-art">
            {items.map((it, i) => (i === index || warmed.has(i) ? <Img key={it.id} src={bgOf(it.background)} alt="" loading={i === index ? "eager" : "lazy"} fetchPriority={i === index ? "high" : undefined} className="hero-backdrop" data-current={i === index} /> : null))}
          </div>
          <div className="hero-scrim" style={scrim ? ({ "--glow-scrim": `rgb(${scrim.join(" ")})` } as CSSProperties) : undefined} />
          <Fragment key={item.id}>{content ? content(item) : <HeroContent item={item} />}</Fragment>
          {!phone && pager}
          {(count > 1 || (!phone && onSurprise)) && (
            <div className="hero-steps">
              {!phone && onSurprise && (
                <IconButton variant="glass" className="hero-next hero-surprise pressable" label="Surprise Me" title="Surprise Me — pick an unwatched title for you" onClick={onSurprise}><Shuffle size={20} /></IconButton>
              )}
              {count > 1 && (
                <>
                  <IconButton variant="glass" className="hero-next pressable" label="Previous featured" onClick={() => setIndex(wrap(index - 1))}><ChevronLeft size={22} /></IconButton>
                  <IconButton variant="glass" className="hero-next pressable" label="Next featured" onClick={() => setIndex(wrap(index + 1))}><ChevronRight size={22} /></IconButton>
                </>
              )}
            </div>
          )}
        </div>
        {ultrawide && count > 1 && nextItem && <HeroPeek item={{ ...nextItem, background: bgOf(nextItem.background) }} side="next" onClick={() => setIndex(wrap(index + 1))} />}
      </div>
      {phone && count > 1 && pager}
    </section>
  );
}

function useHeroSwipe(enabled: boolean, step: (dir: 1 | -1) => void, swiped: React.RefObject<boolean>) {
  const start = useRef<{ id: number; x: number; y: number; lastX: number; lastT: number; vx: number; tracking: boolean } | null>(null);
  if (!enabled) return {};
  const reset = (el: HTMLElement | null) => { if (el) { delete el.dataset.dragging; el.style.removeProperty("transform"); } };
  return {
    onPointerDown: (e: React.PointerEvent<HTMLElement>) => {
      swiped.current = false;
      if (e.pointerType === "touch" && e.isPrimary) start.current = { id: e.pointerId, x: e.clientX, y: e.clientY, lastX: e.clientX, lastT: e.timeStamp, vx: 0, tracking: false };
    },
    onPointerMove: (e: React.PointerEvent<HTMLElement>) => {
      const s = start.current;
      if (!s || s.id !== e.pointerId) return;
      const dx = e.clientX - s.x, dy = e.clientY - s.y;
      if (!s.tracking) {
        if (Math.abs(dx) < SWIPE_MIN_PX) return;
        if (Math.abs(dy) > Math.abs(dx)) { start.current = null; return; }
        s.tracking = swiped.current = true;
        try { e.currentTarget.setPointerCapture(e.pointerId); } catch {}
        if (!prefersReducedMotion()) e.currentTarget.dataset.dragging = "";
      }
      const dt = e.timeStamp - s.lastT;
      if (dt > 0) { const inst = (e.clientX - s.lastX) / dt; s.vx = s.vx === 0 ? inst : inst * 0.65 + s.vx * 0.35; s.lastX = e.clientX; s.lastT = e.timeStamp; }
      if (!prefersReducedMotion()) e.currentTarget.style.transform = `translate3d(${rubberband(dx, e.currentTarget.offsetWidth || 360, 0.28).toFixed(1)}px, 0, 0)`;
    },
    onPointerUp: (e: React.PointerEvent<HTMLElement>) => {
      const s = start.current; start.current = null; reset(e.currentTarget);
      if (!s || s.id !== e.pointerId) return;
      const dx = e.clientX - s.x;
      if (Math.abs(dx) < SWIPE_MIN_PX || Math.abs(dx) < Math.abs(e.clientY - s.y)) return;
      swiped.current = true;
      const vx = e.timeStamp - s.lastT > 80 ? 0 : s.vx;
      const speed = Math.abs(vx) || Math.abs(dx) / Math.max(1, e.timeStamp - s.lastT || 1);
      if (!(vx !== 0 && Math.sign(vx) !== Math.sign(dx) && Math.abs(vx) > SWIPE_VELOCITY) && (Math.abs(dx) >= SWIPE_DISTANCE_PX || speed > SWIPE_VELOCITY)) step(dx < 0 ? 1 : -1);
    },
    onPointerCancel: (e: React.PointerEvent<HTMLElement>) => { start.current = null; reset(e.currentTarget); },
  };
}

function HeroPeek({ item, side, onClick }: { item: MetaPreview; side: "prev" | "next"; onClick: () => void }) {
  const [layers, setLayers] = useState<{ id: string; src?: string }[]>(() => [{ id: item.id, src: item.background }]);
  useEffect(() => {
    setLayers((prev) => (prev.at(-1)?.id === item.id ? prev : [...prev.slice(-1), { id: item.id, src: item.background }]));
    const t = window.setTimeout(() => setLayers((prev) => prev.slice(-1)), 650);
    return () => window.clearTimeout(t);
  }, [item.id, item.background]);
  return (
    <button className="hero-peek" data-side={side} onClick={onClick} aria-label={`${side === "prev" ? "Previous" : "Next"} featured: ${item.name}`} tabIndex={-1}>
      {layers.map((l, idx) => <Img key={l.id} src={l.src} alt="" className="hero-peek-img" data-current={idx === layers.length - 1} />)}
    </button>
  );
}

function HeroContent({ item }: { item: MetaPreview }) {
  const { navigate } = useNavigation(), { data: settings } = useSettings(), phone = useFormFactor().form === "phone";
  const { data: ratings } = useRatings(item.type, item.id, !!settings?.ratingsOnHero);
  const intent = useIntent(item);
  return (
    <ClassicHeroContent
      item={item} phone={phone} lead={item.type === "movie" ? "Movie" : "Series"}
      phoneTags={item.genres?.length ? item.genres.slice(0, 3) : item.releaseInfo ? [item.releaseInfo] : []}
      facts={joinFacts([...kindFacts(item), item.releaseInfo])}
      kindBefore={!phone && item.imdbRating && <RatingRing value={item.imdbRating} imdbId={item.id} />}
      kindAfter={!phone && <AgeRatingBadge certification={item.certification} />}
      extra={settings?.ratingsOnHero && ratings && <ScoreRow ratings={ratings} />}
      onWatch={() => navigate({ name: "detail", type: item.type, id: item.id, preview: item })}
      watchProps={intent}
    />
  );
}

function LazyShelf({ shelf, eager, exclude }: { shelf: HomeShelf; eager: boolean; exclude: Set<string> }) {
  const { ref, items, skip, onMore } = useSurfaceShelfRow(shelf, eager, exclude, false);
  const shape = useFormFactor().form === "phone" ? "poster" : shelf.shape;
  const TitleCard = shape === "landscape" ? LandscapeCard : PosterCard;
  return <div ref={ref}>{!skip && <Shelf title={shelf.title} onOpen={onMore} shape={shape} items={items} card={(item) => <TitleCard key={item.id} item={item} />} />}</div>;
}

function AddonShelf({ catalog }: { catalog: AddonCatalog }) {
  const { ref, data, hidden, title, onMore } = useSurfaceAddonRow(catalog, false);
  return <div ref={ref} data-addon-row={catalog.id}>{!hidden && <Shelf title={title} onOpen={onMore} items={data} card={(item) => <PosterCard key={item.id} item={item} />} />}</div>;
}
