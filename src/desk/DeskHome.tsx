import { memo, Suspense, useLayoutEffect, useRef, useState } from "react";
import { useIntent } from "../components/PosterCard";
import { DeskBillboardFrame, HeroBrand, HeroPlayMyList, HomeChips, SurfaceHomeRows, useHomeController, type HomeView } from "../components/shared/browseHome";
import { ChipCaret } from "../components/shared/browseSection";
import { ScoreRow } from "../components/title/TitleDetails";
import { ALL_GENRES, BROWSE_GENRES } from "../lib/catalog";
import { useRatings, useSettings } from "../lib/net";
import { useNavigation } from "../lib/router";
import type { ContentType, MetaPreview } from "../lib/types";
import { lazyNamed, prefersReducedMotion } from "../lib/ui";
import { IconClose } from "../phone/icons";
import { TopBar } from "./Bar";
import type { Chrome } from "./Nav";
import { ContinueRow, Row } from "./Rows";

export type { HomeView };

const ListDialog = lazyNamed(() => import("./ListDialog"), "ListDialog");
const viewId = (v: HomeView) => (v.kind === "all" ? "all" : v.kind === "type" ? v.type : `genre:${v.type ?? ""}:${v.genre}`);
const viewRank = (v: HomeView) => (v.kind === "all" ? 0 : v.kind === "type" ? (v.type === "series" ? 1 : 2) : 3);

export const DeskHome = memo(function DeskHome({ view, onView, chrome }: { view: HomeView; onView: (v: HomeView) => void; chrome: Chrome }) {
  const scroller = useRef<HTMLDivElement>(null);
  const { items, typed, featured, setShown, rows, tintStyle, settings, addonRows, heroKey } = useHomeController(view, { requireBackdrop: true, alternatingShapes: true });
  const [choosing, setChoosing] = useState<"all" | ContentType | null>(null);
  const [everChose, setEverChose] = useState(false);
  if (choosing !== null && !everChose) setEverChose(true);

  const pageName = view.kind === "all" ? undefined : view.kind === "type" ? (view.type === "movie" ? "Movies" : "Shows") : view.genre;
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
          {featured.length ? <Billboard key={heroKey} items={featured} onShown={setShown} /> : items === undefined ? <div className="dk-billboard dk-skeleton" aria-hidden /> : null}
          <SurfaceHomeRows
            prefix="dk"
            RowComp={Row}
            continueRow={<ContinueRow />}
            showContinue={view.kind === "all" && (settings?.showContinueWatching ?? true)}
            showAddons={view.kind !== "genre"}
            typed={typed}
            addonRows={addonRows}
            rows={rows}
            alternating
          />
        </div>
      </div>
      {everChose && (
        <Suspense fallback={null}>
          <ListDialog
            open={choosing !== null}
            label="Categories"
            options={genres.map((g) => ({ id: g, label: g }))}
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
  const type = view.type;
  const name = type === "movie" ? "Movies" : type === "series" ? "Shows" : view.kind === "genre" ? view.genre : "";
  return (
    <div className="dk-head">
      <h1 className="dk-head-name">
        {view.kind === "genre" && type ? <button type="button" className="dk-head-crumb" onClick={() => onView({ kind: "type", type })}>{name}</button> : name}
      </h1>
      <button type="button" className="dk-chip dk-head-genres" aria-pressed={view.kind === "genre" || undefined} onClick={() => onGenres(type ?? "all")}>
        {view.kind === "genre" ? view.genre : "Genres"}<ChipCaret />
      </button>
      {view.kind === "genre" && (
        <button type="button" className="dk-chip dk-chip-x" aria-label={type ? `All ${name}` : "Back to everything"} onClick={() => onView(type ? { kind: "type", type } : { kind: "all" })}>
          <IconClose size={20} stroke={2} />
        </button>
      )}
    </div>
  );
}

export const Billboard = memo(function Billboard({ items, onShown, kicker }: { items: MetaPreview[]; onShown: (i: number) => void; kicker?: (index: number) => string | undefined }) {
  const [shown, setShown] = useState(0);
  const { navigate } = useNavigation();
  const intent = useIntent(items[Math.min(shown, items.length - 1)]);
  return (
    <DeskBillboardFrame
      items={items}
      preloadNext
      onShown={(i) => { setShown(i); onShown(i); }}
      getLabel={(m) => m.name}
      onOpen={(m) => navigate({ name: "detail", type: m.type, id: m.id, preview: m })}
      intent={intent}
      renderBody={(item, i) => <BillboardBody key={item.id} item={item} kicker={kicker?.(i)} />}
    />
  );
});

function BillboardBody({ item, kicker }: { item: MetaPreview; kicker?: string }) {
  const { data: settings } = useSettings();
  const { data: ratings } = useRatings(item.type, item.id, !!settings?.ratingsOnHero);
  const year = item.releaseInfo?.match(/\d{4}/)?.[0];
  return (
    <div className="dk-bb-body">
      <HeroBrand logo={item.logo} name={item.name} logoClass="dk-bb-logo" nameClass="dk-bb-name" />
      <p className="dk-bb-line">
        {kicker ?? (
          <>
            {item.type === "series" ? "Show" : "Movie"}
            {year && <i aria-hidden>✦</i>}
            {year}
            {(item.genres ?? []).slice(0, 2).map((g) => <span key={g}><i aria-hidden>✦</i>{g}</span>)}
          </>
        )}
      </p>
      {settings?.ratingsOnHero && ratings && <div className="dk-bb-scores"><ScoreRow ratings={ratings} /></div>}
      {item.description && <p className="dk-bb-desc">{item.description}</p>}
      <HeroPlayMyList item={item} prefix="dk" />
    </div>
  );
}
