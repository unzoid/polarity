import "../styles/anime.css";
import { useQueryClient } from "@tanstack/react-query";
import { Fragment, memo, useCallback, useEffect, useMemo, useState, type ReactNode } from "react";
import { menuPoint, openCardMenu } from "../components/CardMenu";
import { Dropdown } from "../components/Dropdown";
import { Calendar, Close, Filters, Grid, Star } from "../components/icons";
import { Img } from "../components/Img";
import { Sheet } from "../components/Sheet";
import {
  ANIME_NO_FILTERS, AnimeMatureCover, airingTimeLabel, animeFilterOptions, animeFormatLabel,
  animeGenreLabel, animeSeasonLabel, animeSortOptions, animeStatusLabel, animeTagLabel,
  formatAnimeCountdown, useAnimeCardData, useAnimeHub, useAnimeScheduleState, useOpenAnimeItem,
  useScheduleSlot, type AnimeCardShape,
} from "../components/shared/browseAnime";
import { ClassicHeroContent } from "../components/shared/browseHome";
import { ArtTitle, Card } from "../components/title/Card";
import { PosterGrid } from "../components/title/PosterGrid";
import { Shelf } from "../components/title/Shelf";
import { Chip } from "../components/ui/Chip";
import { EmptyState } from "../components/ui/EmptyState";
import { SearchField } from "../components/ui/SearchField";
import { Skeleton } from "../components/ui/Skeleton";
import {
  ANIME_GENRES, ANIME_TAGS, animeItemToPreview, untilAiring, useAnimeBrowseCatalog, useAnimeGenreShelf,
  type BrowseFilters, type MediaFormat, type MediaSeason, type MediaStatus,
} from "../lib/anime";
import { api } from "../lib/api";
import { joinFacts } from "../lib/format";
import { useLocale, useT } from "../lib/i18n";
import { keys } from "../lib/net";
import { useNavigation, useRouter, type Route } from "../lib/router";
import { usePref } from "../lib/settings";
import type { AnimeItem, MetaPreview } from "../lib/types";
import { useFormFactor, useNearViewport } from "../lib/ui";
import { HeroCarousel } from "../components/anime/HeroCarousel";

const EMPTY_ANIME_ITEMS: AnimeItem[] = [];

const ShowAnimeCard = memo(function ShowAnimeCard({ item, shape, label }: { item: AnimeItem; shape: AnimeCardShape; label?: string }) {
  const t = useT();
  const { name, score, airing, open, hidden, blur } = useAnimeCardData(item, shape);
  const [art, artFallbacks] = useMemo(() => {
    const urls = (shape === "landscape" ? [item.background, item.poster] : [item.poster, item.background]).filter(
      (u, i, all): u is string => !!u && all.indexOf(u) === i,
    );
    return [urls[0], urls.slice(1)] as const;
  }, [shape, item.background, item.poster]);
  if (hidden) return null;
  const fmt = animeFormatLabel(t, item.format);
  const detail = label ?? item.seasonLabel ?? [airing ? fmt : item.year, airing ? t("anime.sched.inCountdown", { time: formatAnimeCountdown(untilAiring(airing.airingAt), t) }) : fmt].filter(Boolean).join(" · ");
  return (
    <Card shape={shape} className="anime-card" frameClass="anime-card-frame" art={art} artFallbacks={artFallbacks} title={name} detail={detail} {...open}>
      {shape === "landscape" && <ArtTitle name={name} logo={item.logo} logos={item.logos} decorative />}
      {blur && <AnimeMatureCover size={24} />}
      {shape === "poster" && score && <span className="card-score card-score-art anime-card-score tabular" title={t("anime.scoreTitle")}><Star size={11} />{score}</span>}
    </Card>
  );
});

export function Anime() {
  const t = useT();
  const { locale } = useLocale();
  const hub = useAnimeHub("classic");
  const animeTitles = usePref("animeTitles");
  const { navigate } = useNavigation();
  const openSchedule = useCallback(() => navigate({ name: "anime-schedule" }), [navigate]);
  const renderTodayCard = useCallback((item: AnimeItem) => <ShowAnimeCard key={item.id} item={item} shape="landscape" label={airingTimeLabel(item, t, locale)} />, [t, locale]);
  const heroPreviews = useMemo(() => (hub.heroSlides.length ? hub.heroSlides.map((i) => animeItemToPreview(i, animeTitles)) : undefined), [hub.heroSlides, animeTitles]);
  const heroHandlers = useCallback((preview: MetaPreview) => {
    const found = hub.heroSlides.find((a) => a.id === preview.id);
    const go = () => navigate({ name: "detail", type: preview.type, id: preview.id, preview, season: found?.seasonHint });
    return { onClick: go, onContextMenu: (e: React.MouseEvent<HTMLElement>) => { e.preventDefault(); openCardMenu(preview, menuPoint(e), go); } };
  }, [hub.heroSlides, navigate]);
  const heroContent = useCallback((preview: MetaPreview) => {
    const found = hub.heroSlides.find((a) => a.id === preview.id);
    return found ? <AnimeHeroContent item={found} preview={preview} /> : null;
  }, [hub.heroSlides]);

  if (hub.isError && !hub.data) {
    return (
      <div className="scroll anime">
        <EmptyState className="anime-unreachable" action={{ label: t("anime.tryAgainLower"), onClick: () => void hub.refetch() }}>
          {t("anime.loadError")}
        </EmptyState>
      </div>
    );
  }
  const todayRow = hub.showToday && (
    <Shelf key="today" title={t("anime.airingToday")} onOpen={openSchedule} shape="landscape" items={hub.today.data} skeletons={6} card={renderTodayCard} />
  );
  return (
    <div className="scroll home anime" data-hero={hub.hasHero}>
      {hub.hasHero && <HeroCarousel items={heroPreviews} handlers={heroHandlers} content={heroContent} />}
      <AnimeNav />
      <div className="rows home-rows">
        {hub.on.map((s, i) => (
          <Fragment key={s.id}>
            {i === hub.todayAt && todayRow}
            <AnimeShelf title={s.title} shape={s.shape} items={s.items} label={s.label} to={s.to} />
          </Fragment>
        ))}
        {hub.todayAt === hub.on.length && todayRow}
        {hub.showGenres && ANIME_GENRES.map((g, i) => <GenreShelf key={g} genre={g} shape={i % 3 === 0 ? "landscape" : "poster"} />)}
      </div>
    </div>
  );
}

const AnimeNav = memo(function AnimeNav() {
  const t = useT();
  const { navigate } = useNavigation();
  return (
    <nav className="anime-nav" aria-label={t("anime.browseAria")}>
      <Chip className="anime-nav-main" onClick={() => navigate({ name: "anime-schedule" })}><Calendar size={15} /> {t("anime.schedule")}</Chip>
      <Chip className="anime-nav-main" onClick={() => navigate({ name: "anime-browse" })}><Grid size={15} /> {t("anime.browseAllButton")}</Chip>
      <span className="anime-nav-sep" aria-hidden />
      {ANIME_GENRES.map((g) => <Chip key={g} onClick={() => navigate({ name: "anime-browse", genre: g })}>{animeGenreLabel(t, g)}</Chip>)}
      {ANIME_TAGS.map((tag) => <Chip key={tag} onClick={() => navigate({ name: "anime-browse", tag })}>{animeTagLabel(t, tag)}</Chip>)}
    </nav>
  );
});

const AnimeHeroContent = memo(function AnimeHeroContent({ item, preview }: { item: AnimeItem; preview: MetaPreview }) {
  const t = useT();
  const open = useOpenAnimeItem(item);
  const phone = useFormFactor().form === "phone";
  const animeCardCountdown = usePref("animeCardCountdown");
  const airing = animeCardCountdown ? item.airing : undefined;
  const tags = (item.genres ?? []).slice(0, 3).map((g) => animeGenreLabel(t, g));
  return (
    <ClassicHeroContent
      item={preview} phone={phone} part={item.seasonLabel}
      lead={animeFormatLabel(t, item.format) ?? t("anime.title")}
      phoneTags={tags.length ? tags : item.year ? [String(item.year)] : []}
      facts={joinFacts([animeFormatLabel(t, item.format), ...(item.genres ?? []).slice(0, 2).map((g) => animeGenreLabel(t, g)), item.year, airing && t("anime.sched.inCountdown", { time: formatAnimeCountdown(untilAiring(airing.airingAt), t) })])}
      onWatch={open.onClick}
    />
  );
});

const AnimeShelf = memo(function AnimeShelf({
  title, shape, items, label, to, onOpen,
}: {
  title: string; shape: AnimeCardShape; items?: AnimeItem[]; label?: (a: AnimeItem) => string | undefined; to?: Route; onOpen?: () => void;
}) {
  const { navigate } = useNavigation();
  const handleOpen = useMemo(() => onOpen ?? (to ? () => navigate(to) : undefined), [onOpen, to, navigate]);
  const renderCard = useCallback((a: AnimeItem) => <ShowAnimeCard key={a.id} item={a} shape={shape} label={label?.(a)} />, [shape, label]);
  return <Shelf title={title} onOpen={handleOpen} shape={shape} items={items} card={renderCard} />;
});

const GenreShelf = memo(function GenreShelf({ genre, shape }: { genre: string; shape: AnimeCardShape }) {
  const t = useT();
  const [ref, near] = useNearViewport<HTMLDivElement>(false);
  const { data } = useAnimeGenreShelf(genre, near);
  const { navigate } = useNavigation();
  const onOpen = useCallback(() => navigate({ name: "anime-browse", genre, sort: "TRENDING_DESC" }), [navigate, genre]);
  return <div ref={ref}><AnimeShelf title={animeGenreLabel(t, genre)} shape={shape} items={data} onOpen={onOpen} /></div>;
});

const SubPage = ({ title, children }: { title: string; children: ReactNode }) => <div className="scroll anime"><header className="screen-header"><h1 className="t-title1">{title}</h1></header>{children}</div>;
export function AnimeSchedule() {
  const t = useT();
  return <SubPage title={t("anime.schedule")}><ScheduleView /></SubPage>;
}

export type AnimeBrowseProps = Partial<Omit<Extract<Route, { name: "anime-browse" }>, "name">>;

export function AnimeBrowse(props: AnimeBrowseProps = {}) {
  const { current } = useRouter();
  const hasProps = Object.keys(props).length > 0;
  const from = hasProps ? props : current.name === "anime-browse" ? current : undefined;
  const { title, genre, tag, year, season, format, sort } = from ?? {};
  const filters: Partial<BrowseFilters> = {
    ...(genre !== undefined && { genre }),
    ...(tag !== undefined && { tag }),
    ...(year !== undefined && { year }),
    ...(season !== undefined && { season }),
    ...(format !== undefined && { format }),
    ...(sort !== undefined && { sort }),
  };
  return <BrowseView from={filters} title={title} />;
}

function ScheduleView() {
  const t = useT();
  const qc = useQueryClient();
  const { days, dayIdx, setDayIdx, data, isLoading, isError } = useAnimeScheduleState();

  const prefetchDay = useCallback(
    (weekday: string) => {
      void qc.prefetchQuery({
        queryKey: keys.anime.catalogSchedule(weekday),
        queryFn: () => api.animeSchedule(weekday),
        staleTime: 30 * 60_000,
      });
    },
    [qc],
  );

  // Warm tomorrow's schedule in the background so switching tabs feels instant.
  useEffect(() => {
    const tomorrow = days[1]?.weekday;
    if (tomorrow) prefetchDay(tomorrow);
  }, [days, prefetchDay]);

  return (
    <div className="anime-schedule">
      <div className="anime-days" role="radiogroup" aria-label={t("anime.sched.dayAria")}>
        {days.map((d, i) => (
          <button
            key={d.weekday} role="radio" className="anime-day" aria-checked={i === dayIdx}
            onClick={() => setDayIdx(i)}
            onPointerEnter={() => prefetchDay(d.weekday)}
            onFocus={() => prefetchDay(d.weekday)}
          >
            <span className="anime-day-name">{d.dayName}</span><span className="anime-day-date tabular">{d.dateLabel}</span>
          </button>
        ))}
      </div>
      {isError && <EmptyState>{t("anime.sched.loadError")}</EmptyState>}
      {isLoading && <div className="anime-slots">{Array.from({ length: 6 }, (_, i) => <Skeleton key={i} className="anime-slot" height={88} />)}</div>}
      {data && !data.length && <EmptyState>{t("anime.sched.emptyDay")}</EmptyState>}
      <div className="anime-slots">{(data ?? EMPTY_ANIME_ITEMS).map((item) => <ScheduleSlot key={item.id} item={item} />)}</div>
    </div>
  );
}

const ScheduleSlot = memo(function ScheduleSlot({ item }: { item: AnimeItem }) {
  const t = useT();
  const { title, open, left, aired, time, sub } = useScheduleSlot(item);
  return (
    <button className="anime-slot" data-aired={aired} onClick={open.onClick} onContextMenu={open.onContextMenu}>
      <span className="anime-slot-time tabular">{time}</span>
      <Img src={item.poster} alt="" className="anime-slot-cover" />
      <span className="anime-slot-text"><span className="anime-slot-title t-headline">{title}</span><span className="t-caption muted tabular">{sub}</span></span>
      <span className="anime-slot-when tabular">{item.airing ? (aired ? t("anime.sched.aired") : t("anime.sched.inCountdown", { time: formatAnimeCountdown(left, t) })) : ""}</span>
    </button>
  );
});

const THIS_YEAR = new Date().getFullYear();
const YEARS_LIST = Array.from({ length: THIS_YEAR + 2 - 1970 }, (_, i) => THIS_YEAR + 1 - i);

function FilterField({ label, children }: { label: string; children: ReactNode }) {
  return (
    <div className="anime-filter-field">
      <span className="anime-filter-label">{label}</span>
      {children}
    </div>
  );
}

/** Isolated search field so typing keystrokes never re-renders BrowseView or its PosterGrid. */
const BrowseSearchInput = memo(function BrowseSearchInput({ onDebounced }: { onDebounced: (search: string) => void }) {
  const t = useT();
  const [text, setText] = useState("");
  useEffect(() => {
    const trimmed = text.trim();
    const timer = window.setTimeout(() => onDebounced(trimmed), 300);
    return () => window.clearTimeout(timer);
  }, [text, onDebounced]);
  const placeholder = t("anime.filter.searchPlaceholder");
  return <SearchField className="anime-search" value={text} onChange={setText} label={placeholder} placeholder={placeholder} />;
});

const BrowseGrid = memo(function BrowseGrid({
  items, pager,
}: {
  items: AnimeItem[]; pager: ReturnType<typeof useAnimeBrowseCatalog>;
}) {
  return <PosterGrid pager={pager}>{items.map((a) => <ShowAnimeCard key={a.id} item={a} shape="poster" />)}</PosterGrid>;
});

function BrowseView({ from, title }: { from: Partial<BrowseFilters>; title?: string }) {
  const t = useT();
  const [f, setF] = useState<BrowseFilters>(() => {
    const definedFrom = Object.fromEntries(Object.entries(from).filter(([, v]) => v !== undefined)) as Partial<BrowseFilters>;
    return { ...ANIME_NO_FILTERS, search: "", sort: "POPULARITY_DESC", ...definedFrom };
  });
  const onSearch = useCallback((search: string) => setF((prev) => (prev.search === search ? prev : { ...prev, search })), []);
  const set = useCallback((patch: Partial<BrowseFilters>) => setF((prev) => ({ ...prev, ...patch })), []);
  const clearAll = useCallback(() => setF((prev) => ({ ...prev, ...ANIME_NO_FILTERS })), []);
  const q = useAnimeBrowseCatalog(f);

  const items = useMemo(() => {
    const pages = q.data?.pages;
    if (!pages?.length) return EMPTY_ANIME_ITEMS;
    const seen = new Set<string>();
    const out: AnimeItem[] = [];
    for (const page of pages) {
      for (const m of page.items) {
        if (!seen.has(m.id)) {
          seen.add(m.id);
          out.push(m);
        }
      }
    }
    return out;
  }, [q.data?.pages]);

  const [panel, setPanel] = useState(false);
  const openPanel = useCallback(() => setPanel(true), []);
  const closePanel = useCallback(() => setPanel(false), []);

  const { genreOptions, tagOptions, yearOptions, seasonOptions, formatOptions, statusOptions, sortOptions } = useMemo(() => {
    const base = animeFilterOptions(YEARS_LIST, t);
    const anyOpt = { value: "any", label: t("anime.filter.any") } as const;
    return {
      genreOptions: [anyOpt, ...base.genre],
      tagOptions: [anyOpt, ...base.tag],
      yearOptions: [anyOpt, ...base.year],
      seasonOptions: [anyOpt, ...base.season],
      formatOptions: [anyOpt, ...base.format],
      statusOptions: [anyOpt, ...base.status],
      sortOptions: animeSortOptions(t),
    };
  }, [t]);

  type Active = { key: string; label: string; clear: Partial<BrowseFilters> };
  const activeFilters = useMemo(
    () =>
      [
        f.genre ? { key: `genre:${f.genre}`, label: animeGenreLabel(t, f.genre), clear: { genre: "" } } : null,
        f.tag ? { key: `tag:${f.tag}`, label: animeTagLabel(t, f.tag), clear: { tag: "" } } : null,
        f.year ? { key: `year:${f.year}`, label: String(f.year), clear: { year: 0 } } : null,
        f.season ? { key: `season:${f.season}`, label: animeSeasonLabel(t, f.season), clear: { season: "" } } : null,
        f.format ? { key: `format:${f.format}`, label: animeFormatLabel(t, f.format) ?? f.format, clear: { format: "" } } : null,
        f.status ? { key: `status:${f.status}`, label: animeStatusLabel(t, f.status), clear: { status: "" } } : null,
      ].filter(Boolean) as Active[],
    [f.genre, f.tag, f.year, f.season, f.format, f.status, t],
  );

  const routeTitle = title && title !== from.genre && title !== from.tag ? title : undefined;
  const headerTitle = (f.genre ? animeGenreLabel(t, f.genre) : "") || (f.tag ? animeTagLabel(t, f.tag) : "") || routeTitle || t("anime.browseAll");

  return (
    <SubPage title={headerTitle}>
      <div className="anime-browse">
        <div className="anime-filters">
          <BrowseSearchInput onDebounced={onSearch} />
          <button className="anime-filter-button pressable" aria-label={t("anime.filter.filters")} title={t("anime.filter.filters")} aria-expanded={panel} onClick={openPanel}>
            <Filters size={18} />{activeFilters.length > 0 && <span className="anime-filter-count tabular">{activeFilters.length}</span>}
          </button>
          <span className="anime-sort"><Dropdown label={t("anime.sort.label")} value={f.sort} onChange={(v) => set({ sort: v })} options={sortOptions} /></span>
        </div>
        <Sheet open={panel} onClose={closePanel} title={t("anime.filter.filters")} subtitle={activeFilters.length ? t("anime.filter.activeCount", { count: activeFilters.length }) : t("anime.filter.narrowDown")}>
          <div className="anime-filter-panel">
            <FilterField label={t("anime.filter.genre")}><Dropdown label={t("anime.filter.genre")} value={f.genre || "any"} onChange={(v) => set({ genre: v === "any" ? "" : v })} options={genreOptions} /></FilterField>
            <FilterField label={t("anime.filter.kind")}><Dropdown label={t("anime.filter.kind")} value={f.tag || "any"} onChange={(v) => set({ tag: v === "any" ? "" : v })} options={tagOptions} /></FilterField>
            <FilterField label={t("anime.filter.year")}><Dropdown label={t("anime.filter.year")} value={String(f.year || "any")} onChange={(v) => set({ year: v === "any" ? 0 : Number(v) })} options={yearOptions} /></FilterField>
            <FilterField label={t("anime.filter.season")}><Dropdown label={t("anime.filter.season")} value={f.season || "any"} onChange={(v) => set({ season: v === "any" ? "" : (v as MediaSeason) })} options={seasonOptions} /></FilterField>
            <FilterField label={t("anime.filter.format")}><Dropdown label={t("anime.filter.format")} value={f.format || "any"} onChange={(v) => set({ format: v === "any" ? "" : (v as MediaFormat) })} options={formatOptions} /></FilterField>
            <FilterField label={t("anime.filter.status")}><Dropdown label={t("anime.filter.status")} value={f.status || "any"} onChange={(v) => set({ status: v === "any" ? "" : (v as MediaStatus) })} options={statusOptions} /></FilterField>
            {activeFilters.length > 0 && <button className="anime-row-link anime-clear" onClick={clearAll}>{t("anime.filter.clearAll")}</button>}
          </div>
        </Sheet>
        {activeFilters.length > 0 && (
          <div className="anime-active-filters">
            {activeFilters.map((a) => <Chip key={a.key} variant="tag" pressed onClick={() => set(a.clear)} aria-label={t("anime.filter.removeFilterAria", { label: a.label })}>{a.label}<Close size={11} strokeWidth={2.5} /></Chip>)}
            {activeFilters.length > 1 && <button className="anime-row-link anime-clear" onClick={clearAll}>{t("anime.filter.clearAll")}</button>}
          </div>
        )}
        <BrowseGrid items={items} pager={q} />
        {q.data && !items.length && <EmptyState>{t("anime.filter.emptyClassic")}</EmptyState>}
        {q.isError && <EmptyState>{t("anime.loadErrorMoment")}</EmptyState>}
      </div>
    </SubPage>
  );
}
