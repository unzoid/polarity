import "../styles/screens.css";
import { useQuery } from "@tanstack/react-query";
import { memo, useCallback, useDeferredValue, useEffect, useMemo, useRef, useState, type CSSProperties, type ReactNode } from "react";
import { Search as SearchIcon } from "../components/icons";
import { Img } from "../components/Img";
import { PosterCard } from "../components/PosterCard";
import { Segmented } from "../components/Segmented";
import { useBasicSearch, useDebouncedValue, useSmartFilterChips, useTrendingPicks } from "../components/shared/browseSearch";
import { Shelf } from "../components/title/Shelf";
import { EmptyState } from "../components/ui/EmptyState";
import { SearchField } from "../components/ui/SearchField";
import { animeItemToPreview, useAnimeGenreArt } from "../lib/anime";
import { api } from "../lib/api";
import {
  addRecentSearch, applySmartFilters, catalogBound, catalogKey, catalogTitle, clearRecentSearches,
  FOCUS_SEARCH_EVENT, keepWithinLimit, SEARCH_ANIME, SEARCH_GENRES, searchMinLength, searchRows,
  setSearchText, useListable, useRecentSearches, useSearchText, useViewingLimit, type SearchRow,
} from "../lib/catalog";
import { keys, useSmartSearch } from "../lib/net";
import { useNavigation, useRouter } from "../lib/router";
import { usePrefs } from "../lib/settings";
import type { AnimeItem, ContentType, MetaPreview, PersonHit } from "../lib/types";
import { cardArtUrl, useFormFactor, useTogether } from "../lib/ui";
import { initialsOf } from "./Person";

export function Search() {
  const text = useSearchText().trim(), { animeEnabled } = usePrefs(), alone = useRouter().stack.length === 1, phone = useFormFactor().form === "phone";
  return (
    <div className="scroll search-page" data-phone={phone || undefined}>
      {phone && <SearchHeader />}
      {!text ? (phone ? <SearchStart /> : alone && <EmptyState>{animeEnabled ? "Search for movies, series and anime." : "Search for movies and series."}</EmptyState>)
        : text.length < searchMinLength(text) ? <EmptyState>Type another letter to search.</EmptyState>
        : <Results text={text} />}
    </div>
  );
}

function SearchHeader() {
  const text = useSearchText(), { animeEnabled } = usePrefs(), input = useRef<HTMLInputElement>(null);
  useEffect(() => () => setSearchText(""), []);
  useEffect(() => {
    const onFocus = () => {
      const el = input.current;
      if (!el?.closest('.page[data-active="true"]')) return;
      el.closest(".scroll")?.scrollTo({ top: 0, behavior: "smooth" });
      el.focus({ preventScroll: true }); el.select();
    };
    window.addEventListener(FOCUS_SEARCH_EVENT, onFocus);
    return () => window.removeEventListener(FOCUS_SEARCH_EVENT, onFocus);
  }, []);
  return (
    <header className="search-head">
      <SearchField
        ref={input} look="large" label="Search" value={text} onChange={setSearchText}
        placeholder={animeEnabled ? "Movies, series and anime" : "Movies and series"}
        enterKeyHint="search" autoCapitalize="none" autoCorrect="off"
        onKeyDown={(e) => { if (e.key === "Enter") { addRecentSearch(text); e.currentTarget.blur(); } }}
      />
    </header>
  );
}

export function SearchStart() {
  const { animeEnabled } = usePrefs(), recent = useRecentSearches(), together = useTogether();
  const { data: animeArt, isPending: animeArtPending } = useAnimeGenreArt(SEARCH_ANIME, animeEnabled);
  return (
    <div className="search-start" {...together}>
      {recent.length > 0 && (
        <section className="search-start-section">
          <div className="search-start-head"><h2 className="t-title2">Recent</h2><button className="search-start-clear" onClick={clearRecentSearches}>Clear</button></div>
          <div className="search-start-recent">
            {recent.map((r) => <button key={r} className="search-recent-item" onClick={() => setSearchText(r)}><SearchIcon size={18} aria-hidden /><span>{r}</span></button>)}
          </div>
        </section>
      )}
      <section className="search-start-section">
        <h2 className="t-title2">Genres</h2>
        <div className="genre-tiles">{SEARCH_GENRES.map((g) => <MovieGenreTile key={g} genre={g} />)}</div>
      </section>
      {animeEnabled && (
        <section className="search-start-section">
          <h2 className="t-title2">Anime</h2>
          <div className="genre-tiles">{SEARCH_ANIME.map((g) => <GenreTile key={g} genre={g} image={animeArt?.[g]} pending={animeArtPending} />)}</div>
        </section>
      )}
    </div>
  );
}

const TILE_HUES: Record<string, [number, number]> = {
  Action: [32, 345], Comedy: [95, 185], Drama: [200, 250], Horror: [0, 285], "Sci-Fi": [175, 225], Thriller: [280, 210],
  Romance: [330, 15], Documentary: [140, 45], Isekai: [195, 300], Shounen: [20, 50], "Slice of Life": [85, 330],
  Mecha: [220, 165], Iyashikei: [160, 95], Psychological: [265, 320],
};

function MovieGenreTile({ genre }: { genre: string }) {
  const { data, isPending } = useGenreRow("movie", genre);
  return <GenreTile genre={genre} image={cardArtUrl(data?.find((m) => m.background)?.background, "landscape")} pending={isPending} />;
}

function GenreTile({ genre, image, pending }: { genre: string; image?: string; pending: boolean }) {
  const [loaded, setLoaded] = useState<string>(), [failed, setFailed] = useState<string>();
  const [a, b] = TILE_HUES[genre] ?? [220, 280];
  const art = image && failed !== image ? (loaded === image ? "ready" : "loading") : pending ? "loading" : "none";
  return (
    <button className="genre-tile pressable" data-art={art} style={{ "--tile-a": a, "--tile-b": b } as CSSProperties} onClick={() => setSearchText(genre)}>
      {image && failed !== image && <img src={image} alt="" loading="lazy" decoding="async" draggable={false} data-loaded={loaded === image} onLoad={() => setLoaded(image)} onError={() => setFailed(image)} />}
      <span>{genre}</span>
    </button>
  );
}

function useGenreRow(type: ContentType, genre: string) {
  const viewing = useViewingLimit();
  return useQuery({
    queryKey: keys.genreRow(type, genre),
    queryFn: () => api.catalog(type, "popular", 0, genre, catalogBound(type)),
    staleTime: 30 * 60_000,
    select: useCallback((list: MetaPreview[]) => keepWithinLimit(list, viewing), [viewing]),
  });
}

type SearchFilter = "all" | "movies" | "series" | "people" | "anime";

function Results({ text }: { text: string }) {
  const deferred = useDeferredValue(useDebouncedValue(text, 180));
  return <ResultsBody query={deferred} typing={text !== deferred} />;
}

const ResultsBody = memo(function ResultsBody({ query: deferred, typing }: { query: string; typing: boolean }) {
  const [filter, setFilter] = useState<SearchFilter>("all"), { navigate } = useNavigation(), viewing = useViewingLimit();
  useEffect(() => setFilter("all"), [deferred]);

  const { parsed, dismissedChips, activeChips, activeTypeChip, activeGenreChip, dismissChip } = useSmartFilterChips(deferred, deferred);
  const { data, isPlaceholderData, isError, refetch, hasQuery, animeEnabled, anime, fromAddons, movies: rawMovies, series: rawSeries, people, genre: detectedGenre } = useBasicSearch(deferred, { includeAddons: true });
  const smartInstant = useSmartSearch(hasQuery ? deferred : "");
  const genre = hasQuery ? (detectedGenre ?? activeGenreChip) : undefined;
  const animeLeads = animeEnabled && smartInstant.data?.hits[0]?.mediaType === "anime";

  const movies = useMemo(() => applySmartFilters(rawMovies, parsed, dismissedChips), [rawMovies, parsed, dismissedChips]);
  const series = useMemo(() => applySmartFilters(rawSeries, parsed, dismissedChips), [rawSeries, parsed, dismissedChips]);
  const waiting = !hasQuery || (!data && !isError), stale = !waiting && !isError && (typing || isPlaceholderData);
  const mainIds = useMemo(() => new Set([...(movies ?? []).map((m) => m.id), ...(series ?? []).map((s) => s.id)]), [movies, series]);
  const dedupedAddons = useMemo(() => fromAddons.map((r) => ({ ...r, items: r.items ? keepWithinLimit(r.items, viewing).filter((m) => !mainIds.has(m.id)) : undefined })), [fromAddons, viewing, mainIds]);

  const filterOptions: { id: SearchFilter; label: string }[] = [
    { id: "all", label: "All" },
    ...(movies?.length || (genre && filter === "movies") ? [{ id: "movies" as const, label: "Movies" }] : []),
    ...(series?.length || (genre && filter === "series") ? [{ id: "series" as const, label: "Series" }] : []),
    ...(people.length ? [{ id: "people" as const, label: "People" }] : []),
    ...(animeEnabled && anime.items?.length ? [{ id: "anime" as const, label: "Anime" }] : []),
  ];
  const eff: SearchFilter = filter !== "all" ? filter : activeTypeChip === "movie" ? "movies" : activeTypeChip === "series" ? "series" : activeTypeChip === "anime" ? "anime" : "all";
  const showRow = (row: SearchRow) => eff === "all" || (eff === "movies" && (row === "movies" || row === "movieGenre")) || (eff === "series" && (row === "series" || row === "seriesGenre")) || (eff === "anime" && row === "anime");

  const rows: Record<SearchRow, ReactNode> = {
    movieGenre: genre && <GenreRow key="movieGenre" type="movie" genre={genre} />,
    seriesGenre: genre && <GenreRow key="seriesGenre" type="series" genre={genre} />,
    movies: !isError && <ResultRow key="movies" title={genre ? "Movies Named Like It" : "Movies"} items={waiting ? undefined : movies} />,
    series: !isError && <ResultRow key="series" title={genre ? "Series Named Like It" : "Series"} items={waiting ? undefined : series} />,
    anime: animeEnabled && <AnimeRow key="anime" title={anime.title} items={anime.items} loading={anime.loading} failed={anime.failed} retry={anime.retry} onOpen={anime.browse && (() => navigate({ name: "anime-browse", ...anime.browse }))} />,
  };
  const nothing = !waiting && !stale && !isError && !genre && !movies?.length && !series?.length && !people.length && !anime.items?.length && !anime.loading && !dedupedAddons.some((r) => (!r.items && !r.failed) || r.items?.length);

  return (
    <>
      {activeChips.length > 0 && (
        <div className="search-filters" role="group" aria-label="Detected search filters">
          {activeChips.map((chip) => (
            <button key={chip.id} type="button" className="search-recent-item" onClick={() => dismissChip(chip.id)} title={`Remove filter "${chip.label}" and search literally`}>
              <span>{chip.label}</span><span aria-hidden>×</span>
            </button>
          ))}
        </div>
      )}
      {filterOptions.length > 2 && <div className="search-filters"><Segmented label="Filter results" options={filterOptions} value={filter} onChange={setFilter} /></div>}
      {isError && <EmptyState action={{ label: "Try Again", onClick: () => void refetch() }}>Couldn't load search results. Check your connection and try again.</EmptyState>}
      <div className="rows search-rows" data-stale={stale || undefined} onClickCapture={(e) => (e.target as HTMLElement).closest(".card, .search-person-card") && addRecentSearch(deferred)}>
        {searchRows(genre, !!anime.genre || animeLeads).filter(showRow).map((row) => rows[row])}
        {!isError && people.length > 0 && (filter === "all" || filter === "people") && <PeopleRow people={people} />}
        {filter === "all" && dedupedAddons.map((r) => !r.failed && <ResultRow key={catalogKey(r.catalog)} title={catalogTitle(r.catalog)} items={r.items} />)}
      </div>
      {nothing && <><EmptyState>Nothing found for “{deferred}”.</EmptyState><TrendingRecovery /></>}
    </>
  );
});

function PeopleRow({ people }: { people: PersonHit[] }) {
  const { navigate } = useRouter();
  return (
    <Shelf title="People" items={people} card={(p) => (
      <button key={p.id} className="search-person-card pressable" onClick={() => navigate({ name: "person", id: p.id, title: p.name })}>
        <span className="search-person-photo">{p.photo ? <Img src={p.photo} alt="" /> : <span aria-hidden>{initialsOf(p.name)}</span>}</span>
        <span className="search-person-name">{p.name}</span>
        {p.knownFor && <span className="search-person-role">{p.knownFor}</span>}
      </button>
    )} />
  );
}

function TrendingRecovery() {
  const picks = useTrendingPicks(14);
  return picks?.length ? <div className="rows search-recovery"><ResultRow title="Trending Right Now" items={picks} /></div> : null;
}

function GenreRow({ type, genre }: { type: ContentType; genre: string }) {
  const { data } = useGenreRow(type, genre), { navigate } = useNavigation();
  return <ResultRow title={`Popular ${genre} ${type === "movie" ? "Movies" : "Series"}`} items={data} onOpen={() => navigate({ name: "discover", type, genre })} />;
}

function ResultRow({ title, items: found, onOpen }: { title: string; items?: MetaPreview[]; onOpen?: () => void }) {
  const items = useListable(found);
  return items && !items.length ? null : <Shelf title={title} onOpen={onOpen} items={items} card={(item) => <PosterCard key={item.id} item={item} />} />;
}

function AnimeRow({ title, items, loading, failed, retry, onOpen }: { title: string; items?: AnimeItem[]; loading: boolean; failed: boolean; retry: () => void; onOpen?: () => void }) {
  const { animeTitles } = usePrefs(), kept = useRef<AnimeItem[]>(undefined);
  if (items) kept.current = items;
  const shown = items ?? (loading ? kept.current : undefined);
  if (failed && !shown?.length) {
    return <section className="row"><div className="row-header"><h2 className="t-title2">{title}</h2></div><EmptyState action={{ label: "Try Again", onClick: retry }}>Anime results couldn't load.</EmptyState></section>;
  }
  return !loading && !shown?.length ? null : <Shelf title={title} onOpen={onOpen} items={shown} card={(a) => <PosterCard key={a.id} item={animeItemToPreview(a, animeTitles)} />} />;
}
