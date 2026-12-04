import "../styles/screens.css";
import { useQuery } from "@tanstack/react-query";
import { memo, useCallback, useEffect, useMemo, useRef, useState, type CSSProperties, type ReactNode, type Ref } from "react";
import { cardArtUrl } from "../lib/ui";
import { Img } from "../components/Img";
import { PosterCard } from "../components/PosterCard";
import { Segmented } from "../components/Segmented";
import { Shelf } from "../components/title/Shelf";
import { animeItemToPreview, useAnimeGenreArt } from "../lib/anime";
import { api } from "../lib/api";
import {
  addRecentSearch,
  appendQueryToken,
  catalogKey,
  catalogTitle,
  clearRecentSearches,
  clearSearchPivot,
  FOCUS_SEARCH_EVENT,
  genreOf,
  SEARCH_ANIME,
  SEARCH_GENRES,
  searchMinLength,
  searchRows,
  trendingPicks,
  type SearchRow,
  setSearchText,
  useAddonSearches,
  useRecentSearches,
  useListable,
  useSearchPivot,
  useSearchText,
  useTrending,
  useUnifiedSearch,
  catalogBound,
  keepWithinLimit,
  useViewingLimit,
} from "../lib/catalog";
import { usePref } from "../lib/settings";
import { useRouter, useNavigation } from "../lib/router";
import { useFormFactor, useNearViewport, useTogether } from "../lib/ui";
import { keys } from "../lib/net";
import type { AnimeItem, ContentType, MetaPreview, PersonHit } from "../lib/types";
import { EmptyState } from "../components/ui/EmptyState";
import { SearchField } from "../components/ui/SearchField";
import { Search as SearchIcon } from "../components/icons";
import { initialsOf } from "./Person";

/**
 * Results for whatever is typed, one row per kind so movies, series and anime all show without scrolling. A
 * search that names a genre ("horror") leads with that genre's titles; one that names an anime genre alone
 * ("isekai") leads with its anime (`searchRows`). Add-ons whose catalogs take a search
 * follow, a row each (#206).
 *
 * On a desktop or tablet the field is the navbar's. On a phone this is a page of its own, as in phone apps: a
 * title, the field, and with nothing typed your recent searches and genres to start from.
 */
const ADDON_DEBOUNCE_MS = 320;

function pickSearch(q: string) {
  clearSearchPivot();
  setSearchText(q);
}

const renderPosterCard = (item: MetaPreview) => <PosterCard key={item.id} item={item} />;

export function Search() {
  const text = useSearchText().trim();
  const pivot = useSearchPivot();
  const animeEnabled = usePref("animeEnabled");
  const alone = useRouter().stack.length === 1;
  const phone = useFormFactor().form === "phone";

  return (
    <div className="scroll search-page" data-phone={phone || undefined}>
      {phone && <SearchHeader />}
      {!text && !pivot ? (
        phone ? (
          <SearchStart />
        ) : (
          // The stack's root with nothing typed yet: say what the field above is for.
          alone && <EmptyState>{animeEnabled ? "Search for movies, series and anime." : "Search for movies and series."}</EmptyState>
        )
      ) : !pivot && text.length < searchMinLength(text) ? (
        // One Latin letter matches half the catalog: ask for another rather than show an empty page.
        <EmptyState>Type another letter to search.</EmptyState>
      ) : (
        <Results text={text} />
      )}
    </div>
  );
}

/** The phone's field (its large title is the top bar's: NavBar). The field is the page's own, so leaving the page empties it. */
function SearchHeader() {
  const text = useSearchText();
  const animeEnabled = usePref("animeEnabled");
  const input = useRef<HTMLInputElement>(null);

  useEffect(() => () => setSearchText(""), []);

  // The navbar's search icon and Ctrl K, while this page shows: back to the top, into the field.
  useEffect(() => {
    const onFocus = () => {
      const el = input.current;
      if (!el?.closest('.page[data-active="true"]')) return; // a page under a title opened from here
      el.closest(".scroll")?.scrollTo({ top: 0, behavior: "smooth" });
      el.focus({ preventScroll: true });
      el.select();
    };
    window.addEventListener(FOCUS_SEARCH_EVENT, onFocus);
    return () => window.removeEventListener(FOCUS_SEARCH_EVENT, onFocus);
  }, []);

  return (
    <header className="search-head">
      <SearchField
        ref={input}
        look="large"
        label="Search"
        value={text}
        onChange={setSearchText}
        placeholder={animeEnabled ? "Movies, series and anime" : "Movies and series"}
        enterKeyHint="search"
        autoCapitalize="none"
        autoCorrect="off"
        onKeyDown={(e) => {
          if (e.key !== "Enter") return;
          addRecentSearch(text);
          e.currentTarget.blur(); // the keyboard goes, the results show
        }}
      />
    </header>
  );
}

/** Nothing typed on the phone's page: your last searches, then genres as tiles, one tap from their titles. */
export function SearchStart() {
  const animeEnabled = usePref("animeEnabled");
  const recent = useRecentSearches();
  const { data: animeArt, isPending: animeArtPending } = useAnimeGenreArt(SEARCH_ANIME, animeEnabled);
  // The tiles come in as one, pictures and colours together (lib/ui/together.ts), not colour first and a
  // picture here and there after.
  const together = useTogether();
  return (
    <div className="search-start" {...together}>
      {recent.length > 0 && (
        <section className="search-start-section">
          <div className="search-start-head">
            <h2 className="t-title2">Recent</h2>
            <button className="search-start-clear" onClick={clearRecentSearches}>
              Clear
            </button>
          </div>
          <div className="search-start-recent">
            {recent.map((r) => (
              <button key={r} className="search-recent-item" onClick={() => pickSearch(r)}>
                <SearchIcon size={18} aria-hidden />
                <span>{r}</span>
              </button>
            ))}
          </div>
        </section>
      )}
      <section className="search-start-section">
        <h2 className="t-title2">Genres</h2>
        <div className="genre-tiles">
          {SEARCH_GENRES.map((g) => (
            <MovieGenreTile key={g} genre={g} />
          ))}
        </div>
      </section>
      {animeEnabled && (
        <section className="search-start-section">
          <h2 className="t-title2">Anime</h2>
          <div className="genre-tiles">
            {SEARCH_ANIME.map((g) => (
              <GenreTile key={g} genre={g} image={animeArt?.[g]} pending={animeArtPending} />
            ))}
          </div>
        </section>
      )}
    </div>
  );
}

/**
 * Each tile's two hues, as Apple TV's genre tiles: the picture's light parts take the first, shading across to the
 * second, and its shadows a deep shade of the second, so every tile is a pair of opposing colours of its own.
 */
const TILE_HUES: Record<string, [number, number]> = {
  Action: [32, 345],
  Comedy: [95, 185],
  Drama: [200, 250],
  Horror: [0, 285],
  "Sci-Fi": [175, 225],
  Thriller: [280, 210],
  Romance: [330, 15],
  Documentary: [140, 45],
  Isekai: [195, 300],
  Shounen: [20, 50],
  "Slice of Life": [85, 330],
  Mecha: [220, 165],
  Iyashikei: [160, 95],
  Psychological: [265, 320],
};

/**
 * A movie genre's tile: the backdrop of its most popular movie, from the same request the genre's results lead
 * with, so a tap finds them already loaded.
 */
const MovieGenreTile = memo(function MovieGenreTile({ genre }: { genre: string }) {
  const [ref, near] = useNearViewport<HTMLButtonElement>(false);
  const { data, isPending } = useGenreRow("movie", genre, near);
  const image = useMemo(() => cardArtUrl(data?.find((m) => m.background)?.background, "landscape"), [data]);
  return <GenreTile tileRef={ref} genre={genre} image={image} pending={!near || isPending} />;
});

/**
 * A genre to search by: its name over its picture in the genre's two colours. Until its picture is in (and the
 * set's, screens.css) it's a placeholder; a genre with no picture to be had shows its two colours alone.
 */
const GenreTile = memo(function GenreTile({
  genre,
  image,
  pending,
  tileRef,
}: {
  genre: string;
  image?: string;
  pending: boolean;
  tileRef?: Ref<HTMLButtonElement>;
}) {
  const [loaded, setLoaded] = useState<string>();
  const [failed, setFailed] = useState<string>();
  const [a, b] = TILE_HUES[genre] ?? [220, 280];
  const art = image && failed !== image ? (loaded === image ? "ready" : "loading") : pending ? "loading" : "none";
  return (
    <button
      ref={tileRef}
      className="genre-tile pressable"
      data-art={art}
      style={{ "--tile-a": a, "--tile-b": b } as CSSProperties}
      onClick={() => pickSearch(genre)}
    >
      {image && failed !== image && (
        <img
          src={image}
          alt=""
          loading="lazy"
          decoding="async"
          draggable={false}
          data-loaded={loaded === image}
          onLoad={() => setLoaded(image)}
          onError={() => setFailed(image)}
        />
      )}
      <span>{genre}</span>
    </button>
  );
});

function useGenreRow(type: ContentType, genre: string, enabled = true) {
  const viewing = useViewingLimit();
  return useQuery({
    queryKey: keys.genreRow(type, genre),
    queryFn: () => api.catalog(type, "popular", 0, genre, catalogBound(type)),
    staleTime: 30 * 60_000,
    enabled,
    select: useCallback((list: MetaPreview[]) => keepWithinLimit(list, viewing), [viewing]),
  });
}

type SearchFilter = "all" | "movies" | "series" | "people" | "anime";

function Results({ text }: { text: string }) {
  const [addonQuery, setAddonQuery] = useState(text);
  useEffect(() => {
    const t = window.setTimeout(() => setAddonQuery(text), ADDON_DEBOUNCE_MS);
    return () => window.clearTimeout(t);
  }, [text]);
  return <ResultsBody text={text} addonQuery={addonQuery} />;
}

const ResultsBody = memo(function ResultsBody({ text, addonQuery }: { text: string; addonQuery: string }) {
  const search = useUnifiedSearch({ text });
  const {
    query: deferred,
    isSemanticMode,
    ready,
    isError,
    refetch,
    signals,
    dismissSignal,
    relaxations,
    applyRelaxation,
    quickRefiners,
    correctedTitle,
    pivot,
    unifiedTop,
    movies: movieEntries,
    series: seriesEntries,
    animeItems: animeEntries,
    people,
    neighbors,
    neighborsTitle,
    allowAnime,
    animeLoading,
  } = search;

  const [localFilter, setLocalFilter] = useState<{ query: string; value: SearchFilter }>({ query: deferred, value: "all" });
  const filter: SearchFilter = localFilter.query === deferred ? localFilter.value : "all";
  const setFilter = useCallback((value: SearchFilter) => setLocalFilter({ query: deferred, value }), [deferred]);

  const animeEnabled = usePref("animeEnabled");
  const viewing = useViewingLimit();
  const hasAddonQuery = !isSemanticMode && addonQuery.length >= searchMinLength(addonQuery);
  const fromAddons = useAddonSearches(hasAddonQuery ? addonQuery : "");
  const genre = !isSemanticMode && deferred.length >= searchMinLength(deferred) ? genreOf(deferred) : undefined;

  const movies = useMemo(() => movieEntries.filter((e) => e.kind === "meta").map((e) => e.item), [movieEntries]);
  const series = useMemo(() => seriesEntries.filter((e) => e.kind === "meta").map((e) => e.item), [seriesEntries]);
  const animeItems = useMemo(() => animeEntries.filter((e) => e.kind === "anime").map((e) => e.anime), [animeEntries]);
  const topPreviews = useMemo(
    () =>
      unifiedTop.map((e) =>
        e.kind === "anime" ? animeItemToPreview(e.anime, "english") : e.item,
      ),
    [unifiedTop],
  );
  const neighborPreviews = useMemo(
    () =>
      neighbors.map((e) =>
        e.kind === "anime" ? animeItemToPreview(e.anime, "english") : e.item,
      ),
    [neighbors],
  );

  const mainIds = useMemo(
    () => new Set([...movies.map((m) => m.id), ...series.map((s) => s.id), ...animeItems.map((a) => a.id)]),
    [movies, series, animeItems],
  );
  const dedupedAddons = useMemo(
    () =>
      fromAddons.map((r) => ({
        ...r,
        items: r.items ? keepWithinLimit(r.items, viewing).filter((m) => !mainIds.has(m.id)) : undefined,
      })),
    [fromAddons, viewing, mainIds],
  );
  const addonsBusy = hasAddonQuery && dedupedAddons.some((r) => !r.items && !r.failed);
  const addonsFound = dedupedAddons.some((r) => r.items?.length);

  const filterOptions = useMemo(() => {
    const opts: { id: SearchFilter; label: string }[] = [{ id: "all", label: "All" }];
    if (movies.length || (genre && filter === "movies")) opts.push({ id: "movies", label: "Movies" });
    if (series.length || (genre && filter === "series")) opts.push({ id: "series", label: "Series" });
    if (people.length) opts.push({ id: "people", label: "People" });
    if (allowAnime && animeItems.length) opts.push({ id: "anime", label: "Anime" });
    return opts;
  }, [movies.length, series.length, people.length, allowAnime, animeItems.length, genre, filter]);

  const showRow = (row: SearchRow) => {
    if (filter === "all") return true;
    if (filter === "movies") return row === "movies" || row === "movieGenre";
    if (filter === "series") return row === "series" || row === "seriesGenre";
    if (filter === "anime") return row === "anime";
    return false;
  };
  const renderRow = (row: SearchRow): ReactNode => {
    switch (row) {
      case "movieGenre":
        return genre && <GenreRow key="movieGenre" type="movie" genre={genre} />;
      case "seriesGenre":
        return genre && <GenreRow key="seriesGenre" type="series" genre={genre} />;
      case "movies":
        return !isError && <ResultRow key="movies" title={genre ? "Movies Named Like It" : "Movies"} items={!ready ? undefined : movies} />;
      case "series":
        return !isError && <ResultRow key="series" title={genre ? "Series Named Like It" : "Series"} items={!ready ? undefined : series} />;
      case "anime":
        return (
          allowAnime && (
            <AnimeRow
              key="anime"
              title="Anime"
              items={animeItems}
              loading={animeLoading}
              failed={false}
              retry={refetch}
            />
          )
        );
    }
  };
  const onResultClick = useCallback(
    (e: React.MouseEvent<HTMLDivElement>) => {
      if ((e.target as HTMLElement).closest(".card, .search-person-card") && deferred) addRecentSearch(deferred);
    },
    [deferred],
  );
  const nothing =
    ready &&
    !isError &&
    !genre &&
    !unifiedTop.length &&
    !people.length &&
    !animeLoading &&
    !addonsBusy &&
    !addonsFound;

  const animeLeads = animeEnabled && unifiedTop[0]?.kind === "anime";

  return (
    <>
      {correctedTitle && (
        <div className="search-filters">
          <span>Showing results for </span>
          <button type="button" className="search-recent-item" onClick={() => pickSearch(correctedTitle)}>
            {correctedTitle}
          </button>
        </div>
      )}
      {(signals.length > 0 || !!pivot || (isSemanticMode && quickRefiners.length > 0)) && (
        <div className="search-filters" role="group" aria-label="Detected search filters">
          {pivot && !signals.some((s) => s.kind === "pivot") && (
            <button type="button" className="search-recent-item" onClick={() => clearSearchPivot()}>
              <span>Like: {pivot.anchorTitle ?? "Title"}</span>
              <span aria-hidden>×</span>
            </button>
          )}
          {signals.map((sig) =>
            sig.removable ? (
              <button
                key={sig.id}
                type="button"
                className="search-recent-item"
                onClick={() => dismissSignal(sig.id)}
                title={`Remove filter "${sig.label}"`}
              >
                <span>{sig.label}</span>
                <span aria-hidden>×</span>
              </button>
            ) : (
              <span key={sig.id} className="search-recent-item">
                <span>{sig.label}</span>
              </span>
            ),
          )}
          {isSemanticMode &&
            quickRefiners.map((r) => (
              <button
                key={r.id}
                type="button"
                className="search-recent-item"
                onClick={() => setSearchText(appendQueryToken(deferred, r.append))}
              >
                <span>{r.label}</span>
              </button>
            ))}
        </div>
      )}
      {filterOptions.length > 2 && (
        <div className="search-filters">
          <Segmented label="Filter results" options={filterOptions} value={filter} onChange={setFilter} />
        </div>
      )}
      {isError && (
        <EmptyState action={{ label: "Try Again", onClick: refetch }}>
          Couldn't load search results. Check your connection and try again.
        </EmptyState>
      )}
      <div className="rows search-rows" onClickCapture={onResultClick}>
        {isSemanticMode && filter === "all" && topPreviews.length > 0 && (
          <ResultRow title={pivot?.anchorTitle ? `Similar to ${pivot.anchorTitle}` : "Top Results"} items={topPreviews} />
        )}
        {(!isSemanticMode || filter !== "all") &&
          searchRows(genre, animeLeads)
            .filter(showRow)
            .map(renderRow)}
        {!isError && people.length > 0 && (filter === "all" || filter === "people") && <PeopleRow people={people} />}
        {neighborPreviews.length > 0 && neighborsTitle && filter === "all" && (
          <ResultRow title={neighborsTitle} items={neighborPreviews} />
        )}
        {filter === "all" &&
          dedupedAddons.map(
            (r) => !r.failed && <ResultRow key={catalogKey(r.catalog)} title={catalogTitle(r.catalog)} items={r.items} />,
          )}
      </div>
      {nothing && (
        <>
          <EmptyState>Nothing found for “{deferred || pivot?.anchorTitle}”.</EmptyState>
          {relaxations.length > 0 && (
            <div className="search-filters">
              {relaxations.map((rel) => (
                <button key={rel.dropSignalId} type="button" className="search-recent-item" onClick={() => applyRelaxation(rel.dropSignalId)}>
                  <span>{rel.label}</span>
                </button>
              ))}
            </div>
          )}
          <TrendingRecovery />
        </>
      )}
    </>
  );
});

const PeopleRow = memo(function PeopleRow({ people }: { people: PersonHit[] }) {
  const { navigate } = useNavigation();
  const renderPerson = useCallback(
    (p: PersonHit) => (
      <button key={p.id} className="search-person-card pressable" onClick={() => navigate({ name: "person", id: p.id, title: p.name })}>
        <span className="search-person-photo">
          {p.photo ? <Img src={p.photo} alt="" /> : <span aria-hidden>{initialsOf(p.name)}</span>}
        </span>
        <span className="search-person-name">{p.name}</span>
        {p.knownFor && <span className="search-person-role">{p.knownFor}</span>}
      </button>
    ),
    [navigate],
  );
  return <Shelf title="People" items={people} card={renderPerson} />;
});

/** Recovery shelf when a search returns zero hits so the user never hits a dead end. */
const TrendingRecovery = memo(function TrendingRecovery() {
  const trending = useTrending();
  const picks = useMemo(() => trendingPicks(trending.series, trending.movies, [], 14), [trending.series, trending.movies]);
  if (!picks.length) return null;
  return (
    <div className="rows search-recovery">
      <ResultRow title="Trending Right Now" items={picks} />
    </div>
  );
});

const GenreRow = memo(function GenreRow({ type, genre }: { type: ContentType; genre: string }) {
  const { data } = useGenreRow(type, genre);
  const { navigate } = useNavigation();
  const onOpen = useCallback(() => navigate({ name: "discover", type, genre }), [navigate, type, genre]);
  // The heading opens the genre's whole list in Movies or Series.
  return <ResultRow title={`Popular ${genre} ${type === "movie" ? "Movies" : "Series"}`} items={data} onOpen={onOpen} />;
});

/** Leaves out what can't play and has nothing to show (#337): a stub whose poster and backdrop don't load. */
const ResultRow = memo(function ResultRow({ title, items: found, onOpen }: { title: string; items?: MetaPreview[]; onOpen?: () => void }) {
  const items = useListable(found);
  if (items && !items.length) return null;
  return <Shelf title={title} onOpen={onOpen} items={items} card={renderPosterCard} />;
});

const AnimeRow = memo(function AnimeRow({
  title,
  items,
  loading,
  failed,
  retry,
  onOpen,
}: {
  title: string;
  items?: AnimeItem[];
  loading: boolean;
  failed: boolean;
  retry: () => void;
  onOpen?: () => void;
}) {
  const animeTitles = usePref("animeTitles");
  const [kept, setKept] = useState<AnimeItem[] | undefined>(items);
  useEffect(() => {
    if (items) setKept(items);
  }, [items]);
  const shown = items ?? (loading ? kept : undefined);
  const previews = useMemo(() => shown?.map((a) => animeItemToPreview(a, animeTitles)), [shown, animeTitles]);
  // A failed search isn't "no anime": it says so, with a way to try again (test report 1, item 28).
  if (failed && !previews?.length)
    return (
      <section className="row">
        <div className="row-header">
          <h2 className="t-title2">{title}</h2>
        </div>
        <EmptyState action={{ label: "Try Again", onClick: retry }}>Anime results couldn't load.</EmptyState>
      </section>
    );
  if (!loading && !previews?.length) return null;
  return <Shelf title={title} onOpen={onOpen} items={previews} card={renderPosterCard} />;
});
