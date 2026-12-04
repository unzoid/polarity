import { SegmentedControl, SegmentedControlIndicator, SegmentedControlItem } from "@ui-sdk/react/segmented-control";
import { memo, Suspense, useEffect, useMemo, useRef, useState, type CSSProperties } from "react";
import { Img } from "../components/Img";
import {
  ANIME_GENRES,
  FORMAT_LABEL,
  SEASON_LABEL,
  STATUS_LABEL,
  animeItemName,
  countdown,
  untilAiring,
  useAnimeBrowseCatalog,
  useAnimeSchedule,
  type BrowseFilters,
  type MediaFormat,
  type MediaSeason,
  type MediaStatus,
} from "../lib/anime";
import { usePref } from "../lib/settings";
import type { AnimeItem } from "../lib/types";
import { lazyNamed, sizedArt } from "../lib/ui";
import { useCollapse } from "../phone/Header";
import { IconBack, IconClose, IconSearch } from "../phone/icons";
import { useArtTint } from "../phone/tint";
import { BarActions } from "./Bar";
import { DeskAnimePosterCard, useOpenAnimeItem } from "./DeskAnime";
import type { Chrome } from "./Nav";
import { PosterSkeletons } from "./Rows";

const ListDialog = lazyNamed(() => import("./ListDialog"), "ListDialog");

const schedWeekdayFmt = new Intl.DateTimeFormat(undefined, { weekday: "short" });
const schedDateFmt = new Intl.DateTimeFormat(undefined, { month: "short", day: "numeric" });
const schedTimeFmt = new Intl.DateTimeFormat(undefined, { hour: "numeric", minute: "2-digit" });

const SORTS: { id: BrowseFilters["sort"]; label: string }[] = [
  { id: "POPULARITY_DESC", label: "Popularity" },
  { id: "TRENDING_DESC", label: "Trending" },
  { id: "SCORE_DESC", label: "Score" },
  { id: "START_DATE_DESC", label: "Newest" },
  { id: "TITLE_ROMAJI", label: "Title" },
];
const FORMATS: MediaFormat[] = ["TV", "MOVIE", "ONA", "OVA", "SPECIAL", "TV_SHORT"];
const STATUSES: MediaStatus[] = ["RELEASING", "FINISHED", "NOT_YET_RELEASED"];
const SEASONS: MediaSeason[] = ["WINTER", "SPRING", "SUMMER", "FALL"];
const GENRE_OPTIONS = [{ id: "", label: "All Genres" }, ...ANIME_GENRES.map((g) => ({ id: g, label: g }))];
const SEASON_OPTIONS = [{ id: "", label: "Any Season" }, ...SEASONS.map((s) => ({ id: s, label: SEASON_LABEL[s] }))];
const FORMAT_OPTIONS = [{ id: "", label: "Any Format" }, ...FORMATS.map((fmt) => ({ id: fmt, label: FORMAT_LABEL[fmt] }))];
const STATUS_OPTIONS = [{ id: "", label: "Any Status" }, ...STATUSES.map((s) => ({ id: s, label: STATUS_LABEL[s] }))];
const WEEKDAYS = ["sunday", "monday", "tuesday", "wednesday", "thursday", "friday", "saturday"] as const;
const NO_FILTERS = { genre: "", tag: "", season: "", year: 0, format: "", status: "" } as const;

type PickerKind = "sort" | "genre" | "season" | "year" | "format" | "status" | null;

const caret = (
  <svg className="dk-chip-caret" width="12" height="12" viewBox="0 0 12 12" aria-hidden>
    <path d="M2 4.2h8L6 8.6z" fill="currentColor" />
  </svg>
);

/**
 * Desk-native Anime section / browse screen (`Airing This Fall`, `Trending Now`, `Genres`, `Browse All`).
 * Shares Polarity's single `.dk-head` header, glass `.dk-chip` controls, `ListDialog` pickers,
 * and `DeskAnimePosterCard` grid so drilling into any anime shelf stays seamlessly in the same app.
 */
export const DeskAnimeBrowse = memo(function DeskAnimeBrowse({
  title,
  from,
  onBack,
  chrome,
}: {
  title?: string;
  from: Partial<BrowseFilters>;
  onBack: () => void;
  chrome: Chrome;
}) {
  const scroller = useRef<HTMLDivElement>(null);
  const bar = useRef<HTMLElement>(null);
  useCollapse(scroller, bar, 48);

  const [text, setText] = useState("");
  const [searchOpen, setSearchOpen] = useState(false);
  const searchInput = useRef<HTMLInputElement>(null);
  const [f, setF] = useState<BrowseFilters>(() => ({ ...NO_FILTERS, search: "", sort: "POPULARITY_DESC", ...from }));
  const [picking, setPicking] = useState<PickerKind>(null);
  const [everPicked, setEverPicked] = useState(false);
  if (picking !== null && !everPicked) setEverPicked(true);

  useEffect(() => {
    const t = window.setTimeout(() => setF((cur) => (cur.search === text.trim() ? cur : { ...cur, search: text.trim() })), 260);
    return () => window.clearTimeout(t);
  }, [text]);

  const set = (patch: Partial<BrowseFilters>) => setF((cur) => ({ ...cur, ...patch }));
  const q = useAnimeBrowseCatalog(f);

  const items = useMemo(() => {
    const seen = new Set<string>();
    return (q.data?.pages.flatMap((p) => p.items) ?? []).filter((m) => !seen.has(m.id) && seen.add(m.id));
  }, [q.data]);

  const end = useRef<HTMLDivElement>(null);
  const { hasNextPage, isFetchingNextPage, fetchNextPage } = q;
  useEffect(() => {
    const el = end.current;
    if (!el || !hasNextPage) return;
    const io = new IntersectionObserver((entries) => entries[0]?.isIntersecting && !isFetchingNextPage && void fetchNextPage(), { rootMargin: "900px 0px" });
    io.observe(el);
    return () => io.disconnect();
  }, [hasNextPage, isFetchingNextPage, fetchNextPage]);

  const lead = items[0];
  const tint = useArtTint(lead ? sizedArt(lead.background ?? lead.poster, "w300") : undefined);
  const tintStyle = useMemo<CSSProperties | undefined>(() => (tint ? ({ "--tint-dark": tint.dark, "--tint-light": tint.light } as CSSProperties) : undefined), [tint]);

  const thisYear = new Date().getFullYear();
  const yearOptions = useMemo(
    () => [{ id: 0, label: "Any Year" }, ...Array.from({ length: thisYear + 2 - 1970 }, (_, i) => {
      const y = thisYear + 1 - i;
      return { id: y, label: String(y) };
    })],
    [thisYear],
  );

  const heading = title ?? f.genre ?? f.tag ?? "Browse Anime";
  const sortLabel = SORTS.find((s) => s.id === f.sort)?.label ?? "Popularity";
  const seasonChip = f.season ? SEASON_LABEL[f.season] : "Season";
  const activeFilters: { key: string; label: string; clear: Partial<BrowseFilters> }[] = [];
  if (f.genre) activeFilters.push({ key: "genre", label: f.genre, clear: { genre: "" } });
  if (f.tag) activeFilters.push({ key: "tag", label: f.tag, clear: { tag: "" } });
  if (f.year) activeFilters.push({ key: "year", label: String(f.year), clear: { year: 0 } });
  if (f.season) activeFilters.push({ key: "season", label: SEASON_LABEL[f.season], clear: { season: "" } });
  if (f.format) activeFilters.push({ key: "format", label: FORMAT_LABEL[f.format], clear: { format: "" } });
  if (f.status) activeFilters.push({ key: "status", label: STATUS_LABEL[f.status], clear: { status: "" } });

  const expandedSearch = searchOpen || text.length > 0;

  const controls = (
    <>
      <button type="button" className="dk-chip" aria-pressed={f.sort !== "POPULARITY_DESC" || undefined} onClick={() => setPicking("sort")}>
        {sortLabel}
        {caret}
      </button>
      <button type="button" className="dk-chip" aria-pressed={!!f.genre || undefined} onClick={() => setPicking("genre")}>
        {f.genre || "All Genres"}
        {caret}
      </button>
      <button type="button" className="dk-chip" aria-pressed={!!f.season || undefined} onClick={() => setPicking("season")}>
        {seasonChip}
        {caret}
      </button>
      <button type="button" className="dk-chip" aria-pressed={!!f.year || undefined} onClick={() => setPicking("year")}>
        {f.year ? String(f.year) : "Year"}
        {caret}
      </button>
      <button type="button" className="dk-chip" aria-pressed={!!f.format || undefined} onClick={() => setPicking("format")}>
        {f.format ? FORMAT_LABEL[f.format] : "Format"}
        {caret}
      </button>
      <button type="button" className="dk-chip" aria-pressed={!!f.status || undefined} onClick={() => setPicking("status")}>
        {f.status ? STATUS_LABEL[f.status] : "Status"}
        {caret}
      </button>
      <div className="dk-sec-search" data-open={expandedSearch || undefined}>
        <button
          type="button"
          className="dk-sec-search-btn"
          aria-label={expandedSearch ? "Focus search" : "Search anime"}
          aria-expanded={expandedSearch}
          onClick={() => {
            setSearchOpen(true);
            requestAnimationFrame(() => searchInput.current?.focus());
          }}
        >
          <IconSearch size={17} stroke={2} />
        </button>
        <input
          ref={searchInput}
          type="search"
          aria-label="Filter anime"
          placeholder="Filter by title…"
          autoComplete="off"
          spellCheck={false}
          tabIndex={expandedSearch ? 0 : -1}
          value={text}
          onChange={(e) => setText(e.target.value)}
          onBlur={() => !text && setSearchOpen(false)}
          onKeyDown={(e) => {
            if (e.key !== "Escape") return;
            e.preventDefault();
            e.stopPropagation();
            if (text) setText("");
            else {
              setSearchOpen(false);
              searchInput.current?.blur();
            }
          }}
        />
        {text && (
          <button
            type="button"
            className="dk-sec-search-clear"
            aria-label="Clear filter"
            onPointerDown={(e) => e.preventDefault()}
            onClick={() => {
              setText("");
              searchInput.current?.focus();
            }}
          >
            <IconClose size={13} stroke={2.4} />
          </button>
        )}
      </div>
    </>
  );

  return (
    <div className="dk-page dk-section dk-anime-section">
      {chrome === "tabs" && (
        <header className="dk-bar dk-center-bar" ref={bar} data-tauri-drag-region>
          <div className="dk-bar-bg" style={tintStyle} aria-hidden />
          <button type="button" className="dk-round dk-back" aria-label="Back" onClick={onBack}>
            <IconBack size={22} stroke={2.2} />
          </button>
          <h1 className="dk-bar-title dk-center-title">{heading}</h1>
          <BarActions />
        </header>
      )}

      <div className="dk-scroll" ref={scroller}>
        <div className="dk-tint" style={tintStyle} aria-hidden />
        {chrome === "nav" ? (
          <div className="dk-head dk-sec-head">
            <button type="button" className="dk-round dk-head-back" aria-label="Back" onClick={onBack}>
              <IconBack size={20} stroke={2.2} />
            </button>
            <h1 className="dk-head-name">{heading}</h1>
            <div className="dk-sec-controls">{controls}</div>
          </div>
        ) : (
          <nav className="dk-chips" aria-label="Filter anime">
            {controls}
          </nav>
        )}

        {activeFilters.length > 0 && (
          <div className="dk-sec-active" role="group" aria-label="Active filters">
            {activeFilters.map((a) => (
              <button key={a.key} type="button" className="dk-sec-tag" onClick={() => set(a.clear)} aria-label={`Remove ${a.label}`}>
                <span>{a.label}</span>
                <IconClose size={12} stroke={2.4} />
              </button>
            ))}
            {activeFilters.length > 1 && (
              <button type="button" className="dk-text-btn" onClick={() => set(NO_FILTERS)}>
                Clear all
              </button>
            )}
          </div>
        )}

        <AnimeBrowseGrid items={items} stale={q.isPlaceholderData} loading={q.isPending || isFetchingNextPage} />
        <div ref={end} aria-hidden />
        {q.data && !items.length && !q.isFetching && <p className="dk-note">Nothing matches these filters.</p>}
        {q.isError && <p className="dk-note">Couldn't load anime right now. Check your connection.</p>}
      </div>

      {everPicked && (
        <Suspense fallback={null}>
          <ListDialog
            open={picking === "sort"}
            label="Sort by"
            options={SORTS}
            value={f.sort}
            onPick={(v) => {
              setPicking(null);
              set({ sort: v as BrowseFilters["sort"] });
            }}
            onClose={() => setPicking(null)}
          />
          <ListDialog
            open={picking === "genre"}
            label="Genre"
            options={GENRE_OPTIONS}
            value={f.genre}
            onPick={(v) => {
              setPicking(null);
              set({ genre: String(v) });
            }}
            onClose={() => setPicking(null)}
          />
          <ListDialog
            open={picking === "season"}
            label="Season"
            options={SEASON_OPTIONS}
            value={f.season}
            onPick={(v) => {
              setPicking(null);
              set({ season: v as MediaSeason | "" });
            }}
            onClose={() => setPicking(null)}
          />
          <ListDialog
            open={picking === "year"}
            label="Year"
            options={yearOptions}
            value={f.year}
            onPick={(v) => {
              setPicking(null);
              set({ year: Number(v) });
            }}
            onClose={() => setPicking(null)}
          />
          <ListDialog
            open={picking === "format"}
            label="Format"
            options={FORMAT_OPTIONS}
            value={f.format}
            onPick={(v) => {
              setPicking(null);
              set({ format: v as MediaFormat | "" });
            }}
            onClose={() => setPicking(null)}
          />
          <ListDialog
            open={picking === "status"}
            label="Status"
            options={STATUS_OPTIONS}
            value={f.status}
            onPick={(v) => {
              setPicking(null);
              set({ status: v as MediaStatus | "" });
            }}
            onClose={() => setPicking(null)}
          />
        </Suspense>
      )}
    </div>
  );
});

const AnimeBrowseGrid = memo(function AnimeBrowseGrid({ items, stale, loading }: { items: readonly AnimeItem[]; stale: boolean; loading: boolean }) {
  return (
    <div className="dk-grid dk-section-grid dk-anime-grid" data-stale={stale || undefined}>
      {items.map((a) => (
        <DeskAnimePosterCard key={a.id} item={a} />
      ))}
      {loading && <PosterSkeletons count={12} />}
    </div>
  );
});

/**
 * Desk-native 7-day anime broadcast schedule using `@ui-sdk/react/segmented-control` for the day
 * switcher and Polarity's glass schedule rows under the same single `.dk-head` header.
 */
export const DeskAnimeSchedule = memo(function DeskAnimeSchedule({ onBack, chrome }: { onBack: () => void; chrome: Chrome }) {
  const scroller = useRef<HTMLDivElement>(null);
  const bar = useRef<HTMLElement>(null);
  useCollapse(scroller, bar, 48);

  const todayDate = useMemo(() => {
    const d = new Date();
    d.setHours(0, 0, 0, 0);
    return d;
  }, []);
  const days = useMemo(
    () =>
      Array.from({ length: 7 }, (_, i) => {
        const d = new Date(todayDate);
        d.setDate(d.getDate() + i);
        return { date: d, weekday: WEEKDAYS[d.getDay()] };
      }),
    [todayDate],
  );
  const [dayIdx, setDayIdx] = useState(0);
  const active = days[dayIdx];
  const { data, isLoading, isError } = useAnimeSchedule(active.weekday);

  return (
    <div className="dk-page dk-section dk-anime-section">
      {chrome === "tabs" && (
        <header className="dk-bar dk-center-bar" ref={bar} data-tauri-drag-region>
          <div className="dk-bar-bg" aria-hidden />
          <button type="button" className="dk-round dk-back" aria-label="Back" onClick={onBack}>
            <IconBack size={22} stroke={2.2} />
          </button>
          <h1 className="dk-bar-title dk-center-title">Schedule</h1>
          <BarActions />
        </header>
      )}

      <div className="dk-scroll" ref={scroller}>
        {chrome === "nav" && (
          <div className="dk-head dk-sec-head">
            <button type="button" className="dk-round dk-head-back" aria-label="Back" onClick={onBack}>
              <IconBack size={20} stroke={2.2} />
            </button>
            <h1 className="dk-head-name">Schedule</h1>
          </div>
        )}

        <div className="dk-sched">
          <SegmentedControl
            className="dk-sched-days"
            aria-label="Broadcast day"
            value={String(dayIdx)}
            onValueChange={(v) => setDayIdx(Number(v))}
          >
            <SegmentedControlIndicator className="dk-sched-ind" />
            {days.map((d, i) => (
              <SegmentedControlItem key={d.weekday} value={String(i)} className="dk-sched-day">
                <span className="dk-sched-day-name">
                  {i === 0 ? "Today" : i === 1 ? "Tomorrow" : schedWeekdayFmt.format(d.date)}
                </span>
                <span className="dk-sched-day-date tabular">{schedDateFmt.format(d.date)}</span>
              </SegmentedControlItem>
            ))}
          </SegmentedControl>

          {isError && <p className="dk-note">Couldn't load the schedule.</p>}
          {isLoading && (
            <div className="dk-sched-list" aria-busy="true">
              {Array.from({ length: 6 }, (_, i) => (
                <div key={i} className="dk-sched-slot dk-skeleton" aria-hidden />
              ))}
            </div>
          )}
          {data && !data.length && <p className="dk-note">Nothing airs this day.</p>}
          {data && data.length > 0 && (
            <div className="dk-sched-list" key={active.weekday}>
              {data.map((item) => (
                <DeskScheduleSlot key={item.id} item={item} />
              ))}
            </div>
          )}
        </div>
      </div>
    </div>
  );
});

const DeskScheduleSlot = memo(function DeskScheduleSlot({ item }: { item: AnimeItem }) {
  const animeTitles = usePref("animeTitles");
  const title = animeItemName(item, animeTitles);
  const open = useOpenAnimeItem(item);
  const left = item.airing ? untilAiring(item.airing.airingAt) : 0;
  const aired = item.airing ? left <= 0 : false;
  const time = item.airing
    ? schedTimeFmt.format(new Date(item.airing.airingAt * 1000))
    : "TBA";
  const sub = [
    item.seasonLabel,
    item.episodes ? `${item.episodes} Episodes` : undefined,
    item.format && item.format !== "TV" ? FORMAT_LABEL[item.format as MediaFormat] : undefined,
  ]
    .filter(Boolean)
    .join(" · ") || "TV";

  return (
    <button
      type="button"
      className="dk-sched-slot"
      data-aired={aired || undefined}
      onClick={open.onClick}
      onContextMenu={open.onContextMenu}
      onPointerEnter={open.onPointerEnter}
      onPointerLeave={open.onPointerLeave}
    >
      <span className="dk-sched-time tabular">{time}</span>
      <span className="dk-sched-thumb scheme-dark" data-origin="7">
        {item.poster ? <Img src={item.poster} alt="" loading="lazy" decoding="async" draggable={false} /> : <span>{title.slice(0, 2)}</span>}
      </span>
      <span className="dk-sched-info">
        <span className="dk-sched-title">{title}</span>
        <span className="dk-sched-sub tabular">{sub}</span>
      </span>
      {item.airing && <span className="dk-sched-when tabular">{aired ? "Aired" : `in ${countdown(left)}`}</span>}
    </button>
  );
});
