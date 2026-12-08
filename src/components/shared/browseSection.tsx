import { useEffect, useMemo, useRef, useState, useSyncExternalStore, type CSSProperties, type ReactNode } from "react";
import { catalogKey, catalogLabelFor, catalogTitle, genreLabel } from "../../lib/catalog";
import { useT } from "../../lib/i18n";
import type { ContentType, MetaPreview } from "../../lib/types";
import { sizedArt } from "../../lib/ui";
import { useCollapse } from "../../phone/Header";
import { IconBack, IconChevronDown } from "../../phone/icons";
import { useArtTint, type Tint } from "../../phone/tint";
import { TintLayers } from "../../phone/TintLayers";
import { CATALOGS, useDiscover } from "../../screens/Discover";
import { OptionListLayer } from "./browseList";

export const tintToStyle = (tint?: Tint): CSSProperties | undefined =>
  tint ? ({ "--tint-dark": tint.dark, "--tint-light": tint.light } as CSSProperties) : undefined;

export function useMediaQuery(query: string): boolean {
  return useSyncExternalStore(
    (onChange) => {
      if (typeof window === "undefined" || typeof window.matchMedia !== "function") return () => {};
      const mq = window.matchMedia(query);
      mq.addEventListener("change", onChange);
      return () => mq.removeEventListener("change", onChange);
    },
    () => typeof window !== "undefined" && typeof window.matchMedia === "function" && window.matchMedia(query).matches,
    () => false,
  );
}

export function useInfiniteSentinel(hasNextPage: boolean | undefined, isFetchingNextPage: boolean, fetchNextPage: () => unknown, rootMargin = "900px 0px") {
  const ref = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const el = ref.current;
    if (!el || !hasNextPage) return;
    const io = new IntersectionObserver((entries) => entries[0]?.isIntersecting && !isFetchingNextPage && void fetchNextPage(), { rootMargin });
    io.observe(el);
    return () => io.disconnect();
  }, [hasNextPage, isFetchingNextPage, fetchNextPage, rootMargin]);
  return ref;
}

export function ChipCaret() {
  return <svg className="dk-chip-caret" width="12" height="12" viewBox="0 0 12 12" aria-hidden><path d="M2 4.2h8L6 8.6z" fill="currentColor" /></svg>;
}

export function DeskSubPage({ className = "dk-page dk-section", chrome, title, tintStyle, showTint = true, onBack, barActions, controls, controlsAriaLabel, overlays, children }: {
  className?: string; chrome: "tabs" | "nav"; title: string; tintStyle?: CSSProperties; showTint?: boolean;
  onBack: () => void; barActions: ReactNode; controls?: ReactNode; controlsAriaLabel?: string; overlays?: ReactNode; children: ReactNode;
}) {
  const t = useT();
  const scroller = useRef<HTMLDivElement>(null);
  const bar = useRef<HTMLElement>(null);
  useCollapse(scroller, bar, 48);
  return (
    <div className={className}>
      {chrome === "tabs" && (
        <header className="dk-bar dk-center-bar" ref={bar} data-tauri-drag-region>
          <div className="dk-bar-bg" style={tintStyle} aria-hidden />
          <button type="button" className="dk-round dk-back" aria-label={t("common.back")} onClick={onBack}><IconBack size={22} stroke={2.2} /></button>
          <h1 className="dk-bar-title dk-center-title">{title}</h1>
          {barActions}
        </header>
      )}
      <div className="dk-scroll" ref={scroller}>
        {showTint && <div className="dk-tint" style={tintStyle} aria-hidden />}
        {chrome === "nav" ? (
          <div className="dk-head dk-sec-head">
            <button type="button" className="dk-round dk-head-back" aria-label={t("common.back")} onClick={onBack}><IconBack size={20} stroke={2.2} /></button>
            <h1 className="dk-head-name">{title}</h1>
            {controls && <div className="dk-sec-controls">{controls}</div>}
          </div>
        ) : (
          controls && <nav className="dk-chips" aria-label={controlsAriaLabel}>{controls}</nav>
        )}
        {children}
      </div>
      {overlays}
    </div>
  );
}

const FEATURED = 5;

export interface MediaSectionProps {
  mode: "desk" | "phone";
  chrome?: "tabs" | "nav";
  type: ContentType;
  catalog?: string;
  genre?: string;
  addon?: string;
  onBack: () => void;
  barActions?: ReactNode;
  renderHero: (props: { heroKey: string; items: MetaPreview[]; onShown: (i: number) => void; kicker: (i: number) => string }) => ReactNode;
  renderPoster: (item: MetaPreview) => ReactNode;
  renderSkeletons: () => ReactNode;
}

export function MediaSection({ mode, chrome = "tabs", type, catalog, genre, addon, onBack, barActions, renderHero, renderPoster, renderSkeletons }: MediaSectionProps) {
  const t = useT();
  const isDesk = mode === "desk";
  const d = useDiscover({ type, catalog, genre, addon });
  const scroller = useRef<HTMLDivElement>(null);
  const head = useRef<HTMLElement>(null);
  useCollapse(scroller, head, 40);
  const [choosing, setChoosing] = useState<"list" | "genre" | null>(null);

  const featured = useMemo(() => d.items.filter((m) => m.background).slice(0, FEATURED), [d.items]);
  const featuredIds = useMemo(() => new Set(featured.map((m) => m.id)), [featured]);
  const grid = useMemo(() => d.items.filter((m) => !featuredIds.has(m.id)), [d.items, featuredIds]);
  const [shown, setShown] = useState(0);
  const current = featured[Math.min(shown, featured.length - 1)];
  const tint = useArtTint(current ? sizedArt(current.background ?? current.poster, "w300") : undefined);
  const tintStyle = tintToStyle(tint);

  const listName = d.own ? catalogTitle(d.own) : d.catalogLabel;
  const kind = type === "movie" ? t("nav.movies") : t("browse.shows");
  const localizedGenre = d.genre ? genreLabel(d.genre, t) : undefined;
  const title = localizedGenre
    ? t("browse.discover.genreOfKind", { genre: localizedGenre, kind })
    : isDesk && listName !== kind && !listName.includes(kind)
      ? t("browse.discover.listOfKind", { list: listName, kind })
      : isDesk
        ? listName
        : kind;
  const end = useInfiniteSentinel(d.query.hasNextPage, d.query.isFetchingNextPage, d.query.fetchNextPage, isDesk ? "900px 0px" : "800px 0px");

  const listActive = !!d.own || d.catalog !== "trending";
  const chipClass = isDesk ? "dk-chip" : "ph-pill";
  const glyph = isDesk ? <ChipCaret /> : <IconChevronDown size={14} />;
  const chipState = (on: boolean) => (isDesk ? { "aria-pressed": on || undefined } : { "data-set": on || undefined });
  const chips = (
    <>
      <button type="button" className={chipClass} {...chipState(listActive)} onClick={() => setChoosing("list")}>{listName}{glyph}</button>
      {d.genres.length > 0 && <button type="button" className={chipClass} {...chipState(!!d.genre)} onClick={() => setChoosing("genre")}>{localizedGenre ?? t("browse.allGenres")}{glyph}</button>}
    </>
  );

  const heroKey = `${d.own ? catalogKey(d.own) : d.catalog}:${d.genre ?? ""}`;
  const noteClass = isDesk ? "dk-note" : "ph-sect-note";
  const body = (
    <>
      {featured.length > 0
        ? renderHero({ heroKey, items: featured, onShown: setShown, kicker: (i) => t("browse.discover.rankIn", { rank: i + 1, category: localizedGenre ?? listName }) })
        : d.query.isPending && (isDesk ? <div className="dk-billboard dk-skeleton" aria-hidden /> : <div className="ph-carousel" data-wide><div className="ph-hero ph-skeleton" aria-hidden /></div>)}
      <div className={isDesk ? "dk-grid dk-section-grid" : "ps-grid ph-sect-grid"} data-stale={d.query.isPlaceholderData || undefined}>
        {grid.map(renderPoster)}
        {(d.query.isPending || d.query.isFetchingNextPage) && renderSkeletons()}
      </div>
      <div ref={end} aria-hidden />
      {d.empty && <p className={noteClass}>{t("browse.discover.nothingHere")}</p>}
      {d.query.isError && <p className={noteClass}>{t("browse.discover.listLoadFailed")}</p>}
    </>
  );

  const picker = choosing === "list"
    ? {
        label: t("browse.discover.list"),
        options: [...CATALOGS.map((c) => ({ id: `polarity:${c.id}`, label: catalogLabelFor(c.id, t) })), ...d.lists.map((c) => ({ id: `addon:${catalogKey(c)}`, label: catalogTitle(c) }))],
        value: d.own ? `addon:${catalogKey(d.own)}` : `polarity:${d.catalog}`,
        onPick: (id: string) => { setChoosing(null); if (id.startsWith("addon:")) d.setList(id.slice(6)); else { d.setList(""); d.setCatalog(id.slice(9)); } },
      }
    : {
        label: t("browse.genreLabel"),
        options: [...(d.own?.genreRequired ? [] : [{ id: "", label: t("browse.allGenres") }]), ...d.genres.map((g) => ({ id: g, label: genreLabel(g, t) }))],
        value: d.genre ?? "",
        onPick: (g: string) => { setChoosing(null); d.setGenre(g || undefined); },
      };
  const overlays = <OptionListLayer variant={isDesk ? "dialog" : "overlay"} open={choosing !== null} {...picker} onClose={() => setChoosing(null)} />;

  if (isDesk) {
    return <DeskSubPage chrome={chrome} title={title} tintStyle={tintStyle} onBack={onBack} barActions={barActions} controls={chips} controlsAriaLabel={t("browse.filter")} overlays={overlays}>{body}</DeskSubPage>;
  }
  return (
    <div className="ph-section">
      <header className="ph-sect-head" ref={head}>
        <div className="ph-head-bg" style={tintStyle} aria-hidden />
        <button type="button" className="ph-round" aria-label={t("common.back")} onClick={onBack}><IconBack size={24} stroke={2.2} /></button>
        <h1>{title}</h1>
        <span className="ph-round-spacer" aria-hidden />
      </header>
      <div className="ph-scroll" ref={scroller}><TintLayers tint={tint} /><div className="ph-sect-pills">{chips}</div>{body}</div>
      {overlays}
    </div>
  );
}
