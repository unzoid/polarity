import { memo, Suspense, useCallback, useEffect, useMemo, useRef, useState, type CSSProperties, type RefObject } from "react";
import logo from "../assets/polarity-white.png";
import { useArtFocus } from "../components/DetailArt";
import { Img } from "../components/Img";
import { useIntent } from "../components/PosterCard";
import { useLibraryToggle } from "../components/title/LibraryButton";
import { preloadSourcesOverlay } from "../components/title/SourcePicker";
import {
  BROWSE_GENRES,
  catalogKey,
  catalogTitle,
  shelfKey,
  shelfRoute,
  useAddonCatalogRow,
  useBrowseVisible,
  useListable,
  type AddonCatalog,
  type Shelf,
} from "../lib/catalog";
import { prefetchMeta, prefetchStreams, useProgress } from "../lib/net";
import { useNavigation } from "../lib/router";
import type { ContentType, MetaPreview } from "../lib/types";
import { heroBackdropUrl, lazyNamed, prefersReducedMotion, sizedArt, useNearViewport, useOffscreenMark } from "../lib/ui";
import { useHomeFeed, useShelfItems } from "../screens/homeFeed";
import { TabHeader } from "./Header";
import { IconCheck, IconChevronDown, IconClose, IconPlay, IconPlus } from "./icons";
import { Row } from "./Rows";
import { ContinueRow } from "../components/ContinueRow";
import { categories } from "./store";
import { createTintSource, warmArtTint, type TintSource } from "./tint";
import { TintLayers } from "./TintLayers";

const PlayNow = lazyNamed(() => import("./PlayNow"), "PlayNow");

const WORDMARK = <img className="ph-wordmark" src={logo} alt="Polarity" draggable={false} />;

/** What Home shows: everything, one kind (Shows, Movies), or one genre picked from Categories. */
export type HomeView = { kind: "all" } | { kind: "type"; type: ContentType } | { kind: "genre"; genre: string; type?: ContentType };

const EAGER = 2;
/** The featured titles turned through, and how long each stays. */
const FEATURED = 6;
const ADVANCE_MS = 8000;

/**
 * Home: Polarity's wordmark in the bar, a row of chips that scrolls away with the page (Shows, Movies, Anime,
 * Categories), the featured titles as tall cards that turn by themselves or under a finger (the next one peeking
 * in at the edge), then the rows. The page glows with the featured art's colour, easing from one title's to the
 * next as the cards turn (isolated to `TintLayers` + `.ph-head-bg` via `tintSource`, so 8s turns never re-render
 * Home's rows or Continue Watching).
 */
export const PhoneHome = memo(function PhoneHome({ view, onView, active = true }: { view: HomeView; onView: (v: HomeView) => void; active?: boolean }) {
  const scroller = useRef<HTMLDivElement>(null);
  const chipsRef = useRef<HTMLElement>(null);
  const tintSource = useMemo(() => createTintSource(), []);
  const { items, shelves, excludes, settings, addonRows } = useHomeFeed();
  const typed = view.kind === "type" ? view.type : view.kind === "genre" ? view.type : undefined;

  const featured = useMemo(() => {
    const pool = items ?? [];
    const of = typed ? pool.filter((m) => m.type === typed) : pool;
    const withGenre = view.kind === "genre" ? of.filter((m) => m.genres?.includes(view.genre)) : of;
    return (withGenre.length ? withGenre : view.kind === "all" ? of : []).slice(0, FEATURED);
  }, [items, typed, view]);

  useEffect(() => {
    if (!featured.length) tintSource.set(undefined);
  }, [featured.length, tintSource]);

  const rows = useMemo((): { shelf: Shelf; exclude: Set<string> }[] => {
    if (view.kind === "genre") return genreShelves(view.genre, view.type).map((shelf) => ({ shelf, exclude: NONE }));
    const all = shelves.map((shelf, i) => ({ shelf, exclude: excludes[i] }));
    if (!typed) return all;
    const own = all.filter((r) => r.shelf.type === typed);
    return [...own, ...typeExtras(typed, own.map((r) => r.shelf)).map((shelf) => ({ shelf, exclude: NONE }))];
  }, [view, shelves, excludes, typed]);

  const visibleAddons = useMemo(
    () => (view.kind === "genre" ? [] : addonRows.filter((c) => !typed || c.type === typed)),
    [view.kind, addonRows, typed],
  );

  const sub = view.kind !== "all" ? (view.kind === "type" ? (view.type === "movie" ? "Movies" : "Shows") : view.genre) : null;
  return (
    <div className="ph-tab-page ph-home">
      <TabHeader scroller={scroller} tintSource={tintSource} chips={chipsRef} lead={WORDMARK}>
        {sub && <span className="ph-head-sub">{sub}</span>}
      </TabHeader>
      <div className="ph-scroll" ref={scroller}>
        <TintLayers source={tintSource} />
        <Chips view={view} onView={onView} navRef={chipsRef} />
        {featured.length ? (
          <Carousel
            key={`${view.kind}:${typed ?? ""}:${view.kind === "genre" ? view.genre : ""}`}
            items={featured}
            tintSource={tintSource}
            active={active}
          />
        ) : items === undefined ? (
          <div className="ph-carousel">
            <div className="ph-hero ph-skeleton" aria-hidden />
          </div>
        ) : null}
        <div className="ph-rows">
          {view.kind === "all" && (settings?.showContinueWatching ?? true) && <ContinueRow />}
          {visibleAddons.map((c) => (
            <AddonRow key={catalogKey(c)} catalog={c} />
          ))}
          {rows.map(({ shelf, exclude }, i) => (
            <ShelfRow key={shelfKey(shelf).join("/")} shelf={shelf} eager={i < EAGER} exclude={exclude} />
          ))}
        </div>
      </div>
    </div>
  );
});

const NONE = new Set<string>();

/** A genre's rows: what's popular, new and best rated in it, each kind it exists for. */
function genreShelves(genre: string, only?: ContentType): Shelf[] {
  const types: ContentType[] = (only ? [only] : (["series", "movie"] as const)).filter((t) => BROWSE_GENRES[t].includes(genre));
  const name = (t: ContentType) => (t === "movie" ? "Movies" : "Shows");
  return [
    ...types.map((type): Shelf => ({ kind: "catalog", type, id: "popular", genre, title: `Popular ${genre} ${name(type)}`, shape: "poster" })),
    ...types.map((type): Shelf => ({ kind: "catalog", type, id: "new", genre, title: `New ${genre} ${name(type)}`, shape: "poster" })),
    ...types.map((type): Shelf => ({ kind: "catalog", type, id: "top_rated", genre, title: `Critically Acclaimed ${genre} ${name(type)}`, shape: "poster" })),
  ];
}

/** Shows or Movies alone has half Home's rows: its genres' rows fill it out. */
function typeExtras(type: ContentType, have: Shelf[]): Shelf[] {
  const name = type === "movie" ? "Movies" : "Shows";
  const seen = new Set(have.map((s) => shelfKey(s).join("/")));
  return BROWSE_GENRES[type]
    .map((genre): Shelf => ({ kind: "catalog", type, id: "popular", genre, title: `${genre} ${name}`, shape: "poster" }))
    .filter((s) => !seen.has(shelfKey(s).join("/")));
}

const Chips = memo(function Chips({ view, onView, navRef }: { view: HomeView; onView: (v: HomeView) => void; navRef: RefObject<HTMLElement | null> }) {
  const scope = view.kind === "type" ? view.type : view.kind === "genre" ? (view.type ?? "all") : "all";
  if (view.kind !== "all") {
    const label = view.kind === "type" ? (view.type === "movie" ? "Movies" : "Shows") : view.type === "movie" ? "Movies" : view.type === "series" ? "Shows" : undefined;
    return (
      <nav className="ph-chips" ref={navRef} aria-label="Browse">
        <button type="button" className="ph-chip ph-chip-x" aria-label="Back to everything" onClick={() => onView({ kind: "all" })}>
          <IconClose size={20} stroke={2} />
        </button>
        {label && (
          <button type="button" className="ph-chip" aria-pressed onClick={() => view.kind === "genre" && view.type && onView({ kind: "type", type: view.type })}>
            {label}
          </button>
        )}
        <button type="button" className="ph-chip" aria-pressed={view.kind === "genre" || undefined} onClick={() => categories.set(scope)}>
          {view.kind === "genre" ? view.genre : "Categories"}
          <IconChevronDown size={14} />
        </button>
      </nav>
    );
  }
  return (
    <nav className="ph-chips" ref={navRef} aria-label="Browse">
      <button type="button" className="ph-chip" onClick={() => onView({ kind: "type", type: "series" })}>
        Shows
      </button>
      <button type="button" className="ph-chip" onClick={() => onView({ kind: "type", type: "movie" })}>
        Movies
      </button>
      <button type="button" className="ph-chip" onClick={() => categories.set("all")}>
        Categories
        <IconChevronDown size={14} />
      </button>
    </nav>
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
    let t = 0;
    const schedule = () => {
      t = window.setTimeout(() => {
        const free = !touching.current && !document.hidden && !document.querySelector(".ps-layer, .sheet, .ph-list-overlay, .ph-sources-overlay, .player-layer");
        if (free) go(1);
        else schedule();
      }, ADVANCE_MS);
    };
    schedule();
    return () => window.clearTimeout(t);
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
    el.addEventListener("pointerup", onEnd, { passive: true });
    el.addEventListener("pointercancel", onEnd, { passive: true });
    return () => {
      if (raf) cancelAnimationFrame(raf);
      el.removeEventListener("pointerdown", onDown);
      el.removeEventListener("pointermove", onMove);
      el.removeEventListener("pointerup", onEnd);
      el.removeEventListener("pointercancel", onEnd);
    };
  }, [items.length, go]);

  const { navigate } = useNavigation();
  const intent = useIntent(item);
  const open = useCallback(() => navigate({ name: "detail", type: item.type, id: item.id, preview: item }), [navigate, item]);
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
          if (e.key === "Enter") open();
          if (e.key === "ArrowRight") go(1);
          if (e.key === "ArrowLeft") go(-1);
        }}
        style={{ "--dir": dir } as CSSProperties}
        {...intent}
      >
        <div className="ph-hero-window">
          {/* The title coming in, over the one it replaces (first in the tree: the card's picture for the sheet). */}
          <HeroArt key={`${safeIndex}:${item.id}`} item={item} entering={prev >= 0} />
          {prev >= 0 && items[prev] && <HeroArt key={`${prev}:${items[prev].id}`} item={items[prev]} under />}
        </div>
        <div className="ph-hero-shade" aria-hidden />
        <HeroBody key={item.id} item={item} kicker={kicker?.(safeIndex)} wide={wide} />
      </div>
    </div>
  );
});

/** A featured title's picture, placed on its subject. */
const HeroArt = memo(function HeroArt({ item, entering, under }: { item: MetaPreview; entering?: boolean; under?: boolean }) {
  const art = heroBackdropUrl(item.background ?? item.poster);
  const focus = useArtFocus(art, true);
  return (
    <Img
      className="ph-hero-art"
      data-entering={entering || undefined}
      data-under={under || undefined}
      src={art}
      alt=""
      loading="eager"
      style={focus.style}
      draggable={false}
    />
  );
});

/** The title's logo, its kind and genres, and Play (which plays: the next episode or where you left off) beside My List. */
const HeroBody = memo(function HeroBody({ item, kicker, wide }: { item: MetaPreview; kicker?: string; wide?: boolean }) {
  const { data: progress } = useProgress(item.id);
  const { inLibrary, toggle } = useLibraryToggle(item);
  const [playing, setPlaying] = useState(false);
  const [logoFailed, setLogoFailed] = useState(false);
  const series = item.type === "series";
  const started = !!progress?.some((p) => p.position > 30 && p.duration && p.position / p.duration < 0.95);
  const donePlaying = useCallback(() => setPlaying(false), []);
  const onLogoFail = useCallback(() => setLogoFailed(true), []);
  const warmPlay = useCallback(() => {
    void PlayNow.preload().catch(() => {});
    preloadSourcesOverlay();
    void prefetchMeta(item.type, item.id);
    if (item.type === "movie") void prefetchStreams(item.type, item.id);
  }, [item.type, item.id]);
  return (
    <div className="ph-hero-body">
      {kicker && <span className="ph-hero-kicker">{kicker}</span>}
      {item.logo && !logoFailed ? (
        <Img className="ph-hero-logo" src={sizedArt(item.logo, "w500")} alt={item.name} onFail={onLogoFail} draggable={false} />
      ) : (
        <h2 className="ph-hero-name">{item.name}</h2>
      )}
      <p className="ph-hero-tags">
        <b>{series ? "Show" : "Movie"}</b>
        {(item.genres ?? []).slice(0, 3).map((t) => (
          <span key={t}>
            <i aria-hidden>✦</i>
            {t}
          </span>
        ))}
      </p>
      {wide && item.description && <p className="ph-hero-desc">{item.description}</p>}
      <div className="ph-hero-actions">
        <button
          type="button"
          className="ph-btn ph-btn-white"
          onPointerDown={warmPlay}
          onClick={(e) => {
            e.stopPropagation();
            setPlaying(true);
          }}
        >
          <IconPlay size={22} />
          {started ? "Resume" : "Play"}
        </button>
        <button
          type="button"
          className="ph-btn ph-btn-glass"
          aria-pressed={inLibrary}
          onClick={(e) => {
            e.stopPropagation();
            toggle();
          }}
        >
          {inLibrary ? <IconCheck size={24} stroke={2} /> : <IconPlus size={24} stroke={2} />}
          My List
        </button>
      </div>
      {playing && (
        <Suspense fallback={null}>
          <PlayNow item={item} onDone={donePlaying} />
        </Suspense>
      )}
    </div>
  );
});

/** A Home shelf: held as grey posters until it's near the screen, then its titles. */
const ShelfRow = memo(function ShelfRow({ shelf, eager, exclude }: { shelf: Shelf; eager: boolean; exclude: Set<string> }) {
  const [ref, near] = useNearViewport<HTMLDivElement>(eager);
  const { items, skip } = useShelfItems(shelf, near, exclude);
  useOffscreenMark(ref, !items && !skip);
  const { navigate } = useNavigation();
  const to = useMemo(() => shelfRoute(shelf), [shelf]);
  const onMore = useMemo(() => (to ? () => navigate(to) : undefined), [to, navigate]);
  return (
    <div ref={ref} className="ph-row-slot">
      {!skip && <Row title={shelf.title} items={items} onMore={onMore} />}
    </div>
  );
});

/** One of the user's add-on catalogs, as a row; left out when it fails or has nothing. */
const AddonRow = memo(function AddonRow({ catalog }: { catalog: AddonCatalog }) {
  const [ref, near] = useNearViewport<HTMLDivElement>();
  const { data: found, isError } = useAddonCatalogRow(catalog, near);
  const data = useBrowseVisible(useListable(found));
  useOffscreenMark(ref, !data && !isError);
  const { navigate } = useNavigation();
  const onMore = useCallback(
    () => navigate({ name: "discover", type: catalog.type, catalog: catalog.id, addon: catalog.addon }),
    [navigate, catalog.type, catalog.id, catalog.addon],
  );
  return (
    <div ref={ref} className="ph-row-slot" data-addon-row={catalog.id}>
      {!isError && !(data && !data.length) && (
        <Row title={catalogTitle(catalog)} items={data} onMore={onMore} />
      )}
    </div>
  );
});
