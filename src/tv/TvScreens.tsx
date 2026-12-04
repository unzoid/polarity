import { useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { Speed } from "../components/icons";
import { Img } from "../components/Img";
import { usePlaylistItem } from "../components/Playlists";
import { useBasicSearch, useDebouncedValue, useTrendingPicks } from "../components/shared/browseSearch";
import { EmptyState } from "../components/ui/EmptyState";
import {
  addRecentSearch, catalogKey, catalogTitle, clearRecentSearches, GENRES, progressFraction, progressItem,
  searchMinLength, searchRows, shelfKey, todaysShelves, useAddonCatalogRow, useBrowseVisible, useHomeCatalogs,
  useRecentSearches, useSeeds, useShownAbove, useTasteProfile, type AddonCatalog, type SearchRow, type Shape, type Shelf,
} from "../lib/catalog";
import { episodeCode } from "../lib/format";
import { arrangeLibrary, localStream, needsFacts, useDownloads, usePlaylists, useSavedEntries, useWatchedEntries, type PlaylistItem } from "../lib/library";
import { useLibrary, useWatchHistory } from "../lib/net";
import { useNavigation } from "../lib/router";
import type { ContentType, MetaPreview } from "../lib/types";
import { CATALOGS } from "../screens/Discover";
import { useWatchedIds } from "../screens/homeFeed";
import { initialsOf } from "../screens/Person";
import { useBack, usePageActive } from "./shell";
import { playSound } from "./sounds";
import { focusWhenReady } from "./spatial";
import { TvAnimeRail } from "./TvAnime";
import { TvKeyboard } from "./TvKeyboard";
import { TvArrangeRail, useTvLibraryView } from "./TvLibraryArrange";
import { TvBrowse, TvCard, TvContinueRail, TvItemsRail, TvRail, TvShelfRail, type RailRow } from "./TvRails";

const NO_TITLES: MetaPreview[] = [], NO_IDS = new Set<string>(), MAX_QUERY = 60;
const TV_SEARCH_GENRES = ["Action", "Comedy", "Drama", "Sci-Fi", "Thriller", "Horror", "Crime", "Animation", "Romance", "Fantasy", "Mystery", "Adventure", "Family", "Documentary"];

export function TvNote({ title, children }: { title: string; children: ReactNode }) {
  return <div className="tv-note"><h1 className="tv-heading">{title}</h1><EmptyState variant="tv">{children}</EmptyState></div>;
}

const addonRow = (c: AddonCatalog): RailRow => ({ key: `addon:${catalogKey(c)}`, render: (near) => <TvAddonRail catalog={c} enabled={near} /> });
const genreShelf = (type: ContentType, genre: string, id = "popular", prefix = "Popular"): Shelf => ({
  kind: "catalog", type, id, genre, title: `${prefix} ${genre} ${type === "movie" ? "Movies" : "Series"}`, shape: "poster",
});

export function TvHome() {
  const seeds = useSeeds(), taste = useTasteProfile(), watched = useWatchedIds(), addonRows = useHomeCatalogs();
  const shelves = useMemo(() => todaysShelves(seeds, taste), [seeds, taste]);
  const picks = useBrowseVisible(useTrendingPicks(20, true));
  const shownAbove = useShownAbove(shelves, picks ?? NO_TITLES);
  const rows = useMemo<RailRow[]>(() => [
    { key: "continue", render: () => <TvContinueRail /> },
    { key: "trending", render: () => <TvItemsRail title="Trending Now" items={picks} shape="poster" /> },
    ...addonRows.map(addonRow),
    ...shelves.map((shelf, i) => ({
      key: shelfKey(shelf).join("/"),
      render: (near: boolean) => <TvShelfRail shelf={shelf} enabled={near} exclude={shelf.kind === "because" ? new Set([...shownAbove[i], ...watched]) : shownAbove[i]} />,
    })),
  ], [picks, addonRows, shelves, shownAbove, watched]);
  return <TvBrowse rows={rows} />;
}

function TvAddonRail({ catalog, enabled }: { catalog: AddonCatalog; enabled: boolean }) {
  const { data: found, isError } = useAddonCatalogRow(catalog, enabled);
  const data = useBrowseVisible(found);
  return isError ? null : <TvItemsRail title={catalogTitle(catalog)} items={data} shape="poster" />;
}

export function TvDiscover({ type, catalog: initialCatalog, genre: initialGenre }: { type: ContentType; catalog?: string; genre?: string }) {
  const shelves = useMemo<Shelf[]>(() => {
    const noun = type === "movie" ? "Movies" : "Series", shapeAt = (i: number): Shape => (i % 3 === 0 ? "landscape" : "poster");
    const all: Shelf[] = [
      ...CATALOGS.map((c, i): Shelf => ({ kind: "catalog", type, id: c.id, title: `${c.label} ${noun}`, shape: shapeAt(i) })),
      ...GENRES.filter((g) => g.type === type).map((g, i): Shelf => ({ kind: "catalog", type, id: "popular", genre: g.genre, title: g.title, shape: shapeAt(i + 1) })),
    ];
    if (!initialCatalog && !initialGenre) return all;
    const match = all.findIndex((s) => s.kind === "catalog" && (initialGenre ? s.genre === initialGenre : s.id === initialCatalog && !s.genre));
    if (match > 0) return [all[match]!, ...all.slice(0, match), ...all.slice(match + 1)];
    return match < 0 && initialGenre ? [{ kind: "catalog", type, id: initialCatalog || "popular", genre: initialGenre, title: `${initialGenre} ${noun}`, shape: "landscape" }, ...all] : all;
  }, [type, initialCatalog, initialGenre]);
  const shownAbove = useShownAbove(shelves, NO_TITLES);
  const allAddonRows = useHomeCatalogs();
  const addonRows = useMemo(() => allAddonRows.filter((c) => c.type === type), [allAddonRows, type]);
  const rows = useMemo<RailRow[]>(() => [
    ...shelves.map((shelf, i) => ({ key: shelfKey(shelf).join("/"), render: (near: boolean) => <TvShelfRail shelf={shelf} enabled={near} exclude={shownAbove[i]} /> })),
    ...addonRows.map(addonRow),
  ], [shelves, shownAbove, addonRows]);
  return <TvBrowse rows={rows} />;
}

export function TvLibrary() {
  const { data: saved } = useLibrary(), { data: history } = useWatchHistory(), { data: downloads } = useDownloads();
  const watching = useMemo(() => new Map((history ?? []).map((p) => [p.metaId, p.videoId])), [history]);
  const playlists = usePlaylists(), { navigate } = useNavigation();
  const [view, setView] = useTvLibraryView(), lookUp = needsFacts(view);
  const savedEntries = useSavedEntries(lookUp), watchedEntries = useWatchedEntries(lookUp);
  const filters = useMemo(() => ({ ...view, query: "" }), [view]);
  const shownSaved = useMemo(() => savedEntries && arrangeLibrary(savedEntries, filters).items, [savedEntries, filters]);
  const shownHistory = useMemo(() => watchedEntries && arrangeLibrary(watchedEntries, filters).items, [watchedEntries, filters]);

  if (saved?.length === 0 && history?.length === 0 && playlists.length === 0 && !downloads?.length) {
    return <TvNote title="Library">Titles you save, watch or put in a playlist appear here.</TvNote>;
  }
  const rows: RailRow[] = [
    {
      key: "downloads",
      render: () => downloads?.length ? (
        <TvRail title="Downloads">
          {downloads.filter((d) => d.state === "done").map((d) => (
            <TvCard
              key={d.id} shape="landscape"
              item={{ id: d.metaId, type: d.type, name: d.name, poster: d.poster, background: d.thumbnail ?? d.background, logo: d.logo }}
              chip={[d.season != null && d.episode != null ? episodeCode(d.season, d.episode) : null, d.quality].filter(Boolean).join(" · ")}
              onOpen={() => navigate({ name: "player", type: d.type, metaId: d.metaId, videoId: d.id, stream: localStream(d) })}
            />
          ))}
          <button className="tv-card tv-card-more" data-shape="landscape" onClick={() => navigate({ name: "library-collection", view: "downloads" })}>
            <span className="tv-card-frame"><span className="tv-card-fallback">All Downloads</span></span>
          </button>
        </TvRail>
      ) : null,
    },
    { key: "arrange", render: () => (saved?.length || history?.length ? <TvArrangeRail view={view} onChange={setView} nothing={shownSaved?.length === 0 && shownHistory?.length === 0} /> : null) },
    { key: "saved", render: () => <TvItemsRail title="Saved" items={shownSaved} shape="poster" watching={watching} saved /> },
    { key: "watched", render: () => shownHistory?.length ? <TvRail title="Watched">{shownHistory.map((p) => <TvCard key={p.metaId} item={progressItem(p)} shape="landscape" progress={progressFraction(p)} entry={p} />)}</TvRail> : null },
    ...playlists.filter((p) => p.items.length).map((p) => ({
      key: `playlist/${p.id}`,
      render: () => <TvRail title={p.name}>{p.items.map((i) => <TvPlaylistCard key={i.id} item={i} />)}</TvRail>,
    })),
  ];
  return <TvBrowse rows={rows} layout="shelves" />;
}

function TvPlaylistCard({ item }: { item: PlaylistItem }) {
  return <TvCard item={usePlaylistItem(item) ?? { id: item.id, type: item.type, name: "" }} shape="poster" />;
}

export function TvSearch() {
  const active = usePageActive(), { navigate } = useNavigation(), recent = useRecentSearches(), suggestions = useTrendingPicks(18, true);
  const [text, setText] = useState(""), [forcedQuery, setForcedQuery] = useState<string | null>(null), [genre, setGenre] = useState<string | null>(null), [submits, setSubmits] = useState(0);
  const debounced = useDebouncedValue(text.trim(), 250), query = forcedQuery === text.trim() ? forcedQuery : debounced;
  const resultsRef = useRef<HTMLDivElement>(null), pendingFocus = useRef<string | null>(null);
  const focusResults = () => requestAnimationFrame(() => focusWhenReady(resultsRef.current));
  useBack(active && !!genre, () => { setGenre(null); focusResults(); });
  useEffect(() => { if (text) setGenre(null); }, [text]);

  const { data, isPlaceholderData, isError, refetch, hasQuery: searching, animeEnabled, anime, fromAddons, movies, series, people, genre: typedGenre } = useBasicSearch(query, { includeAddons: true });
  const ownRows: Record<SearchRow, ReactNode> = {
    movieGenre: typedGenre && <TvShelfRail key="movieGenre" shelf={genreShelf("movie", typedGenre)} enabled exclude={NO_IDS} />,
    seriesGenre: typedGenre && <TvShelfRail key="seriesGenre" shelf={genreShelf("series", typedGenre)} enabled exclude={NO_IDS} />,
    movies: <TvItemsRail key="movies" title="Movies" items={movies} shape="poster" />,
    series: <TvItemsRail key="series" title="Series" items={series} shape="poster" />,
    anime: animeEnabled && (anime.loading || !!anime.items?.length) && <TvAnimeRail key="anime" title={anime.title} items={anime.items} shape="poster" />,
  };
  const empty = searching && !isError && data && !isPlaceholderData && !movies!.length && !series!.length && !people.length && !anime.loading && !anime.items?.length && fromAddons.every((r) => r.failed || (r.items && !r.items.length));

  const runSearch = (raw: string) => {
    const q = raw.trim().slice(0, MAX_QUERY);
    if (q.length < searchMinLength(q)) return false;
    setText(q); setForcedQuery(q); addRecentSearch(q); pendingFocus.current = q; setSubmits((n) => n + 1);
    return true;
  };
  useEffect(() => {
    if (pendingFocus.current !== query || !data || isPlaceholderData) return;
    pendingFocus.current = null;
    if (data.movies.length || data.series.length || data.people?.length) focusWhenReady(resultsRef.current);
  }, [query, data, isPlaceholderData, submits]);

  const genreShelves: Shelf[] = genre ? [genreShelf("movie", genre), genreShelf("series", genre), genreShelf("movie", genre, "top_rated", "Top Rated"), genreShelf("series", genre, "top_rated", "Top Rated")] : [];
  return (
    <div className="tv-search">
      <aside className="tv-osk">
        <TvKeyboard text={text} onChange={setText} onSubmit={() => runSearch(text) && playSound("select")} placeholder="Search titles" active={active} max={MAX_QUERY} />
        {recent.length > 0 && (
          <section className="tv-recent" data-nav-scroll="center" data-nav-memory aria-label="Recent searches">
            <div className="tv-recent-head"><h2 className="tv-recent-title">Recent Searches</h2><button className="tv-recent-clear" onClick={clearRecentSearches}>Clear</button></div>
            {recent.map((r) => <button key={r} className="tv-recent-item" onClick={() => runSearch(r)}><Speed size={18} /><span>{r}</span></button>)}
          </section>
        )}
      </aside>
      <div className="tv-scroll tv-search-results" data-nav-scroll="start" data-nav-group ref={resultsRef} onClickCapture={(e) => searching && (e.target as HTMLElement).closest(".tv-card") && addRecentSearch(query)}>
        {!searching && genre && <><h1 className="tv-heading tv-genre-heading">{genre}</h1>{genreShelves.map((s) => <TvShelfRail key={shelfKey(s).join("/")} shelf={s} enabled exclude={NO_IDS} />)}</>}
        {!searching && !genre && (
          <>
            <TvRail title="Browse by Genre">
              {TV_SEARCH_GENRES.map((g) => <button key={g} className="tv-card tv-genre" data-shape="genre" onClick={() => { setGenre(g); focusResults(); }}><span className="tv-card-frame"><span className="tv-genre-name">{g}</span></span></button>)}
            </TvRail>
            <TvItemsRail title="Popular Searches" items={suggestions} shape="poster" />
          </>
        )}
        {searching && !data && !isError && <TvItemsRail title="Results" items={undefined} shape="poster" />}
        {searching && isError && <EmptyState variant="tv" action={{ label: "Try Again", onClick: () => void refetch() }}>Couldn't load search results.</EmptyState>}
        {searching && data && (
          <>
            {searchRows(typedGenre, !!anime.genre).map((row) => ownRows[row])}
            {people.length > 0 && (
              <TvRail title="People">
                {people.map((p) => (
                  <button key={p.id} className="tv-card" data-shape="poster" onClick={() => navigate({ name: "person", id: p.id, title: p.name })}>
                    <span className="tv-card-frame">{p.photo ? <Img src={p.photo} alt="" /> : <span className="tv-card-fallback">{initialsOf(p.name)}</span>}</span>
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
