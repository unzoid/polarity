import "../styles/detail.css";
import { useQuery } from "@tanstack/react-query";
import { Fragment, memo, useCallback, useEffect, useMemo, useRef, useState, useSyncExternalStore, type ReactNode } from "react";
import { prefetchTitlePage, useEntryShown } from "../lib/anime";
import { HeroGlow } from "../components/HeroGlow";
import { ChevronLeft, ChevronRight, Play, Shuffle } from "../components/icons";
import { Img } from "../components/Img";
import { TitleHeading } from "../components/title/TitleHeading";
import { AgeRatingBadge, ScoreRow } from "../components/title/TitleDetails";
import { LandscapeCard, PosterCard, useIntent } from "../components/PosterCard";
import { ArtTitle, Card, ProgressBar } from "../components/title/Card";
import { Shelf } from "../components/title/Shelf";
import { ContinueEditRow } from "../components/ContinueEditRow";
import { RatingRing } from "../components/RatingRing";
import { api } from "../lib/api";
import { episodeCode, formatRemaining, joinFacts, kindFacts } from "../lib/format";
import {
  keys,
  preloadImage,
  useRatings,
  useSettings,
} from "../lib/net";
import { dismissUpNext, removeContinueEntries, useUpNextContinueWatching, type ContinueEntry } from "../lib/library";
import { heroBackdropUrl, prefersReducedMotion, rubberband, useArtGate, useCardIntent, useFormFactor, useNearViewport, type Rgb } from "../lib/ui";
import { useNavigation } from "../lib/router";
import {
  browseVisible,
  catalogKey,
  catalogTitle,
  progressItem,
  shelfKey,
  shelfRoute,
  useAddonCatalogRow,
  useListable,
  type AddonCatalog,
  type BrowseRules,
  type Shelf as HomeShelf,
} from "../lib/catalog";
import { cardMenu } from "../components/CardMenu";
import type { MetaPreview } from "../lib/types";
import { Button, IconButton } from "../components/ui/Button";
import { LibraryButton } from "../components/title/LibraryButton";
import { Skeleton } from "../components/ui/Skeleton";
import { useHomeFeed, useShelfItems } from "./homeFeed";

export { useHomeFeed, useShelfItems };

/**
 * The page, top to bottom: featured carousel, what you're watching, then the
 * the add-on catalogs switched on in Settings → Add-ons (#206), then the
 * day's shelves (lib/catalog/shelves.ts). A title already shown higher up (the
 * carousel included) is left out of the shelves below it. Shelves below the
 * fold only fetch when scrolled near.
 */

/** The first shelves load immediately; the rest wait until they're close. */
const EAGER_SHELVES = 2;

const renderPosterCard = (item: MetaPreview) => <PosterCard key={item.id} item={item} />;
const renderLandscapeCard = (item: MetaPreview) => <LandscapeCard key={item.id} item={item} />;

/** Cap concurrent Continue Watching meta lookups so large continue rows never starve Hero/shelves on boot. */
const CONTINUE_META_CONCURRENCY = 4;
let continueMetaActive = 0;
const continueMetaQueue: (() => void)[] = [];
function limitContinueMeta<T>(fn: () => Promise<T>): Promise<T> {
  return new Promise<T>((resolve, reject) => {
    const run = () => {
      continueMetaActive++;
      fn()
        .then(resolve, reject)
        .finally(() => {
          continueMetaActive--;
          continueMetaQueue.shift()?.();
        });
    };
    if (continueMetaActive < CONTINUE_META_CONCURRENCY) run();
    else continueMetaQueue.push(run);
  });
}

export function Home() {
  const { items, shelves, excludes, settings, addonRows, surpriseMe, rules } = useHomeFeed();

  return (
    <div className="scroll home">
      {items?.length !== 0 && <HeroCarousel items={items} onSurprise={surpriseMe} />}
      <div className="rows home-rows">
        {(settings?.showContinueWatching ?? true) && <ContinueRow />}
        {addonRows.map((c) => (
          <AddonShelf key={catalogKey(c)} catalog={c} rules={rules} />
        ))}
        {shelves.map((shelf, i) => (
          <LazyShelf
            key={shelfKey(shelf).join("/")}
            shelf={shelf}
            eager={i < EAGER_SHELVES}
            exclude={excludes[i]}
            rules={rules}
          />
        ))}
      </div>
    </div>
  );
}

// --- Hero ----------------------------------------------------------------

const ADVANCE_MS = 9000;

/**
 * Featured carousel: a framed card, with the page behind it tinted by the art. Auto-advances, but never while you're
 * pointing at it, while the window is in the background, or when the OS asks
 * for reduced motion. The art cross-fades rather than slides: a full-screen
 * slide is a vestibular trigger and an abrupt cut is a brightness jump.
 */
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
  items,
  index: controlledIndex,
  setIndex: controlledSetIndex,
  content,
  handlers,
  onSurprise,
}: {
  items?: MetaPreview[];
  index?: number;
  setIndex?: (i: number | ((i: number) => number)) => void;
  /** The text block over the art, for a page whose titles open somewhere else (Anime). */
  content?: (item: MetaPreview) => ReactNode;
  /** What clicking and right-clicking the art does; by default the title's page and its options menu. */
  handlers?: (item: MetaPreview) => { onClick: () => void; onContextMenu: (e: React.MouseEvent<HTMLElement>) => void };
  /** Optional "Surprise Me" picker shown alongside the default hero actions. */
  onSurprise?: () => void;
}) {
  const { navigate } = useNavigation();
  const phone = useFormFactor().form === "phone";
  const ultrawide = useSyncExternalStore(subscribeUltrawide, isUltrawide, () => false);
  const osReduced = useSyncExternalStore(subscribeOsReducedMotion, getOsReducedMotion, () => false);
  const [picked, setPicked] = useState(0);
  const count = items?.length ?? 0;
  const rawIndex = controlledIndex ?? picked;
  const index = count ? ((rawIndex % count) + count) % count : 0;
  const setIndex = useCallback(
    (next: number | ((i: number) => number)) => {
      if (controlledSetIndex) controlledSetIndex(next);
      else setPicked((prev) => {
        const cur = count ? ((prev % count) + count) % count : 0;
        return typeof next === "function" ? next(cur) : next;
      });
    },
    [controlledSetIndex, count],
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
    const onVis = () => {
      inactiveRef.current = document.hidden;
      syncPaused();
    };
    const onBlur = () => {
      inactiveRef.current = true;
      syncPaused();
    };
    const onFocus = () => {
      inactiveRef.current = document.hidden;
      syncPaused();
    };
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
  const rawItem = items?.[index];
  const bgOf = useCallback((u?: string) => heroBackdropUrl(u, phone), [phone]);
  const item = useMemo(() => (rawItem ? { ...rawItem, background: bgOf(rawItem.background) } : undefined), [rawItem, bgOf]);
  // The logo or name waits for the current backdrop (#173).
  const gate = useArtGate(item?.background);
  const gateReady = gate["data-art"] === "ready";
  const gateRef = gate.ref;
  const heroRef = useCallback(
    (node: HTMLDivElement | null) => {
      hero.current = node;
      gateRef(node);
    },
    [gateRef],
  );

  // Only mount slides that are active, were shown, or have been warmed ahead so hidden slides don't contend at t=0.
  const [warmed, setWarmed] = useState<ReadonlySet<number>>(() => new Set([index]));
  useEffect(() => {
    setWarmed((prev) => (prev.has(index) ? prev : new Set(prev).add(index)));
  }, [index]);

  const { data: settings } = useSettings();
  const rotate = settings?.heroAutoplay ?? true;
  const reducedMotion =
    settings?.reduceMotion === "on"
      ? true
      : settings?.reduceMotion === "off"
        ? false
        : osReduced || prefersReducedMotion();
  const canRotate = rotate && !reducedMotion && count > 1;

  // Decode the next backdrop ahead of time once the current slide is in (after a short settle window),
  // so slide 0 never competes with slide 1 at initial load yet the cross-fade never waits.
  const [nextWarmed, setNextWarmed] = useState(false);
  useEffect(() => {
    setNextWarmed(false);
  }, [index]);
  useEffect(() => {
    if (!items || count < 2 || !gateReady) return;
    const nextIdx = (index + 1) % count;
    const t = window.setTimeout(() => {
      const nextBg = bgOf(items[nextIdx]?.background);
      preloadImage(nextBg);
      setNextWarmed(true);
      setWarmed((prev) => (prev.has(nextIdx) ? prev : new Set(prev).add(nextIdx)));
    }, 1500);
    return () => window.clearTimeout(t);
  }, [items, index, count, gateReady, bgOf]);

  // A sideways swipe on touch steps through the titles, as the arrows do.
  const swiped = useRef(false);
  const swipeHandlers = useHeroSwipe(count > 1, (dir) => setIndex((index + dir + count) % count), swiped);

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

  const prevRaw = count > 1 ? items?.[(index - 1 + count) % count] : undefined;
  const nextRaw = count > 1 ? items?.[(index + 1) % count] : undefined;
  const prevPeekItem = useMemo(
    () => (ultrawide && prevRaw ? { ...prevRaw, background: bgOf(prevRaw.background) } : undefined),
    [ultrawide, prevRaw, bgOf],
  );
  const nextPeekItem = useMemo(
    () => (ultrawide && nextRaw ? { ...nextRaw, background: bgOf(nextRaw.background) } : undefined),
    [ultrawide, nextRaw, bgOf],
  );
  const goPrev = useCallback(() => setIndex((prev) => (prev - 1 + count) % count), [setIndex, count]);
  const goNext = useCallback(() => setIndex((prev) => (prev + 1) % count), [setIndex, count]);

  if (!items || !item) {
    return (
      <section className="hero">
        <Skeleton className="hero-card hero-placeholder" />
      </section>
    );
  }

  const h = handlers?.(item) ?? {
    onClick: () => navigate({ name: "detail", type: item.type, id: item.id, preview: item }),
    onContextMenu: cardMenu(item).onContextMenu,
  };
  const nextBg = nextWarmed ? bgOf(items[(index + 1) % count]?.background) : undefined;

  const pager = (
    <div className="hero-pager">
      <div className="hero-dots" role="tablist" aria-label="Featured">
        {items.map((it, i) => (
          <button
            key={it.id}
            role="tab"
            aria-selected={i === index}
            aria-label={it.name}
            className="hero-dot"
            onClick={() => setIndex(i)}
          >
            {i === index && canRotate && (
              <span key={index} className="hero-dot-clip">
                <span
                  ref={setDotFillRef}
                  className="hero-dot-fill"
                  style={{ animationDuration: `${ADVANCE_MS}ms` }}
                  onAnimationEnd={(e) => {
                    if (e.target === e.currentTarget && hero.current?.checkVisibility({ visibilityProperty: true }) !== false) {
                      setIndex((prev) => (prev + 1) % count);
                    }
                  }}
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
      {/* The page around the card takes on a dark shade of the art's colour, as Netflix's, fading down the window. */}
      <HeroGlow src={item.background} next={nextBg} area={phone ? "middle" : "whole"} onColor={handleScrimColor} />
      <div className="hero-stage">
      {prevPeekItem && <HeroPeek item={prevPeekItem} side="prev" onClick={goPrev} />}
      <div
        className="hero-card"
        ref={heroRef}
        data-art={gate["data-art"]}
        onPointerEnter={(e) => {
          if (e.pointerType !== "touch") {
            hoveredRef.current = true;
            syncPaused();
          }
        }}
        onPointerLeave={(e) => {
          if (e.pointerType !== "touch") {
            hoveredRef.current = false;
            syncPaused();
          }
        }}
        onFocusCapture={() => {
          focusedRef.current = true;
          syncPaused();
        }}
        onBlurCapture={(e) => {
          if (!e.currentTarget.contains(e.relatedTarget as Node | null)) {
            focusedRef.current = false;
            syncPaused();
          }
        }}
        {...swipeHandlers}
        // The whole card opens the title, except where its own controls sit (or a swipe just ended on it).
        onClick={(e) => !swiped.current && !(e.target as Element).closest("button, a") && h.onClick()}
        // ← and → step through the featured titles while focus is on the card's controls.
        onKeyDown={(e) => {
          if (count < 2 || e.defaultPrevented || e.altKey || e.ctrlKey || e.metaKey) return;
          if (e.key !== "ArrowLeft" && e.key !== "ArrowRight") return;
          e.preventDefault();
          setIndex((index + (e.key === "ArrowLeft" ? count - 1 : 1)) % count);
        }}
        onContextMenu={h.onContextMenu}
      >
        <div className="hero-art">
          {items.map((it, i) =>
            i === index || warmed.has(i) ? (
              <Img
                key={it.id}
                src={bgOf(it.background)}
                alt=""
                loading={i === index ? "eager" : "lazy"}
                fetchPriority={i === index ? "high" : undefined}
                className="hero-backdrop"
                data-current={i === index}
              />
            ) : null,
          )}
        </div>
        <div ref={setScrimNode} className="hero-scrim" />

        {/* Keyed: the text block swaps with a short blur-masked fade. */}
        <Fragment key={item.id}>{content ? content(item) : <HeroContent item={item} />}</Fragment>

        {!phone && pager}
        {(count > 1 || (!phone && onSurprise)) && (
          <div className="hero-steps">
            {!phone && onSurprise && (
              <IconButton
                variant="glass"
                className="hero-next hero-surprise pressable"
                label="Surprise Me"
                title="Surprise Me — pick an unwatched title for you"
                onClick={onSurprise}
              >
                <Shuffle size={20} />
              </IconButton>
            )}
            {count > 1 && (
              <>
                <IconButton variant="glass" className="hero-next pressable" label="Previous featured" onClick={goPrev}>
                  <ChevronLeft size={22} />
                </IconButton>
                <IconButton variant="glass" className="hero-next pressable" label="Next featured" onClick={goNext}>
                  <ChevronRight size={22} />
                </IconButton>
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

/** Below this many pixels sideways a touch is a tap. */
const SWIPE_MIN_PX = 12;
/** Past either, the swipe turns the page: a long drag or a quick flick (px per ms), whichever comes first. */
const SWIPE_DISTANCE_PX = 56;
const SWIPE_VELOCITY = 0.3;

/**
 * Touch swipes on the featured card (mouse and pen keep their click). The card
 * lets the page scroll up and down (`touch-action: pan-y`), so a vertical move
 * cancels the pointer and only sideways ones reach here. `swiped` stays set
 * until the click that follows the lifted finger, so that click doesn't open
 * the title.
 */
function useHeroSwipe(enabled: boolean, step: (dir: 1 | -1) => void, swiped: React.RefObject<boolean>) {
  const start = useRef<{ id: number; x: number; y: number; lastX: number; lastT: number; vx: number; tracking: boolean } | null>(null);
  if (!enabled) return {};
  const reset = (el: HTMLElement | null) => {
    if (!el) return;
    delete el.dataset.dragging;
    el.style.removeProperty("transform");
  };
  return {
    onPointerDown: (e: React.PointerEvent<HTMLElement>) => {
      swiped.current = false;
      if (e.pointerType !== "touch" || !e.isPrimary) return;
      start.current = { id: e.pointerId, x: e.clientX, y: e.clientY, lastX: e.clientX, lastT: e.timeStamp, vx: 0, tracking: false };
    },
    onPointerMove: (e: React.PointerEvent<HTMLElement>) => {
      const s = start.current;
      if (!s || s.id !== e.pointerId) return;
      const dx = e.clientX - s.x;
      const dy = e.clientY - s.y;
      if (!s.tracking) {
        if (Math.abs(dx) < SWIPE_MIN_PX) return;
        if (Math.abs(dy) > Math.abs(dx)) {
          start.current = null;
          return;
        }
        s.tracking = true;
        swiped.current = true;
        try {
          e.currentTarget.setPointerCapture(e.pointerId);
        } catch {}
        if (!prefersReducedMotion()) e.currentTarget.dataset.dragging = "";
      }
      const dt = e.timeStamp - s.lastT;
      if (dt > 0) {
        const inst = (e.clientX - s.lastX) / dt;
        s.vx = s.vx === 0 ? inst : inst * 0.65 + s.vx * 0.35;
        s.lastX = e.clientX;
        s.lastT = e.timeStamp;
      }
      if (!prefersReducedMotion()) {
        const w = e.currentTarget.offsetWidth || 360;
        const follow = rubberband(dx, w, 0.28);
        e.currentTarget.style.transform = `translate3d(${follow.toFixed(1)}px, 0, 0)`;
      }
    },
    onPointerUp: (e: React.PointerEvent<HTMLElement>) => {
      const s = start.current;
      start.current = null;
      reset(e.currentTarget);
      if (!s || s.id !== e.pointerId) return;
      const dx = e.clientX - s.x;
      if (Math.abs(dx) < SWIPE_MIN_PX || Math.abs(dx) < Math.abs(e.clientY - s.y)) return;
      swiped.current = true;
      const stale = e.timeStamp - s.lastT > 80;
      const vx = stale ? 0 : s.vx;
      const avgV = Math.abs(dx) / Math.max(1, e.timeStamp - s.lastT || 1);
      const speed = Math.abs(vx) > 0 ? Math.abs(vx) : avgV;
      const reversed = vx !== 0 && Math.sign(vx) !== Math.sign(dx) && Math.abs(vx) > SWIPE_VELOCITY;
      if (!reversed && (Math.abs(dx) >= SWIPE_DISTANCE_PX || speed > SWIPE_VELOCITY)) step(dx < 0 ? 1 : -1);
    },
    onPointerCancel: (e: React.PointerEvent<HTMLElement>) => {
      start.current = null;
      reset(e.currentTarget);
    },
  };
}

/**
 * On a window much wider than the card (ultrawide), the featured titles
 * before and after it, dimmed at its sides, the way a carousel continues.
 * Hidden by CSS everywhere else.
 */
const HeroPeek = memo(function HeroPeek({ item, side, onClick }: { item: MetaPreview; side: "prev" | "next"; onClick: () => void }) {
  // Keep the outgoing backdrop mounted briefly beneath the incoming one so peek slides crossfade smoothly.
  const [layers, setLayers] = useState<{ id: string; src?: string }[]>(() => [{ id: item.id, src: item.background }]);
  useEffect(() => {
    setLayers((prev) => {
      if (prev.at(-1)?.id === item.id) return prev;
      return [...prev.slice(-1), { id: item.id, src: item.background }];
    });
    const t = window.setTimeout(() => setLayers((prev) => prev.slice(-1)), 650);
    return () => window.clearTimeout(t);
  }, [item.id, item.background]);

  return (
    <button className="hero-peek" data-side={side} onClick={onClick} aria-label={`${side === "prev" ? "Previous" : "Next"} featured: ${item.name}`} tabIndex={-1}>
      {layers.map((l, idx) => (
        <Img
          key={l.id}
          src={l.src}
          alt=""
          className="hero-peek-img"
          data-current={idx === layers.length - 1}
        />
      ))}
    </button>
  );
});

const HeroContent = memo(function HeroContent({ item }: { item: MetaPreview }) {
  const { navigate } = useNavigation();
  const { data: settings } = useSettings();
  const { data: ratings } = useRatings(item.type, item.id, !!settings?.ratingsOnHero);
  const intent = useIntent(item);
  const open = () => navigate({ name: "detail", type: item.type, id: item.id, preview: item });
  // A phone's card is Netflix's: Watch Now and Save side by side, each half the width (cards.css).
  const phone = useFormFactor().form === "phone";
  const facts = joinFacts([...kindFacts(item), item.releaseInfo]);
  const kind = item.type === "movie" ? "Movie" : "Series";
  const phoneTags = item.genres?.length ? item.genres.slice(0, 3) : item.releaseInfo ? [item.releaseInfo] : [];

  return (
    <div className="hero-content">
      <TitleHeading name={item.name} logo={item.logo} logos={item.logos} backdrop={item.background} look="hero" />
      <p className="hero-kind t-callout tabular">
        {!phone && item.imdbRating && <RatingRing value={item.imdbRating} imdbId={item.id} />}
        {phone ? (
          <span className="hero-kind-text">
            <span className="hero-kind-lead">{kind}</span>
            {phoneTags.map((tag) => (
              <Fragment key={tag}>
                <span className="hero-kind-dot" aria-hidden>
                  •
                </span>
                <span>{tag}</span>
              </Fragment>
            ))}
          </span>
        ) : (
          facts && <span className="hero-kind-text">{facts}</span>
        )}
        {!phone && <AgeRatingBadge certification={item.certification} />}
      </p>
      {settings?.ratingsOnHero && ratings && <ScoreRow ratings={ratings} />}
      <p className="hero-description t-body">{item.description}</p>
      <div className="hero-actions">
        <Button variant="primary" onClick={open} {...intent}>
          <Play size={18} fill="currentColor" /> Watch Now
        </Button>
        <LibraryButton item={item} labelled={phone} />
      </div>
    </div>
  );
});

// --- Shelves --------------------------------------------------------------

const CatalogRow = memo(function CatalogRow({
  shelf,
  enabled,
  exclude,
  rules,
}: {
  shelf: HomeShelf;
  enabled: boolean;
  exclude: Set<string>;
  rules: BrowseRules;
}) {
  const { title } = shelf;
  // An upright screen is a poster's shape: a phone's shelves are all posters, three and a bit across, and
  // only Continue Watching keeps its wide stills. Wide cards there showed one and a half to a row.
  const shape = useFormFactor().form === "phone" ? "poster" : shelf.shape;
  const { items, skip } = useShelfItems(shelf, enabled, exclude, rules);
  const { navigate } = useNavigation();
  const to = useMemo(() => shelfRoute(shelf), [shelf]);
  const onOpen = useMemo(() => (to ? () => navigate(to) : undefined), [to, navigate]);
  if (skip) return null;
  return (
    <Shelf
      title={title}
      onOpen={onOpen}
      shape={shape}
      items={items}
      card={shape === "landscape" ? renderLandscapeCard : renderPosterCard}
    />
  );
});

/** Holds a shelf back (as a skeleton) until it's near the viewport. */
const LazyShelf = memo(function LazyShelf({
  shelf,
  eager,
  exclude,
  rules,
}: {
  shelf: HomeShelf;
  eager: boolean;
  exclude: Set<string>;
  rules: BrowseRules;
}) {
  const [ref, near] = useNearViewport<HTMLDivElement>(eager);
  return (
    <div ref={ref}>
      <CatalogRow shelf={shelf} enabled={near} exclude={exclude} rules={rules} />
    </div>
  );
});

/**
 * An add-on's catalog as a row (#206): fetched once near, left out when the add-on fails, is
 * too slow or has nothing. Its titles aren't deduplicated against the shelves: it's the user's list.
 */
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
      {!isError && !(data && !data.length) && (
        <Shelf
          title={catalogTitle(catalog)}
          onOpen={onOpen}
          items={data}
          card={renderPosterCard}
        />
      )}
    </div>
  );
});

export const ContinueRow = memo(function ContinueRow() {
  const entries = useUpNextContinueWatching();
  const items = useMemo(() => entries.map((e) => e.progress), [entries]);
  const byVideo = useMemo(() => new Map(entries.map((e) => [e.progress.videoId, e])), [entries]);
  const order = useMemo(() => items.map((p) => p.videoId).join(" "), [items]);
  const remove = useCallback(
    (selected: typeof items) => removeContinueEntries(selected.map((p) => byVideo.get(p.videoId) ?? { progress: p })),
    [byVideo],
  );
  const renderCard = useCallback(
    (p: (typeof items)[number]) => <ContinueCard entry={byVideo.get(p.videoId) ?? { progress: p }} />,
    [byVideo],
  );
  if (!entries.length) return null;
  // Edit picks several cards to remove at once (components/ContinueEditRow.tsx).
  return (
    <ContinueEditRow
      items={items}
      order={order}
      remove={remove}
      card={renderCard}
    />
  );
});

/**
 * Continue Watching card: clicking the play button resumes (or starts the next episode) straight away;
 * clicking anywhere else on the card opens the title's page.
 * With seasons as separate shows, an anime shows the entry the episode is part of (#22).
 */
const ContinueCard = memo(function ContinueCard({ entry: cw }: { entry: ContinueEntry }) {
  const { progress: p, upNext } = cw;
  const { navigate } = useNavigation();
  const [cardRef, near] = useNearViewport<HTMLElement>(false);
  const stored = useMemo(() => progressItem(p), [p]);
  const { item, entry, opens } = useEntryShown(stored, p.videoId);
  // Warm title page on hover/focus intent rather than firing for every card on Home mount.
  const intent = useCardIntent(() => prefetchTitlePage(p.type, opens), 120);
  const open = useCallback(
    () => navigate({ name: "detail", type: p.type, id: opens, preview: opens === item.id ? item : undefined }),
    [navigate, p.type, opens, item],
  );
  // The player goes on with the saved source only while the add-ons still offer it (#394).
  const resume = useCallback(
    () => navigate({ name: "player", type: p.type, metaId: p.metaId, videoId: p.videoId }),
    [navigate, p.type, p.metaId, p.videoId],
  );
  const fraction = p.duration ? p.position / p.duration : 0;
  const remaining = formatRemaining(p.position, p.duration);
  // Only look up metadata once near the viewport, skip when an anime entry already has its backdrop & episode info,
  // and cap concurrent lookups so Continue Watching never competes with Hero / eager shelves at boot.
  const needsMeta = !entry || !p.background || p.season == null;
  const meta = useQuery({
    queryKey: keys.meta(p.type, p.metaId),
    queryFn: () => limitContinueMeta(() => api.meta(p.type, p.metaId)),
    staleTime: 60 * 60_000,
    enabled: near && needsMeta,
  });
  const logo = meta.data?.logo;
  const artChain = useMemo(
    () => [p.background, meta.data?.background, p.poster, meta.data?.poster].filter((u, i, a): u is string => !!u && a.indexOf(u) === i),
    [p.background, meta.data?.background, p.poster, meta.data?.poster],
  );
  const artFallbacks = useMemo(() => artChain.slice(1), [artChain]);
  const captionTitle = entry
    ? `Episode ${entry.number} · ${p.episodeTitle ?? item.name}`
    : p.season != null
      ? `${episodeCode(p.season, p.episode)} · ${p.episodeTitle ?? p.name}`
      : joinFacts(["Movie", meta.data?.releaseInfo]);
  const menu = useMemo(
    () => cardMenu(stored, p, upNext ? { onRemoveContinue: () => dismissUpNext([cw]) } : undefined),
    [stored, p, upNext, cw],
  );

  return (
    <Card
      ref={cardRef}
      shape="landscape"
      frameClass="card-frame-resume"
      art={artChain[0]}
      artFallbacks={artFallbacks}
      fallback={<span className="card-fallback t-headline">{item.name}</span>}
      title={captionTitle}
      // Always shown: it's what you're watching, not a description.
      keepCaption
      onClick={open}
      {...intent}
      actions={
        <button
          type="button"
          className="card-play"
          aria-label={upNext ? `Play next episode of ${item.name}` : `Resume ${item.name}`}
          onClick={(e) => {
            e.stopPropagation();
            resume();
          }}
        >
          <Play size={20} fill="currentColor" />
        </button>
      }
      {...menu}
    >
      {/* The logo names the show; an entry of it goes by its own name. */}
      <ArtTitle name={item.name} logo={entry ? undefined : logo} pending={!entry && near && meta.isLoading} />
      {/* Where you are, on the picture like Apple TV's: a bar and the time left, or Up Next (#38). */}
      <div className="card-resume">
        {upNext ? (
          <span className="card-resume-upnext">Up Next</span>
        ) : (
          <>
            <ProgressBar fraction={fraction} />
            {remaining && <span className="card-resume-left tabular">{remaining}</span>}
          </>
        )}
      </div>
    </Card>
  );
});
