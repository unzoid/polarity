import { useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { Speed } from "../components/icons";
import { addRecentSearch, clearRecentSearches, genreOf, searchMinLength, searchRows, useRecentSearches, type SearchRow } from "../lib/catalog";
import { playSound } from "./sounds";
import { useContinueWatching, useLibrary, useSearch, useWatchHistory } from "../lib/net";
import {
  catalogKey,
  catalogTitle,
  GENRES,
  progressFraction,
  progressItem,
  shelfKey,
  todaysShelves,
  trendingPicks,
  useAddonCatalogRow,
  useAddonSearches,
  useBrowseVisible,
  useHomeCatalogs,
  useSeeds,
  useShownAbove,
  useTasteProfile,
  useTrending,
  type AddonCatalog,
  type Shape,
  type Shelf,
} from "../lib/catalog";
import type { ContentType, MetaPreview } from "../lib/types";
import { useBack, usePageActive } from "./shell";
import { focusWhenReady } from "./spatial";
import { usePlaylistItem } from "../components/Playlists";
import { localStream, type PlaylistItem, useDownloads, usePlaylists } from "../lib/library";
import { arrangeLibrary, needsFacts, useSavedEntries, useWatchedEntries } from "../lib/library";
import { TvArrangeRail, useTvLibraryView } from "./TvLibraryArrange";
import { episodeCode } from "../lib/format";
import { useNavigation } from "../lib/router";
import { TvBrowse, TvCard, TvContinueRail, TvItemsRail, TvRail, TvShelfRail, type RailRow } from "./TvRails";
import { TvKeyboard } from "./TvKeyboard";
import { TvAnimeRail } from "./TvAnime";
import { useAnimeSearchCatalog, withoutAnimeItems } from "../lib/anime";
import { usePrefs } from "../lib/settings";
import { Img } from "../components/Img";
import { EmptyState } from "../components/ui/EmptyState";
import { initialsOf } from "../screens/Person";

const NO_TITLES: MetaPreview[] = [];

/** Home: what you're watching, friends, what's trending, the add-on catalogs switched on (#206), then the day's shelves. */
export function TvHome() {
  const seeds = useSeeds();
  const taste = useTasteProfile();
  const shelves = useMemo(() => todaysShelves(seeds, taste), [seeds, taste]);
  const trending = useTrending();
  const allPicks = useMemo(
    () => (trending.series && trending.movies ? trendingPicks(trending.series, trending.movies, [], 20) : undefined),
    [trending.series, trending.movies],
  );
  // Without the hidden and (when asked) the watched (lib/catalog/browseFilter.ts).
  const picks = useBrowseVisible(allPicks);
  const shownAbove = useShownAbove(shelves, picks ?? NO_TITLES);
  const { data: watching } = useContinueWatching();
  const { data: history } = useWatchHistory();
  const watched = useMemo(
    () => new Set([...(watching ?? []).map((p) => p.metaId), ...(history ?? []).map((p) => p.metaId)]),
    [watching, history],
  );
  const addonRows = useHomeCatalogs();

  const continueRow = useMemo<RailRow>(() => ({ key: "continue", render: () => <TvContinueRail /> }), []);
  const trendingRow = useMemo<RailRow>(
    () => ({ key: "trending", render: () => <TvItemsRail title="Trending Now" items={picks} shape="poster" /> }),
    [picks],
  );
  const addonRailRows = useMemo<RailRow[]>(
    () => addonRows.map((c) => ({ key: `addon:${catalogKey(c)}`, render: (near: boolean) => <TvAddonRail catalog={c} enabled={near} /> })),
    [addonRows],
  );
  const shelfRows = useMemo<RailRow[]>(
    () =>
      shelves.map((shelf, i) => {
        const exclude = shelf.kind === "because" ? new Set([...shownAbove[i], ...watched]) : shownAbove[i];
        return {
          key: shelfKey(shelf).join("/"),
          render: (near: boolean) => <TvShelfRail shelf={shelf} enabled={near} exclude={exclude} />,
        };
      }),
    [shelves, shownAbove, watched],
  );
  const rows = useMemo<RailRow[]>(
    () => [continueRow, trendingRow, ...addonRailRows, ...shelfRows],
    [continueRow, trendingRow, addonRailRows, shelfRows],
  );
  return <TvBrowse rows={rows} />;
}

/** An add-on's catalog as a rail; a failing, slow or empty one leaves itself out. */
function TvAddonRail({ catalog, enabled }: { catalog: AddonCatalog; enabled: boolean }) {
  const { data: found, isError } = useAddonCatalogRow(catalog, enabled);
  const data = useBrowseVisible(found);
  if (isError) return null;
  return <TvItemsRail title={catalogTitle(catalog)} items={data} shape="poster" />;
}

const CATALOGS = [
  { id: "trending", title: "Trending" },
  { id: "popular", title: "Popular" },
  { id: "new", title: "New" },
  { id: "top_rated", title: "Top Rated" },
  { id: "gems", title: "Hidden Gems" },
  { id: "classics", title: "Classics" },
];

/** Series or Movies: every catalog, then every genre, then the add-on catalogs that are on Home (#206), as rails. */
export function TvDiscover({ type, catalog: initialCatalog, genre: initialGenre }: { type: ContentType; catalog?: string; genre?: string }) {
  const shelves = useMemo<Shelf[]>(() => {
    const noun = type === "movie" ? "Movies" : "Series";
    const shapeAt = (i: number): Shape => (i % 3 === 0 ? "landscape" : "poster");
    const catalogs = CATALOGS.map((c, i): Shelf => ({ kind: "catalog", type, id: c.id, title: `${c.title} ${noun}`, shape: shapeAt(i) }));
    const genres = GENRES.filter((g) => g.type === type).map(
      (g, i): Shelf => ({ kind: "catalog", type, id: "popular", genre: g.genre, title: g.title, shape: shapeAt(i + 1) }),
    );
    const all = [...catalogs, ...genres];
    if (!initialCatalog && !initialGenre) return all;
    const match = all.findIndex(
      (s) => s.kind === "catalog" && (initialGenre ? s.genre === initialGenre : s.id === initialCatalog && !s.genre),
    );
    if (match > 0) return [all[match]!, ...all.slice(0, match), ...all.slice(match + 1)];
    if (match < 0 && initialGenre) {
      return [{ kind: "catalog", type, id: initialCatalog || "popular", genre: initialGenre, title: `${initialGenre} ${noun}`, shape: "landscape" }, ...all];
    }
    return all;
  }, [type, initialCatalog, initialGenre]);
  const shownAbove = useShownAbove(shelves, NO_TITLES);
  const allAddonRows = useHomeCatalogs();
  const addonRows = useMemo(() => allAddonRows.filter((c) => c.type === type), [allAddonRows, type]);
  const rows = useMemo<RailRow[]>(
    () => [
      ...shelves.map((shelf, i) => ({
        key: shelfKey(shelf).join("/"),
        render: (near: boolean) => <TvShelfRail shelf={shelf} enabled={near} exclude={shownAbove[i]} />,
      })),
      ...addonRows.map((c) => ({ key: `addon:${catalogKey(c)}`, render: (near: boolean) => <TvAddonRail catalog={c} enabled={near} /> })),
    ],
    [shelves, shownAbove, addonRows],
  );
  return <TvBrowse rows={rows} />;
}

/** Library: your downloads, what you've saved, what you've watched and your playlists, as shelves on black (TvBrowse). */
export function TvLibrary() {
  const { data: saved } = useLibrary();
  const { data: history } = useWatchHistory();
  const watching = useMemo(() => new Map((history ?? []).map((p) => [p.metaId, p.videoId])), [history]);
  const { data: downloads } = useDownloads();
  const playlists = usePlaylists();
  const { navigate } = useNavigation();
  // Only what's here to watch: a download still coming down can't play yet.
  const ready = (downloads ?? []).filter((d) => d.state === "done");
  // Type, status and sort for Saved and Watched; titles are looked up only when the view needs it.
  const [view, setView] = useTvLibraryView();
  const lookUp = needsFacts(view);
  const savedEntries = useSavedEntries(lookUp);
  const watchedEntries = useWatchedEntries(lookUp);
  const filters = useMemo(() => ({ ...view, query: "" }), [view]);
  const shownSaved = useMemo(() => savedEntries && arrangeLibrary(savedEntries, filters).items, [savedEntries, filters]);
  const shownHistory = useMemo(() => watchedEntries && arrangeLibrary(watchedEntries, filters).items, [watchedEntries, filters]);

  if (saved?.length === 0 && history?.length === 0 && playlists.length === 0 && !downloads?.length) {
    return (
      <div className="tv-note">
        <h1 className="tv-heading">Library</h1>
        <EmptyState variant="tv">Titles you save, watch or put in a playlist appear here.</EmptyState>
      </div>
    );
  }

  const rows: RailRow[] = [
    {
      key: "downloads",
      render: () =>
        downloads?.length ? (
          <TvRail title="Downloads">
            {ready.map((d) => (
              <TvCard
                key={d.id}
                item={{ id: d.metaId, type: d.type, name: d.name, poster: d.poster, background: d.thumbnail ?? d.background, logo: d.logo }}
                shape="landscape"
                chip={[d.season != null && d.episode != null ? episodeCode(d.season, d.episode) : null, d.quality].filter(Boolean).join(" · ")}
                onOpen={() => navigate({ name: "player", type: d.type, metaId: d.metaId, videoId: d.id, stream: localStream(d) })}
              />
            ))}
            {/* The whole page: what's still coming down, every title, the deletes (#15). */}
            <button className="tv-card tv-card-more" data-shape="landscape" onClick={() => navigate({ name: "library-collection", view: "downloads" })}>
              <span className="tv-card-frame">
                <span className="tv-card-fallback">All Downloads</span>
              </span>
            </button>
          </TvRail>
        ) : null,
    },
    {
      key: "arrange",
      render: () =>
        saved?.length || history?.length ? (
          <TvArrangeRail view={view} onChange={setView} nothing={shownSaved?.length === 0 && shownHistory?.length === 0} />
        ) : null,
    },
    { key: "saved", render: () => <TvItemsRail title="Saved" items={shownSaved} shape="poster" watching={watching} saved /> },
    {
      key: "watched",
      render: () =>
        shownHistory?.length ? (
          <TvRail title="Watched">
            {shownHistory.map((p) => (
              <TvCard key={p.metaId} item={progressItem(p)} shape="landscape" progress={progressFraction(p)} entry={p} />
            ))}
          </TvRail>
        ) : null,
    },
    ...playlists
      .filter((p) => p.items.length)
      .map((p) => ({
        key: `playlist/${p.id}`,
        render: () => (
          <TvRail title={p.name}>
            {p.items.map((i) => (
              <TvPlaylistCard key={i.id} item={i} />
            ))}
          </TvRail>
        ),
      })),
  ];
  return <TvBrowse rows={rows} layout="shelves" />;
}

function TvPlaylistCard({ item }: { item: PlaylistItem }) {
  const shown = usePlaylistItem(item);
  return <TvCard item={shown ?? { id: item.id, type: item.type, name: "" }} shape="poster" />;
}

const MAX_QUERY = 60;

/**
 * Search, controller-first: an on-screen keyboard on the left, results on
 * the right as you type. A real keyboard types straight in, too.
 */
export function TvSearch() {
  const active = usePageActive();
  const { navigate } = useNavigation();
  const [text, setText] = useState("");
  const [query, setQuery] = useState("");
  const { data, isPlaceholderData, isError, refetch } = useSearch(query);
  const recent = useRecentSearches();
  const trending = useTrending();
  const suggestions = useMemo(
    () => (trending.series && trending.movies ? trendingPicks(trending.series, trending.movies, [], 18) : undefined),
    [trending.series, trending.movies],
  );

  // The network waits for a pause in typing.
  useEffect(() => {
    const t = window.setTimeout(() => setQuery(text.trim()), 250);
    return () => window.clearTimeout(t);
  }, [text]);

  // A genre picked from "Browse by Genre" fills the results; Back (or typing) returns to the list.
  const [genre, setGenre] = useState<string | null>(null);
  const resultsRef = useRef<HTMLDivElement>(null);
  const openGenre = (g: string) => {
    setGenre(g);
    // The tile you pressed is gone: land on the genre's first title once it's in.
    requestAnimationFrame(() => focusWhenReady(resultsRef.current));
  };
  useBack(active && !!genre, () => {
    setGenre(null);
    requestAnimationFrame(() => focusWhenReady(resultsRef.current));
  });
  useEffect(() => {
    if (text) setGenre(null);
  }, [text]);

  const searching = query.length >= searchMinLength(query);
  // Anime from the show-first Rust backend; a show already in Anime shows once.
  const { animeEnabled } = usePrefs();
  const anime = useAnimeSearchCatalog(animeEnabled && searching ? query : "");
  const movies = withoutAnimeItems(data?.movies, anime.items);
  const series = withoutAnimeItems(data?.series, anime.items);
  const people = data?.people ?? [];
  const fromAddons = useAddonSearches(searching ? query : "");
  const addonsQuiet = fromAddons.every((r) => r.failed || (r.items && !r.items.length));
  const typedGenre = searching ? genreOf(query) : undefined;
  const ownRows: Record<SearchRow, ReactNode> = {
    movieGenre: typedGenre && <TvShelfRail key="movieGenre" shelf={genreShelf("movie", typedGenre)} enabled exclude={NO_IDS} />,
    seriesGenre: typedGenre && <TvShelfRail key="seriesGenre" shelf={genreShelf("series", typedGenre)} enabled exclude={NO_IDS} />,
    movies: <TvItemsRail key="movies" title="Movies" items={movies} shape="poster" />,
    series: <TvItemsRail key="series" title="Series" items={series} shape="poster" />,
    anime: animeEnabled && (anime.loading || !!anime.items?.length) && <TvAnimeRail key="anime" title={anime.title} items={anime.items} shape="poster" />,
  };
  const empty =
    searching && !isError && data && !isPlaceholderData && !movies!.length && !series!.length && !people.length && !anime.loading && !anime.items?.length && addonsQuiet;

  // Enter (or a recent search): search now, and go to the first result once it's in.
  const pendingFocus = useRef<string | null>(null);
  const [submits, setSubmits] = useState(0);
  const runSearch = (q: string) => {
    q = q.trim().slice(0, MAX_QUERY);
    if (q.length < searchMinLength(q)) return false;
    setText(q);
    setQuery(q);
    addRecentSearch(q);
    pendingFocus.current = q;
    setSubmits((n) => n + 1); // the same search again still moves to the results
    return true;
  };
  useEffect(() => {
    if (pendingFocus.current !== query || !data || isPlaceholderData) return;
    pendingFocus.current = null;
    if (data.movies.length || data.series.length || data.people?.length) return focusWhenReady(resultsRef.current);
  }, [query, data, isPlaceholderData, submits]);

  return (
    <div className="tv-search">
      <aside className="tv-osk">
        <TvKeyboard
          text={text}
          onChange={setText}
          // Enter in the field (the shell's own Enter sound doesn't reach it).
          onSubmit={() => runSearch(text) && playSound("select")}
          placeholder="Search titles"
          active={active}
          max={MAX_QUERY}
        />
        {recent.length > 0 && (
          <section className="tv-recent" data-nav-scroll="center" data-nav-memory aria-label="Recent searches">
            <div className="tv-recent-head">
              <h2 className="tv-recent-title">Recent Searches</h2>
              <button className="tv-recent-clear" onClick={clearRecentSearches}>
                Clear
              </button>
            </div>
            {recent.map((r) => (
              <button key={r} className="tv-recent-item" onClick={() => runSearch(r)}>
                <Speed size={18} />
                <span>{r}</span>
              </button>
            ))}
          </section>
        )}
      </aside>
      <div
        className="tv-scroll tv-search-results"
        data-nav-scroll="start"
        // Down from a row goes to the row under it, never across to the keyboard beside the results.
        data-nav-group
        ref={resultsRef}
        // Opening a result counts as running the search.
        onClickCapture={(e) => searching && (e.target as HTMLElement).closest(".tv-card") && addRecentSearch(query)}
      >
        {!searching && genre && <TvGenreResults genre={genre} />}
        {!searching && !genre && (
          <>
            <TvRail title="Browse by Genre">
              {SEARCH_GENRES.map((g) => (
                <button key={g} className="tv-card tv-genre" data-shape="genre" onClick={() => openGenre(g)}>
                  <span className="tv-card-frame">
                    <span className="tv-genre-name">{g}</span>
                  </span>
                </button>
              ))}
            </TvRail>
            <TvItemsRail title="Popular Searches" items={suggestions} shape="poster" />
          </>
        )}
        {searching && !data && !isError && <TvItemsRail title="Results" items={undefined} shape="poster" />}
        {searching && isError && (
          <EmptyState variant="tv" action={{ label: "Try Again", onClick: () => void refetch() }}>
            Couldn't load search results.
          </EmptyState>
        )}
        {searching && data && (
          <>
            {/* Search's own rows in desktop's order: a genre's popular titles first, an anime genre's anime by its kind (#338, #431). */}
            {searchRows(typedGenre, !!anime.genre).map((row) => ownRows[row])}
            {people.length > 0 && (
              <TvRail title="People">
                {people.map((p) => (
                  <button
                    key={p.id}
                    className="tv-card"
                    data-shape="poster"
                    onClick={() => navigate({ name: "person", id: p.id, title: p.name })}
                  >
                    <span className="tv-card-frame">
                      {p.photo ? <Img src={p.photo} alt="" /> : <span className="tv-card-fallback">{initialsOf(p.name)}</span>}
                    </span>
                    <span className="tv-card-title">{p.name}</span>
                  </button>
                ))}
              </TvRail>
            )}
            {fromAddons.map((r) => !r.failed && <TvItemsRail key={catalogKey(r.catalog)} title={catalogTitle(r.catalog)} items={r.items} shape="poster" />)}
          </>
        )}
        {empty && <EmptyState variant="tv">Nothing found for “{query}”.</EmptyState>}
      </div>
    </div>
  );
}

/** Genres to browse from Search. */
const SEARCH_GENRES = [
  "Action",
  "Comedy",
  "Drama",
  "Sci-Fi",
  "Thriller",
  "Horror",
  "Crime",
  "Animation",
  "Romance",
  "Fantasy",
  "Mystery",
  "Adventure",
  "Family",
  "Documentary",
];

/** One genre's popular and top-rated titles, movies and series. */
/** A genre's popular movies or series, as desktop's search names them (#338). */
const genreShelf = (type: ContentType, genre: string): Shelf => ({
  kind: "catalog",
  type,
  id: "popular",
  genre,
  title: `Popular ${genre} ${type === "movie" ? "Movies" : "Series"}`,
  shape: "poster",
});

function TvGenreResults({ genre }: { genre: string }) {
  const shelves: Shelf[] = [
    { kind: "catalog", type: "movie", id: "popular", genre, title: `Popular ${genre} Movies`, shape: "poster" },
    { kind: "catalog", type: "series", id: "popular", genre, title: `Popular ${genre} Series`, shape: "poster" },
    { kind: "catalog", type: "movie", id: "top_rated", genre, title: `Top Rated ${genre} Movies`, shape: "poster" },
    { kind: "catalog", type: "series", id: "top_rated", genre, title: `Top Rated ${genre} Series`, shape: "poster" },
  ];
  return (
    <>
      <h1 className="tv-heading tv-genre-heading">{genre}</h1>
      {shelves.map((s) => (
        <TvShelfRail key={shelfKey(s).join("/")} shelf={s} enabled exclude={NO_IDS} />
      ))}
    </>
  );
}
const NO_IDS = new Set<string>();

