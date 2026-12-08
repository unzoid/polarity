import { memo, useCallback, useEffect, useMemo, useRef, useState, type ReactNode, type RefObject } from "react";
import { Speed } from "../components/icons";
import { Img } from "../components/Img";
import { usePlaylistItem } from "../components/Playlists";
import { useTrendingPicks } from "../components/shared/browseSearch";
import { EmptyState } from "../components/ui/EmptyState";
import {
  addRecentSearch,
  appendQueryToken,
  catalogKey,
  catalogLabelFor,
  catalogTitle,
  clearRecentSearches,
  clearSearchPivot,
  formatHitReasons,
  formatHitSubtitle,
  GENRES,
  genreLabel,
  genreOf,
  genreShelfTitle,
  progressFraction,
  progressItem,
  searchMinLength,
  searchRows,
  shelfKey,
  todaysShelves,
  tvQuickChips,
  useAddonCatalogRow,
  useAddonSearches,
  useBrowseVisible,
  useHomeCatalogs,
  useRecentSearches,
  useSearchPivot,
  useSeeds,
  useShownAbove,
  useTasteProfile,
  useUnifiedSearch,
  VIBE_PROMPTS,
  type AddonCatalog,
  type SearchRow,
  type Shape,
  type Shelf,
} from "../lib/catalog";
import { episodeCode } from "../lib/format";
import { t, useT, type TranslateFn } from "../lib/i18n";
import { arrangeLibrary, localStream, needsFacts, useDownloads, usePlaylists, useSavedEntries, useWatchedEntries, type Download, type PlaylistItem } from "../lib/library";
import { useLibrary, useWatchHistory } from "../lib/net";
import { useNavigation } from "../lib/router";
import { usePref } from "../lib/settings";
import type { ContentType, MetaPreview, Progress } from "../lib/types";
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

const NO_TITLES: MetaPreview[] = [], NO_IDS = new Set<string>(), MAX_QUERY = 120;
const TV_SEARCH_GENRES = ["Action", "Comedy", "Drama", "Sci-Fi", "Thriller", "Horror", "Crime", "Animation", "Romance", "Fantasy", "Mystery", "Adventure", "Family", "Documentary"];

export function TvNote({ title, children }: { title: string; children: ReactNode }) {
  return <div className="tv-note"><h1 className="tv-heading">{title}</h1><EmptyState variant="tv">{children}</EmptyState></div>;
}

const addonRow = (c: AddonCatalog): RailRow => ({ key: `addon:${catalogKey(c)}`, render: (near) => <TvAddonRail catalog={c} enabled={near} /> });
const genreShelf = (type: ContentType, genre: string, id: "popular" | "top_rated" = "popular", translate: TranslateFn = t): Shelf => {
  const label = genreLabel(genre, translate);
  const title =
    id === "top_rated"
      ? type === "movie"
        ? translate("browse.shelf.topRatedGenreMovies", { genre: label })
        : translate("browse.shelf.topRatedGenreSeries", { genre: label })
      : type === "movie"
        ? translate("browse.shelf.popularGenreMovies", { genre: label })
        : translate("browse.shelf.popularGenreSeries", { genre: label });
  return { kind: "catalog", type, id, genre, title, shape: "poster" };
};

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
export function TvHome() {
  const translate = useT();
  const seeds = useSeeds(), taste = useTasteProfile(), watched = useWatchedIds(), addonRows = useHomeCatalogs();
  const shelves = useMemo(() => todaysShelves(seeds, taste, translate), [seeds, taste, translate]);
  const picks = useBrowseVisible(useTrendingPicks(20, true));
  const shownAbove = useShownAbove(shelves, picks ?? NO_TITLES);
  const continueRow = useMemo<RailRow>(() => ({ key: "continue", render: () => <TvContinueRail /> }), []);
  const trendingRow = useMemo<RailRow>(
    () => ({ key: "trending", render: () => <TvItemsRail title={translate("browse.shelf.trendingNow")} items={picks} shape="poster" /> }),
    [picks, translate],
  );
  const addonRailRows = useMemo<RailRow[]>(() => addonRows.map(addonRow), [addonRows]);
  const shelfRows = useStableShelfRows(shelves, shownAbove, watched);
  const rows = useMemo<RailRow[]>(
    () => [continueRow, trendingRow, ...addonRailRows, ...shelfRows],
    [continueRow, trendingRow, addonRailRows, shelfRows],
  );
  return <TvBrowse rows={rows} />;
}

const TvAddonRail = memo(function TvAddonRail({ catalog, enabled }: { catalog: AddonCatalog; enabled: boolean }) {
  const { data: found, isError } = useAddonCatalogRow(catalog, enabled);
  const data = useBrowseVisible(found);
  return isError ? null : <TvItemsRail title={catalogTitle(catalog)} items={data} shape="poster" />;
});

export function TvDiscover({ type, catalog: initialCatalog, genre: initialGenre }: { type: ContentType; catalog?: string; genre?: string }) {
  const translate = useT();
  const shelves = useMemo<Shelf[]>(() => {
    const noun = type === "movie" ? translate("nav.movies") : translate("nav.series");
    const shapeAt = (i: number): Shape => (i % 3 === 0 ? "landscape" : "poster");
    const all: Shelf[] = [
      ...CATALOGS.map((c, i): Shelf => ({
        kind: "catalog",
        type,
        id: c.id,
        title: translate("browse.discover.listOfKind", { list: catalogLabelFor(c.id, translate), kind: noun }),
        shape: shapeAt(i),
      })),
      ...GENRES.filter((g) => g.type === type).map((g, i): Shelf => ({
        kind: "catalog",
        type,
        id: "popular",
        genre: g.genre,
        title: genreShelfTitle(type, g.genre, translate),
        shape: shapeAt(i + 1),
      })),
    ];
    if (!initialCatalog && !initialGenre) return all;
    const match = all.findIndex((s) => s.kind === "catalog" && (initialGenre ? s.genre === initialGenre : s.id === initialCatalog && !s.genre));
    if (match > 0) return [all[match]!, ...all.slice(0, match), ...all.slice(match + 1)];
    return match < 0 && initialGenre
      ? [{ kind: "catalog", type, id: initialCatalog || "popular", genre: initialGenre, title: translate("browse.discover.genreOfKind", { genre: genreLabel(initialGenre, translate), kind: noun }), shape: "landscape" }, ...all]
      : all;
  }, [type, initialCatalog, initialGenre, translate]);
  const shownAbove = useShownAbove(shelves, NO_TITLES);
  const allAddonRows = useHomeCatalogs();
  const addonRows = useMemo(() => allAddonRows.filter((c) => c.type === type), [allAddonRows, type]);
  const shelfRows = useStableShelfRows(shelves, shownAbove);
  const addonRailRows = useMemo<RailRow[]>(() => addonRows.map(addonRow), [addonRows]);
  const rows = useMemo<RailRow[]>(() => [...shelfRows, ...addonRailRows], [shelfRows, addonRailRows]);
  return <TvBrowse rows={rows} />;
}

export function TvLibrary() {
  const translate = useT();
  const { data: saved } = useLibrary(), { data: history } = useWatchHistory(), { data: downloads } = useDownloads();
  const watching = useMemo(() => new Map((history ?? []).map((p) => [p.metaId, p.videoId])), [history]);
  const playlists = usePlaylists(), { navigate } = useNavigation();
  // Only what's here to watch: a download still coming down can't play yet.
  const ready = useMemo(() => (downloads ?? []).filter((d) => d.state === "done"), [downloads]);
  const hasDownloads = !!downloads?.length;
  const [view, setView] = useTvLibraryView(), lookUp = needsFacts(view);
  const savedEntries = useSavedEntries(lookUp), watchedEntries = useWatchedEntries(lookUp);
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
          <TvRail title={translate("library.downloads")}>
            {ready.slice(0, 12).map((d) => (
              <TvLibraryDownloadCard key={d.id} download={d} />
            ))}
            {/* The whole page: what's still coming down, every title, the deletes (#15). */}
            <button className="tv-card tv-card-more" data-shape="landscape" onClick={() => navigate({ name: "library-collection", view: "downloads" })}>
              <span className="tv-card-frame">
                <span className="tv-card-fallback">{translate("browse.tv.allDownloads")}</span>
              </span>
            </button>
          </TvRail>
        ) : null,
    }),
    [hasDownloads, ready, navigate, translate],
  );

  const arrangeRow = useMemo<RailRow>(
    () => ({
      key: "arrange",
      render: () => (hasAnySavedOrHistory ? <TvArrangeRail view={view} onChange={setView} nothing={arrangeNothing} /> : null),
    }),
    [hasAnySavedOrHistory, view, setView, arrangeNothing],
  );

  const savedRow = useMemo<RailRow>(
    () => ({ key: "saved", render: () => <TvItemsRail title={translate("browse.tv.saved")} items={shownSaved} shape="poster" watching={watching} saved /> }),
    [shownSaved, watching, translate],
  );

  const watchedRow = useMemo<RailRow>(
    () => ({
      key: "watched",
      render: () =>
        shownHistory?.length ? (
          <TvRail title={translate("detail.episode.watched")}>
            {shownHistory.map((p) => (
              <TvWatchedCard key={p.metaId} progress={p} />
            ))}
          </TvRail>
        ) : null,
    }),
    [shownHistory, translate],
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

  if (saved?.length === 0 && history?.length === 0 && playlistRows.length === 0 && !downloads?.length) {
    return <TvNote title={translate("library.title")}>{translate("browse.tv.emptyLibrary")}</TvNote>;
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

const TvWatchedCard = memo(function TvWatchedCard({ progress: p }: { progress: Progress }) {
  const item = useMemo(() => progressItem(p), [p]);
  return <TvCard item={item} shape="landscape" progress={progressFraction(p)} entry={p} />;
});

const TvPlaylistCard = memo(function TvPlaylistCard({ item }: { item: PlaylistItem }) {
  const shown = usePlaylistItem(item);
  const fallback = useMemo<MetaPreview>(() => ({ id: item.id, type: item.type, name: "" }), [item.id, item.type]);
  return <TvCard item={shown ?? fallback} shape="poster" />;
});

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
  useEffect(
    () => () => {
      cancelFocus.current?.();
      clearSearchPivot();
    },
    [],
  );

  const focusResults = useCallback(() => {
    cancelFocus.current?.();
    const raf = requestAnimationFrame(() => {
      cancelFocus.current = focusWhenReady(resultsRef.current);
    });
    cancelFocus.current = () => cancelAnimationFrame(raf);
  }, []);

  const openGenre = useCallback(
    (g: string) => {
      clearSearchPivot();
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

  useBack(active && !genre && !!pivot, () => {
    clearSearchPivot();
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
        pivotTitle={pivot?.anchorTitle ?? undefined}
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
        onSetText={setText}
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
  pivotTitle,
  onChangeText,
  onSubmitQuery,
  onApplyToken,
}: {
  active: boolean;
  text: string;
  pivotTitle?: string;
  onChangeText: (next: string) => void;
  onSubmitQuery: (q: string) => void;
  onApplyToken: (token: string) => void;
}) {
  const translate = useT();
  const recent = useRecentSearches();
  const animeEnabled = usePref("animeEnabled");
  const quickChips = useMemo(() => {
    const chips = tvQuickChips(translate);
    return animeEnabled ? chips : chips.filter((c) => c.token !== "anime");
  }, [animeEnabled, translate]);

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
        placeholder={pivotTitle ? translate("browse.search.placeholderRefineShort", { title: pivotTitle }) : translate("browse.search.placeholderVibeTv")}
        active={active}
        max={MAX_QUERY}
      />
      <section className="tv-quick-chips" aria-label={translate("browse.search.quickModifiers")}>
        {quickChips.map((chip) => (
          <button key={chip.token} type="button" className="tv-quick-chip" onClick={() => onApplyToken(chip.token)}>
            + {chip.label}
          </button>
        ))}
      </section>
      {recent.length > 0 && (
        <section className="tv-recent" data-nav-scroll="center" data-nav-memory aria-label={translate("browse.recentSearches")}>
          <div className="tv-recent-head">
            <h2 className="tv-recent-title">{translate("browse.search.recentSearchesHeading")}</h2>
            <button className="tv-recent-clear" onClick={clearRecentSearches}>
              {translate("common.clear")}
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
  onSetText,
  onPickQuery,
}: {
  text: string;
  pivot: ReturnType<typeof useSearchPivot>;
  genre: string | null;
  submits: number;
  pendingFocus: RefObject<string | null>;
  resultsRef: RefObject<HTMLDivElement | null>;
  onOpenGenre: (g: string) => void;
  onSetText: (next: string) => void;
  onPickQuery: (q: string) => void;
}) {
  const translate = useT();
  const { navigate } = useNavigation();
  const animeEnabled = usePref("animeEnabled");
  const search = useUnifiedSearch({ text, pivot, onSetText });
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
    disambiguation,
    applyDisambiguation,
    unifiedTop,
    movies,
    series,
    animeItems,
    people,
    neighbors,
    neighborsTitle,
    allowAnime,
    animeLoading,
    animeTitle,
    animeGenre,
    liveFetching,
    hasViewingLimit,
  } = search;

  const suggestions = useTrendingPicks(18, true);
  const vibePrompts = useMemo(
    () => (animeEnabled ? VIBE_PROMPTS : VIBE_PROMPTS.filter((p) => !p.includes("anime"))),
    [animeEnabled],
  );

  const fromAddons = useAddonSearches(searching && !isSemanticMode ? query : "");
  const addonsQuiet = fromAddons.every((r) => r.failed || (r.items && !r.items.length));
  const typedGenre = searching && !isSemanticMode ? genreOf(query) : undefined;
  const movieGenreShelf = useMemo(() => (typedGenre ? genreShelf("movie", typedGenre, "popular", translate) : undefined), [typedGenre, translate]);
  const seriesGenreShelf = useMemo(() => (typedGenre ? genreShelf("series", typedGenre, "popular", translate) : undefined), [typedGenre, translate]);

  const moviePreviews = useMemo(() => movies.filter((e) => e.kind === "meta").map((e) => e.item), [movies]);
  const seriesPreviews = useMemo(() => series.filter((e) => e.kind === "meta").map((e) => e.item), [series]);
  const animeOnly = useMemo(() => animeItems.filter((e) => e.kind === "anime").map((e) => e.anime), [animeItems]);

  const ownRows: Record<SearchRow, ReactNode> = {
    movieGenre: movieGenreShelf && <TvShelfRail key="movieGenre" shelf={movieGenreShelf} enabled exclude={NO_IDS} />,
    seriesGenre: seriesGenreShelf && <TvShelfRail key="seriesGenre" shelf={seriesGenreShelf} enabled exclude={NO_IDS} />,
    movies: moviePreviews.length > 0 && <TvItemsRail key="movies" title={translate("nav.movies")} items={moviePreviews} shape="poster" />,
    series: seriesPreviews.length > 0 && <TvItemsRail key="series" title={translate("nav.series")} items={seriesPreviews} shape="poster" />,
    anime: allowAnime && (animeLoading || animeOnly.length > 0) && <TvAnimeRail key="anime" title={animeTitle} items={animeOnly} shape="poster" />,
  };

  const empty =
    searching &&
    ready &&
    !liveFetching &&
    !isError &&
    !typedGenre &&
    !animeGenre &&
    !unifiedTop.length &&
    !people.length &&
    !animeLoading &&
    !animeOnly.length &&
    addonsQuiet;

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
          <TvRail title={translate("browse.search.tryByVibe")}>
            {vibePrompts.map((prompt) => (
              <button key={prompt} type="button" className="tv-card tv-vibe-card" onClick={() => onPickQuery(prompt)}>
                <span className="tv-vibe-card-text">{prompt}</span>
              </button>
            ))}
          </TvRail>
          <TvRail title={translate("browse.browseByGenre")}>
            {TV_SEARCH_GENRES.map((g) => (
              <button key={g} className="tv-card tv-genre" data-shape="genre" onClick={() => onOpenGenre(g)}>
                <span className="tv-card-frame">
                  <span className="tv-genre-name">{genreLabel(g, translate)}</span>
                </span>
              </button>
            ))}
          </TvRail>
          <TvItemsRail title={translate("browse.search.popularSearches")} items={suggestions} shape="poster" />
        </>
      )}
      {searching && correctedTitle && (
        <div className="tv-search-banner">
          <span>{translate("browse.search.showingResultsFor")} </span>
          <button type="button" className="tv-signal-chip" onClick={() => onPickQuery(correctedTitle)}>
            {correctedTitle}
          </button>
        </div>
      )}
      {searching && disambiguation && (
        <div className="tv-search-banner">
          <button type="button" className="tv-signal-chip" onClick={applyDisambiguation}>
            {disambiguation.label}
          </button>
        </div>
      )}
      {searching && (signals.length > 0 || !!pivot) && (
        <div className="tv-search-signals" role="group" aria-label={translate("browse.search.detectedFilters")}>
          {pivot && !signals.some((s) => s.kind === "pivot") && (
            <button type="button" className="tv-signal-chip" data-kind="pivot" onClick={() => clearSearchPivot()}>
              {translate("browse.search.likePivot", { title: pivot.anchorTitle ?? translate("browse.titleFallback") })} ×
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
      {searching && (!ready || (liveFetching && !unifiedTop.length && !people.length)) && !isError && (
        <TvItemsRail title={translate("browse.search.topResults")} items={undefined} shape="poster" />
      )}
      {searching && isError && (
        <EmptyState variant="tv" action={{ label: translate("browse.search.tryAgain"), onClick: () => void refetch() }}>
          {translate("browse.search.loadFailedShort")}
        </EmptyState>
      )}
      {searching && ready && !empty && (
        <>
          {isSemanticMode && unifiedTop.length > 0 ? (
            <TvRail title={pivot?.anchorTitle ? translate("browse.search.similarTo", { title: pivot.anchorTitle }) : translate("browse.search.topResults")}>
              {unifiedTop.map((entry) => {
                const item = entry.kind === "anime" ? { id: entry.anime.id, type: entry.anime.type, name: entry.anime.name, poster: entry.anime.poster, background: entry.anime.background } : entry.item;
                const reasons = entry.hit ? formatHitReasons(entry.hit, 2) : [];
                const sub = entry.hit ? formatHitSubtitle(entry.hit, entry.hydrated, translate) : "";
                const chip = reasons.length ? reasons.join(" · ") : sub || undefined;
                return <TvCard key={entry.id} item={item} shape="poster" chip={chip} />;
              })}
            </TvRail>
          ) : (
            searchRows(typedGenre, !!animeGenre).map((row) => ownRows[row])
          )}
          {people.length > 0 && (
            <TvRail title={translate("browse.search.people")}>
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
          <EmptyState variant="tv">
            {translate("browse.search.nothingFoundFor", { query: query || pivot?.anchorTitle || "" })}
            {hasViewingLimit ? ` ${translate("browse.viewingLimitSearchHint")}` : ""}
          </EmptyState>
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

const TvGenreResults = memo(function TvGenreResults({ genre }: { genre: string }) {
  const translate = useT();
  const shelves = useMemo<Shelf[]>(
    () => [
      genreShelf("movie", genre, "popular", translate),
      genreShelf("series", genre, "popular", translate),
      genreShelf("movie", genre, "top_rated", translate),
      genreShelf("series", genre, "top_rated", translate),
    ],
    [genre, translate],
  );
  return (
    <>
      <h1 className="tv-heading tv-genre-heading">{genreLabel(genre, translate)}</h1>
      {shelves.map((s) => (
        <TvShelfRail key={shelfKey(s).join("/")} shelf={s} enabled exclude={NO_IDS} />
      ))}
    </>
  );
});
