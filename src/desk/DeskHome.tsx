import { memo, startTransition, Suspense, useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { useIntent } from "../components/PosterCard";
import {
  HeroBrand, HeroPlayMyList, HeroSlideArt, HomeChips, useHomeController, useSurfaceAddonRow, useSurfaceShelfRow, type HomeView,
} from "../components/shared/browseHome";
import { ChipCaret } from "../components/shared/browseSection";
import { ScoreRow } from "../components/title/TitleDetails";
import { ALL_GENRES, BROWSE_GENRES, catalogKey, genreLabel, shelfKey, type AddonCatalog, type Shelf } from "../lib/catalog";
import { useT } from "../lib/i18n";
import { useRatings, useSettings } from "../lib/net";
import { useNavigation } from "../lib/router";
import type { ContentType, MetaPreview } from "../lib/types";
import { dismissDepth, heroBackdropUrl, lazyNamed, prefersReducedMotion } from "../lib/ui";
import { IconClose } from "../phone/icons";
import { TopBar } from "./Bar";
import type { Chrome } from "./Nav";
import { ContinueRow, Row } from "./Rows";

export type { HomeView };

const ListDialog = lazyNamed(() => import("./ListDialog"), "ListDialog");
const ADVANCE_MS = 9000;
const BILLBOARD_BLOCKERS = ".dk-layer, .dk-pushed, .player-layer, .t3s, .ph-sources-overlay, .ph-play-pending, .dk-cmd-panel, .dk-pick-dlg, .dk-list";
const EAGER = 2;
const INITIAL_SHELVES = 4;

const viewId = (v: HomeView) => (v.kind === "all" ? "all" : v.kind === "type" ? v.type : `genre:${v.type ?? ""}:${v.genre}`);
const viewRank = (v: HomeView) => (v.kind === "all" ? 0 : v.kind === "type" ? (v.type === "series" ? 1 : 2) : 3);

export const DeskHome = memo(function DeskHome({ view, onView, chrome }: { view: HomeView; onView: (v: HomeView) => void; chrome: Chrome }) {
  const t = useT();
  const scroller = useRef<HTMLDivElement>(null);
  const { items, featured, setShown, rows, tintStyle, settings, addonRows } = useHomeController(view, { requireBackdrop: true, alternatingShapes: true });
  const [choosing, setChoosing] = useState<"all" | ContentType | null>(null);
  const [everChose, setEverChose] = useState(false);
  if (choosing !== null && !everChose) setEverChose(true);

  const shelvesTyped = view.kind === "all" ? undefined : view.type;

  const pageName = view.kind === "all" ? undefined : view.kind === "type" ? (view.type === "movie" ? t("nav.movies") : t("browse.shows")) : genreLabel(view.genre, t);
  const genres = choosing === "movie" || choosing === "series" ? BROWSE_GENRES[choosing] : ALL_GENRES;

  const content = useRef<HTMLDivElement>(null);
  const prevView = useRef(view);
  useLayoutEffect(() => {
    if (viewId(prevView.current) === viewId(view)) return;
    const from = prevView.current;
    prevView.current = view;
    if (scroller.current) scroller.current.scrollTop = 0;
    if (!content.current || prefersReducedMotion()) return;
    const dir = Math.sign(viewRank(view) - viewRank(from)) || 1;
    content.current.getAnimations().forEach((a) => a.cancel());
    content.current.animate([{ opacity: 0, translate: `${dir * 48}px 0` }, { opacity: 1, translate: "0 0" }], { duration: 320, easing: "cubic-bezier(0.2, 0.8, 0.2, 1)" });
  }, [view]);

  return (
    <div className="dk-page dk-home">
      {chrome === "tabs" && <TopBar logo title={pageName} scroller={scroller} tint={tintStyle} />}
      <div className="dk-scroll" ref={scroller}>
        <div className="dk-tint" style={tintStyle} aria-hidden />
        <div className="dk-home-body" ref={content}>
          {chrome === "tabs" ? <HomeChips view={view} onView={onView} prefix="dk" onCategories={setChoosing} /> : view.kind !== "all" && <PageHead view={view} onView={onView} onGenres={setChoosing} />}
          {featured.length ? <Billboard items={featured} onShown={setShown} /> : items === undefined ? <div className="dk-billboard dk-skeleton" aria-hidden /> : null}
          <HomeShelves
            viewKey={viewId(view)}
            showContinue={view.kind === "all" && (settings?.showContinueWatching ?? true)}
            showAddons={view.kind !== "genre"}
            typed={shelvesTyped}
            addonRows={addonRows}
            rows={rows}
          />
        </div>
      </div>
      {everChose && (
        <Suspense fallback={null}>
          <ListDialog
            open={choosing !== null}
            label={t("browse.categories")}
            options={genres.map((g) => ({ id: g, label: genreLabel(g, t) }))}
            value={view.kind === "genre" ? view.genre : undefined}
            onPick={(genre) => {
              const type = choosing === "movie" || choosing === "series" ? choosing : undefined;
              setChoosing(null);
              onView({ kind: "genre", genre: String(genre), type });
            }}
            onClose={() => setChoosing(null)}
          />
        </Suspense>
      )}
    </div>
  );
});

function PageHead({ view, onView, onGenres }: { view: Exclude<HomeView, { kind: "all" }>; onView: (v: HomeView) => void; onGenres: (scope: "all" | ContentType) => void }) {
  const t = useT();
  const type = view.type;
  const name = type === "movie" ? t("nav.movies") : type === "series" ? t("browse.shows") : view.kind === "genre" ? genreLabel(view.genre, t) : "";
  return (
    <div className="dk-head">
      <h1 className="dk-head-name">
        {view.kind === "genre" && type ? <button type="button" className="dk-head-crumb" onClick={() => onView({ kind: "type", type })}>{name}</button> : name}
      </h1>
      <button type="button" className="dk-chip dk-head-genres" aria-pressed={view.kind === "genre" || undefined} onClick={() => onGenres(type ?? "all")}>
        {view.kind === "genre" ? genreLabel(view.genre, t) : t("browse.genres")}<ChipCaret />
      </button>
      {view.kind === "genre" && (
        <button type="button" className="dk-chip dk-chip-x" aria-label={type ? t("browse.allOfKind", { kind: name }) : t("browse.backToEverything")} onClick={() => onView(type ? { kind: "type", type } : { kind: "all" })}>
          <IconClose size={20} stroke={2} />
        </button>
      )}
    </div>
  );
}

export const Billboard = memo(function Billboard({ items, onShown, kicker }: { items: MetaPreview[]; onShown: (i: number) => void; kicker?: (index: number) => string | undefined }) {
  const card = useRef<HTMLDivElement>(null);
  const firstId = items[0]?.id;
  const [{ index, prev, forId }, setState] = useState({ index: 0, prev: -1, forId: firstId });
  const activeIndex = forId === firstId ? Math.min(index, items.length - 1) : 0;
  const activePrev = forId === firstId ? prev : -1;
  const go = useCallback(
    (step: 1 | -1) =>
      setState((s) => {
        const cur = s.forId === firstId ? Math.min(s.index, items.length - 1) : 0;
        return { index: (cur + step + items.length) % items.length, prev: cur, forId: firstId };
      }),
    [items.length, firstId],
  );
  useEffect(() => { onShown(activeIndex); }, [activeIndex, onShown]);
  useEffect(() => {
    const next = items[(activeIndex + 1) % items.length];
    const url = next && heroBackdropUrl(next.background ?? next.poster);
    if (url) new Image().src = url;
  }, [activeIndex, items]);

  const hovered = useRef(false);
  useEffect(() => {
    if (items.length < 2 || prefersReducedMotion()) return;
    const el = card.current;
    let visible = true;
    let timer = 0;
    const stop = () => {
      if (timer) {
        window.clearInterval(timer);
        timer = 0;
      }
    };
    const start = () => {
      if (timer || document.hidden || !visible) return;
      timer = window.setInterval(() => {
        const page = card.current?.closest<HTMLElement>(".dk-tab-page");
        // Held while a title, page, settings, overlay, or player is over it: turning under a dialog's blur or player wastes work.
        const free =
          !hovered.current &&
          !document.hidden &&
          page?.dataset.active === "true" &&
          dismissDepth() === 0 &&
          !document.querySelector(BILLBOARD_BLOCKERS);
        if (free) go(1);
      }, ADVANCE_MS);
    };
    const onVis = () => (document.hidden ? stop() : start());
    const io =
      el && typeof IntersectionObserver !== "undefined"
        ? new IntersectionObserver(([e]) => {
            visible = !!e?.isIntersecting;
            if (visible) start();
            else stop();
          })
        : null;
    if (el && io) io.observe(el);
    document.addEventListener("visibilitychange", onVis);
    start();
    return () => {
      stop();
      io?.disconnect();
      document.removeEventListener("visibilitychange", onVis);
    };
  }, [items.length, go]);

  const item = items[activeIndex];
  const { navigate } = useNavigation();
  const intent = useIntent(item);
  const open = () => navigate({ name: "detail", type: item.type, id: item.id, preview: item });
  return (
    <div
      ref={card}
      className="dk-billboard scheme-dark"
      data-origin="12"
      role="button"
      tabIndex={0}
      aria-label={item.name}
      aria-roledescription="carousel"
      onClick={(e) => e.currentTarget.contains(e.target as Node) && open()}
      onKeyDown={(e) => {
        if (e.target !== e.currentTarget) return;
        if (e.key === "Enter") open();
        if (e.key === "ArrowRight") go(1);
        if (e.key === "ArrowLeft") go(-1);
      }}
      {...intent}
      onPointerEnter={() => {
        hovered.current = true;
        intent.onPointerEnter?.();
      }}
      onPointerLeave={() => {
        hovered.current = false;
        intent.onPointerLeave?.();
      }}
    >
      <div className="dk-bb-window">
        <HeroSlideArt className="dk-bb-art" key={`${activeIndex}:${item.id}`} item={item} entering={activePrev >= 0} />
        {activePrev >= 0 && items[activePrev] && <HeroSlideArt className="dk-bb-art" key={`${activePrev}:${items[activePrev].id}`} item={items[activePrev]} under />}
      </div>
      <div className="dk-bb-shade" aria-hidden />
      <BillboardBody key={item.id} item={item} kicker={kicker?.(activeIndex)} />
    </div>
  );
});

function BillboardBody({ item, kicker }: { item: MetaPreview; kicker?: string }) {
  const t = useT();
  const { data: settings } = useSettings();
  const { data: ratings } = useRatings(item.type, item.id, !!settings?.ratingsOnHero);
  const year = item.releaseInfo?.match(/\d{4}/)?.[0];
  return (
    <div className="dk-bb-body">
      <HeroBrand logo={item.logo} name={item.name} logoClass="dk-bb-logo" nameClass="dk-bb-name" />
      <p className="dk-bb-line">
        {kicker ?? (
          <>
            {item.type === "series" ? t("browse.show") : t("media.movie")}
            {year && <i aria-hidden>✦</i>}
            {year}
            {(item.genres ?? []).slice(0, 2).map((g) => <span key={g}><i aria-hidden>✦</i>{genreLabel(g, t)}</span>)}
          </>
        )}
      </p>
      {settings?.ratingsOnHero && ratings && <div className="dk-bb-scores"><ScoreRow ratings={ratings} /></div>}
      {item.description && <p className="dk-bb-desc">{item.description}</p>}
      <HeroPlayMyList item={item} prefix="dk" />
    </div>
  );
}

/** Memoized shelf stack so hero slide & tint changes never diff or re-render rows below. */
const HomeShelves = memo(function HomeShelves({
  viewKey,
  showContinue,
  showAddons,
  typed,
  addonRows,
  rows,
}: {
  viewKey: string;
  showContinue: boolean;
  showAddons: boolean;
  typed?: ContentType;
  addonRows: AddonCatalog[];
  rows: { shelf: Shelf; exclude: Set<string> }[];
}) {
  // Mount the first visible shelves immediately on view switch, then append below-the-fold slots on the next frame
  // so switching between Home / Shows / Movies never blocks the paint frame with 18 simultaneous shelf mounts.
  const [expandedFor, setExpandedFor] = useState(viewKey);
  const expanded = expandedFor === viewKey || rows.length <= INITIAL_SHELVES;
  useEffect(() => {
    if (expandedFor === viewKey) return;
    const raf = requestAnimationFrame(() => startTransition(() => setExpandedFor(viewKey)));
    return () => cancelAnimationFrame(raf);
  }, [viewKey, expandedFor]);

  const shownRows = expanded ? rows : rows.slice(0, INITIAL_SHELVES);
  const filteredAddons = useMemo(
    () => (showAddons ? addonRows.filter((c) => !typed || c.type === typed) : []),
    [showAddons, addonRows, typed],
  );
  return (
    <div className="dk-rows">
      {showContinue && <ContinueRow />}
      {expanded && filteredAddons.map((c) => <AddonRow key={catalogKey(c)} catalog={c} />)}
      {shownRows.map(({ shelf, exclude }, i) => (
        <ShelfRow key={shelfKey(shelf).join("/")} shelf={shelf} shape={i % 2 === 1 ? "landscape" : "poster"} eager={i < EAGER} exclude={exclude} />
      ))}
    </div>
  );
});

const ShelfRow = memo(function ShelfRow({ shelf, shape, eager, exclude }: { shelf: Shelf; shape: "poster" | "landscape"; eager: boolean; exclude: Set<string> }) {
  const { ref, items, skip, onMore } = useSurfaceShelfRow(shelf, eager, exclude);
  return (
    <div ref={ref} className="dk-row-slot" data-shape={shape}>
      {!skip && <Row title={shelf.title} items={items} shape={shape} onMore={onMore} />}
    </div>
  );
});

const AddonRow = memo(function AddonRow({ catalog }: { catalog: AddonCatalog }) {
  const { ref, data, hidden, title, onMore } = useSurfaceAddonRow(catalog);
  return (
    <div ref={ref} className="dk-row-slot" data-addon-row={catalog.id}>
      {!hidden && <Row title={title} items={data} onMore={onMore} />}
    </div>
  );
});
