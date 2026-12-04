import "../styles/anime.css";
import { useCallback, useMemo, useState, type ReactNode } from "react";
import { menuPoint, openCardMenu } from "../components/CardMenu";
import { Dropdown } from "../components/Dropdown";
import { Calendar, Close, Filters, Grid, Star } from "../components/icons";
import { Img } from "../components/Img";
import { Sheet } from "../components/Sheet";
import {
  ANIME_NO_FILTERS, ANIME_SORTS, AnimeMatureCover, airingTimeLabel, animeFilterOptions,
  useAnimeBrowseState, useAnimeCardData, useAnimeHub, useAnimeScheduleState, useOpenAnimeItem, useScheduleSlot,
  type AnimeCardShape,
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
  ANIME_GENRES, ANIME_TAGS, FORMAT_LABEL, animeItemToPreview, countdown,
  untilAiring, useAnimeGenreShelf, type BrowseFilters, type MediaFormat, type MediaSeason, type MediaStatus,
} from "../lib/anime";
import { joinFacts } from "../lib/format";
import { useNavigation, useRouter } from "../lib/router";
import { usePrefs } from "../lib/settings";
import type { AnimeItem, MetaPreview } from "../lib/types";
import { useFormFactor, useNearViewport } from "../lib/ui";
import { HeroCarousel } from "./Home";

function ShowAnimeCard({ item, shape, label }: { item: AnimeItem; shape: AnimeCardShape; label?: string }) {
  const { name, score, airing, open, art, artFallbacks, hidden, blur } = useAnimeCardData(item, shape);
  if (hidden) return null;
  const fmt = item.format && FORMAT_LABEL[item.format as MediaFormat];
  const detail = label ?? item.seasonLabel ?? [airing ? fmt : item.year, airing ? `in ${countdown(untilAiring(airing.airingAt))}` : fmt].filter(Boolean).join(" · ");
  return (
    <Card shape={shape} className="anime-card" frameClass="anime-card-frame" art={art} artFallbacks={artFallbacks} title={name} detail={detail} {...open}>
      {shape === "landscape" && <ArtTitle name={name} logo={item.logo} logos={item.logos} decorative />}
      {blur && <AnimeMatureCover size={24} />}
      {shape === "poster" && score && <span className="card-score card-score-art anime-card-score tabular" title="Score"><Star size={11} />{score}</span>}
    </Card>
  );
}

export function Anime() {
  const hub = useAnimeHub("classic"), { animeTitles } = usePrefs(), { navigate } = useNavigation();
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
        <EmptyState className="anime-unreachable" action={{ label: "Try again", onClick: () => void hub.refetch() }}>
          Couldn't load anime catalogs. Check your connection and try again.
        </EmptyState>
      </div>
    );
  }
  const todayRow = hub.showToday && (
    <Shelf key="today" title="Airing Today" onOpen={() => navigate({ name: "anime-schedule" })} shape="landscape" items={hub.today.data} skeletons={6} card={(item) => <ShowAnimeCard key={item.id} item={item} shape="landscape" label={airingTimeLabel(item)} />} />
  );
  return (
    <div className="scroll home anime" data-hero={hub.hasHero}>
      {hub.hasHero && <HeroCarousel items={heroPreviews} handlers={heroHandlers} content={heroContent} />}
      <nav className="anime-nav" aria-label="Browse anime">
        <Chip className="anime-nav-main" onClick={() => navigate({ name: "anime-schedule" })}><Calendar size={15} /> Schedule</Chip>
        <Chip className="anime-nav-main" onClick={() => navigate({ name: "anime-browse" })}><Grid size={15} /> Browse All</Chip>
        <span className="anime-nav-sep" aria-hidden />
        {ANIME_GENRES.map((g) => <Chip key={g} onClick={() => navigate({ name: "anime-browse", genre: g })}>{g}</Chip>)}
        {ANIME_TAGS.map((t) => <Chip key={t} onClick={() => navigate({ name: "anime-browse", tag: t })}>{t}</Chip>)}
      </nav>
      <div className="rows home-rows">
        {hub.on.map((s, i) => [i === hub.todayAt && todayRow, <AnimeShelf key={s.id} title={s.title} shape={s.shape} items={s.items} label={s.label} onOpen={() => navigate(s.to)} />])}
        {hub.todayAt === hub.on.length && todayRow}
        {hub.showGenres && ANIME_GENRES.map((g, i) => <GenreShelf key={g} genre={g} shape={i % 3 === 0 ? "landscape" : "poster"} />)}
      </div>
    </div>
  );
}

function AnimeHeroContent({ item, preview }: { item: AnimeItem; preview: MetaPreview }) {
  const open = useOpenAnimeItem(item), phone = useFormFactor().form === "phone", { animeCardCountdown } = usePrefs();
  const airing = animeCardCountdown ? item.airing : undefined, tags = (item.genres ?? []).slice(0, 3);
  return (
    <ClassicHeroContent
      item={preview} phone={phone} part={item.seasonLabel}
      lead={item.format ? FORMAT_LABEL[item.format as MediaFormat] : "Anime"}
      phoneTags={tags.length ? tags : item.year ? [String(item.year)] : []}
      facts={joinFacts([item.format && FORMAT_LABEL[item.format as MediaFormat], ...(item.genres ?? []).slice(0, 2), item.year, airing && `in ${countdown(untilAiring(airing.airingAt))}`])}
      onWatch={open.onClick}
    />
  );
}

function AnimeShelf({ title, shape, items, label, onOpen }: { title: string; shape: AnimeCardShape; items?: AnimeItem[]; label?: (a: AnimeItem) => string | undefined; onOpen?: () => void }) {
  return <Shelf title={title} onOpen={onOpen} shape={shape} items={items} card={(a) => <ShowAnimeCard key={a.id} item={a} shape={shape} label={label?.(a)} />} />;
}

function GenreShelf({ genre, shape }: { genre: string; shape: AnimeCardShape }) {
  const [ref, near] = useNearViewport<HTMLDivElement>(false), { data } = useAnimeGenreShelf(genre, near), { navigate } = useNavigation();
  return <div ref={ref}><AnimeShelf title={genre} shape={shape} items={data} onOpen={() => navigate({ name: "anime-browse", genre, sort: "TRENDING_DESC" })} /></div>;
}

const SubPage = ({ title, children }: { title: string; children: ReactNode }) => <div className="scroll anime"><header className="screen-header"><h1 className="t-title1">{title}</h1></header>{children}</div>;
export const AnimeSchedule = () => <SubPage title="Schedule"><ScheduleView /></SubPage>;

export function AnimeBrowse() {
  const { current } = useRouter(), from = current.name === "anime-browse" ? current : undefined;
  const { name: _, title, ...filters } = from ?? { name: "anime-browse" };
  return <SubPage title={title ?? from?.genre ?? from?.tag ?? "Browse Anime"}><BrowseView from={filters} /></SubPage>;
}

function ScheduleView() {
  const { days, dayIdx, setDayIdx, data, isLoading, isError } = useAnimeScheduleState();
  return (
    <div className="anime-schedule">
      <div className="anime-days" role="radiogroup" aria-label="Day">
        {days.map((d, i) => (
          <button key={d.weekday} role="radio" className="anime-day" aria-checked={i === dayIdx} onClick={() => setDayIdx(i)}>
            <span className="anime-day-name">{d.dayName}</span><span className="anime-day-date tabular">{d.dateLabel}</span>
          </button>
        ))}
      </div>
      {isError && <EmptyState>Couldn't load the schedule.</EmptyState>}
      {isLoading && <div className="anime-slots">{Array.from({ length: 6 }, (_, i) => <Skeleton key={i} className="anime-slot" height={88} />)}</div>}
      {data && !data.length && <EmptyState>Nothing airs this day.</EmptyState>}
      <div className="anime-slots">{(data ?? []).map((item) => <ScheduleSlot key={item.id} item={item} />)}</div>
    </div>
  );
}

function ScheduleSlot({ item }: { item: AnimeItem }) {
  const { title, open, left, aired, time, sub } = useScheduleSlot(item);
  return (
    <button className="anime-slot" data-aired={aired} onClick={open.onClick} onContextMenu={open.onContextMenu}>
      <span className="anime-slot-time tabular">{time}</span>
      <Img src={item.poster} alt="" className="anime-slot-cover" />
      <span className="anime-slot-text"><span className="anime-slot-title t-headline">{title}</span><span className="t-caption muted tabular">{sub}</span></span>
      <span className="anime-slot-when tabular">{item.airing ? (aired ? "Aired" : `in ${countdown(left)}`) : ""}</span>
    </button>
  );
}

function BrowseView({ from }: { from: Partial<BrowseFilters> }) {
  const { text, setText, f, set, q, items, years, activeFilters } = useAnimeBrowseState(from, 300);
  const [panel, setPanel] = useState(false), opts = animeFilterOptions(years);
  const dropdowns = [
    { label: "Genre", value: f.genre || "any", onChange: (v: string) => set({ genre: v === "any" ? "" : v }), options: opts.genre },
    { label: "Kind", value: f.tag || "any", onChange: (v: string) => set({ tag: v === "any" ? "" : v }), options: opts.tag },
    { label: "Year", value: String(f.year || "any"), onChange: (v: string) => set({ year: v === "any" ? 0 : Number(v) }), options: opts.year },
    { label: "Season", value: f.season || "any", onChange: (v: string) => set({ season: v === "any" ? "" : (v as MediaSeason) }), options: opts.season },
    { label: "Format", value: f.format || "any", onChange: (v: string) => set({ format: v === "any" ? "" : (v as MediaFormat) }), options: opts.format },
    { label: "Status", value: f.status || "any", onChange: (v: string) => set({ status: v === "any" ? "" : (v as MediaStatus) }), options: opts.status },
  ];
  return (
    <div className="anime-browse">
      <div className="anime-filters">
        <SearchField className="anime-search" value={text} onChange={setText} label="Search anime" placeholder="Search anime" />
        <button className="anime-filter-button pressable" aria-label="Filters" title="Filters" aria-expanded={panel} onClick={() => setPanel(true)}>
          <Filters size={18} />{activeFilters.length > 0 && <span className="anime-filter-count tabular">{activeFilters.length}</span>}
        </button>
        <span className="anime-sort"><Dropdown label="Sort" value={f.sort} onChange={(v) => set({ sort: v })} options={ANIME_SORTS} /></span>
      </div>
      <Sheet open={panel} onClose={() => setPanel(false)} title="Filters" subtitle={activeFilters.length ? `${activeFilters.length} on` : "Narrow the list down"}>
        <div className="anime-filter-panel">
          {dropdowns.map((d) => <div key={d.label} className="anime-filter-field"><span className="anime-filter-label">{d.label}</span><Dropdown label={d.label} value={d.value} onChange={d.onChange} options={[{ value: "any", label: "Any" }, ...d.options]} /></div>)}
          {activeFilters.length > 0 && <button className="anime-row-link anime-clear" onClick={() => set(ANIME_NO_FILTERS)}>Clear all</button>}
        </div>
      </Sheet>
      {activeFilters.length > 0 && (
        <div className="anime-active-filters">
          {activeFilters.map((a) => <Chip key={a.label} variant="tag" pressed onClick={() => set(a.clear)} aria-label={`Remove ${a.label}`}>{a.label}<Close size={11} strokeWidth={2.5} /></Chip>)}
          {activeFilters.length > 1 && <button className="anime-row-link anime-clear" onClick={() => set(ANIME_NO_FILTERS)}>Clear all</button>}
        </div>
      )}
      <PosterGrid pager={q}>{items.map((a) => <ShowAnimeCard key={a.id} item={a} shape="poster" />)}</PosterGrid>
      {q.data && !items.length && <EmptyState>Nothing matches. Try fewer filters.</EmptyState>}
      {q.isError && <EmptyState>Couldn't load anime right now. Try again in a moment.</EmptyState>}
    </div>
  );
}
