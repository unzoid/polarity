import { SegmentedControl, SegmentedControlIndicator, SegmentedControlItem } from "@ui-sdk/react/segmented-control";
import { memo, Suspense, useMemo, useRef, useState, type CSSProperties } from "react";
import { Img } from "../components/Img";
import {
  ANIME_NO_FILTERS, ANIME_SORTS, animeFilterOptions, useAnimeBrowseState, useAnimeScheduleState, useScheduleSlot,
} from "../components/shared/browseAnime";
import { ChipCaret, DeskSubPage, tintToStyle, useInfiniteSentinel } from "../components/shared/browseSection";
import { FORMAT_LABEL, SEASON_LABEL, STATUS_LABEL, countdown, type BrowseFilters, type MediaFormat, type MediaSeason, type MediaStatus } from "../lib/anime";
import type { AnimeItem } from "../lib/types";
import { lazyNamed, sizedArt } from "../lib/ui";
import { IconClose, IconSearch } from "../phone/icons";
import { useArtTint } from "../phone/tint";
import { BarActions } from "./Bar";
import { DeskAnimePosterCard } from "./DeskAnime";
import type { Chrome } from "./Nav";
import { PosterSkeletons } from "./Rows";

const ListDialog = lazyNamed(() => import("./ListDialog"), "ListDialog");
type PickerKind = "sort" | "genre" | "season" | "year" | "format" | "status";

export const DeskAnimeBrowse = memo(function DeskAnimeBrowse({ title, from, onBack, chrome }: { title?: string; from: Partial<BrowseFilters>; onBack: () => void; chrome: Chrome }) {
  const { text, setText, f, set, q, items, years, activeFilters } = useAnimeBrowseState(from, 260);
  const [searchOpen, setSearchOpen] = useState(false), searchInput = useRef<HTMLInputElement>(null);
  const [picking, setPicking] = useState<PickerKind | null>(null), [everPicked, setEverPicked] = useState(false);
  if (picking !== null && !everPicked) setEverPicked(true);

  const end = useInfiniteSentinel(q.hasNextPage, q.isFetchingNextPage, q.fetchNextPage, "900px 0px");
  const lead = items[0], tint = useArtTint(lead ? sizedArt(lead.background ?? lead.poster, "w300") : undefined);
  const tintStyle = useMemo<CSSProperties | undefined>(() => tintToStyle(tint), [tint]);
  const expandedSearch = searchOpen || text.length > 0;
  const opts = useMemo(() => animeFilterOptions(years), [years]);

  const pickers: Record<PickerKind, { chip: string; active: boolean; label: string; options: { id: string | number; label: string }[]; value: string | number; onPick: (v: string | number) => void }> = {
    sort: { chip: ANIME_SORTS.find((s) => s.id === f.sort)?.label ?? "Popularity", active: f.sort !== "POPULARITY_DESC", label: "Sort by", options: ANIME_SORTS, value: f.sort, onPick: (v) => set({ sort: v as BrowseFilters["sort"] }) },
    genre: { chip: f.genre || "All Genres", active: !!f.genre, label: "Genre", options: [{ id: "", label: "All Genres" }, ...opts.genre], value: f.genre, onPick: (v) => set({ genre: String(v) }) },
    season: { chip: f.season ? SEASON_LABEL[f.season] : "Season", active: !!f.season, label: "Season", options: [{ id: "", label: "Any Season" }, ...opts.season], value: f.season, onPick: (v) => set({ season: v as MediaSeason | "" }) },
    year: { chip: f.year ? String(f.year) : "Year", active: !!f.year, label: "Year", options: [{ id: 0, label: "Any Year" }, ...opts.year], value: f.year, onPick: (v) => set({ year: Number(v) }) },
    format: { chip: f.format ? FORMAT_LABEL[f.format] : "Format", active: !!f.format, label: "Format", options: [{ id: "", label: "Any Format" }, ...opts.format], value: f.format, onPick: (v) => set({ format: v as MediaFormat | "" }) },
    status: { chip: f.status ? STATUS_LABEL[f.status] : "Status", active: !!f.status, label: "Status", options: [{ id: "", label: "Any Status" }, ...opts.status], value: f.status, onPick: (v) => set({ status: v as MediaStatus | "" }) },
  };
  const picker = picking ? pickers[picking] : null;

  const controls = (
    <>
      {(Object.entries(pickers) as [PickerKind, (typeof pickers)[PickerKind]][]).map(([kind, p]) => (
        <button key={kind} type="button" className="dk-chip" aria-pressed={p.active || undefined} onClick={() => setPicking(kind)}>{p.chip}<ChipCaret /></button>
      ))}
      <div className="dk-sec-search" data-open={expandedSearch || undefined}>
        <button type="button" className="dk-sec-search-btn" aria-label={expandedSearch ? "Focus search" : "Search anime"} aria-expanded={expandedSearch} onClick={() => { setSearchOpen(true); requestAnimationFrame(() => searchInput.current?.focus()); }}>
          <IconSearch size={17} stroke={2} />
        </button>
        <input
          ref={searchInput} type="search" aria-label="Filter anime" placeholder="Filter by title…" autoComplete="off" spellCheck={false} tabIndex={expandedSearch ? 0 : -1}
          value={text} onChange={(e) => setText(e.target.value)} onBlur={() => !text && setSearchOpen(false)}
          onKeyDown={(e) => { if (e.key !== "Escape") return; e.preventDefault(); e.stopPropagation(); if (text) setText(""); else { setSearchOpen(false); searchInput.current?.blur(); } }}
        />
        {text && <button type="button" className="dk-sec-search-clear" aria-label="Clear filter" onPointerDown={(e) => e.preventDefault()} onClick={() => { setText(""); searchInput.current?.focus(); }}><IconClose size={13} stroke={2.4} /></button>}
      </div>
    </>
  );

  return (
    <DeskSubPage
      className="dk-page dk-section dk-anime-section" chrome={chrome} title={title ?? f.genre ?? f.tag ?? "Browse Anime"} tintStyle={tintStyle} onBack={onBack} barActions={<BarActions />} controls={controls} controlsAriaLabel="Filter anime"
      overlays={everPicked && <Suspense fallback={null}><ListDialog open={picker !== null} label={picker?.label ?? ""} options={picker?.options ?? []} value={picker?.value} onPick={(v) => { picker?.onPick(v); setPicking(null); }} onClose={() => setPicking(null)} /></Suspense>}
    >
      {activeFilters.length > 0 && (
        <div className="dk-sec-active" role="group" aria-label="Active filters">
          {activeFilters.map((a) => <button key={a.key} type="button" className="dk-sec-tag" onClick={() => set(a.clear)} aria-label={`Remove ${a.label}`}><span>{a.label}</span><IconClose size={12} stroke={2.4} /></button>)}
          {activeFilters.length > 1 && <button type="button" className="dk-text-btn" onClick={() => set(ANIME_NO_FILTERS)}>Clear all</button>}
        </div>
      )}
      <AnimeBrowseGrid items={items} stale={q.isPlaceholderData} loading={q.isPending || q.isFetchingNextPage} />
      <div ref={end} aria-hidden />
      {q.data && !items.length && !q.isFetching && <p className="dk-note">Nothing matches these filters.</p>}
      {q.isError && <p className="dk-note">Couldn't load anime right now. Check your connection.</p>}
    </DeskSubPage>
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

export const DeskAnimeSchedule = memo(function DeskAnimeSchedule({ onBack, chrome }: { onBack: () => void; chrome: Chrome }) {
  const { days, dayIdx, setDayIdx, active, data, isLoading, isError } = useAnimeScheduleState();
  return (
    <DeskSubPage className="dk-page dk-section dk-anime-section" chrome={chrome} title="Schedule" showTint={false} onBack={onBack} barActions={<BarActions />}>
      <div className="dk-sched">
        <SegmentedControl className="dk-sched-days" aria-label="Broadcast day" value={String(dayIdx)} onValueChange={(v) => setDayIdx(Number(v))}>
          <SegmentedControlIndicator className="dk-sched-ind" />
          {days.map((d, i) => <SegmentedControlItem key={d.weekday} value={String(i)} className="dk-sched-day"><span className="dk-sched-day-name">{d.dayName}</span><span className="dk-sched-day-date tabular">{d.dateLabel}</span></SegmentedControlItem>)}
        </SegmentedControl>
        {isError && <p className="dk-note">Couldn't load the schedule.</p>}
        {isLoading && <div className="dk-sched-list" aria-busy="true">{Array.from({ length: 6 }, (_, i) => <div key={i} className="dk-sched-slot dk-skeleton" aria-hidden />)}</div>}
        {data && !data.length && <p className="dk-note">Nothing airs this day.</p>}
        {!!data?.length && <div className="dk-sched-list" key={active.weekday}>{data.map((item) => <DeskScheduleSlot key={item.id} item={item} />)}</div>}
      </div>
    </DeskSubPage>
  );
});

const DeskScheduleSlot = memo(function DeskScheduleSlot({ item }: { item: AnimeItem }) {
  const { title, open: { preview: _, onFocus: _f, onBlur: _b, ...open }, left, aired, time, sub } = useScheduleSlot(item);
  return (
    <button type="button" className="dk-sched-slot" data-aired={aired || undefined} {...open}>
      <span className="dk-sched-time tabular">{time}</span>
      <span className="dk-sched-thumb scheme-dark" data-origin="7">
        {item.poster ? <Img src={item.poster} alt="" loading="lazy" decoding="async" draggable={false} /> : <span>{title.slice(0, 2)}</span>}
      </span>
      <span className="dk-sched-info"><span className="dk-sched-title">{title}</span><span className="dk-sched-sub tabular">{sub}</span></span>
      {item.airing && <span className="dk-sched-when tabular">{aired ? "Aired" : `in ${countdown(left)}`}</span>}
    </button>
  );
});
