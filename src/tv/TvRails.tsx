import {
  Children,
  createContext,
  memo,
  useCallback,
  useContext,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type FocusEvent,
  type ReactNode,
  type RefObject,
} from "react";
import { CardRating } from "../components/ImdbBadge";
import { Img } from "../components/Img";
import { LogoOrName, ProgressBar, useCardArt } from "../components/title/Card";
import { isAnimePreview, useEntryShown, type EntryAt } from "../lib/anime";
import { episodeCode, formatRemaining } from "../lib/format";
import { prefetchMeta, preloadImage, useCatalog, useMeta, useRecommend } from "../lib/net";
import { useUpNextContinueWatching, type ContinueEntry } from "../lib/library";
import { useNavigation } from "../lib/router";
import { cardArtUrl, detailBackdropUrl, useArtGate, useCardIntent } from "../lib/ui";
import { useBrowseShelf, useListable, type Shape, type Shelf } from "../lib/catalog";
import type { MetaPreview, Progress } from "../lib/types";
import { Facts, StageProvider, TvStage, titleFacts, useHasStage, useStage, useStageSeed, useStagedTitle, type StageEntry } from "./TvStage";
import { isMenuKey, openCardMenu } from "./TvCardMenu";
import { refocusNear } from "./spatial";
import { Skeleton } from "../components/ui/Skeleton";

/** Resting on a card this long means interest: fetch its page ahead. Longer than desktop — a held D-pad passes every card. */
const INTENT_MS = 450;

/**
 * How a browse screen lays its rails out (TvBrowse's `layout`). "shelves" (the Library): no stage, every
 * card a poster, the focused one opening out to the title's backdrop, its details under its own row.
 */
const ShelvesLayout = createContext(false);

/** Card rating visibility/placement from Settings so TvCard skips mounting hidden <CardRating> nodes. */
export const TvCardRatingsContext = createContext<{ show: boolean; position: "poster" | "below" }>({
  show: false,
  position: "poster",
});

/** Only the top rows of a stage-layout browse screen can win initial stage seeding. */
const StageSeedAllowed = createContext(true);

/** Shared IntersectionObserver so off-screen landscape cards defer TitleLogo fetches & pixel probing. */
let nearIo: IntersectionObserver | null | undefined;
const nearCallbacks = new WeakMap<Element, () => void>();
function getNearObserver() {
  if (nearIo === undefined) {
    nearIo =
      typeof IntersectionObserver === "undefined"
        ? null
        : new IntersectionObserver(
            (entries) => {
              for (const e of entries) {
                if (!e.isIntersecting) continue;
                const cb = nearCallbacks.get(e.target);
                nearCallbacks.delete(e.target);
                nearIo!.unobserve(e.target);
                cb?.();
              }
            },
            { rootMargin: "200px 100% 200px 100%" },
          );
  }
  return nearIo;
}

function useNearViewport(ref: RefObject<Element | null>, enabled: boolean) {
  const [seen, setSeen] = useState(() => !enabled || typeof IntersectionObserver === "undefined");
  useEffect(() => {
    if (!enabled || seen) return;
    const node = ref.current;
    const io = getNearObserver();
    if (!node || !io) {
      setSeen(true);
      return;
    }
    nearCallbacks.set(node, () => setSeen(true));
    io.observe(node);
    return () => {
      nearCallbacks.delete(node);
      io.unobserve(node);
    };
  }, [enabled, seen, ref]);
  return [seen, setSeen] as const;
}

const RAIL_WINDOW_THRESHOLD = 24;
const RAIL_WINDOW_OVERSCAN = 6;
const RAIL_SLEEP_MS = 280;

/**
 * Horizontal windowing for long TV rails (>24 items, e.g. Library Saved/Watched/Playlists & TvPerson).
 * Tracks both `scrollLeft` and focused child index so fast held D-pad sweeps never outrun the rendered slice.
 */
function useTvRailWindow(trackRef: RefObject<HTMLDivElement | null>, count: number) {
  const active = count > RAIL_WINDOW_THRESHOLD;
  const [metrics, setMetrics] = useState({ width: 220, gap: 20 });
  const metricsRef = useRef(metrics);
  metricsRef.current = metrics;

  const [range, setRange] = useState(() =>
    active ? { start: 0, end: Math.min(count, RAIL_WINDOW_OVERSCAN * 2 + 10) } : { start: 0, end: count },
  );
  const rangeRef = useRef(range);
  rangeRef.current = range;

  const [prevCount, setPrevCount] = useState(count);
  if (prevCount !== count) {
    setPrevCount(count);
    const next = active ? { start: 0, end: Math.min(count, RAIL_WINDOW_OVERSCAN * 2 + 10) } : { start: 0, end: count };
    if (range.start !== next.start || range.end !== next.end) setRange(next);
  }

  const updateFromScroll = useCallback(() => {
    if (!active) return;
    const el = trackRef.current;
    if (!el) return;
    const { width, gap } = metricsRef.current;
    const stride = Math.max(1, width + gap);
    const visStart = Math.floor(el.scrollLeft / stride);
    const visCount = Math.ceil((el.clientWidth || 1600) / stride);
    const nextStart = Math.max(0, visStart - RAIL_WINDOW_OVERSCAN);
    const nextEnd = Math.min(count, visStart + visCount + RAIL_WINDOW_OVERSCAN);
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
  }, [active, count, trackRef]);

  const ensureIndex = useCallback(
    (idx: number) => {
      if (!active) return;
      const cur = rangeRef.current;
      const margin = Math.max(2, RAIL_WINDOW_OVERSCAN - 2);
      if ((idx >= cur.start + margin || cur.start === 0) && (idx < cur.end - margin || cur.end >= count)) return;
      const el = trackRef.current;
      const { width, gap } = metricsRef.current;
      const stride = Math.max(1, width + gap);
      const visCount = Math.ceil((el?.clientWidth || 1600) / stride);
      const nextStart = Math.max(0, idx - RAIL_WINDOW_OVERSCAN);
      const nextEnd = Math.min(count, Math.max(idx + RAIL_WINDOW_OVERSCAN + 2, nextStart + visCount + RAIL_WINDOW_OVERSCAN));
      setRange((prev) => (prev.start === nextStart && prev.end === nextEnd ? prev : { start: nextStart, end: nextEnd }));
    },
    [active, count, trackRef],
  );

  useLayoutEffect(() => {
    if (!active) return;
    const el = trackRef.current;
    if (!el) return;
    const sample = el.querySelector<HTMLElement>(":scope > :not([data-spacer])");
    if (sample) {
      const w = sample.offsetWidth;
      const cs = getComputedStyle(el);
      const g = parseFloat(cs.columnGap || cs.gap) || 20;
      if (w > 0 && (Math.abs(w - metricsRef.current.width) > 1 || Math.abs(g - metricsRef.current.gap) > 0.5)) {
        metricsRef.current = { width: w, gap: g };
        setMetrics({ width: w, gap: g });
      }
    }
    updateFromScroll();
  }, [active, trackRef, updateFromScroll]);

  const rafRef = useRef(0);
  const onScroll = useCallback(() => {
    if (!active || rafRef.current) return;
    rafRef.current = requestAnimationFrame(() => {
      rafRef.current = 0;
      updateFromScroll();
    });
  }, [active, updateFromScroll]);

  const onFocusCapture = useCallback(
    (e: FocusEvent<HTMLDivElement>) => {
      if (!active) return;
      const track = trackRef.current;
      if (!track) return;
      const target = e.target as HTMLElement;
      let domIdx = 0;
      for (let c = track.firstElementChild; c; c = c.nextElementSibling) {
        if (c.hasAttribute("data-spacer")) continue;
        if (c === target || c.contains(target)) {
          ensureIndex(rangeRef.current.start + domIdx);
          return;
        }
        domIdx++;
      }
    },
    [active, trackRef, ensureIndex],
  );

  useEffect(() => () => cancelAnimationFrame(rafRef.current), []);

  if (!active) {
    return { active: false, start: 0, end: count, leadPx: 0, trailPx: 0, onScroll, onFocusCapture };
  }
  const stride = metrics.width + metrics.gap;
  const start = Math.min(range.start, count);
  const end = Math.min(range.end, count);
  const leadPx = start > 0 ? Math.max(0, Math.round(start * stride - metrics.gap)) : 0;
  const trailPx = end < count ? Math.max(0, Math.round((count - end) * stride - metrics.gap)) : 0;
  return { active: true, start, end, leadPx, trailPx, onScroll, onFocusCapture };
}

/**
 * A title on a rail. Focus is the selection, as on any TV: the card lifts,
 * the stage above shows the title, and Enter / A opens it.
 */
export const TvCard = memo(function TvCard({
  item: stored,
  shape,
  artFallbacks,
  progress,
  kicker,
  chip,
  entry,
  watching,
  onOpen,
  localOnly,
  onFocusChange,
  staged,
  stagePending = false,
  logoPending = false,
}: {
  item: MetaPreview;
  shape: Shape;
  /** Pictures to try in turn when the card's own won't load. */
  artFallbacks?: string[];
  progress?: number;
  kicker?: string;
  /** Short label shown on the card itself, e.g. "S2, E4 · 23m left". */
  chip?: string;
  /** The watch progress this card stands for, if it's one video (Continue Watching). */
  entry?: Progress;
  /** The episode being watched (`entry`'s by default): with seasons as separate shows, an anime shows its entry (#22). */
  watching?: string;
  onOpen?: () => void;
  /** Not (yet) one of the app's titles, as with anime from AniList: no page to fetch ahead, no options menu. */
  localOnly?: boolean;
  onFocusChange?: (focused: boolean) => void;
  /** What the stage shows for this card where it isn't the card's own art (the Anime tab's featured row, #325). */
  staged?: MetaPreview;
  /** The stage's art and logo aren't known yet: it shows neither, nor the name for a moment (#343, #431). */
  stagePending?: boolean;
  /** The card's logo isn't known yet: the name waits a moment for it (#343). */
  logoPending?: boolean;
}) {
  const { navigate } = useNavigation();
  const { item, entry: shownEntry } = useEntryShown(stored, watching ?? entry?.videoId);
  const onStage = staged ?? item;
  const stage = useStage();
  const hasStage = useHasStage();
  const seedStage = useStageSeed();
  const seedAllowed = useContext(StageSeedAllowed);
  const shelves = useContext(ShelvesLayout);
  const ratings = useContext(TvCardRatingsContext);
  // On the shelves every card is a poster, whatever the rail asked for; focus opens it out (`wide`).
  const look: Shape = shelves ? "poster" : shape;
  // The backdrop is only fetched while the card has focus (and released after collapse on blur).
  const [woke, setWoke] = useState(false);
  const sleepTimer = useRef<number>(undefined);
  const el = useRef<HTMLButtonElement>(null);
  const [nearViewport, setNearViewport] = useNearViewport(el, look === "landscape");
  const intent = useCardIntent(() => {
    if (!localOnly) prefetchMeta(item.type, item.id);
    preloadImage(detailBackdropUrl(item.background));
  }, INTENT_MS);
  useEffect(() => () => window.clearTimeout(sleepTimer.current), []);
  // Show on the stage until something is focused, if this is the first card of a top row.
  useEffect(() => {
    if (!seedAllowed || !el.current) return;
    const prev = el.current.previousElementSibling;
    if (prev && !prev.hasAttribute("data-spacer")) return;
    seedStage({ item: onStage, kicker, pending: stagePending }, el.current);
    // Again once a placeholder title (a playlist entry still loading) fills in, or better art arrives.
  }, [seedAllowed, seedStage, item.id, onStage.name, onStage.background, onStage.logo, stagePending]);
  // Art that won't load falls back to the title, not an empty frame; better art arriving gets a fresh try.
  const preferred = cardArtUrl(look === "poster" ? (item.poster ?? item.background) : (item.background ?? item.poster), look);
  const sizedFallbacks = useMemo(
    () => artFallbacks?.map((u) => cardArtUrl(u, look)).filter((u): u is string => !!u),
    [artFallbacks, look],
  );
  const { shown: art, onError: onArtError } = useCardArt(preferred);
  // The logo and name wait for the art (#173).
  const gate = useArtGate(art, sizedFallbacks);
  // An anime shown by its entry opens that entry (TvAnimeDetail takes it on to the title's page with just its episodes).
  const open = onOpen ?? (() => navigate(shownEntry ? { name: "anime-detail", id: shownEntry.anilist } : { name: "detail", type: item.type, id: item.id, preview: item }));

  return (
    <button
      ref={el}
      className="tv-card"
      data-shape={look}
      aria-label={item.name}
      onClick={open}
      onFocus={() => {
        window.clearTimeout(sleepTimer.current);
        if (shelves) setWoke(true);
        if (!nearViewport) setNearViewport(true);
        stage({ item: onStage, kicker, pending: stagePending });
        onFocusChange?.(true);
        intent.onFocus();
      }}
      onBlur={() => {
        intent.onBlur();
        onFocusChange?.(false);
        if (shelves) {
          window.clearTimeout(sleepTimer.current);
          sleepTimer.current = window.setTimeout(() => {
            if (!el.current?.hasAttribute("data-menu-open")) setWoke(false);
          }, RAIL_SLEEP_MS);
        }
      }}
      // Options: X / Square on a controller (sent as the Menu key), the Menu key, or a right-click.
      onKeyDown={(e) => {
        if (localOnly || !isMenuKey(e)) return;
        e.preventDefault();
        openCardMenu({ item: stored, entry, anchor: e.currentTarget });
      }}
      onContextMenu={(e) => {
        e.preventDefault();
        if (localOnly) return;
        e.currentTarget.focus({ preventScroll: true });
        openCardMenu({ item: stored, entry, anchor: e.currentTarget });
      }}
    >
      <span className="tv-card-frame" {...gate}>
        {art ? (
          <Img src={art} fallbacks={sizedFallbacks} alt="" className="tv-card-img" onFail={onArtError} />
        ) : (
          <span className="tv-card-fallback">{item.name}</span>
        )}
        {look === "landscape" && art && (
          <>
            <span className="tv-card-scrim art-after" />
            {nearViewport && (
              <LogoOrName logo={item.logo} logos={item.logos} pending={logoPending} alt="" logoClass="tv-card-logo" name={<span className="tv-card-name art-after">{item.name}</span>} />
            )}
          </>
        )}
        {shelves && <WideArt item={item} awake={woke} localOnly={localOnly} />}
        {chip && <span className="tv-card-chip">{chip}</span>}
        {progress != null && <ProgressBar fraction={progress} />}
        {look === "poster" && ratings.show && ratings.position === "poster" && <CardRating rating={item.imdbRating} placement="poster" />}
      </span>
      {look === "poster" && ratings.show && ratings.position !== "poster" && <CardRating rating={item.imdbRating} />}
      {!hasStage && look === "poster" && item.name && (
        <span className="tv-card-caption" aria-hidden>
          {item.name}
        </span>
      )}
    </button>
  );
});

/**
 * A shelves card opened out (focused): the title's backdrop and logo across the wider frame, over its poster.
 * Its logo comes from the title's page where the card doesn't carry one (the history only knows the art).
 */
function WideArt({ item, awake, localOnly }: { item: MetaPreview; awake: boolean; localOnly?: boolean }) {
  const meta = useMeta(item.type, item.id, awake && !item.logo && !localOnly && !isAnimePreview(item.id));
  const logo = item.logo ?? meta.data?.logo ?? undefined;
  const logos = item.logos ?? meta.data?.logos;
  const art = cardArtUrl(item.background ?? item.poster, "landscape");
  return (
    <span className="tv-card-wide" aria-hidden>
      {awake && art && <Img src={art} alt="" className="tv-card-img" />}
      <span className="tv-card-scrim" />
      {awake && (
        <LogoOrName logo={logo} logos={logos} pending={meta.isLoading} alt="" logoClass="tv-card-logo" name={<span className="tv-card-name">{item.name}</span>} />
      )}
    </span>
  );
}

/** One horizontal shelf. Its focused card stays pinned to the left edge as it scrolls. */
export function TvRail({
  title,
  note,
  shelfInfo = true,
  children,
}: {
  title?: string;
  note?: string;
  /** On shelves layout, whether this rail shows a title-info block underneath (false for Arrange). */
  shelfInfo?: boolean;
  children: ReactNode;
}) {
  const shelves = useContext(ShelvesLayout);
  const trackRef = useRef<HTMLDivElement>(null);
  const list = Children.toArray(children);
  const win = useTvRailWindow(trackRef, list.length);
  const visible = win.active ? list.slice(win.start, win.end) : children;
  const hasInfo = shelves && shelfInfo;
  const body = (
    <>
      {title && (
        <h2 className="tv-rail-title">
          {title}
          {note && <span className="tv-rail-note"> · {note}</span>}
        </h2>
      )}
      <div
        ref={trackRef}
        className="tv-rail-track"
        data-nav-rail
        onScroll={win.active ? win.onScroll : undefined}
        onFocusCapture={win.active ? win.onFocusCapture : undefined}
      >
        {win.leadPx > 0 && <span className="tv-rail-spacer" data-spacer="lead" aria-hidden style={{ width: win.leadPx }} />}
        {visible}
        {win.trailPx > 0 && <span className="tv-rail-spacer" data-spacer="trail" aria-hidden style={{ width: win.trailPx }} />}
      </div>
    </>
  );
  return (
    <section className="tv-rail" data-nav-row data-nav-memory data-has-shelf-info={hasInfo || undefined}>
      {/* On the shelves each row is its own stage: its focused title's details sit under it. */}
      {hasInfo ? <StageProvider render={(entry) => <TvShelfInfo entry={entry} />}>{body}</StageProvider> : body}
    </section>
  );
}

/**
 * Under a shelves row (placed after the cards by CSS): the focused title's facts and synopsis, which a
 * stage shows above the rails elsewhere. Only the row you're on shows it (tv.css).
 */
function TvShelfInfo({ entry }: { entry: StageEntry | null }) {
  const { shown } = useStagedTitle(entry);
  return (
    <div className="tv-shelf-info" aria-live="polite">
      {shown && (
        <div key={shown.id} className="tv-shelf-info-body">
          {entry?.kicker && <p className="tv-stage-kicker">{entry.kicker}</p>}
          <Facts facts={titleFacts(shown)} />
          {shown.description && <p className="tv-shelf-description">{shown.description}</p>}
        </div>
      )}
    </div>
  );
}

/**
 * A shelf still loading. Its first card can take focus, so moving down stops here instead of
 * jumping over it (test report 1, item 20); when the cards arrive, focus moves onto them.
 * When `idle` (far off-screen before lookahead enables the shelf), draws a single static
 * placeholder with zero shimmer GPU layers.
 */
export function TvSkeletonRail({ title, shape, count = 8, note, idle = false }: { title?: string; shape: Shape; count?: number; note?: string; idle?: boolean }) {
  const first = useRef<HTMLSpanElement>(null);
  const hasStage = useHasStage();
  const shelves = useContext(ShelvesLayout);
  useLayoutEffect(
    () => () => {
      const el = first.current;
      if (el && document.activeElement === el) refocusNear(el.getBoundingClientRect());
    },
    [],
  );
  if (idle) {
    return (
      <TvRail title={title} note={note}>
        <span ref={first} className="tv-card tv-card-skeleton" data-shape={shape} data-idle tabIndex={0} role="img" aria-label="Loading" data-nav-loading>
          <span className="tv-card-frame" />
          {!hasStage && !shelves && shape === "poster" && <span className="tv-card-caption" aria-hidden />}
        </span>
      </TvRail>
    );
  }
  return (
    <TvRail title={title} note={note}>
      {Array.from({ length: count }, (_, i) =>
        i === 0 ? (
          <span key={i} ref={first} className="tv-card tv-card-skeleton" data-shape={shape} tabIndex={0} role="img" aria-label="Loading" data-nav-loading>
            <Skeleton as="span" className="tv-card-frame" />
            {!hasStage && !shelves && shape === "poster" && <span className="tv-card-caption" aria-hidden />}
          </span>
        ) : (
          <span key={i} className="tv-card tv-card-skeleton" data-shape={shape} aria-hidden>
            <Skeleton as="span" className="tv-card-frame" />
          </span>
        ),
      )}
    </TvRail>
  );
}

/** `watching`: title id → the episode last watched, for saved anime shown by their entry (#22). */
export const TvItemsRail = memo(function TvItemsRail({
  title,
  items: given,
  shape,
  watching,
  saved,
}: {
  title: string;
  items?: MetaPreview[];
  shape: Shape;
  watching?: ReadonlyMap<string, string>;
  /** The user's own titles: all of them, even ones a catalog's list would leave out (#337). */
  saved?: boolean;
}) {
  const listed = useListable(given);
  const items = saved ? given : listed;
  if (!items) return <TvSkeletonRail title={title} shape={shape} />;
  if (!items.length) return null;
  return (
    <TvRail title={title}>
      {items.map((item) => (
        <TvCard key={item.id} item={item} shape={shape} watching={watching?.get(item.id)} />
      ))}
    </TvRail>
  );
});

/** With fewer fresh titles than this, a shelf shows its full list, repeats and all. */
const MIN_FRESH = 6;

/** A day's shelf (lib/catalog/shelves.ts), fetched once it's close to the focused row. */
export const TvShelfRail = memo(function TvShelfRail({ shelf, enabled, exclude }: { shelf: Shelf; enabled: boolean; exclude: Set<string> }) {
  const isCatalog = shelf.kind === "catalog";
  const catalog = useCatalog(shelf.type, isCatalog ? shelf.id : "", isCatalog ? shelf.genre : undefined, enabled && isCatalog);
  const recommended = useRecommend(shelf.type, isCatalog ? "" : shelf.seed, enabled && !isCatalog);
  const { data: found, isError } = isCatalog ? catalog : recommended;
  // Hidden and watched titles go too, and a shelf they leave short loads more (lib/catalog/browseFilter.ts).
  const data = useBrowseShelf(found, isCatalog ? { type: shelf.type, id: shelf.id, genre: shelf.genre } : undefined);
  const items = useMemo(() => {
    if (!data) return undefined;
    const fresh = data.filter((m) => !exclude.has(m.id));
    return fresh.length >= MIN_FRESH || shelf.kind === "because" ? fresh : data;
  }, [data, exclude, shelf.kind]);

  if (isError) return null;
  if (!enabled && !items) return <TvSkeletonRail title={shelf.title} shape={shelf.shape} idle />;
  if (shelf.kind === "because" && items && items.length < 4) return null;
  return <TvItemsRail title={shelf.title} items={items} shape={shelf.shape} />;
});

/** Pick up where you left off: straight into the player, no detour. */
export function TvContinueRail() {
  const entries = useUpNextContinueWatching();
  if (!entries.length) return null;
  return (
    <TvRail title="Continue Watching">
      {entries.map((cw) => (
        <TvContinueCard key={cw.progress.videoId} cw={cw} />
      ))}
    </TvRail>
  );
}

/**
 * With seasons as separate shows, an anime's episode goes by its number in its entry (#22). The title's logo over the
 * art, as desktop's Continue Watching (#437): the title page's logos, checked by `TitleLogo`; nothing in its place while
 * the title loads (#343), the name where there's none. An entry of a show goes by its own name.
 */
const TvContinueCard = memo(function TvContinueCard({ cw }: { cw: ContinueEntry }) {
  const { progress: p, upNext } = cw;
  const { navigate } = useNavigation();
  const plain = useMemo(() => continueItem(p), [p]);
  const { entry } = useEntryShown(plain, p.videoId);
  const meta = useMeta(p.type, p.metaId, !entry);
  const stored = useMemo(
    () => (entry || !meta.data ? plain : { ...plain, logo: meta.data.logo ?? undefined, logos: meta.data.logos }),
    [plain, entry, meta.data],
  );
  const onOpen = useCallback(
    () => navigate({ name: "player", type: p.type, metaId: p.metaId, videoId: p.videoId }),
    [navigate, p.type, p.metaId, p.videoId],
  );
  return (
    <TvCard
      item={stored}
      logoPending={!entry && meta.isLoading}
      shape="landscape"
      progress={!upNext && p.duration ? p.position / p.duration : undefined}
      kicker={continueKicker(p, entry, upNext)}
      chip={continueChip(p, entry, upNext)}
      entry={p}
      onOpen={onOpen}
    />
  );
});

const continueItem = (p: Progress): MetaPreview => ({
  id: p.metaId,
  type: p.type,
  name: p.name,
  background: p.background,
  poster: p.poster,
});

const episodeOf = (p: Progress, entry?: EntryAt) => (entry ? `Episode ${entry.number}` : p.season != null ? episodeCode(p.season, p.episode) : null);

/** The short form for the card itself: episode code (shows only) and time left (or Up Next). */
function continueChip(p: Progress, entry?: EntryAt, upNext?: boolean) {
  return [episodeOf(p, entry), upNext ? "Up Next" : formatRemaining(p.position, p.duration)].filter(Boolean).join(" · ");
}

function continueKicker(p: Progress, entry?: EntryAt, upNext?: boolean) {
  const episode = episodeOf(p, entry);
  const where = episode ? `${episode}${p.episodeTitle ? ` · ${p.episodeTitle}` : ""}` : null;
  return [upNext ? "Up Next" : null, where, upNext ? null : formatRemaining(p.position, p.duration)].filter(Boolean).join(" · ");
}

/** Rows ahead of the focused one that load in advance, so moving down never waits. */
const LOOKAHEAD = 3;

export interface RailRow {
  key: string;
  render: (near: boolean) => ReactNode;
}

/**
 * One row of a browse screen. Moving to another row re-renders only the rows whose `near` changes,
 * not every shelf and card on the page each step of a held direction (#36).
 */
const BrowseRow = memo(function BrowseRow({ row, near }: { row: RailRow; near: boolean }) {
  return row.render(near);
});

/**
 * A browse screen: the stage on top, rails below. The focused rail always
 * sits at the same height just under the stage — moving down slides the
 * rails up rather than moving your eye down the screen.
 *
 * `layout="shelves"` (the Library): no stage and no colour from the art, just rows on black under the
 * navbar; the focused row sits at the top with its focused title's details under it (ShelvesLayout).
 */
export function TvBrowse({ rows, layout = "stage" }: { rows: RailRow[]; layout?: "stage" | "shelves" }) {
  const [maxRow, setMaxRow] = useState(0);
  const railsRef = useRef<HTMLDivElement>(null);
  const onFocus = useCallback((e: FocusEvent<HTMLDivElement>) => {
    const row = (e.target as HTMLElement).closest<HTMLElement>("[data-row]");
    if (!row) return;
    const idx = Number(row.dataset.row);
    setMaxRow((m) => (idx > m ? idx : m));
  }, []);
  // On shelves layout, mark the first title shelf so its info displays before focus enters the rails (zero :has()).
  useLayoutEffect(() => {
    if (layout !== "shelves" || !railsRef.current) return;
    const el = railsRef.current;
    const prev = el.querySelector<HTMLElement>("[data-first-shelf]");
    const next = el.querySelector<HTMLElement>(".tv-rail[data-has-shelf-info]");
    if (prev && prev !== next) prev.removeAttribute("data-first-shelf");
    if (next && next !== prev) next.setAttribute("data-first-shelf", "");
  }, [layout, rows]);
  const rails = (
    <div ref={railsRef} className="tv-rails" data-nav-scroll="start" onFocus={onFocus}>
      {rows.map((r, i) => {
        const near = i <= maxRow + LOOKAHEAD;
        return (
          <div key={r.key} data-row={i} data-offscreen={!near || undefined}>
            <StageSeedAllowed.Provider value={layout === "shelves" || i <= 1}>
              <BrowseRow row={r} near={near} />
            </StageSeedAllowed.Provider>
          </div>
        );
      })}
    </div>
  );
  return (
    <div className="tv-browse" data-layout={layout}>
      {layout === "shelves" ? (
        <ShelvesLayout.Provider value>{rails}</ShelvesLayout.Provider>
      ) : (
        <StageProvider render={(entry) => <TvStage entry={entry} />}>{rails}</StageProvider>
      )}
    </div>
  );
}
