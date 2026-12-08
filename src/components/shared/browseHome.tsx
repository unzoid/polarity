import { useQuery } from "@tanstack/react-query";
import { Fragment, memo, Suspense, useCallback, useEffect, useMemo, useRef, useState, type CSSProperties, type ReactNode, type RefObject } from "react";
import { prefetchTitlePage, useEntryShown } from "../../lib/anime";
import { api } from "../../lib/api";
import {
  BROWSE_GENRES, catalogKey, catalogTitle, genreLabel, progressItem, shelfKey, shelfRoute,
  useAddonCatalogRow, useBrowseVisible, useListable, type AddonCatalog, type Shelf,
} from "../../lib/catalog";
import { formatRemaining } from "../../lib/format";
import { useT, type TranslateFn } from "../../lib/i18n";
import { dismissUpNext, type ContinueEntry } from "../../lib/library";
import { keys, useProgress } from "../../lib/net";
import { useNavigation } from "../../lib/router";
import type { ContentType, MetaPreview, Progress } from "../../lib/types";
import { cardArtUrl, heroBackdropUrl, lazyNamed, prefersReducedMotion, sizedArt, useCardIntent, useNearViewport, useOffscreenMark } from "../../lib/ui";
import { IconCheck, IconChevronDown, IconChevronRight, IconClose, IconPlay, IconPlus } from "../../phone/icons";
import { useArtTint } from "../../phone/tint";
import { useHomeFeed, useShelfItems } from "../../screens/homeFeed";
import { cardMenu } from "../CardMenu";
import { useArtFocus } from "../DetailArt";
import { Play } from "../icons";
import { Img } from "../Img";
import { useIntent } from "../PosterCard";
import { ArtTitle } from "../title/Card";
import { LibraryButton, useLibraryToggle } from "../title/LibraryButton";
import { TitleHeading } from "../title/TitleHeading";
import { Button } from "../ui/Button";
import { ChipCaret, tintToStyle } from "./browseSection";

const PlayNow = lazyNamed(() => import("../../phone/PlayNow"), "PlayNow");

export type HomeView = { kind: "all" } | { kind: "type"; type: ContentType } | { kind: "genre"; genre: string; type?: ContentType };

const FEATURED = 6, EAGER_ROWS = 2, NONE = new Set<string>(), DESK_BLOCKER = ".dk-layer, .dk-pushed, .player-layer, .t3s";

function genreShelves(genre: string, alternating: boolean, t: TranslateFn, only?: ContentType): Shelf[] {
  const types: ContentType[] = (only ? [only] : (["series", "movie"] as const)).filter((ty) => BROWSE_GENRES[ty].includes(genre));
  const wide = alternating ? "landscape" : "poster";
  const label = genreLabel(genre, t);
  return [
    ...types.map((type): Shelf => ({
      kind: "catalog", type, id: "popular", genre,
      title: type === "movie" ? t("browse.shelf.popularGenreMovies", { genre: label }) : t("browse.shelf.popularGenreShows", { genre: label }),
      shape: wide,
    })),
    ...types.map((type): Shelf => ({
      kind: "catalog", type, id: "new", genre,
      title: type === "movie" ? t("browse.shelf.newGenreMovies", { genre: label }) : t("browse.shelf.newGenreShows", { genre: label }),
      shape: "poster",
    })),
    ...types.map((type): Shelf => ({
      kind: "catalog", type, id: "top_rated", genre,
      title: type === "movie" ? t("browse.shelf.criticallyAcclaimedGenreMovies", { genre: label }) : t("browse.shelf.criticallyAcclaimedGenreShows", { genre: label }),
      shape: wide,
    })),
  ];
}

function typeExtras(type: ContentType, have: Shelf[], alternating: boolean, t: TranslateFn): Shelf[] {
  const seen = new Set(have.map((s) => shelfKey(s).join("/")));
  const kind = type === "movie" ? t("nav.movies") : t("browse.shows");
  return BROWSE_GENRES[type]
    .map((genre, i): Shelf => ({
      kind: "catalog", type, id: "popular", genre,
      title: t("browse.discover.genreOfKind", { genre: genreLabel(genre, t), kind }),
      shape: alternating && i % 2 === 0 ? "landscape" : "poster",
    }))
    .filter((s) => !seen.has(shelfKey(s).join("/")));
}

export function useHomeController(view: HomeView, { requireBackdrop, alternatingShapes }: { requireBackdrop: boolean; alternatingShapes: boolean }) {
  const t = useT();
  const { items, shelves, excludes, settings, addonRows } = useHomeFeed();
  const typed = view.kind === "all" ? undefined : view.type;
  const featured = useMemo(() => {
    const of = typed ? (items ?? []).filter((m) => m.type === typed) : (items ?? []);
    const withGenre = view.kind === "genre" ? of.filter((m) => m.genres?.includes(view.genre)) : of;
    const chosen = withGenre.length ? withGenre : view.kind === "all" ? of : [];
    return (requireBackdrop ? chosen.filter((m) => m.background) : chosen).slice(0, FEATURED);
  }, [items, typed, view, requireBackdrop]);
  const [shown, setShown] = useState(0);
  const current = featured[Math.min(shown, featured.length - 1)];
  const rows = useMemo((): { shelf: Shelf; exclude: Set<string> }[] => {
    if (view.kind === "genre") return genreShelves(view.genre, alternatingShapes, t, view.type).map((shelf) => ({ shelf, exclude: NONE }));
    const all = shelves.map((shelf, i) => ({ shelf, exclude: excludes[i] }));
    if (!typed) return all;
    const own = all.filter((r) => r.shelf.type === typed);
    return [...own, ...typeExtras(typed, own.map((r) => r.shelf), alternatingShapes, t).map((shelf) => ({ shelf, exclude: NONE }))];
  }, [view, shelves, excludes, typed, alternatingShapes, t]);
  const tint = useArtTint(current ? sizedArt(current.background ?? current.poster, "w300") : undefined);
  const tintStyle = useMemo<CSSProperties | undefined>(() => tintToStyle(tint), [tint]);
  return { items, typed, featured, setShown, rows, tint, tintStyle, settings, addonRows, heroKey: `${view.kind}:${typed ?? ""}:${view.kind === "genre" ? view.genre : ""}` };
}

export function useScrollEdges(ref: RefObject<HTMLDivElement | null>, threshold: number, initialEnd: boolean, dep?: unknown) {
  const [edges, setEdges] = useState({ start: true, end: initialEnd });
  const raf = useRef(0);
  const measure = useCallback(() => {
    const s = ref.current;
    if (!s) return;
    const start = s.scrollLeft <= threshold, end = s.scrollLeft + s.clientWidth >= s.scrollWidth - threshold;
    setEdges((e) => (e.start === start && e.end === end ? e : { start, end }));
  }, [ref, threshold]);
  const onScroll = useCallback(() => { if (!raf.current) raf.current = requestAnimationFrame(() => { raf.current = 0; measure(); }); }, [measure]);
  useEffect(() => {
    const s = ref.current;
    if (!s) return;
    const ro = new ResizeObserver(measure);
    ro.observe(s);
    return () => { cancelAnimationFrame(raf.current); ro.disconnect(); };
  }, [ref, measure]);
  useEffect(() => { measure(); }, [measure, dep]);
  return { edges, onScroll };
}

export function useHeroCarousel<T extends { background?: string; poster?: string }>(
  items: readonly T[], onShown: (i: number) => void, cardRef: RefObject<HTMLElement | null>, pausedRef: RefObject<boolean>,
  { pageSelector, blockerSelector, ms, preloadNext = true }: { pageSelector: string; blockerSelector: string; ms: number; preloadNext?: boolean },
) {
  const [{ index, prev, dir }, setState] = useState({ index: 0, prev: -1, dir: 1 });
  const go = useCallback((step: 1 | -1) => setState((s) => ({ index: (s.index + step + items.length) % items.length, prev: s.index, dir: step })), [items.length]);
  useEffect(() => onShown(index), [index, onShown]);
  useEffect(() => {
    const next = preloadNext && items.length ? items[(index + 1) % items.length] : undefined;
    const url = next && heroBackdropUrl(next.background ?? next.poster);
    if (url) new Image().src = url;
  }, [index, items, preloadNext]);
  useEffect(() => {
    if (items.length < 2 || prefersReducedMotion()) return;
    const t = window.setInterval(() => {
      const page = cardRef.current?.closest<HTMLElement>(pageSelector);
      if (!pausedRef.current && !document.hidden && page?.dataset.active === "true" && !document.querySelector(blockerSelector)) go(1);
    }, ms);
    return () => window.clearInterval(t);
  }, [items.length, cardRef, pausedRef, pageSelector, blockerSelector, ms, go]);
  return { index: Math.min(index, Math.max(0, items.length - 1)), prev, dir, go };
}

export function HeroSlideArt({ className, item, entering, under }: { className: string; item: { background?: string; poster?: string }; entering?: boolean; under?: boolean }) {
  const art = heroBackdropUrl(item.background ?? item.poster);
  const focus = useArtFocus(art, true);
  return <Img className={className} data-entering={entering || undefined} data-under={under || undefined} src={art} alt="" loading="eager" style={focus.style} draggable={false} />;
}

export function HeroBrand({ logo, name, logoClass, nameClass }: { logo?: string; name: string; logoClass: string; nameClass: string }) {
  const [failed, setFailed] = useState(false);
  useEffect(() => setFailed(false), [logo, name]);
  return logo && !failed ? <Img className={logoClass} src={sizedArt(logo, "w500")} alt={name} onFail={() => setFailed(true)} draggable={false} /> : <h2 className={nameClass}>{name}</h2>;
}

export function ClassicHeroContent({ item, phone, part, lead, phoneTags, facts, kindBefore, kindAfter, extra, onWatch, watchProps }: {
  item: MetaPreview; phone: boolean; part?: string; lead: string; phoneTags: string[]; facts: string;
  kindBefore?: ReactNode; kindAfter?: ReactNode; extra?: ReactNode; onWatch: () => void; watchProps?: Record<string, unknown>;
}) {
  const t = useT();
  return (
    <div className="hero-content">
      <TitleHeading name={item.name} logo={item.logo} logos={item.logos} backdrop={item.background} look="hero" />
      {part && <p className="hero-part t-caption">{part}</p>}
      <p className="hero-kind t-callout tabular">
        {kindBefore}
        {phone ? (
          <span className="hero-kind-text">
            <span className="hero-kind-lead">{lead}</span>
            {phoneTags.map((tag) => <Fragment key={tag}><span className="hero-kind-dot" aria-hidden>•</span><span>{tag}</span></Fragment>)}
          </span>
        ) : facts && <span className="hero-kind-text">{facts}</span>}
        {kindAfter}
      </p>
      {extra}
      <p className="hero-description t-body">{item.description}</p>
      <div className="hero-actions">
        <Button variant="primary" onClick={onWatch} {...watchProps}><Play size={18} fill="currentColor" /> {t("browse.discover.watchNow")}</Button>
        <LibraryButton item={item} labelled={phone} />
      </div>
    </div>
  );
}

export function DeskBillboardFrame<T extends { id: string; background?: string; poster?: string }>({
  items, onShown, preloadNext = false, getLabel, onOpen, intent, renderBody,
}: {
  items: readonly T[]; onShown: (i: number) => void; preloadNext?: boolean;
  getLabel: (item: T) => string; onOpen: (item: T) => void;
  intent?: { onPointerEnter?: () => void; onPointerLeave?: () => void; onFocus?: () => void; onBlur?: () => void };
  renderBody: (item: T, index: number) => ReactNode;
}) {
  const card = useRef<HTMLDivElement>(null), hovered = useRef(false);
  const { index, prev, go } = useHeroCarousel(items, onShown, card, hovered, { pageSelector: ".dk-tab-page", blockerSelector: DESK_BLOCKER, ms: 9000, preloadNext });
  const item = items[index], prevItem = prev >= 0 ? items[prev] : undefined;
  return (
    <div
      ref={card} className="dk-billboard scheme-dark" data-origin="12" role="button" tabIndex={0} aria-label={getLabel(item)} aria-roledescription="carousel"
      onClick={(e) => e.currentTarget.contains(e.target as Node) && onOpen(item)}
      onKeyDown={(e) => {
        if (e.target !== e.currentTarget) return;
        if (e.key === "Enter") onOpen(item);
        if (e.key === "ArrowRight") go(1);
        if (e.key === "ArrowLeft") go(-1);
      }}
      {...intent}
      onPointerEnter={() => { hovered.current = true; intent?.onPointerEnter?.(); }}
      onPointerLeave={() => { hovered.current = false; intent?.onPointerLeave?.(); }}
    >
      <div className="dk-bb-window">
        <HeroSlideArt className="dk-bb-art" key={`${index}:${item.id}`} item={item} entering={prev >= 0} />
        {prevItem && <HeroSlideArt className="dk-bb-art" key={`${prev}:${prevItem.id}`} item={prevItem} under />}
      </div>
      <div className="dk-bb-shade" aria-hidden />
      {renderBody(item, index)}
    </div>
  );
}

export function HeroPlayMyList({ item, prefix }: { item: MetaPreview; prefix: "dk" | "ph" }) {
  const t = useT();
  const { data: progress } = useProgress(item.id);
  const { inLibrary, toggle } = useLibraryToggle(item);
  const [playing, setPlaying] = useState(false);
  const started = !!progress?.some((p) => p.position > 30 && p.duration && p.position / p.duration < 0.95);
  return (
    <>
      <div className={prefix === "dk" ? "dk-bb-actions" : "ph-hero-actions"}>
        <button type="button" className={`${prefix}-btn ${prefix}-btn-white`} onPointerDown={() => void PlayNow.preload().catch(() => {})} onClick={(e) => { e.stopPropagation(); setPlaying(true); }}>
          <IconPlay size={22} />{started ? t("detail.resume") : t("detail.play")}
        </button>
        <button type="button" className={`${prefix}-btn ${prefix}-btn-glass`} aria-pressed={inLibrary} onClick={(e) => { e.stopPropagation(); toggle(); }}>
          {inLibrary ? <IconCheck size={24} stroke={2} /> : <IconPlus size={24} stroke={2} />}{t("browse.myList")}
        </button>
      </div>
      {playing && <Suspense fallback={null}><PlayNow item={item} onDone={() => setPlaying(false)} /></Suspense>}
    </>
  );
}

export function HomeChips({ view, onView, prefix, onCategories }: { view: HomeView; onView: (v: HomeView) => void; prefix: "dk" | "ph"; onCategories: (scope: "all" | ContentType) => void }) {
  const t = useT();
  const glyph = prefix === "dk" ? <ChipCaret /> : <IconChevronDown size={14} />;
  if (view.kind === "all") {
    return (
      <nav className={`${prefix}-chips`} aria-label={t("browse.browse")}>
        <button type="button" className={`${prefix}-chip`} onClick={() => onView({ kind: "type", type: "series" })}>{t("browse.shows")}</button>
        <button type="button" className={`${prefix}-chip`} onClick={() => onView({ kind: "type", type: "movie" })}>{t("nav.movies")}</button>
        <button type="button" className={`${prefix}-chip`} onClick={() => onCategories("all")}>{t("browse.categories")}{glyph}</button>
      </nav>
    );
  }
  const type = view.type;
  return (
    <nav className={`${prefix}-chips`} aria-label={t("browse.browse")}>
      <button type="button" className={`${prefix}-chip ${prefix}-chip-x`} aria-label={t("browse.backToEverything")} onClick={() => onView({ kind: "all" })}><IconClose size={20} stroke={2} /></button>
      {type && <button type="button" className={`${prefix}-chip`} aria-pressed onClick={() => view.kind === "genre" && onView({ kind: "type", type })}>{type === "movie" ? t("nav.movies") : t("browse.shows")}</button>}
      <button type="button" className={`${prefix}-chip`} aria-pressed={view.kind === "genre" || undefined} onClick={() => onCategories(type ?? "all")}>{view.kind === "genre" ? genreLabel(view.genre, t) : t("browse.categories")}{glyph}</button>
    </nav>
  );
}

export const SurfacePoster = memo(function SurfacePoster({
  prefix,
  item: stored,
  entry,
  progress,
  eager = false,
}: {
  prefix: "dk" | "ph";
  item: MetaPreview;
  entry?: Progress;
  progress?: number;
  eager?: boolean;
}) {
  const { item, opens } = useEntryShown(stored, entry?.videoId);
  const { navigate } = useNavigation();
  const intent = useIntent(opens === item.id ? item : { ...item, id: opens });
  const art = cardArtUrl(item.poster, "poster");
  const bg = cardArtUrl(item.background, "landscape");
  const primarySrc = art ?? bg;
  const [failedSrc, setFailedSrc] = useState<string>();
  const failed = !!primarySrc && failedSrc === primarySrc;
  const fallbacks = useMemo(() => (art && bg ? [bg] : undefined), [art, bg]);
  return (
    <button
      type="button" className={`${prefix}-poster scheme-dark`} data-origin="4" aria-label={item.name}
      onClick={() => navigate({ name: "detail", type: item.type, id: opens, preview: opens === item.id ? item : undefined })}
      {...intent} {...cardMenu(stored, entry)}
    >
      {!failed && primarySrc
        ? (
          <Img
            src={primarySrc}
            fallbacks={fallbacks}
            keepPreviousKey={item.id}
            alt=""
            loading={eager ? "eager" : "lazy"}
            decoding="async"
            draggable={false}
            onFail={() => setFailedSrc(primarySrc)}
          />
        )
        : <span className={`${prefix}-poster-name`}>{item.name}</span>}
      {progress != null && <span className={`${prefix}-progress`} aria-hidden><i style={{ width: `${Math.round(Math.min(1, Math.max(0, progress)) * 100)}%` }} /></span>}
    </button>
  );
});

export function DeskLandscapeCardView({ name, bg, fallbacks, logo, logos, sub, overlay, handlers }: {
  name: string; bg?: string; fallbacks?: string[]; logo?: string; logos?: string[]; sub?: string; overlay?: ReactNode; handlers: React.ButtonHTMLAttributes<HTMLButtonElement>;
}) {
  const [failed, setFailed] = useState(false);
  return (
    <button type="button" className="dk-lc scheme-dark" data-origin="10" aria-label={name} {...handlers}>
      {!failed && bg ? <Img className="dk-lc-img" src={bg} fallbacks={fallbacks?.length ? fallbacks : undefined} alt="" loading="lazy" decoding="async" draggable={false} onFail={() => setFailed(true)} /> : <span className="dk-poster-name">{name}</span>}
      {overlay}
      <span className="dk-lc-shade" aria-hidden />
      <span className="dk-lc-body" aria-hidden>
        <span className="dk-lc-brand"><ArtTitle name={name} logo={logo} logos={logos} decorative /></span>
        {sub && <span className="dk-lc-sub tabular">{sub}</span>}
      </span>
    </button>
  );
}

export function SurfacePosterSkeletons({ prefix, count }: { prefix: "dk" | "ph"; count: number }) {
  return <>{Array.from({ length: count }, (_, i) => <span key={i} className={`${prefix}-poster ${prefix}-skeleton`} aria-hidden />)}</>;
}

export function SurfaceRowHeader({ prefix, title, count, onMore, action }: { prefix: "dk" | "ph"; title: ReactNode; count?: number; onMore?: () => void; action?: ReactNode }) {
  const head = (
    <>
      <span className={`${prefix}-row-name`}>{title}</span>
      {count !== undefined && <span className={`${prefix}-row-count`}>{count}</span>}
      {onMore && <IconChevronRight size={prefix === "dk" ? 18 : 17} stroke={2.6} className={`${prefix}-row-chev`} />}
    </>
  );
  return <h2 className={`${prefix}-row-title`}>{onMore ? <button type="button" className={`${prefix}-row-more`} onClick={onMore}>{head}</button> : head}{action}</h2>;
}

export function useSurfaceShelfRow(shelf: Shelf, eager: boolean, exclude: Set<string>, markOffscreen = true) {
  const [ref, near] = useNearViewport<HTMLDivElement>(eager);
  const { items, skip } = useShelfItems(shelf, near, exclude);
  useOffscreenMark(ref, markOffscreen && !items && !skip);
  const { navigate } = useNavigation();
  const to = shelfRoute(shelf);
  const onMore = useCallback(() => { if (to) navigate(to); }, [navigate, to]);
  return { ref, items, skip, onMore: to ? onMore : undefined };
}

export function useSurfaceAddonRow(catalog: AddonCatalog, markOffscreen = true) {
  const [ref, near] = useNearViewport<HTMLDivElement>();
  const { data: found, isError } = useAddonCatalogRow(catalog, near);
  const data = useBrowseVisible(useListable(found));
  useOffscreenMark(ref, markOffscreen && !data && !isError);
  const { navigate } = useNavigation();
  const onMore = useCallback(() => navigate({ name: "discover", type: catalog.type, catalog: catalog.id, addon: catalog.addon }), [navigate, catalog.type, catalog.id, catalog.addon]);
  return { ref, data, hidden: isError || (data !== undefined && !data.length), title: catalogTitle(catalog), onMore };
}

type SurfaceRowProps = { title: ReactNode; items?: readonly MetaPreview[]; shape?: "poster" | "landscape"; onMore?: () => void };

const SurfaceShelfSlot = memo(function SurfaceShelfSlot({ prefix, RowComp, shelf, shape, eager, exclude }: {
  prefix: "dk" | "ph"; RowComp: React.ComponentType<SurfaceRowProps>; shelf: Shelf; shape?: "poster" | "landscape"; eager: boolean; exclude: Set<string>;
}) {
  const { ref, items, skip, onMore } = useSurfaceShelfRow(shelf, eager, exclude);
  return <div ref={ref} className={`${prefix}-row-slot`} data-shape={shape}>{!skip && <RowComp title={shelf.title} items={items} shape={shape} onMore={onMore} />}</div>;
});

const SurfaceAddonSlot = memo(function SurfaceAddonSlot({ prefix, RowComp, catalog }: { prefix: "dk" | "ph"; RowComp: React.ComponentType<SurfaceRowProps>; catalog: AddonCatalog }) {
  const { ref, data, hidden, title, onMore } = useSurfaceAddonRow(catalog);
  return <div ref={ref} className={`${prefix}-row-slot`} data-addon-row={catalog.id}>{!hidden && <RowComp title={title} items={data} onMore={onMore} />}</div>;
});

export const SurfaceHomeRows = memo(function SurfaceHomeRows({ prefix, RowComp, continueRow, showContinue, showAddons, typed, addonRows, rows, alternating }: {
  prefix: "dk" | "ph"; RowComp: React.ComponentType<SurfaceRowProps>; continueRow: ReactNode;
  showContinue: boolean; showAddons: boolean; typed?: ContentType; addonRows: AddonCatalog[];
  rows: { shelf: Shelf; exclude: Set<string> }[]; alternating?: boolean;
}) {
  return (
    <div className={`${prefix}-rows`}>
      {showContinue && continueRow}
      {showAddons && addonRows.filter((c) => !typed || c.type === typed).map((c) => <SurfaceAddonSlot key={catalogKey(c)} prefix={prefix} RowComp={RowComp} catalog={c} />)}
      {rows.map(({ shelf, exclude }, i) => (
        <SurfaceShelfSlot key={shelfKey(shelf).join("/")} prefix={prefix} RowComp={RowComp} shelf={shelf} shape={alternating ? (i % 2 === 1 ? "landscape" : "poster") : undefined} eager={i < EAGER_ROWS} exclude={exclude} />
      ))}
    </div>
  );
});

const CONTINUE_INTENT_DELAY = 120;

export function useContinueCardModel(cw: ContinueEntry, artMode: "raw" | "landscape") {
  const t = useT();
  const { progress: p, upNext } = cw;
  const { navigate } = useNavigation();
  const stored = useMemo(() => progressItem(p), [p]);
  const { item, entry, opens } = useEntryShown(stored, p.videoId);
  const intent = useCardIntent(() => prefetchTitlePage(p.type, opens), CONTINUE_INTENT_DELAY);
  const open = useCallback(
    () => navigate({ name: "detail", type: p.type, id: opens, preview: opens === item.id ? item : undefined }),
    [navigate, p.type, opens, item],
  );
  const resume = useCallback(
    () => navigate({ name: "player", type: p.type, metaId: p.metaId, videoId: p.videoId }),
    [navigate, p.type, p.metaId, p.videoId],
  );
  const meta = useQuery({ queryKey: keys.meta(p.type, p.metaId), queryFn: () => api.meta(p.type, p.metaId), staleTime: 60 * 60_000 });
  const artChain = useMemo(() => {
    const raw = (artMode === "landscape" ? [p.background, meta.data?.background, item.background, p.poster, meta.data?.poster] : [p.background, meta.data?.background, p.poster, meta.data?.poster])
      .filter((u, i, a): u is string => !!u && a.indexOf(u) === i);
    return artMode === "landscape" ? raw.map((u) => cardArtUrl(u, "landscape") ?? u) : raw;
  }, [artMode, p.background, meta.data?.background, item.background, p.poster, meta.data?.poster]);
  const artFallbacks = useMemo(() => (artChain.length > 1 ? artChain.slice(1) : undefined), [artChain]);
  const menu = useMemo(
    () => cardMenu(stored, p, upNext ? { onRemoveContinue: () => dismissUpNext([cw]) } : undefined),
    [stored, p, upNext, cw],
  );
  return {
    p, upNext, item, entry, meta, logo: meta.data?.logo, artChain, artFallbacks, intent,
    open, resume,
    fraction: p.duration ? Math.min(1, Math.max(0, p.position / p.duration)) : 0,
    remaining: formatRemaining(p.position, p.duration),
    playLabel: upNext ? t("browse.continue.playNextEpisodeOf", { title: item.name }) : t("browse.continue.resumeTitle", { title: item.name }),
    menu,
  };
}
