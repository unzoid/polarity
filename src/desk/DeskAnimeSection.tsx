import { SegmentedControl, SegmentedControlIndicator, SegmentedControlItem } from "@ui-sdk/react/segmented-control";
import { memo, Suspense, useMemo, useRef, useState, type CSSProperties } from "react";
import { Img } from "../components/Img";
import {
  ANIME_NO_FILTERS, animeFilterOptions, animeFormatLabel, animeGenreLabel, animeSeasonLabel,
  animeSortLabel, animeSortOptions, animeStatusLabel, animeTagLabel, formatAnimeCountdown,
  useAnimeBrowseState, useAnimeScheduleState, useScheduleSlot,
} from "../components/shared/browseAnime";
import { ChipCaret, DeskSubPage, tintToStyle, useInfiniteSentinel } from "../components/shared/browseSection";
import type { BrowseFilters, MediaFormat, MediaSeason, MediaStatus } from "../lib/anime";
import { useT } from "../lib/i18n";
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
  const t = useT();
  const { text, setText, f, set, q, items, years, activeFilters } = useAnimeBrowseState(from, 260);
  const [searchOpen, setSearchOpen] = useState(false), searchInput = useRef<HTMLInputElement>(null);
  const [picking, setPicking] = useState<PickerKind | null>(null), [everPicked, setEverPicked] = useState(false);
  if (picking !== null && !everPicked) setEverPicked(true);

  const end = useInfiniteSentinel(q.hasNextPage, q.isFetchingNextPage, q.fetchNextPage, "900px 0px");
  const lead = items[0], tint = useArtTint(lead ? sizedArt(lead.background ?? lead.poster, "w300") : undefined);
  const tintStyle = useMemo<CSSProperties | undefined>(() => tintToStyle(tint), [tint]);
  const expandedSearch = searchOpen || text.length > 0;
  const opts = useMemo(() => animeFilterOptions(years, t), [years, t]);
  const sortOptions = useMemo(() => animeSortOptions(t), [t]);

  const pickers: Record<PickerKind, { chip: string; active: boolean; label: string; options: { id: string | number; label: string }[]; value: string | number; onPick: (v: string | number) => void }> = {
    sort: { chip: animeSortLabel(t, f.sort), active: f.sort !== "POPULARITY_DESC", label: t("browse.sortBy"), options: sortOptions, value: f.sort, onPick: (v) => set({ sort: v as BrowseFilters["sort"] }) },
    genre: { chip: f.genre ? animeGenreLabel(t, f.genre) : t("anime.filter.allGenres"), active: !!f.genre, label: t("anime.filter.genre"), options: [{ id: "", label: t("anime.filter.allGenres") }, ...opts.genre], value: f.genre, onPick: (v) => set({ genre: String(v) }) },
    season: { chip: f.season ? animeSeasonLabel(t, f.season) : t("anime.filter.season"), active: !!f.season, label: t("anime.filter.season"), options: [{ id: "", label: t("anime.filter.anySeason") }, ...opts.season], value: f.season, onPick: (v) => set({ season: v as MediaSeason | "" }) },
    year: { chip: f.year ? String(f.year) : t("anime.filter.year"), active: !!f.year, label: t("anime.filter.year"), options: [{ id: 0, label: t("anime.filter.anyYear") }, ...opts.year], value: f.year, onPick: (v) => set({ year: Number(v) }) },
    format: { chip: f.format ? (animeFormatLabel(t, f.format) ?? f.format) : t("anime.filter.format"), active: !!f.format, label: t("anime.filter.format"), options: [{ id: "", label: t("anime.filter.anyFormat") }, ...opts.format], value: f.format, onPick: (v) => set({ format: v as MediaFormat | "" }) },
    status: { chip: f.status ? animeStatusLabel(t, f.status) : t("anime.filter.status"), active: !!f.status, label: t("anime.filter.status"), options: [{ id: "", label: t("anime.filter.anyStatus") }, ...opts.status], value: f.status, onPick: (v) => set({ status: v as MediaStatus | "" }) },
  };
  const picker = picking ? pickers[picking] : null;

  const controls = (
    <>
      {(Object.entries(pickers) as [PickerKind, (typeof pickers)[PickerKind]][]).map(([kind, p]) => (
        <button key={kind} type="button" className="dk-chip" aria-pressed={p.active || undefined} onClick={() => setPicking(kind)}>{p.chip}<ChipCaret /></button>
      ))}
      <div className="dk-sec-search" data-open={expandedSearch || undefined}>
        <button type="button" className="dk-sec-search-btn" aria-label={expandedSearch ? t("anime.filter.focusSearchAria") : t("anime.filter.searchPlaceholder")} aria-expanded={expandedSearch} onClick={() => { setSearchOpen(true); requestAnimationFrame(() => searchInput.current?.focus()); }}>
          <IconSearch size={17} stroke={2} />
        </button>
        <input
          ref={searchInput} type="search" aria-label={t("anime.filter.filterAnimeAria")} placeholder={t("anime.filter.filterPlaceholder")} autoComplete="off" spellCheck={false} tabIndex={expandedSearch ? 0 : -1}
          value={text} onChange={(e) => setText(e.target.value)} onBlur={() => !text && setSearchOpen(false)}
          onKeyDown={(e) => { if (e.key !== "Escape") return; e.preventDefault(); e.stopPropagation(); if (text) setText(""); else { setSearchOpen(false); searchInput.current?.blur(); } }}
        />
        {text && <button type="button" className="dk-sec-search-clear" aria-label={t("anime.filter.clearFilterAria")} onPointerDown={(e) => e.preventDefault()} onClick={() => { setText(""); searchInput.current?.focus(); }}><IconClose size={13} stroke={2.4} /></button>}
      </div>
    </>
  );

  const pageTitle = title || (f.genre ? animeGenreLabel(t, f.genre) : "") || (f.tag ? animeTagLabel(t, f.tag) : "") || t("anime.browseAll");

  return (
    <DeskSubPage
      className="dk-page dk-section dk-anime-section" chrome={chrome} title={pageTitle} tintStyle={tintStyle} onBack={onBack} barActions={<BarActions />} controls={controls} controlsAriaLabel={t("anime.filter.filterAnimeAria")}
      overlays={everPicked && <Suspense fallback={null}><ListDialog open={picker !== null} label={picker?.label ?? ""} options={picker?.options ?? []} value={picker?.value} onPick={(v) => { picker?.onPick(v); setPicking(null); }} onClose={() => setPicking(null)} /></Suspense>}
    >
      {activeFilters.length > 0 && (
        <div className="dk-sec-active" role="group" aria-label={t("anime.filter.activeFiltersAria")}>
          {activeFilters.map((a) => <button key={a.key} type="button" className="dk-sec-tag" onClick={() => set(a.clear)} aria-label={t("anime.filter.removeFilterAria", { label: a.label })}><span>{a.label}</span><IconClose size={12} stroke={2.4} /></button>)}
          {activeFilters.length > 1 && <button type="button" className="dk-text-btn" onClick={() => set(ANIME_NO_FILTERS)}>{t("anime.filter.clearAll")}</button>}
        </div>
      )}
      <AnimeBrowseGrid items={items} stale={q.isPlaceholderData} loading={q.isPending || q.isFetchingNextPage} />
      <div ref={end} aria-hidden />
      {q.data && !items.length && !q.isFetching && <p className="dk-note">{t("anime.filter.emptyDesk")}</p>}
      {q.isError && <p className="dk-note">{t("anime.loadErrorConnection")}</p>}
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
  const t = useT();
  const { days, dayIdx, setDayIdx, active, data, isLoading, isError } = useAnimeScheduleState();
  return (
    <DeskSubPage className="dk-page dk-section dk-anime-section" chrome={chrome} title={t("anime.schedule")} showTint={false} onBack={onBack} barActions={<BarActions />}>
      <div className="dk-sched">
        <SegmentedControl className="dk-sched-days" aria-label={t("anime.sched.broadcastDayAria")} value={String(dayIdx)} onValueChange={(v) => setDayIdx(Number(v))}>
          <SegmentedControlIndicator className="dk-sched-ind" />
          {days.map((d, i) => <SegmentedControlItem key={d.weekday} value={String(i)} className="dk-sched-day"><span className="dk-sched-day-name">{d.dayName}</span><span className="dk-sched-day-date tabular">{d.dateLabel}</span></SegmentedControlItem>)}
        </SegmentedControl>
        {isError && <p className="dk-note">{t("anime.sched.loadError")}</p>}
        {isLoading && <div className="dk-sched-list" aria-busy="true">{Array.from({ length: 6 }, (_, i) => <div key={i} className="dk-sched-slot dk-skeleton" aria-hidden />)}</div>}
        {data && !data.length && <p className="dk-note">{t("anime.sched.emptyDay")}</p>}
        {!!data?.length && <div className="dk-sched-list" key={active.weekday}>{data.map((item) => <DeskScheduleSlot key={item.id} item={item} />)}</div>}
      </div>
    </DeskSubPage>
  );
});

const DeskScheduleSlot = memo(function DeskScheduleSlot({ item }: { item: AnimeItem }) {
  const t = useT();
  const { title, open: { preview: _, onFocus: _f, onBlur: _b, ...open }, left, aired, time, sub } = useScheduleSlot(item);
  return (
    <button type="button" className="dk-sched-slot" data-aired={aired || undefined} {...open}>
      <span className="dk-sched-time tabular">{time}</span>
      <span className="dk-sched-thumb scheme-dark" data-origin="7">
        {item.poster ? <Img src={item.poster} alt="" loading="lazy" decoding="async" draggable={false} /> : <span>{title.slice(0, 2)}</span>}
      </span>
      <span className="dk-sched-info"><span className="dk-sched-title">{title}</span><span className="dk-sched-sub tabular">{sub}</span></span>
      {item.airing && <span className="dk-sched-when tabular">{aired ? t("anime.sched.aired") : t("anime.sched.inCountdown", { time: formatAnimeCountdown(left, t) })}</span>}
    </button>
  );
});
