import "../styles/screens.css";
import { keepPreviousData, useInfiniteQuery } from "@tanstack/react-query";
import { memo, useCallback, useMemo, useState, useSyncExternalStore } from "react";
import { Dropdown } from "../components/Dropdown";
import { Close, Filters, Play, Shuffle } from "../components/icons";
import { Img } from "../components/Img";
import { PosterCard } from "../components/PosterCard";
import { RatingRing } from "../components/RatingRing";
import { Segmented } from "../components/Segmented";
import { dedupeById } from "../components/shared/browseSearch";
import { LibraryButton } from "../components/title/LibraryButton";
import { PosterGrid } from "../components/title/PosterGrid";
import { AgeRatingBadge } from "../components/title/TitleDetails";
import { Button } from "../components/ui/Button";
import { EmptyState } from "../components/ui/EmptyState";
import { api } from "../lib/api";
import {
  BROWSE_GENRES, browsable, catalogBound, catalogExtra, catalogItems, catalogKey, catalogLabelFor, catalogTitle,
  genreLabel, keepWithinLimit, pickForMe, useAddonCatalogs, useBrowseVisible, useListable, useTasteProfile, useViewingLimit,
} from "../lib/catalog";
import { joinFacts } from "../lib/format";
import { useT } from "../lib/i18n";
import { keys } from "../lib/net";
import { useNavigation } from "../lib/router";
import type { ContentType, MetaPreview } from "../lib/types";
import { detailBackdropUrl, useFormFactor } from "../lib/ui";
import { useWatchedIds } from "./homeFeed";

const NARROW_DISCOVER_QUERY = "(max-width: 920px)";

let narrowDiscoverMq: MediaQueryList | null | undefined;
function getNarrowDiscoverMq() {
  if (narrowDiscoverMq === undefined) {
    narrowDiscoverMq = typeof window !== "undefined" && typeof window.matchMedia === "function" ? window.matchMedia(NARROW_DISCOVER_QUERY) : null;
  }
  return narrowDiscoverMq;
}
function subscribeNarrowDiscover(onChange: () => void) {
  const mq = getNarrowDiscoverMq();
  if (!mq) return () => {};
  mq.addEventListener("change", onChange);
  return () => mq.removeEventListener("change", onChange);
}
function readNarrowDiscover() {
  return getNarrowDiscoverMq()?.matches ?? false;
}

export const CATALOGS = [
  { id: "trending", label: "Trending" }, { id: "popular", label: "Popular" }, { id: "top_rated", label: "Top Rated" },
  { id: "new", label: "New" }, { id: "gems", label: "Hidden Gems" }, { id: "classics", label: "Classics" },
];

type Era = "" | "2020s" | "2010s" | "2000s" | "classic";
type MinRating = "" | "7" | "8";

function matchesEra(item: MetaPreview, era: Era) {
  if (!era) return true;
  const y = Number(item.releaseInfo?.match(/\d{4}/)?.[0]);
  return !!y && (era === "2020s" ? y >= 2020 : era === "2010s" ? y >= 2010 && y <= 2019 : era === "2000s" ? y >= 2000 && y <= 2009 : y < 2000);
}

const matchesRating = (item: MetaPreview, minRating: MinRating) => !minRating || Number.parseFloat(item.imdbRating ?? "") >= Number(minRating);

function FilterGroup<T extends string>({ label, ariaLabel, options, value, onChange }: {
  label: string; ariaLabel: string; options: readonly { value: T; label: string }[]; value: T; onChange: (v: T) => void;
}) {
  return (
    <div className="discover-filter-group">
      <span className="discover-filter-label">{label}</span>
      <div className="discover-filter-pills" role="group" aria-label={ariaLabel}>
        {options.map((opt) => <button key={opt.value || "any"} type="button" className="discover-filter-pill pressable" aria-pressed={value === opt.value} onClick={() => onChange(opt.value)}>{opt.label}</button>)}
      </div>
    </div>
  );
}

export function Discover(props: { type: ContentType; catalog?: string; genre?: string; addon?: string }) {
  const t = useT();
  const { type } = props;
  const phone = useFormFactor().form === "phone";
  const narrow = useSyncExternalStore(subscribeNarrowDiscover, readNarrowDiscover, () => false);
  const { navigate } = useNavigation();
  const d = useDiscover(props);
  const catalogOptions = useMemo(() => CATALOGS.map((c) => ({ id: c.id, label: catalogLabelFor(c.id, t) })), [t]);
  const catalogDropdownOptions = useMemo(() => CATALOGS.map((c) => ({ value: c.id, label: catalogLabelFor(c.id, t) })), [t]);
  const eraOptions = useMemo<{ value: Era; label: string }[]>(
    () => [
      { value: "", label: t("browse.discover.anyEra") },
      { value: "2020s", label: t("browse.discover.era2020s") },
      { value: "2010s", label: t("browse.discover.era2010s") },
      { value: "2000s", label: t("browse.discover.era2000s") },
      { value: "classic", label: t("browse.discover.eraClassic") },
    ],
    [t],
  );
  const ratingOptions = useMemo<{ value: MinRating; label: string }[]>(
    () => [
      { value: "", label: t("browse.discover.anyRating") },
      { value: "7", label: "7.0+" },
      { value: "8", label: "8.0+" },
    ],
    [t],
  );
  const listOptions = useMemo(
    () => [{ value: "", label: "Polarity" }, ...d.lists.map((c) => ({ value: catalogKey(c), label: catalogTitle(c) }))],
    [d.lists],
  );
  const openSpotlight = useCallback(() => {
    if (d.spotlight) navigate({ name: "detail", type: d.spotlight.type, id: d.spotlight.id, preview: d.spotlight });
  }, [navigate, d.spotlight]);
  const activeChips = useMemo(
    () => {
      const ratingLabel = ratingOptions.find((r) => r.value === d.minRating)?.label;
      return [
        d.era ? { key: "era", label: eraOptions.find((e) => e.value === d.era)?.label, clear: () => d.setEra("") } : null,
        d.minRating && ratingLabel ? { key: "rating", label: t("browse.discover.ratedMin", { rating: ratingLabel }), clear: () => d.setMinRating("") } : null,
      ].filter((x): x is { key: string; label: string; clear: () => void } => !!x?.label);
    },
    [d.era, d.minRating, d.setEra, d.setMinRating, eraOptions, ratingOptions, t],
  );

  return (
    <div className="scroll">
      <header className="screen-header discover-header">
        <h1 className="discover-title">{type === "movie" ? t("nav.movies") : t("nav.series")}</h1>
        <div className="discover-top">
          <div className="discover-primary">
            {!!d.lists.length && (
              <Dropdown label={t("browse.discover.list")} value={d.own ? d.list : ""} onChange={d.setList} options={listOptions} />
            )}
            {!d.own && (phone || narrow
              ? <Dropdown label={t("browse.catalog")} value={d.catalog} onChange={d.setCatalog} options={catalogDropdownOptions} />
              : <Segmented options={catalogOptions} value={d.catalog} onChange={d.setCatalog} label={t("browse.catalog")} />)}
          </div>
          <div className="discover-tools">
            {!d.own && (
              <button type="button" className="discover-tool-btn pressable" aria-expanded={d.filtersOpen} data-active={d.filtersOpen || d.refinedCount > 0 || undefined} onClick={() => d.setFiltersOpen((o) => !o)}>
                <Filters size={14} /><span>{t("browse.discover.filters")}</span>
                {d.refinedCount > 0 && <span className="discover-tool-count tabular">{d.refinedCount}</span>}
              </button>
            )}
            {d.items.length > 0 && <button type="button" className="discover-tool-btn pressable" onClick={d.surprise} title={t("browse.discover.surpriseMeHint")}><Shuffle size={14} /><span>{t("browse.discover.surpriseMe")}</span></button>}
          </div>
        </div>
        {d.genres.length > 0 && (
          <div className="discover-genres" role="group" aria-label={t("browse.discover.filterByGenre")}>
            {!d.own?.genreRequired && <button type="button" className="discover-genre-pill pressable" aria-pressed={!d.genre} onClick={() => d.setGenre(undefined)}>{t("browse.all")}</button>}
            {d.genres.map((g) => <button key={g} type="button" className="discover-genre-pill pressable" aria-pressed={d.genre === g} onClick={() => d.setGenre(d.genre === g && !d.own?.genreRequired ? undefined : g)}>{genreLabel(g, t)}</button>)}
          </div>
        )}
        {!d.own && d.filtersOpen && (
          <div className="discover-filter-tray" role="region" aria-label={t("browse.discover.refineResults")}>
            <FilterGroup label={t("browse.discover.era")} ariaLabel={t("browse.discover.era")} options={eraOptions} value={d.era} onChange={d.setEra} />
            <FilterGroup label={t("browse.discover.rating")} ariaLabel={t("browse.discover.minRating")} options={ratingOptions} value={d.minRating} onChange={d.setMinRating} />
            {d.hasFilters && <button type="button" className="discover-filter-reset" onClick={d.resetFilters}>{t("browse.discover.resetAll")}</button>}
          </div>
        )}
        {!d.own && !d.filtersOpen && activeChips.length > 0 && (
          <div className="discover-active-bar">
            {activeChips.map((c) => <button key={c.key} type="button" className="discover-active-chip pressable" onClick={c.clear}>{c.label} <Close size={12} /></button>)}
            <button type="button" className="discover-filter-reset" onClick={d.resetFilters}>{t("browse.clearAll")}</button>
          </div>
        )}
      </header>
      {d.spotlight && (
        <DiscoverSpotlight
          item={d.spotlight}
          kicker={d.genre ? t("browse.discover.rankInGenreCatalog", { rank: 1, genre: genreLabel(d.genre, t), catalog: d.catalogLabel }) : t("browse.discover.rankIn", { rank: 1, category: d.catalogLabel })}
          phone={phone}
          onOpen={openSpotlight}
        />
      )}
      <PosterGrid pager={d.query} stale={d.query.isPlaceholderData}>{d.gridItems.map((item) => <PosterCard key={item.id} item={item} />)}</PosterGrid>
      {d.empty && (
        <EmptyState action={d.hasFilters ? { label: t("browse.discover.resetFilters"), onClick: d.resetFilters } : undefined}>
          {d.hasFilters ? t("browse.discover.noTitlesMatch") : type === "movie" ? t("browse.discover.noMovies") : t("browse.discover.noSeries")}
        </EmptyState>
      )}
      {d.query.isError && <EmptyState>{d.own ? t("browse.discover.addonLoadFailed", { addon: d.own.addonName }) : t("browse.catalogLoadFailed")}</EmptyState>}
    </div>
  );
}

export function useDiscover({ type, catalog: initialCatalog, genre: initialGenre, addon: initialAddon }: {
  type: ContentType; catalog?: string; genre?: string; addon?: string;
}) {
  const t = useT();
  const viewing = useViewingLimit(), { navigate } = useNavigation(), taste = useTasteProfile(), watchedIds = useWatchedIds();
  const [catalog, setCatalog] = useState(() => (CATALOGS.some((c) => c.id === initialCatalog) ? initialCatalog! : "trending"));
  const [picked, setGenre] = useState(initialGenre);
  const [era, setEra] = useState<Era>("");
  const [minRating, setMinRating] = useState<MinRating>("");
  const [filtersOpen, setFiltersOpen] = useState(false);
  const allAddonCatalogs = useAddonCatalogs();
  const lists = useMemo(() => allAddonCatalogs.filter((c) => c.type === type && browsable(c)), [allAddonCatalogs, type]);
  const [list, setList] = useState(() => (initialAddon && initialCatalog ? catalogKey({ addon: initialAddon, type, id: initialCatalog }) : ""));
  const own = useMemo(() => lists.find((c) => catalogKey(c) === list), [lists, list]);
  const genres = own ? own.genres : BROWSE_GENRES[type];
  const genre = picked && genres.includes(picked) ? picked : own?.genreRequired ? own.genres[0] : undefined;

  const query = useInfiniteQuery({
    queryKey: own ? keys.addonCatalogPages(own.addon, type, own.id, genre) : keys.discover(type, catalog, genre),
    queryFn: ({ pageParam }) => own ? api.addonCatalog(own.addon, type, own.id, catalogExtra(own, { genre, skip: pageParam })) : api.catalog(type, catalog, pageParam, genre, catalogBound(type)),
    initialPageParam: 0,
    getNextPageParam: (last: MetaPreview[], pages) => {
      if (!last.length || (own && !own.pages)) return undefined;
      const before = new Set<string>();
      let total = 0;
      for (let i = 0; i < pages.length - 1; i++) {
        const page = pages[i];
        total += page.length;
        for (let j = 0; j < page.length; j++) before.add(page[j].id);
      }
      total += last.length;
      for (let j = 0; j < last.length; j++) {
        if (!before.has(last[j].id)) return total;
      }
      return undefined;
    },
    placeholderData: keepPreviousData,
  });

  const deduped = useMemo(() => {
    const pages = query.data?.pages;
    if (!pages?.length) return [] as MetaPreview[];
    const flat: MetaPreview[] = [];
    for (let i = 0; i < pages.length; i++) {
      const page = pages[i];
      for (let j = 0; j < page.length; j++) flat.push(page[j]);
    }
    const all = keepWithinLimit(flat, viewing);
    return own ? catalogItems(own, all) : dedupeById(all);
  }, [query.data?.pages, viewing, own]);
  const visibleItems = useBrowseVisible(useListable(deduped));
  const baseItems = visibleItems ?? [];
  const items = useMemo(
    () => (era || minRating ? baseItems.filter((m) => matchesEra(m, era) && matchesRating(m, minRating)) : baseItems),
    [baseItems, era, minRating],
  );
  const refinedCount = (era ? 1 : 0) + (minRating ? 1 : 0);
  const hasFilters = !!genre || refinedCount > 0 || !!own;
  const resetFilters = useCallback(() => {
    setList("");
    setGenre(undefined);
    setEra("");
    setMinRating("");
    setCatalog("trending");
    setFiltersOpen(false);
  }, []);
  const surprise = useCallback(() => {
    const chosen = pickForMe(items, watchedIds, taste);
    if (chosen) navigate({ name: "detail", type: chosen.type, id: chosen.id, preview: chosen });
  }, [items, watchedIds, taste, navigate]);
  const empty = !query.isPending && !query.isFetchingNextPage && !query.isError && visibleItems !== undefined && !items.length && (!query.hasNextPage || refinedCount > 0);
  const catalogLabel = catalogLabelFor(catalog, t);
  const spotlight = useMemo(() => (own || refinedCount > 0 || items.length < 4 ? null : items.find((m) => !!m.background) ?? null), [own, refinedCount, items]);
  const gridItems = useMemo(() => (spotlight ? items.filter((m) => m.id !== spotlight.id) : items), [items, spotlight]);

  return {
    own, lists, list, setList, catalog, setCatalog, genres, genre, setGenre, era, setEra, minRating, setMinRating,
    filtersOpen, setFiltersOpen, query, items, refinedCount, hasFilters, resetFilters, surprise, empty, catalogLabel, spotlight, gridItems,
  };
}

const DiscoverSpotlight = memo(function DiscoverSpotlight({ item, kicker, phone, onOpen }: { item: MetaPreview; kicker: string; phone: boolean; onOpen: () => void }) {
  const t = useT();
  const bg = detailBackdropUrl(item.background, phone);
  const facts = joinFacts([item.releaseInfo, ...(item.genres?.slice(0, 2).map((g) => genreLabel(g, t)) ?? [])]);
  return (
    <section className="discover-spotlight scheme-dark" aria-label={t("browse.discover.featuredItem", { title: item.name })} onClick={(e) => !(e.target as Element).closest("button, a") && onOpen()}>
      {bg && <Img src={bg} alt="" loading="eager" className="discover-spotlight-bg" />}
      <div className="discover-spotlight-scrim" aria-hidden />
      <div className="discover-spotlight-body">
        <span className="discover-spotlight-kicker">{kicker}</span>
        <h2 className="discover-spotlight-title">{item.name}</h2>
        <p className="discover-spotlight-meta t-callout tabular">{item.imdbRating && <RatingRing value={item.imdbRating} imdbId={item.id} />}{facts && <span>{facts}</span>}<AgeRatingBadge certification={item.certification} /></p>
        {item.description && <p className="discover-spotlight-desc t-body">{item.description}</p>}
        <div className="discover-spotlight-actions"><Button variant="primary" size="sm" onClick={onOpen}><Play size={15} fill="currentColor" /> {t("browse.discover.watchNow")}</Button><LibraryButton item={item} /></div>
      </div>
    </section>
  );
});
