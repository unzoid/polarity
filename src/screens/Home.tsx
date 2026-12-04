import "../styles/detail.css";
import { Fragment, memo, useCallback, useEffect, useMemo, useRef, useState, useSyncExternalStore, type ReactNode } from "react";
import { cardMenu } from "../components/CardMenu";
import { ContinueRow } from "../components/ContinueRow";
import { HeroGlow } from "../components/HeroGlow";
import { ChevronLeft, ChevronRight, Shuffle } from "../components/icons";
import { Img } from "../components/Img";
import { LandscapeCard, PosterCard, useIntent } from "../components/PosterCard";
import { RatingRing } from "../components/RatingRing";
import { ClassicHeroContent } from "../components/shared/browseHome";
import { Shelf } from "../components/title/Shelf";
import { AgeRatingBadge, ScoreRow } from "../components/title/TitleDetails";
import { IconButton } from "../components/ui/Button";
import { Skeleton } from "../components/ui/Skeleton";
import {
  browseVisible, catalogKey, catalogTitle, shelfKey, shelfRoute, useAddonCatalogRow, useListable,
  type AddonCatalog, type BrowseRules, type Shelf as HomeShelf,
} from "../lib/catalog";
import { joinFacts, kindFacts } from "../lib/format";
import { preloadImage, useRatings, useSettings } from "../lib/net";
import { useNavigation } from "../lib/router";
import type { MetaPreview } from "../lib/types";
import { heroBackdropUrl, prefersReducedMotion, rubberband, useArtGate, useFormFactor, useNearViewport, type Rgb } from "../lib/ui";
import { useHomeFeed, useShelfItems } from "./homeFeed";

export { ContinueRow, useHomeFeed, useShelfItems };

const EAGER_SHELVES = 2;
const ADVANCE_MS = 9000, SWIPE_MIN_PX = 12, SWIPE_DISTANCE_PX = 56, SWIPE_VELOCITY = 0.3;

const renderPosterCard = (item: MetaPreview) => <PosterCard key={item.id} item={item} />;
const renderLandscapeCard = (item: MetaPreview) => <LandscapeCard key={item.id} item={item} />;

export function Home() {
  const { items, shelves, excludes, settings, addonRows, surpriseMe, rules } = useHomeFeed();
  return (
    <div className="scroll home">
      {items?.length !== 0 && <HeroCarousel items={items} onSurprise={surpriseMe} />}
      <div className="rows home-rows">
        {(settings?.showContinueWatching ?? true) && <ContinueRow />}
        {addonRows.map((c) => <AddonShelf key={catalogKey(c)} catalog={c} rules={rules} />)}
        {shelves.map((shelf, i) => (
          <LazyShelf key={shelfKey(shelf).join("/")} shelf={shelf} eager={i < EAGER_SHELVES} exclude={excludes[i]} rules={rules} />
        ))}
      </div>
    </div>
  );
}

let ultrawideMq: MediaQueryList | null | undefined;
function getUltrawideMq() {
  if (ultrawideMq === undefined) {
    ultrawideMq = typeof window !== "undefined" && typeof window.matchMedia === "function" ? window.matchMedia("(min-aspect-ratio: 2/1)") : null;
  }
  return ultrawideMq;
}
function subscribeUltrawide(onChange: () => void) {
  const mq = getUltrawideMq();
  if (!mq) return () => {};
  mq.addEventListener("change", onChange);
  return () => mq.removeEventListener("change", onChange);
}
function isUltrawide() {
  return getUltrawideMq()?.matches ?? false;
}

let osReducedMq: MediaQueryList | null | undefined;
function getOsReducedMq() {
  if (osReducedMq === undefined) {
    osReducedMq = typeof window !== "undefined" && typeof window.matchMedia === "function" ? window.matchMedia("(prefers-reduced-motion: reduce)") : null;
  }
  return osReducedMq;
}
function subscribeOsReducedMotion(onChange: () => void) {
  const mq = getOsReducedMq();
  if (!mq) return () => {};
  mq.addEventListener("change", onChange);
  return () => mq.removeEventListener("change", onChange);
}
function getOsReducedMotion() {
  return getOsReducedMq()?.matches ?? false;
}

export const HeroCarousel = memo(function HeroCarousel({
  items, index: controlledIndex, setIndex: controlledSetIndex, content, handlers, onSurprise,
}: {
  items?: MetaPreview[]; index?: number; setIndex?: (i: number | ((i: number) => number)) => void;
  content?: (item: MetaPreview) => ReactNode;
  handlers?: (item: MetaPreview) => { onClick: () => void; onContextMenu: (e: React.MouseEvent<HTMLElement>) => void };
  onSurprise?: () => void;
}) {
  const { navigate } = useNavigation();
  const phone = useFormFactor().form === "phone";
  const ultrawide = useSyncExternalStore(subscribeUltrawide, isUltrawide, () => false);
  const osReduced = useSyncExternalStore(subscribeOsReducedMotion, getOsReducedMotion, () => false);
  const [picked, setPicked] = useState(0);
  const count = items?.length ?? 0;
  const wrap = (n: number) => (count ? ((n % count) + count) % count : 0);
  const index = wrap(controlledIndex ?? picked);
  const setIndex = useCallback(
    (next: number | ((i: number) => number)) => (controlledSetIndex ? controlledSetIndex(next) : setPicked((p) => (typeof next === "function" ? next(wrap(p)) : next))),
    [controlledSetIndex, count], // eslint-disable-line react-hooks/exhaustive-deps
  );

  // Track hover, focus and window visibility in refs and mirror `data-paused` directly onto the
  // active progress dot so pointer/focus transitions never trigger a full HeroCarousel re-render.
  const hoveredRef = useRef(false);
  const focusedRef = useRef(false);
  const inactiveRef = useRef(typeof document !== "undefined" && document.hidden);
  const dotFillRef = useRef<HTMLSpanElement | null>(null);
  const syncPaused = useCallback(() => {
    const el = dotFillRef.current;
    if (!el) return;
    if (hoveredRef.current || focusedRef.current || inactiveRef.current) el.dataset.paused = "true";
    else delete el.dataset.paused;
  }, []);
  const setDotFillRef = useCallback(
    (node: HTMLSpanElement | null) => {
      dotFillRef.current = node;
      if (node) syncPaused();
    },
    [syncPaused],
  );
  useEffect(() => {
    const onVis = () => { inactiveRef.current = document.hidden; syncPaused(); };
    const onBlur = () => { inactiveRef.current = true; syncPaused(); };
    const onFocus = () => { inactiveRef.current = document.hidden; syncPaused(); };
    document.addEventListener("visibilitychange", onVis);
    window.addEventListener("blur", onBlur);
    window.addEventListener("focus", onFocus);
    return () => {
      document.removeEventListener("visibilitychange", onVis);
      window.removeEventListener("blur", onBlur);
      window.removeEventListener("focus", onFocus);
    };
  }, [syncPaused]);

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

  // Apply extracted glow scrim colour directly to the scrim element via CSS custom property
  // instead of storing RGB in React state (0 HeroCarousel re-renders on colour extraction).
  const scrimNodeRef = useRef<HTMLDivElement | null>(null);
  const lastScrimRef = useRef<Rgb | null>(null);
  const applyScrim = useCallback((node: HTMLDivElement | null, rgb: Rgb | null) => {
    if (!node) return;
    if (rgb) node.style.setProperty("--glow-scrim", `rgb(${rgb.join(" ")})`);
    else node.style.removeProperty("--glow-scrim");
  }, []);
  const setScrimNode = useCallback(
    (node: HTMLDivElement | null) => {
      scrimNodeRef.current = node;
      applyScrim(node, lastScrimRef.current);
    },
    [applyScrim],
  );
  const handleScrimColor = useCallback(
    (rgb: Rgb | null) => {
      lastScrimRef.current = rgb;
      applyScrim(scrimNodeRef.current, rgb);
    },
    [applyScrim],
  );

  const prevRaw = count > 1 ? items?.[wrap(index - 1)] : undefined;
  const nextRaw = count > 1 ? items?.[wrap(index + 1)] : undefined;
  const prevPeekItem = useMemo(() => (ultrawide && prevRaw ? { ...prevRaw, background: bgOf(prevRaw.background) } : undefined), [ultrawide, prevRaw, bgOf]);
  const nextPeekItem = useMemo(() => (ultrawide && nextRaw ? { ...nextRaw, background: bgOf(nextRaw.background) } : undefined), [ultrawide, nextRaw, bgOf]);
  const goPrev = useCallback(() => setIndex((prev) => (prev - 1 + count) % count), [setIndex, count]);
  const goNext = useCallback(() => setIndex((prev) => (prev + 1) % count), [setIndex, count]);

  if (!items || !item) return <section className="hero"><Skeleton className="hero-card hero-placeholder" /></section>;

  const h = handlers?.(item) ?? { onClick: () => navigate({ name: "detail", type: item.type, id: item.id, preview: item }), onContextMenu: cardMenu(item).onContextMenu };
  const nextBg = nextWarmed ? bgOf(nextRaw?.background) : undefined;
  const pager = (
    <div className="hero-pager">
      <div className="hero-dots" role="tablist" aria-label="Featured">
        {items.map((it, i) => (
          <button key={it.id} role="tab" aria-selected={i === index} aria-label={it.name} className="hero-dot" onClick={() => setIndex(i)}>
            {i === index && canRotate && (
              <span key={index} className="hero-dot-clip">
                <span
                  ref={setDotFillRef}
                  className="hero-dot-fill"
                  style={{ animationDuration: `${ADVANCE_MS}ms` }}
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
      <HeroGlow src={item.background} next={nextBg} area={phone ? "middle" : "whole"} onColor={handleScrimColor} />
      <div className="hero-stage">
        {prevPeekItem && <HeroPeek item={prevPeekItem} side="prev" onClick={goPrev} />}
        <div
          className="hero-card" ref={heroRef} data-art={gate["data-art"]}
          onPointerEnter={(e) => { if (e.pointerType !== "touch") { hoveredRef.current = true; syncPaused(); } }}
          onPointerLeave={(e) => { if (e.pointerType !== "touch") { hoveredRef.current = false; syncPaused(); } }}
          onFocusCapture={() => { focusedRef.current = true; syncPaused(); }}
          onBlurCapture={(e) => { if (!e.currentTarget.contains(e.relatedTarget as Node | null)) { focusedRef.current = false; syncPaused(); } }}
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
          <div ref={setScrimNode} className="hero-scrim" />
          <Fragment key={item.id}>{content ? content(item) : <HeroContent item={item} />}</Fragment>
          {!phone && pager}
          {(count > 1 || (!phone && onSurprise)) && (
            <div className="hero-steps">
              {!phone && onSurprise && (
                <IconButton variant="glass" className="hero-next hero-surprise pressable" label="Surprise Me" title="Surprise Me — pick an unwatched title for you" onClick={onSurprise}><Shuffle size={20} /></IconButton>
              )}
              {count > 1 && (
                <>
                  <IconButton variant="glass" className="hero-next pressable" label="Previous featured" onClick={goPrev}><ChevronLeft size={22} /></IconButton>
                  <IconButton variant="glass" className="hero-next pressable" label="Next featured" onClick={goNext}><ChevronRight size={22} /></IconButton>
                </>
              )}
            </div>
          )}
        </div>
        {nextPeekItem && <HeroPeek item={nextPeekItem} side="next" onClick={goNext} />}
      </div>
      {phone && count > 1 && pager}
    </section>
  );
});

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

const HeroPeek = memo(function HeroPeek({ item, side, onClick }: { item: MetaPreview; side: "prev" | "next"; onClick: () => void }) {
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
});

const HeroContent = memo(function HeroContent({ item }: { item: MetaPreview }) {
  const { navigate } = useNavigation(), { data: settings } = useSettings(), phone = useFormFactor().form === "phone";
  const { data: ratings } = useRatings(item.type, item.id, !!settings?.ratingsOnHero);
  const intent = useIntent(item);
  const onWatch = useCallback(() => navigate({ name: "detail", type: item.type, id: item.id, preview: item }), [navigate, item]);
  const phoneTags = useMemo(() => (item.genres?.length ? item.genres.slice(0, 3) : item.releaseInfo ? [item.releaseInfo] : []), [item.genres, item.releaseInfo]);
  const facts = useMemo(() => joinFacts([...kindFacts(item), item.releaseInfo]), [item]);
  return (
    <ClassicHeroContent
      item={item} phone={phone} lead={item.type === "movie" ? "Movie" : "Series"}
      phoneTags={phoneTags}
      facts={facts}
      kindBefore={!phone && item.imdbRating && <RatingRing value={item.imdbRating} imdbId={item.id} />}
      kindAfter={!phone && <AgeRatingBadge certification={item.certification} />}
      extra={settings?.ratingsOnHero && ratings && <ScoreRow ratings={ratings} />}
      onWatch={onWatch}
      watchProps={intent}
    />
  );
});

const CatalogRow = memo(function CatalogRow({
  shelf, enabled, exclude, rules,
}: {
  shelf: HomeShelf; enabled: boolean; exclude: Set<string>; rules: BrowseRules;
}) {
  const shape = useFormFactor().form === "phone" ? "poster" : shelf.shape;
  const { items, skip } = useShelfItems(shelf, enabled, exclude, rules);
  const { navigate } = useNavigation();
  const to = useMemo(() => shelfRoute(shelf), [shelf]);
  const onOpen = useMemo(() => (to ? () => navigate(to) : undefined), [to, navigate]);
  if (skip) return null;
  return <Shelf title={shelf.title} onOpen={onOpen} shape={shape} items={items} card={shape === "landscape" ? renderLandscapeCard : renderPosterCard} />;
});

const LazyShelf = memo(function LazyShelf({
  shelf, eager, exclude, rules,
}: {
  shelf: HomeShelf; eager: boolean; exclude: Set<string>; rules: BrowseRules;
}) {
  const [ref, near] = useNearViewport<HTMLDivElement>(eager);
  return <div ref={ref}><CatalogRow shelf={shelf} enabled={near} exclude={exclude} rules={rules} /></div>;
});

const AddonShelf = memo(function AddonShelf({ catalog, rules }: { catalog: AddonCatalog; rules: BrowseRules }) {
  const [ref, near] = useNearViewport<HTMLDivElement>();
  const { data: found, isError } = useAddonCatalogRow(catalog, near);
  const listable = useListable(found);
  const data = useMemo(() => browseVisible(listable, rules), [listable, rules]);
  const { navigate } = useNavigation();
  const onOpen = useCallback(
    () => navigate({ name: "discover", type: catalog.type, catalog: catalog.id, addon: catalog.addon }),
    [navigate, catalog.type, catalog.id, catalog.addon],
  );
  return (
    <div ref={ref} data-addon-row={catalog.id}>
      {!isError && !(data && !data.length) && <Shelf title={catalogTitle(catalog)} onOpen={onOpen} items={data} card={renderPosterCard} />}
    </div>
  );
});
