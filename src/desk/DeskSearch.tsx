import { useQuery } from "@tanstack/react-query";
import { useDeferredValue, useEffect, useMemo, useRef, useState, type CSSProperties } from "react";
import { Img } from "../components/Img";
import { Tip } from "../components/ui/Tooltip";
import { animeItemName, animeItemToPreview, useAnimeSearchCatalog, withoutAnimeItems } from "../lib/anime";
import { api } from "../lib/api";
import {
  addRecentSearch,
  applySmartFilters,
  catalogBound,
  clearRecentSearches,
  keepWithinLimit,
  looksLikeTitle,
  parseSmartQuery,
  searchMinLength,
  setSearchPhase,
  setSearchText,
  useBrowseFeatured,
  useFeatured,
  useRecentSearches,
  useSearchActivity,
  useSearchText,
  useViewingLimit,
  type ParsedSmartQuery,
} from "../lib/catalog";
import { useSearch, useSettings, useSmartSearch } from "../lib/net";
import { useNavigation } from "../lib/router";
import { usePrefs } from "../lib/settings";
import { accentSpectrum, resolveAccent } from "../lib/theme";
import type { AnimeItem, ContentType, MetaPreview, SmartSearchItem } from "../lib/types";
import { IconSearch } from "../phone/icons";
import { BarActions } from "./Bar";
import type { Chrome } from "./Nav";
import { Poster, PosterSkeletons } from "./Rows";

type ResultScope = "all" | "series" | "movie" | "anime";

type UnifiedEntry =
  | { kind: "meta"; id: string; item: MetaPreview }
  | { kind: "anime"; id: string; anime: AnimeItem };

const VIBE_PROMPTS = [
  "comforting christmas movie",
  "cozy anime without fighting",
  "new jersey mob boss",
  "slow burn korean revenge thriller",
  "fun sci-fi movie not depressing",
  "old documentary with war",
] as const;

/**
 * Clean, responsive Search page: recent searches, subtle vibe prompts, and popular poster grid
 * while empty; instant (< 3 ms) local semantic/fuzzy results progressively enriched by live
 * TMDB/Cinemeta/Jikan metadata while typing, paired with an accent-spectrum top aurora and
 * optical beam inside the search bar.
 */
export function DeskSearch({ active, chrome }: { active: boolean; chrome: Chrome }) {
  const text = useSearchText();
  const activity = useSearchActivity();
  const { data: settings } = useSettings();
  const [sp1, sp2, sp3] = accentSpectrum(settings ? resolveAccent(settings) : "#5E5CE6");
  const spectrumStyle = { "--sp-1": sp1, "--sp-2": sp2, "--sp-3": sp3 } as CSSProperties;
  const input = useRef<HTMLInputElement>(null);
  useEffect(() => {
    if (active) input.current?.focus({ preventScroll: true });
    else input.current?.blur();
  }, [active]);
  const query = text.trim();
  const hasQuery = query.length >= searchMinLength(query);
  const phase = hasQuery ? activity.phase : "idle";
  const showDoneRing = phase === "settled" && activity.doneSeq > 0;

  useEffect(() => {
    if (!hasQuery) setSearchPhase("idle");
    return () => setSearchPhase("idle");
  }, [hasQuery]);

  return (
    <div className="dk-page dk-search">
      <div
        className="dk-search-aurora"
        data-phase={phase !== "idle" ? phase : undefined}
        style={spectrumStyle}
        aria-hidden
      />
      {chrome === "tabs" && (
        <header className="dk-bar dk-search-bar" data-tauri-drag-region>
          <label className="dk-field" data-phase={phase !== "idle" ? phase : undefined} style={spectrumStyle}>
            <span className="dk-search-beam" aria-hidden />
            {showDoneRing && (
              <span key={activity.doneSeq} className="dk-search-done-ring" aria-hidden />
            )}
            <IconSearch size={22} />
            <input
              ref={input}
              type="search"
              aria-label="Search"
              enterKeyHint="search"
              autoComplete="off"
              spellCheck={false}
              placeholder="Titles, vibes, or describe a plot…"
              value={text}
              onChange={(e) => setSearchText(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === "Enter" && query) addRecentSearch(query);
                if (e.key === "Escape" && text) {
                  e.preventDefault();
                  setSearchText("");
                }
              }}
            />
            {text && (
              <button
                type="button"
                className="dk-field-clear"
                aria-label="Clear"
                onPointerDown={(e) => e.preventDefault()}
                onClick={() => {
                  setSearchText("");
                  input.current?.focus();
                }}
              >
                <svg width="18" height="18" viewBox="0 0 18 18" aria-hidden>
                  <circle cx="9" cy="9" r="9" fill="currentColor" />
                  <path d="M6 6l6 6M12 6l-6 6" stroke="var(--dk-field)" strokeWidth="1.8" strokeLinecap="round" />
                </svg>
              </button>
            )}
          </label>
          <BarActions />
        </header>
      )}
      <div className="dk-scroll">
        {hasQuery ? (
          <div key="results" className="dk-search-view">
            <Results text={query} />
          </div>
        ) : (
          <div key="discover" className="dk-search-discover dk-search-view">
            <Recent />
            <VibePrompts />
            <Popular />
          </div>
        )}
      </div>
    </div>
  );
}

function Recent() {
  const recent = useRecentSearches();
  if (!recent.length) return null;
  return (
    <section className="dk-recent">
      <h2 className="dk-row-title">
        <span className="dk-row-name">Recent Searches</span>
        <button type="button" className="dk-text-btn" onClick={clearRecentSearches}>
          Clear
        </button>
      </h2>
      <div className="dk-recent-list">
        {recent.slice(0, 8).map((q) => (
          <button key={q} type="button" className="dk-search-pill" onClick={() => setSearchText(q)}>
            <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden>
              <circle cx="12" cy="12" r="9" />
              <path d="M12 7v5l3 2" />
            </svg>
            <span>{q}</span>
          </button>
        ))}
      </div>
    </section>
  );
}

function VibePrompts() {
  const { animeEnabled } = usePrefs();
  const prompts = useMemo(
    () => (animeEnabled ? VIBE_PROMPTS : VIBE_PROMPTS.filter((p) => !p.includes("anime"))),
    [animeEnabled],
  );
  return (
    <section className="dk-vibe-prompts">
      <h2 className="dk-row-title">
        <span className="dk-row-name">Try Searching by Vibe</span>
      </h2>
      <div className="dk-recent-list">
        {prompts.map((prompt) => (
          <button
            key={prompt}
            type="button"
            className="dk-search-pill"
            onClick={() => setSearchText(prompt)}
          >
            <span>{prompt}</span>
          </button>
        ))}
      </div>
    </section>
  );
}

function Popular() {
  const items = useBrowseFeatured(useFeatured().data);
  return (
    <section className="dk-grid-block">
      <h2 className="dk-row-title">
        <span className="dk-row-name">Popular</span>
      </h2>
      <div className="dk-grid">
        {items ? (
          items.slice(0, 21).map((m) => <Poster key={`${m.type}:${m.id}`} item={m} />)
        ) : (
          <PosterSkeletons count={14} />
        )}
      </div>
    </section>
  );
}

/**
 * Catalog-backed lookup for pure smart-filter queries (e.g. "90s romcom movies 8+", "80s horror")
 * where no literal title text remains to send to `/search`.
 */
function useSmartCatalog(
  parsed: ParsedSmartQuery,
  dismissed: ReadonlySet<string>,
  enabled: boolean,
) {
  const viewing = useViewingLimit();
  const activeChips = useMemo(
    () => parsed.chips.filter((c) => !dismissed.has(c.id)),
    [parsed.chips, dismissed],
  );
  const genres = useMemo(
    () => activeChips.filter((c) => c.kind === "genre" && c.genre).map((c) => c.genre!),
    [activeChips],
  );
  const mediaType = activeChips.find((c) => c.kind === "type")?.mediaType;
  const decade = activeChips.find((c) => c.kind === "decade")?.yearRange;
  const types: ContentType[] = mediaType === "movie" ? ["movie"] : mediaType === "series" ? ["series"] : ["movie", "series"];
  const key = [genres.join(","), types.join(","), decade?.join("-") ?? ""].join("|");

  return useQuery({
    queryKey: ["smart-search-catalog", key],
    enabled: enabled && (genres.length > 0 || !!decade || activeChips.some((c) => c.kind === "rating")),
    staleTime: 10 * 60_000,
    queryFn: async () => {
      const wantClassics = !!decade && decade[0] < 2010;
      const catalogs = wantClassics ? ["classics", "top_rated", "popular"] : ["popular", "top_rated"];
      const primaryGenres = genres.length ? genres.slice(0, 2) : [undefined];
      const jobs: Promise<{ type: ContentType; items: MetaPreview[] }>[] = [];

      for (const ty of types) {
        const bound = catalogBound(ty);
        for (const g of primaryGenres) {
          for (const cat of catalogs) {
            jobs.push(
              api
                .catalog(ty, cat, 0, g, bound)
                .then((items) => ({ type: ty, items }))
                .catch(() => ({ type: ty, items: [] })),
            );
            if (cat === "popular") {
              jobs.push(
                api
                  .catalog(ty, cat, 20, g, bound)
                  .then((items) => ({ type: ty, items }))
                  .catch(() => ({ type: ty, items: [] })),
              );
            }
          }
        }
      }

      const settled = await Promise.all(jobs);
      const seenMovie = new Set<string>();
      const seenSeries = new Set<string>();
      const movies: MetaPreview[] = [];
      const series: MetaPreview[] = [];
      for (const { type, items } of settled) {
        for (const item of items) {
          if (type === "movie") {
            if (!seenMovie.has(item.id)) {
              seenMovie.add(item.id);
              movies.push(item);
            }
          } else if (!seenSeries.has(item.id)) {
            seenSeries.add(item.id);
            series.push(item);
          }
        }
      }
      return { movies, series };
    },
    select: (res) => ({
      movies: keepWithinLimit(res.movies, viewing),
      series: keepWithinLimit(res.series, viewing),
    }),
  });
}

function smartHitToAnimeItem(hit: SmartSearchItem): AnimeItem {
  const p = hit.preview;
  const yearMatch = p.releaseInfo?.match(/\d{4}/);
  const year = yearMatch ? Number(yearMatch[0]) : undefined;
  return {
    id: p.id,
    type: p.type,
    titles: { english: p.name },
    name: p.name,
    poster: p.poster,
    background: p.background,
    logo: p.logo,
    logos: p.logos,
    description: p.description,
    year,
    genres: p.genres,
    format: p.type === "movie" ? "MOVIE" : "TV",
  };
}

function foldTitle(s: string): string {
  return s.toLowerCase().replace(/[^a-z0-9]+/g, " ").trim();
}

function Results({ text }: { text: string }) {
  // Fast local debounce (65ms) for the < 3ms Rust index; gentler debounce (220ms) for network APIs.
  const [fastQuery, setFastQuery] = useState(text);
  const [query, setQuery] = useState(text);
  const [scope, setScope] = useState<ResultScope>("all");
  const [dismissedChips, setDismissedChips] = useState<Set<string>>(() => new Set());

  useEffect(() => {
    const tFast = window.setTimeout(() => setFastQuery(text), 65);
    const tNet = window.setTimeout(() => setQuery(text), 220);
    return () => {
      window.clearTimeout(tFast);
      window.clearTimeout(tNet);
    };
  }, [text]);
  useEffect(() => {
    setScope("all");
    setDismissedChips(new Set());
  }, [text]);

  const deferred = useDeferredValue(query);
  const { animeEnabled, animeTitles } = usePrefs();
  const smart = useMemo(() => parseSmartQuery(deferred), [deferred]);
  // Instant (< 3 ms, zero network) local semantic + fuzzy search.
  const smartInstant = useSmartSearch(fastQuery);
  const smartData = smartInstant.data;
  const smartHits = useMemo(() => smartData?.hits ?? [], [smartData?.hits]);

  // Live TMDB / Cinemeta title search.
  const literal = useSearch(smart.chips.length ? deferred : "");
  const literalSettled = !smart.chips.length || (!!literal.data && !literal.isPlaceholderData) || literal.isError;
  const isTitle =
    !!smart.chips.length && !!literal.data && !literal.isPlaceholderData && looksLikeTitle(deferred, [...literal.data.movies, ...literal.data.series]);
  const parsed = useMemo(() => (isTitle ? { ...smart, chips: [], genres: [], textQuery: deferred.trim() } : smart), [isTitle, smart, deferred]);
  const activeChips = useMemo(
    () => parsed.chips.filter((c) => !dismissedChips.has(c.id)),
    [parsed.chips, dismissedChips],
  );
  const activeTypeChip = activeChips.find((c) => c.kind === "type")?.mediaType;
  const hasLiteralText = parsed.textQuery.length >= searchMinLength(parsed.textQuery);
  const pureFilterQuery = activeChips.length > 0 && !hasLiteralText;
  const searchTerm = pureFilterQuery ? "" : deferred;

  const textSearch = useSearch(searchTerm);
  const smartCatalog = useSmartCatalog(parsed, dismissedChips, pureFilterQuery);
  const rawMovies = pureFilterQuery ? smartCatalog.data?.movies : textSearch.data?.movies;
  const rawSeries = pureFilterQuery ? smartCatalog.data?.series : textSearch.data?.series;
  const isError = pureFilterQuery ? smartCatalog.isError : textSearch.isError;
  const liveReady = literalSettled && (pureFilterQuery ? !!smartCatalog.data : !!textSearch.data && !textSearch.isPlaceholderData);
  const refetch = pureFilterQuery ? smartCatalog.refetch : textSearch.refetch;

  // Respect explicit "movie" / "series" filter chips so "comforting christmas movie" doesn't also dump 24 anime.
  const allowAnime = animeEnabled && activeTypeChip !== "movie" && activeTypeChip !== "series";
  const animeTerm = allowAnime && !pureFilterQuery ? deferred : allowAnime && activeTypeChip === "anime" ? parsed.genres[0] ?? "anime" : "";
  const anime = useAnimeSearchCatalog(animeTerm);

  const smartMoviePreviews = useMemo(
    () => smartHits.filter((h) => h.mediaType === "movie").map((h) => h.preview),
    [smartHits],
  );
  const smartSeriesPreviews = useMemo(
    () => smartHits.filter((h) => h.mediaType === "series").map((h) => h.preview),
    [smartHits],
  );
  const smartAnimeItems = useMemo(
    () => (allowAnime ? smartHits.filter((h) => h.mediaType === "anime").map(smartHitToAnimeItem) : []),
    [allowAnime, smartHits],
  );

  const liveMetaById = useMemo(() => {
    const map = new Map<string, MetaPreview>();
    for (const m of rawMovies ?? []) map.set(m.id, m);
    for (const s of rawSeries ?? []) map.set(s.id, s);
    return map;
  }, [rawMovies, rawSeries]);

  const liveAnimeById = useMemo(() => {
    const map = new Map<string, AnimeItem>();
    for (const a of anime.items ?? []) map.set(a.id, a);
    return map;
  }, [anime.items]);

  const liveHasStrongTitle = useMemo(() => {
    const nq = foldTitle(deferred);
    const words = nq.split(" ").filter((w) => w.length > 1);
    if (!words.length) return false;
    const pool = [...(rawMovies ?? []).slice(0, 3), ...(rawSeries ?? []).slice(0, 3)];
    return pool.some((m) => {
      const nt = foldTitle(m.name);
      return nt === nq || words.every((w) => nt.includes(w));
    });
  }, [deferred, rawMovies, rawSeries]);

  const wordCount = useMemo(() => fastQuery.trim().split(/\s+/).filter(Boolean).length, [fastQuery]);
  const isFuzzyMode = smartData?.mode === "fuzzy" && !!smartData.correctedTitle;
  const hasSmartSignals = (smartData?.signals.length ?? 0) > 0;
  const smartActive =
    !pureFilterQuery &&
    smartHits.length > 0 &&
    (isFuzzyMode || hasSmartSignals || (smartData?.mode === "semantic" && wordCount >= 3 && !liveHasStrongTitle));
  const smartLeads = !pureFilterQuery && smartHits.length > 0 && (isFuzzyMode || !liveReady || smartActive);

  const lastDoneQuery = useRef("");
  const stillWorking =
    !pureFilterQuery &&
    (text !== query ||
      !literalSettled ||
      textSearch.isFetching ||
      smartInstant.isFetching ||
      (allowAnime && anime.loading));

  useEffect(() => {
    if (!smartActive) {
      setSearchPhase("idle");
      return;
    }
    if (stillWorking) {
      setSearchPhase("searching");
      return;
    }
    const normalized = text.trim().toLowerCase();
    const t = window.setTimeout(() => {
      const shouldSpin = normalized.length > 0 && lastDoneQuery.current !== normalized;
      if (shouldSpin) lastDoneQuery.current = normalized;
      setSearchPhase("settled", shouldSpin);
    }, 260);
    return () => window.clearTimeout(t);
  }, [smartActive, stillWorking, text]);

  const animeItems = useMemo(() => {
    if (!allowAnime) return [];
    const live = anime.items ?? [];
    if (!smartAnimeItems.length) return live;
    const seen = new Set<string>();
    const out: AnimeItem[] = [];
    if (smartLeads || !live.length) {
      for (const s of smartAnimeItems) {
        if (seen.add(s.id)) out.push(liveAnimeById.get(s.id) ?? s);
      }
      for (const l of live) {
        if (seen.add(l.id)) out.push(l);
      }
    } else {
      for (const l of live) {
        if (seen.add(l.id)) out.push(l);
      }
      for (const s of smartAnimeItems) {
        if (seen.add(s.id)) out.push(s);
      }
    }
    return out;
  }, [allowAnime, anime.items, smartAnimeItems, liveAnimeById, smartLeads]);

  const animeIdSet = useMemo(() => new Set(animeItems.map((a) => a.id)), [animeItems]);

  const movies = useMemo(() => {
    const base = liveReady ? rawMovies : smartMoviePreviews.length ? smartMoviePreviews : rawMovies;
    return applySmartFilters(withoutAnimeItems(base, animeItems), parsed, dismissedChips) ?? [];
  }, [liveReady, rawMovies, smartMoviePreviews, animeItems, parsed, dismissedChips]);

  const series = useMemo(() => {
    const base = liveReady ? rawSeries : smartSeriesPreviews.length ? smartSeriesPreviews : rawSeries;
    return applySmartFilters(withoutAnimeItems(base, animeItems), parsed, dismissedChips) ?? [];
  }, [liveReady, rawSeries, smartSeriesPreviews, animeItems, parsed, dismissedChips]);

  // Unified Top Results across Movies, Shows, and Anime in true relevance order.
  const unifiedTop = useMemo<UnifiedEntry[]>(() => {
    const seen = new Set<string>();
    const out: UnifiedEntry[] = [];
    const allowMeta = (m: MetaPreview) => {
      const kept = applySmartFilters([m], parsed, dismissedChips);
      return (kept?.length ?? 0) > 0;
    };
    const onlyAnime = activeTypeChip === "anime";

    if (smartLeads) {
      for (const h of smartHits) {
        if (seen.has(h.preview.id)) continue;
        if (h.mediaType === "anime") {
          if (!allowAnime) continue;
          const a = liveAnimeById.get(h.preview.id) ?? smartHitToAnimeItem(h);
          seen.add(a.id);
          out.push({ kind: "anime", id: a.id, anime: a });
        } else if (!onlyAnime) {
          if (animeIdSet.has(h.preview.id)) continue;
          const upgraded = liveMetaById.get(h.preview.id) ?? h.preview;
          if (!allowMeta(upgraded)) continue;
          seen.add(upgraded.id);
          out.push({ kind: "meta", id: `${upgraded.type}:${upgraded.id}`, item: upgraded });
        }
      }
      if (!onlyAnime) {
        for (const m of interleave(series, movies)) {
          if (!seen.has(m.id)) {
            seen.add(m.id);
            out.push({ kind: "meta", id: `${m.type}:${m.id}`, item: m });
          }
        }
      }
      for (const a of animeItems) {
        if (!seen.has(a.id)) {
          seen.add(a.id);
          out.push({ kind: "anime", id: a.id, anime: a });
        }
      }
      return out;
    }

    const nq = foldTitle(deferred);
    const directAnime: AnimeItem[] = [];
    const otherAnime: AnimeItem[] = [];
    for (const a of animeItems) {
      const nt = foldTitle(animeItemName(a, animeTitles));
      if (nq.length >= 3 && (nt === nq || nt.startsWith(nq))) directAnime.push(a);
      else otherAnime.push(a);
    }

    for (const a of directAnime) {
      if (!seen.has(a.id)) {
        seen.add(a.id);
        out.push({ kind: "anime", id: a.id, anime: a });
      }
    }
    if (!onlyAnime) {
      for (const m of interleave(series, movies)) {
        if (!seen.has(m.id)) {
          seen.add(m.id);
          out.push({ kind: "meta", id: `${m.type}:${m.id}`, item: m });
        }
      }
    }
    for (const a of otherAnime) {
      if (!seen.has(a.id)) {
        seen.add(a.id);
        out.push({ kind: "anime", id: a.id, anime: a });
      }
    }
    return out;
  }, [
    smartLeads,
    smartHits,
    allowAnime,
    liveAnimeById,
    animeIdSet,
    liveMetaById,
    parsed,
    dismissedChips,
    activeTypeChip,
    series,
    movies,
    animeItems,
    deferred,
    animeTitles,
  ]);

  const hasInstantResults = !pureFilterQuery && unifiedTop.length > 0;
  const ready = hasInstantResults || liveReady;

  // Quiet, unboxed inline typo line only when a misspelling was corrected (e.g. "atark on titan").
  const typoLine = !pureFilterQuery && isFuzzyMode && smartData?.correctedTitle && (
    <p className="dk-search-correction" role="status" aria-live="polite">
      <span>Showing results for </span>
      <button type="button" onClick={() => setSearchText(smartData.correctedTitle!)}>
        {smartData.correctedTitle}
      </button>
    </p>
  );

  const chipsBar = activeChips.length > 0 && (
    <div className="dk-search-scopes" role="group" aria-label="Smart search filters">
      {activeChips.map((chip) => (
        <Tip key={chip.id} content={`Remove “${chip.label}” filter`} side="top">
          <button
            type="button"
            className="dk-search-pill"
            onClick={() => setDismissedChips((prev) => new Set(prev).add(chip.id))}
          >
            <span>{chip.label}</span>
            <span aria-hidden>×</span>
          </button>
        </Tip>
      ))}
    </div>
  );

  if (isError && !hasInstantResults)
    return (
      <>
        {typoLine}
        {chipsBar}
        <div className="dk-state">
          <p>Search isn't working right now.</p>
          <button type="button" className="dk-btn dk-btn-glass" onClick={() => void refetch()}>
            Try Again
          </button>
        </div>
      </>
    );

  if (!ready)
    return (
      <>
        {typoLine}
        {chipsBar}
        <div className="dk-grid-block">
          <h2 className="dk-row-title">
            <span className="dk-row-name">Top Results</span>
          </h2>
          <div className="dk-grid" aria-busy>
            <PosterSkeletons count={14} />
          </div>
        </div>
      </>
    );

  const totalCount = unifiedTop.length;
  if (!totalCount && !anime.loading && !smartInstant.isLoading)
    return (
      <>
        {typoLine}
        {chipsBar}
        <div className="dk-state">
          <h2>No matches for “{deferred}”</h2>
          <p>{activeChips.length ? "Click × on a filter chip above to broaden your search." : "Try a different title, mood, or plot description."}</p>
        </div>
      </>
    );

  const tabs: { id: ResultScope; label: string; count: number }[] = [
    { id: "all", label: "All", count: totalCount },
    ...(series.length ? [{ id: "series" as const, label: "Shows", count: series.length }] : []),
    ...(movies.length ? [{ id: "movie" as const, label: "Movies", count: movies.length }] : []),
    ...(allowAnime && (animeItems.length || anime.loading) ? [{ id: "anime" as const, label: "Anime", count: animeItems.length }] : []),
  ];
  const activeScope = tabs.some((t) => t.id === scope) ? scope : "all";

  return (
    <div onClickCapture={(e) => (e.target as HTMLElement).closest(".dk-poster") && addRecentSearch(deferred)}>
      {typoLine}
      {chipsBar}
      {tabs.length > 2 && (
        <div className="dk-search-scopes" role="tablist" aria-label="Filter results">
          {tabs.map((t) => (
            <button
              key={t.id}
              type="button"
              role="tab"
              aria-selected={activeScope === t.id}
              className="dk-search-scope"
              onClick={() => setScope(t.id)}
            >
              <span>{t.label}</span>
              {t.count > 0 && <span className="dk-search-scope-n tabular">{t.count}</span>}
            </button>
          ))}
        </div>
      )}
      <div key={activeScope} className="dk-search-view">
        {activeScope === "all" && unifiedTop.length > 0 && (
          <div className="dk-grid-block">
            <h2 className="dk-row-title">
              <span className="dk-row-name">Top Results</span>
            </h2>
            <div className="dk-grid">
              {unifiedTop.map((entry) =>
                entry.kind === "anime" ? (
                  <AnimePoster key={`anime:${entry.id}`} anime={entry.anime} />
                ) : (
                  <Poster key={entry.id} item={entry.item} />
                ),
              )}
            </div>
          </div>
        )}
        {activeScope === "series" && series.length > 0 && (
          <div className="dk-grid-block">
            <h2 className="dk-row-title">
              <span className="dk-row-name">Shows</span>
            </h2>
            <div className="dk-grid">
              {series.map((m) => (
                <Poster key={`${m.type}:${m.id}`} item={m} />
              ))}
            </div>
          </div>
        )}
        {activeScope === "movie" && movies.length > 0 && (
          <div className="dk-grid-block">
            <h2 className="dk-row-title">
              <span className="dk-row-name">Movies</span>
            </h2>
            <div className="dk-grid">
              {movies.map((m) => (
                <Poster key={`${m.type}:${m.id}`} item={m} />
              ))}
            </div>
          </div>
        )}
        {activeScope === "anime" && (
          <div className="dk-grid-block">
            <h2 className="dk-row-title">
              <span className="dk-row-name">Anime</span>
            </h2>
            <div className="dk-grid">
              {animeItems.length ? animeItems.map((a) => <AnimePoster key={a.id} anime={a} />) : <PosterSkeletons count={7} />}
            </div>
          </div>
        )}
      </div>
    </div>
  );
}

function AnimePoster({ anime }: { anime: AnimeItem }) {
  const { navigate } = useNavigation();
  const { animeTitles } = usePrefs();
  const [failed, setFailed] = useState(false);
  const title = animeItemName(anime, animeTitles);
  const src = anime.poster ?? anime.background;
  useEffect(() => {
    setFailed(false);
  }, [src]);
  return (
    <button
      type="button"
      className="dk-poster scheme-dark"
      data-origin="4"
      aria-label={title}
      onClick={() => navigate({ name: "detail", type: anime.type, id: anime.id, preview: animeItemToPreview(anime, animeTitles), season: anime.seasonHint })}
    >
      {!failed && src ? (
        <Img
          src={src}
          fallbacks={anime.poster && anime.background ? [anime.background] : undefined}
          alt=""
          loading="lazy"
          decoding="async"
          draggable={false}
          onFail={() => setFailed(true)}
        />
      ) : (
        <span className="dk-poster-name">{title}</span>
      )}
    </button>
  );
}

function interleave<T>(a: T[], b: T[]): T[] {
  const out: T[] = [];
  for (let i = 0; i < Math.max(a.length, b.length); i++) {
    if (i < a.length) out.push(a[i]);
    if (i < b.length) out.push(b[i]);
  }
  return out;
}
