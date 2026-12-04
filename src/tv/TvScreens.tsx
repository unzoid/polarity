import { memo, useCallback, useEffect, useMemo, useRef, useState, type ReactNode, type RefObject } from "react";
import { Speed } from "../components/icons";
import {
  addRecentSearch,
  appendQueryToken,
  clearRecentSearches,
  clearSearchPivot,
  formatHitReasons,
  formatHitSubtitle,
  genreOf,
  searchMinLength,
  searchRows,
  TV_QUICK_CHIPS,
  useRecentSearches,
  useSearchPivot,
  useUnifiedSearch,
  VIBE_PROMPTS,
  type SearchRow,
} from "../lib/catalog";
import { playSound } from "./sounds";
import { useContinueWatching, useLibrary, useWatchHistory } from "../lib/net";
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
import { localStream, type Download, type PlaylistItem, useDownloads, usePlaylists } from "../lib/library";
import { arrangeLibrary, needsFacts, useSavedEntries, useWatchedEntries } from "../lib/library";
import { TvArrangeRail, useTvLibraryView } from "./TvLibraryArrange";
import { episodeCode } from "../lib/format";
import { useNavigation } from "../lib/router";
import { TvBrowse, TvCard, TvContinueRail, TvItemsRail, TvRail, TvShelfRail, type RailRow } from "./TvRails";
import { TvKeyboard } from "./TvKeyboard";
import { TvAnimeRail } from "./TvAnime";
import { usePref } from "../lib/settings";
import { Img } from "../components/Img";
import { EmptyState } from "../components/ui/EmptyState";
import { initialsOf } from "../screens/Person";

const NO_TITLES: MetaPreview[] = [];

function sameSet(a: Set<string>, b: Set<string>) {
  if (a === b) return true;
  if (a.size !== b.size) return false;
  for (const id of a) if (!b.has(id)) return false;
  return true;
}

/**
 * Preserves `RailRow` object identity for every shelf whose `shelf` and effective `exclude` set
 * have unchanged contents — so loading shelf #10 never re-renders shelves #0..#9 via `memo(BrowseRow)`.
 */
function useStableShelfRows(shelves: Shelf[], shownAbove: Set<string>[], watched?: Set<string>) {
  const cache = useRef(new Map<string, { shelf: Shelf; exclude: Set<string>; row: RailRow }>());
  return useMemo<RailRow[]>(() => {
    const nextCache = new Map<string, { shelf: Shelf; exclude: Set<string>; row: RailRow }>();
    const out = shelves.map((shelf, i) => {
      const key = shelfKey(shelf).join("/");
      const rawExclude = shelf.kind === "because" && watched ? new Set([...shownAbove[i], ...watched]) : shownAbove[i];
      const prev = cache.current.get(key);
      if (prev && prev.shelf === shelf && sameSet(prev.exclude, rawExclude)) {
        nextCache.set(key, prev);
        return prev.row;
      }
      const row: RailRow = {
        key,
        render: (near: boolean) => <TvShelfRail shelf={shelf} enabled={near} exclude={rawExclude} />,
      };
      nextCache.set(key, { shelf, exclude: rawExclude, row });
      return row;
    });
    cache.current = nextCache;
    return out;
  }, [shelves, shownAbove, watched]);
}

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
  const shelfRows = useStableShelfRows(shelves, shownAbove, watched);
  const rows = useMemo<RailRow[]>(
    () => [continueRow, trendingRow, ...addonRailRows, ...shelfRows],
    [continueRow, trendingRow, addonRailRows, shelfRows],
  );
  return <TvBrowse rows={rows} />;
}

/** An add-on's catalog as a rail; a failing, slow or empty one leaves itself out. */
const TvAddonRail = memo(function TvAddonRail({ catalog, enabled }: { catalog: AddonCatalog; enabled: boolean }) {
  const { data: found, isError } = useAddonCatalogRow(catalog, enabled);
  const data = useBrowseVisible(found);
  if (isError) return null;
  return <TvItemsRail title={catalogTitle(catalog)} items={data} shape="poster" />;
});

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
  const shelfRows = useStableShelfRows(shelves, shownAbove);
  const addonRailRows = useMemo<RailRow[]>(
    () => addonRows.map((c) => ({ key: `addon:${catalogKey(c)}`, render: (near: boolean) => <TvAddonRail catalog={c} enabled={near} /> })),
    [addonRows],
  );
  const rows = useMemo<RailRow[]>(() => [...shelfRows, ...addonRailRows], [shelfRows, addonRailRows]);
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
  const ready = useMemo(() => (downloads ?? []).filter((d) => d.state === "done"), [downloads]);
  const hasDownloads = !!downloads?.length;
  // Type, status and sort for Saved and Watched; titles are looked up only when the view needs it.
  const [view, setView] = useTvLibraryView();
  const lookUp = needsFacts(view);
  const savedEntries = useSavedEntries(lookUp);
  const watchedEntries = useWatchedEntries(lookUp);
  const filters = useMemo(() => ({ ...view, query: "" }), [view]);
  const shownSaved = useMemo(() => savedEntries && arrangeLibrary(savedEntries, filters).items, [savedEntries, filters]);
  const shownHistory = useMemo(() => watchedEntries && arrangeLibrary(watchedEntries, filters).items, [watchedEntries, filters]);
  const hasAnySavedOrHistory = !!(saved?.length || history?.length);
  const arrangeNothing = shownSaved?.length === 0 && shownHistory?.length === 0;

  const downloadsRow = useMemo<RailRow>(
    () => ({
      key: "downloads",
      render: () =>
        hasDownloads ? (
          <TvRail title="Downloads">
            {ready.map((d) => (
              <TvLibraryDownloadCard key={d.id} download={d} />
            ))}
            {/* The whole page: what's still coming down, every title, the deletes (#15). */}
            <button className="tv-card tv-card-more" data-shape="landscape" onClick={() => navigate({ name: "library-collection", view: "downloads" })}>
              <span className="tv-card-frame">
                <span className="tv-card-fallback">All Downloads</span>
              </span>
            </button>
          </TvRail>
        ) : null,
    }),
    [hasDownloads, ready, navigate],
  );

  const arrangeRow = useMemo<RailRow>(
    () => ({
      key: "arrange",
      render: () => (hasAnySavedOrHistory ? <TvArrangeRail view={view} onChange={setView} nothing={arrangeNothing} /> : null),
    }),
    [hasAnySavedOrHistory, view, setView, arrangeNothing],
  );

  const savedRow = useMemo<RailRow>(
    () => ({ key: "saved", render: () => <TvItemsRail title="Saved" items={shownSaved} shape="poster" watching={watching} saved /> }),
    [shownSaved, watching],
  );

  const watchedRow = useMemo<RailRow>(
    () => ({
      key: "watched",
      render: () =>
        shownHistory?.length ? (
          <TvRail title="Watched">
            {shownHistory.map((p) => (
              <TvWatchedCard key={p.metaId} progress={p} />
            ))}
          </TvRail>
        ) : null,
    }),
    [shownHistory],
  );

  const playlistRows = useMemo<RailRow[]>(
    () =>
      playlists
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
    [playlists],
  );

  const rows = useMemo<RailRow[]>(
    () => [downloadsRow, arrangeRow, savedRow, watchedRow, ...playlistRows],
    [downloadsRow, arrangeRow, savedRow, watchedRow, playlistRows],
  );

  if (saved?.length === 0 && history?.length === 0 && playlists.length === 0 && !downloads?.length) {
    return (
      <div className="tv-note">
        <h1 className="tv-heading">Library</h1>
        <EmptyState variant="tv">Titles you save, watch or put in a playlist appear here.</EmptyState>
      </div>
    );
  }

  return <TvBrowse rows={rows} layout="shelves" />;
}

const TvLibraryDownloadCard = memo(function TvLibraryDownloadCard({ download: d }: { download: Download }) {
  const { navigate } = useNavigation();
  const item = useMemo<MetaPreview>(
    () => ({ id: d.metaId, type: d.type, name: d.name, poster: d.poster, background: d.thumbnail ?? d.background, logo: d.logo }),
    [d.metaId, d.type, d.name, d.poster, d.thumbnail, d.background, d.logo],
  );
  const chip = [d.season != null && d.episode != null ? episodeCode(d.season, d.episode) : null, d.quality].filter(Boolean).join(" · ");
  const onOpen = useCallback(
    () => navigate({ name: "player", type: d.type, metaId: d.metaId, videoId: d.id, stream: localStream(d) }),
    [navigate, d],
  );
  return <TvCard item={item} shape="landscape" chip={chip} onOpen={onOpen} />;
});

const TvWatchedCard = memo(function TvWatchedCard({ progress: p }: { progress: import("../lib/types").Progress }) {
  const item = useMemo(() => progressItem(p), [p]);
  return <TvCard item={item} shape="landscape" progress={progressFraction(p)} entry={p} />;
});

const TvPlaylistCard = memo(function TvPlaylistCard({ item }: { item: PlaylistItem }) {
  const shown = usePlaylistItem(item);
  const fallback = useMemo<MetaPreview>(() => ({ id: item.id, type: item.type, name: "" }), [item.id, item.type]);
  return <TvCard item={shown ?? fallback} shape="poster" />;
});

const MAX_QUERY = 120;

/**
 * Search, controller-first: an on-screen keyboard + quick vibe/constraint chips on the left,
 * instant Smart Search v2 results on the right as you type.
 */
export function TvSearch() {
  const active = usePageActive();
  const [text, setText] = useState("");
  const pivot = useSearchPivot();
  // A genre picked from "Browse by Genre" fills the results; Back (or typing) returns to the list.
  const [genre, setGenre] = useState<string | null>(null);
  const resultsRef = useRef<HTMLDivElement>(null);
  const cancelFocus = useRef<(() => void) | undefined>(undefined);
  useEffect(() => () => cancelFocus.current?.(), []);

  const focusResults = useCallback(() => {
    cancelFocus.current?.();
    const raf = requestAnimationFrame(() => {
      cancelFocus.current = focusWhenReady(resultsRef.current);
    });
    cancelFocus.current = () => cancelAnimationFrame(raf);
  }, []);

  const openGenre = useCallback(
    (g: string) => {
      setGenre(g);
      focusResults();
    },
    [focusResults],
  );

  const clearGenre = useCallback(() => setGenre(null), []);

  useBack(active && !!genre, () => {
    setGenre(null);
    focusResults();
  });

  // Enter (or a recent/vibe search): search now, and go to the first result once it's in.
  const pendingFocus = useRef<string | null>(null);
  const [submits, setSubmits] = useState(0);
  const onSubmitQuery = useCallback((q: string) => {
    setText(q);
    addRecentSearch(q);
    pendingFocus.current = q;
    setSubmits((n) => n + 1);
  }, []);

  const onApplyToken = useCallback((token: string) => {
    setGenre(null);
    setText((prev) => appendQueryToken(prev, token).slice(0, MAX_QUERY));
    playSound("select");
  }, []);

  return (
    <div className="tv-search">
      <TvSearchInputPane
        active={active}
        text={text}
        onChangeText={(next) => {
          setText(next);
          if (next) clearGenre();
        }}
        onSubmitQuery={onSubmitQuery}
        onApplyToken={onApplyToken}
      />
      <TvSearchResultsPane
        text={text}
        pivot={pivot}
        genre={genre}
        submits={submits}
        pendingFocus={pendingFocus}
        resultsRef={resultsRef}
        onOpenGenre={openGenre}
        onPickQuery={(q) => {
          clearSearchPivot();
          setGenre(null);
          onSubmitQuery(q);
        }}
      />
    </div>
  );
}

/** Isolated input pane: OSK + quick vibe/constraint chips + recent searches. */
function TvSearchInputPane({
  active,
  text,
  onChangeText,
  onSubmitQuery,
  onApplyToken,
}: {
  active: boolean;
  text: string;
  onChangeText: (next: string) => void;
  onSubmitQuery: (q: string) => void;
  onApplyToken: (token: string) => void;
}) {
  const recent = useRecentSearches();
  const animeEnabled = usePref("animeEnabled");
  const quickChips = useMemo(
    () => (animeEnabled ? TV_QUICK_CHIPS : TV_QUICK_CHIPS.filter((c) => c.token !== "anime")),
    [animeEnabled],
  );

  const runSearch = useCallback(
    (q: string) => {
      q = q.trim().slice(0, MAX_QUERY);
      if (q.length < searchMinLength(q)) return false;
      onSubmitQuery(q);
      return true;
    },
    [onSubmitQuery],
  );

  const textRef = useRef(text);
  textRef.current = text;
  const handleSubmit = useCallback(() => {
    if (runSearch(textRef.current)) playSound("select");
  }, [runSearch]);

  return (
    <aside className="tv-osk">
      <TvKeyboard
        text={text}
        onChange={onChangeText}
        onSubmit={handleSubmit}
        placeholder="Titles, vibes, or describe a plot"
        active={active}
        max={MAX_QUERY}
      />
      <section className="tv-quick-chips" aria-label="Quick search modifiers">
        {quickChips.map((chip) => (
          <button key={chip.token} type="button" className="tv-quick-chip" onClick={() => onApplyToken(chip.token)}>
            + {chip.label}
          </button>
        ))}
      </section>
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
  );
}

const TvSearchResultsPane = memo(function TvSearchResultsPane({
  text,
  pivot,
  genre,
  submits,
  pendingFocus,
  resultsRef,
  onOpenGenre,
  onPickQuery,
}: {
  text: string;
  pivot: ReturnType<typeof useSearchPivot>;
  genre: string | null;
  submits: number;
  pendingFocus: RefObject<string | null>;
  resultsRef: RefObject<HTMLDivElement | null>;
  onOpenGenre: (g: string) => void;
  onPickQuery: (q: string) => void;
}) {
  const { navigate } = useNavigation();
  const animeEnabled = usePref("animeEnabled");
  const search = useUnifiedSearch({ text, pivot });
  const {
    query,
    hasQuery: searching,
    isSemanticMode,
    ready,
    isError,
    refetch,
    signals,
    dismissSignal,
    relaxations,
    applyRelaxation,
    correctedTitle,
    unifiedTop,
    movies,
    series,
    animeItems,
    people,
    neighbors,
    neighborsTitle,
    allowAnime,
    animeLoading,
  } = search;

  const trending = useTrending();
  const suggestions = useMemo(
    () => (trending.series && trending.movies ? trendingPicks(trending.series, trending.movies, [], 18) : undefined),
    [trending.series, trending.movies],
  );
  const vibePrompts = useMemo(
    () => (animeEnabled ? VIBE_PROMPTS : VIBE_PROMPTS.filter((p) => !p.includes("anime"))),
    [animeEnabled],
  );

  const fromAddons = useAddonSearches(searching && !isSemanticMode ? query : "");
  const addonsQuiet = fromAddons.every((r) => r.failed || (r.items && !r.items.length));
  const typedGenre = searching && !isSemanticMode ? genreOf(query) : undefined;
  const movieGenreShelf = useMemo(() => (typedGenre ? genreShelf("movie", typedGenre) : undefined), [typedGenre]);
  const seriesGenreShelf = useMemo(() => (typedGenre ? genreShelf("series", typedGenre) : undefined), [typedGenre]);

  const moviePreviews = useMemo(() => movies.filter((e) => e.kind === "meta").map((e) => e.item), [movies]);
  const seriesPreviews = useMemo(() => series.filter((e) => e.kind === "meta").map((e) => e.item), [series]);
  const animeOnly = useMemo(() => animeItems.filter((e) => e.kind === "anime").map((e) => e.anime), [animeItems]);

  const ownRows: Record<SearchRow, ReactNode> = {
    movieGenre: movieGenreShelf && <TvShelfRail key="movieGenre" shelf={movieGenreShelf} enabled exclude={NO_IDS} />,
    seriesGenre: seriesGenreShelf && <TvShelfRail key="seriesGenre" shelf={seriesGenreShelf} enabled exclude={NO_IDS} />,
    movies: moviePreviews.length > 0 && <TvItemsRail key="movies" title="Movies" items={moviePreviews} shape="poster" />,
    series: seriesPreviews.length > 0 && <TvItemsRail key="series" title="Series" items={seriesPreviews} shape="poster" />,
    anime: allowAnime && (animeLoading || animeOnly.length > 0) && <TvAnimeRail key="anime" title="Anime" items={animeOnly} shape="poster" />,
  };

  const empty = searching && ready && !isError && !unifiedTop.length && !people.length && !animeLoading && addonsQuiet;

  useEffect(() => {
    if (pendingFocus.current !== query || !ready) return;
    pendingFocus.current = null;
    if (unifiedTop.length || people.length) return focusWhenReady(resultsRef.current);
  }, [query, ready, unifiedTop.length, people.length, submits, pendingFocus, resultsRef]);

  return (
    <div
      className="tv-scroll tv-search-results"
      data-nav-scroll="start"
      data-nav-group
      ref={resultsRef}
      onClickCapture={(e) => searching && query && (e.target as HTMLElement).closest(".tv-card") && addRecentSearch(query)}
    >
      {!searching && genre && <TvGenreResults genre={genre} />}
      {!searching && !genre && (
        <>
          <TvRail title="Try Searching by Vibe">
            {vibePrompts.map((prompt) => (
              <button key={prompt} type="button" className="tv-card tv-vibe-card" onClick={() => onPickQuery(prompt)}>
                <span className="tv-vibe-card-text">{prompt}</span>
              </button>
            ))}
          </TvRail>
          <TvRail title="Browse by Genre">
            {SEARCH_GENRES.map((g) => (
              <button key={g} className="tv-card tv-genre" data-shape="genre" onClick={() => onOpenGenre(g)}>
                <span className="tv-card-frame">
                  <span className="tv-genre-name">{g}</span>
                </span>
              </button>
            ))}
          </TvRail>
          <TvItemsRail title="Popular Searches" items={suggestions} shape="poster" />
        </>
      )}
      {searching && correctedTitle && (
        <div className="tv-search-banner">
          <span>Showing results for </span>
          <button type="button" className="tv-signal-chip" onClick={() => onPickQuery(correctedTitle)}>
            {correctedTitle}
          </button>
        </div>
      )}
      {searching && (signals.length > 0 || !!pivot) && (
        <div className="tv-search-signals" role="group" aria-label="Detected search filters">
          {pivot && !signals.some((s) => s.kind === "pivot") && (
            <button type="button" className="tv-signal-chip" data-kind="pivot" onClick={() => clearSearchPivot()}>
              Like: {pivot.anchorTitle ?? "Title"} ×
            </button>
          )}
          {signals.map((sig) =>
            sig.removable ? (
              <button
                key={sig.id}
                type="button"
                className="tv-signal-chip"
                data-kind={sig.kind}
                onClick={() => dismissSignal(sig.id)}
              >
                {sig.label} ×
              </button>
            ) : (
              <span key={sig.id} className="tv-signal-chip" data-kind={sig.kind}>
                {sig.label}
              </span>
            ),
          )}
        </div>
      )}
      {searching && !ready && !isError && <TvItemsRail title="Top Results" items={undefined} shape="poster" />}
      {searching && isError && (
        <EmptyState variant="tv" action={{ label: "Try Again", onClick: refetch }}>
          Couldn't load search results.
        </EmptyState>
      )}
      {searching && ready && !empty && (
        <>
          {isSemanticMode && unifiedTop.length > 0 ? (
            <TvRail title={pivot?.anchorTitle ? `Similar to ${pivot.anchorTitle}` : "Top Results"}>
              {unifiedTop.map((entry) => {
                const item = entry.kind === "anime" ? { id: entry.anime.id, type: entry.anime.type, name: entry.anime.name, poster: entry.anime.poster, background: entry.anime.background } : entry.item;
                const reasons = entry.hit ? formatHitReasons(entry.hit, 2) : [];
                const sub = entry.hit ? formatHitSubtitle(entry.hit, entry.hydrated) : "";
                const chip = reasons.length ? reasons.join(" · ") : sub || undefined;
                return <TvCard key={entry.id} item={item} shape="poster" chip={chip} />;
              })}
            </TvRail>
          ) : (
            searchRows(typedGenre, false).map((row) => ownRows[row])
          )}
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
          {neighbors.length > 0 && neighborsTitle && (
            <TvRail title={neighborsTitle}>
              {neighbors.map((entry) => {
                const item = entry.kind === "anime" ? { id: entry.anime.id, type: entry.anime.type, name: entry.anime.name, poster: entry.anime.poster, background: entry.anime.background } : entry.item;
                const reasons = entry.hit ? formatHitReasons(entry.hit, 2) : [];
                return <TvCard key={`nb:${entry.id}`} item={item} shape="poster" chip={reasons.length ? reasons.join(" · ") : undefined} />;
              })}
            </TvRail>
          )}
          {!isSemanticMode &&
            fromAddons.map((r) => !r.failed && <TvItemsRail key={catalogKey(r.catalog)} title={catalogTitle(r.catalog)} items={r.items} shape="poster" />)}
        </>
      )}
      {empty && (
        <div className="tv-search-empty">
          <EmptyState variant="tv">Nothing found for “{query || pivot?.anchorTitle}”.</EmptyState>
          {relaxations.length > 0 && (
            <div className="tv-search-signals">
              {relaxations.map((rel) => (
                <button key={rel.dropSignalId} type="button" className="tv-signal-chip" onClick={() => applyRelaxation(rel.dropSignalId)}>
                  {rel.label}
                </button>
              ))}
            </div>
          )}
        </div>
      )}
    </div>
  );
});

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

const TvGenreResults = memo(function TvGenreResults({ genre }: { genre: string }) {
  const shelves = useMemo<Shelf[]>(
    () => [
      { kind: "catalog", type: "movie", id: "popular", genre, title: `Popular ${genre} Movies`, shape: "poster" },
      { kind: "catalog", type: "series", id: "popular", genre, title: `Popular ${genre} Series`, shape: "poster" },
      { kind: "catalog", type: "movie", id: "top_rated", genre, title: `Top Rated ${genre} Movies`, shape: "poster" },
      { kind: "catalog", type: "series", id: "top_rated", genre, title: `Top Rated ${genre} Series`, shape: "poster" },
    ],
    [genre],
  );
  return (
    <>
      <h1 className="tv-heading tv-genre-heading">{genre}</h1>
      {shelves.map((s) => (
        <TvShelfRail key={shelfKey(s).join("/")} shelf={s} enabled exclude={NO_IDS} />
      ))}
    </>
  );
});
const NO_IDS = new Set<string>();

