import { useCallback, useDeferredValue, useEffect, useMemo, useRef, useState } from "react";
import { ANIME_GENRES, ANIME_TAGS, animeItemName, useAnimeSearchCatalog, withoutAnimeItems } from "../anime";
import { keys, queryClient, smartSearchV2Key, useHydrateSmartHits, useSearch, useSmartSearchV2 } from "../net";
import { usePrefs } from "../settings";
import { genreOf } from "./genres";
import type {
  AnimeItem,
  HydratedMeta,
  HydrateRequestItem,
  MetaPreview,
  PersonHit,
  SmartHit,
  SmartIntent,
  SmartPivot,
  SmartRelaxation,
  SmartSearchItemV2,
  SmartSearchRequest,
  SmartSignal,
} from "../types";
import { searchMinLength, setSearchPhase, useSearchPivot, clearSearchPivot } from "./searchQuery";
import {
  applyHydration,
  quickRefinersFor,
  smartHitToAnimeItem,
  viewingLimitToCertMax,
  type QuickRefiner,
} from "./smartSearch";
import { useViewingLimit } from "./viewingLimit";

export type UnifiedSearchEntry =
  | { kind: "meta"; id: string; item: MetaPreview; hit?: SmartHit; hydrated?: HydratedMeta }
  | { kind: "anime"; id: string; anime: AnimeItem; hit?: SmartHit; hydrated?: HydratedMeta };

export interface UseUnifiedSearchOptions {
  /** Raw text in the search field. */
  text: string;
  /** Optional override pivot (defaults to shared `useSearchPivot()`). */
  pivot?: SmartPivot | null;
  /** Whether to drive the shared global navbar aurora/beam activity indicator. */
  publishPhase?: boolean;
}

export interface UnifiedSearchResult {
  /** Trimmed query string. */
  query: string;
  /** True when either query meets min length or an explicit `[Like: X]` pivot is active. */
  hasQuery: boolean;
  /** Active Phase A query string (debounced 0–35ms). */
  fastQuery: string;
  /** Active Phase B query string (debounced 0–110ms). */
  liveQuery: string;
  /** Rust-authoritative classified intent. */
  intent: SmartIntent | null;
  /** True for vibe / filter / pivot searches where cards show semantic micro-tags & never reorder on Phase B. */
  isSemanticMode: boolean;
  /** True when `intent.kind === "person"` or people hits dominate. */
  peopleLeads: boolean;
  /** True when we have at least Phase A or Phase B results to display (zero-skeleton when Phase A answers). */
  ready: boolean;
  /** True while Phase A (or required live search) is still loading with nothing yet to show. */
  loading: boolean;
  /** True when live anime catalog is still loading. */
  animeLoading: boolean;
  /** True when live anime catalog failed to load. */
  animeFailed: boolean;
  /** Heading for the anime row ("Anime" or "Popular <Genre> Anime"). */
  animeTitle: string;
  /** Matched anime genre or tag when the query names one outright. */
  animeGenre?: string;
  /** Browse route params when the anime row header links to Anime Browse. */
  animeBrowse?: { genre?: string; tag?: string };
  /** True if live search failed AND Phase A had no local hits to fall back on. */
  isError: boolean;
  refetch: () => void;
  /** Rust-authoritative removable intent chips (`1990s`, `Not scary`, `Korean`, `Like: Inception`, ...). */
  signals: SmartSignal[];
  /** Dismisses a signal chip (re-queries Rust `< 2ms` with `excludeSignals`, or clears active pivot). */
  dismissSignal: (id: string) => void;
  /** Actionable constraint relaxations returned by Rust when filters narrow results too far. */
  relaxations: SmartRelaxation[];
  /** Applies a relaxation suggestion (`dropSignalId`). */
  applyRelaxation: (dropSignalId: string) => void;
  /** Contextual 1-tap refiners (`+ Under 100m`, `+ Not scary`, `+ Movies only`, `+ Top rated`). */
  quickRefiners: QuickRefiner[];
  /** Inline typo correction when `intent.kind === "fuzzyTitle"`. */
  correctedTitle: string | null;
  /** Optional 1-click disambiguation (e.g. search literally vs semantic). */
  disambiguation: { query: string; label: string } | null;
  /** Active `[Like: X]` pivot, if any. */
  pivot: SmartPivot | null;
  clearPivot: () => void;
  /** Unified ranked results across Movies, Shows, and Anime (strictly order-stable on hydration). */
  unifiedTop: UnifiedSearchEntry[];
  movies: UnifiedSearchEntry[];
  series: UnifiedSearchEntry[];
  animeItems: UnifiedSearchEntry[];
  people: PersonHit[];
  /** Dedicated "More Like <Title>" shelf preserved on ExactTitle / FuzzyTitle queries. */
  neighbors: UnifiedSearchEntry[];
  neighborsTitle: string | null;
  /** Whether anime scope should be shown (respects pref + active non-anime media signal). */
  allowAnime: boolean;
  /** Whether live text search is still running (separate from fast local settle). */
  liveFetching: boolean;
}

const EMPTY_SIGNALS: SmartSignal[] = [];
const EMPTY_RELAXATIONS: SmartRelaxation[] = [];
const EMPTY_HITS: SmartSearchItemV2[] = [];
const EMPTY_PEOPLE: PersonHit[] = [];
const MAX_HYDRATE = 24;

function foldTitle(s: string): string {
  return s.toLowerCase().replace(/[^a-z0-9]+/g, " ").trim();
}

function interleaveEntries<T>(a: readonly T[], b: readonly T[]): T[] {
  const out: T[] = [];
  for (let i = 0; i < Math.max(a.length, b.length); i++) {
    if (i < a.length) out.push(a[i]);
    if (i < b.length) out.push(b[i]);
  }
  return out;
}

function entryFromSmart(item: SmartSearchItemV2, hydrated?: HydratedMeta): UnifiedSearchEntry {
  if (item.hit.mediaType === "anime") {
    const anime = smartHitToAnimeItem(item, hydrated);
    return { kind: "anime", id: anime.id, anime, hit: item.hit, hydrated };
  }
  const upgraded = applyHydration(item.preview, hydrated);
  return { kind: "meta", id: `${upgraded.type}:${upgraded.id}`, item: upgraded, hit: item.hit, hydrated };
}

/**
 * Shared Smart Search v2 progressive hook used across Desktop, Tablet, Phone, TV, and Classic screens.
 *
 * Guarantees:
 * - Single Rust-authoritative parser (`smart_search_v2`): zero duplicate frontend regexes.
 * - Race-free merge: only combines Phase A & Phase B when their originating query matches.
 * - Intent-gated Phase B: high-confidence semantic/filter/pivot/fuzzy queries ONLY run in-place
 *   `hydrate_smart_hits` (zero TMDB text search, zero AniList spam, zero reordering, instant beam settle).
 * - Preserves `neighbors` on ExactTitle/FuzzyTitle as a dedicated "More Like <Title>" shelf.
 */
export function useUnifiedSearch({ text, pivot: pivotOverride, publishPhase = false }: UseUnifiedSearchOptions): UnifiedSearchResult {
  const sharedPivot = useSearchPivot();
  const activePivot = pivotOverride !== undefined ? pivotOverride : sharedPivot;
  const trimmed = text.trim();
  const hasPivot = !!activePivot;
  const hasQuery = hasPivot || trimmed.length >= searchMinLength(trimmed);

  const { animeEnabled, animeTitles } = usePrefs();
  const viewing = useViewingLimit();
  const certMax = viewingLimitToCertMax(viewing.limit);

  // Dismissed Rust signal IDs for the current query/pivot session.
  const [excludeSignals, setExcludeSignals] = useState<string[]>([]);
  const resetKey = `${trimmed}\0${activePivot?.anchorId ?? ""}`;
  const prevResetKey = useRef(resetKey);
  useEffect(() => {
    if (prevResetKey.current !== resetKey) {
      prevResetKey.current = resetKey;
      setExcludeSignals((prev) => (prev.length ? [] : prev));
    }
  }, [resetKey]);

  // Adaptive debounce: 0ms on cache hit / jump / pivot / first query; 35ms Phase A; 110ms Phase B.
  const prevTrimmed = useRef(trimmed);
  const prevHasQuery = useRef(hasQuery);
  const [fastQuery, setFastQuery] = useState(trimmed);
  const [netQuery, setNetQuery] = useState(trimmed);

  const previewReq: SmartSearchRequest = useMemo(
    () => ({
      query: trimmed,
      limit: 36,
      excludeSignals,
      allowAnime: animeEnabled,
      certMax: certMax ?? null,
      hideUnrated: viewing.hideUnrated,
      pivot: activePivot ? { ...activePivot, modifier: trimmed } : null,
    }),
    [trimmed, excludeSignals, animeEnabled, certMax, viewing.hideUnrated, activePivot],
  );

  const cachedFast = hasQuery && !!queryClient.getQueryData(keys.smartSearchV2(smartSearchV2Key(previewReq)));
  const cachedNet = hasQuery && !hasPivot && trimmed.length > 0 && !!queryClient.getQueryData(keys.search(trimmed));
  const jumped = hasQuery && (!prevHasQuery.current || Math.abs(trimmed.length - prevTrimmed.current.length) >= 2 || hasPivot);
  const immediateFast = hasQuery && (cachedFast || jumped || !fastQuery);
  const immediateNet = hasQuery && (cachedNet || (jumped && trimmed.length > 2));
  const activeFastQuery = !hasQuery ? "" : immediateFast ? trimmed : fastQuery;
  const activeNetQuery = !hasQuery ? "" : immediateNet ? trimmed : netQuery;

  useEffect(() => {
    prevTrimmed.current = trimmed;
    prevHasQuery.current = hasQuery;
    if (!hasQuery) {
      setFastQuery((prev) => (prev ? "" : prev));
      setNetQuery((prev) => (prev ? "" : prev));
      return;
    }
    let tFast = 0;
    let tNet = 0;
    if (immediateFast) setFastQuery((prev) => (prev === trimmed ? prev : trimmed));
    else tFast = window.setTimeout(() => setFastQuery(trimmed), 35);

    if (immediateNet) setNetQuery((prev) => (prev === trimmed ? prev : trimmed));
    else tNet = window.setTimeout(() => setNetQuery(trimmed), 110);

    return () => {
      if (tFast) window.clearTimeout(tFast);
      if (tNet) window.clearTimeout(tNet);
    };
  }, [trimmed, hasQuery, immediateFast, immediateNet]);

  const deferredNet = useDeferredValue(activeNetQuery);

  // --- Phase A: Instant local Rust smart_search_v2 (< 5 ms) ---
  const phaseAReq: SmartSearchRequest = useMemo(
    () => ({
      query: activeFastQuery,
      limit: 36,
      excludeSignals,
      allowAnime: animeEnabled,
      certMax: certMax ?? null,
      hideUnrated: viewing.hideUnrated,
      pivot: activePivot ? { ...activePivot, modifier: activeFastQuery } : null,
    }),
    [activeFastQuery, excludeSignals, animeEnabled, certMax, viewing.hideUnrated, activePivot],
  );

  const smartQuery = useSmartSearchV2(phaseAReq, hasQuery);

  // Race-free guard: only accept Phase A payload whose echoed query matches `activeFastQuery`.
  const smartData = useMemo(() => {
    const d = smartQuery.data;
    if (!d || !hasQuery) return undefined;
    if (d.query.trim() !== activeFastQuery.trim()) return undefined;
    return d;
  }, [smartQuery.data, hasQuery, activeFastQuery]);

  const smartHits = smartData?.hits ?? EMPTY_HITS;
  const smartNeighbors = smartData?.neighbors ?? EMPTY_HITS;
  const signals = smartData?.signals ?? EMPTY_SIGNALS;
  const relaxations = smartData?.relaxations ?? EMPTY_RELAXATIONS;
  const intent = smartData?.intent ?? null;

  // Determine whether non-anime media constraint is active (e.g. "media:movie" or "media:series").
  const hasNonAnimeMediaSignal = useMemo(
    () => signals.some((s) => s.kind === "media" && s.id !== "media:anime" && !s.id.startsWith("media:anime")),
    [signals],
  );
  const onlyAnimeSignal = useMemo(
    () => signals.some((s) => s.id === "media:anime" || s.id === "media:anime_movie" || s.id === "media:anime_series"),
    [signals],
  );
  const allowAnime = animeEnabled && !hasNonAnimeMediaSignal;

  const lowerTrimmed = trimmed.toLowerCase();
  const exactGenre = !hasPivot && trimmed.length >= searchMinLength(trimmed) ? genreOf(trimmed) : undefined;
  const exactAnimeGenre =
    !hasPivot && trimmed.length > 0
      ? (ANIME_GENRES.find((g) => g.toLowerCase() === lowerTrimmed) ?? ANIME_TAGS.find((t) => t.toLowerCase() === lowerTrimmed))
      : undefined;
  const isPureGenreQuery = !hasPivot && (!!exactGenre || !!exactAnimeGenre);

  // --- Phase B Gate ---
  // High-confidence SemanticVibe / FilterBrowse / PivotLike / FuzzyTitle:
  //   -> shouldFetchLiveText === false -> ONLY run lightweight in-place `hydrate_smart_hits`!
  // ExactTitle / Person / LowConfidence (or when local index is unavailable/empty):
  //   -> shouldFetchLiveText === true -> run live `search` (+ AniList only if anime allowed & navigational).
  const phaseASettled = !!smartData || smartQuery.isError;
  const wantLiveText =
    hasQuery &&
    !hasPivot &&
    deferredNet.length >= searchMinLength(deferredNet) &&
    (isPureGenreQuery || smartQuery.isError || (phaseASettled && (smartData?.shouldFetchLiveText ?? true)));

  const liveSearch = useSearch(wantLiveText ? deferredNet : "");
  const liveMatchesQuery =
    wantLiveText && !!liveSearch.data && !liveSearch.isPlaceholderData && deferredNet.trim() === activeFastQuery.trim();
  const liveData = liveMatchesQuery ? liveSearch.data : undefined;

  // Hit AniList/Jikan anime catalog search for pure genre queries or navigational live text searches.
  const wantLiveAnime = allowAnime && hasQuery && !hasPivot && deferredNet.length >= searchMinLength(deferredNet) && (isPureGenreQuery || (wantLiveText && intent?.kind !== "person"));
  const animeLive = useAnimeSearchCatalog(wantLiveAnime ? deferredNet : "");
  const liveAnimeItems = wantLiveAnime && deferredNet.trim() === activeFastQuery.trim() ? animeLive.items : undefined;

  // In-place hydration for visible Phase A hits (+ top neighbors) when NOT doing full live text merge,
  // or to upgrade Phase A semantic/neighbor items that live search didn't return.
  const hydrateItems = useMemo<HydrateRequestItem[]>(() => {
    if (!smartData) return [];
    const seen = new Set<string>();
    const out: HydrateRequestItem[] = [];
    for (const entry of [...smartHits, ...smartNeighbors.slice(0, 6)]) {
      const h = entry.hit;
      if (seen.has(h.id)) continue;
      seen.add(h.id);
      out.push({
        id: h.id,
        mediaType: h.mediaType,
        tmdbId: h.tmdbId ?? null,
        anilistId: h.anilistId ?? null,
      });
      if (out.length >= MAX_HYDRATE) break;
    }
    return out;
  }, [smartData, smartHits, smartNeighbors]);

  const hydrateQuery = useHydrateSmartHits(hydrateItems, hasQuery && hydrateItems.length > 0);
  const hydratedById = useMemo(() => {
    const map = new Map<string, HydratedMeta>();
    for (const h of hydrateQuery.data ?? []) map.set(h.id, h);
    return map;
  }, [hydrateQuery.data]);

  const liveMetaById = useMemo(() => {
    const map = new Map<string, MetaPreview>();
    for (const m of liveData?.movies ?? []) map.set(m.id, m);
    for (const s of liveData?.series ?? []) map.set(s.id, s);
    return map;
  }, [liveData]);

  const liveAnimeById = useMemo(() => {
    const map = new Map<string, AnimeItem>();
    for (const a of liveAnimeItems ?? []) map.set(a.id, a);
    return map;
  }, [liveAnimeItems]);

  const isSemanticMode =
    !isPureGenreQuery &&
    (hasPivot ||
      intent?.kind === "semanticVibe" ||
      intent?.kind === "filterBrowse" ||
      intent?.kind === "pivotLike" ||
      (signals.length > 0 && intent?.kind !== "exactTitle" && intent?.kind !== "person"));

  const people = liveData?.people ?? EMPTY_PEOPLE;
  const peopleLeads = intent?.kind === "person" || (people.length > 0 && !isSemanticMode && foldTitle(people[0].name) === foldTitle(activeFastQuery));

  // Build unified results strictly without clobbering or reordering semantic hits.
  const { unifiedTop, movies, series, animeItems } = useMemo(() => {
    const seen = new Set<string>();
    const top: UnifiedSearchEntry[] = [];
    const movieList: UnifiedSearchEntry[] = [];
    const seriesList: UnifiedSearchEntry[] = [];
    const animeList: UnifiedSearchEntry[] = [];

    const pushEntry = (entry: UnifiedSearchEntry, bucket: "movie" | "series" | "anime") => {
      const rawId = entry.kind === "anime" ? entry.anime.id : entry.item.id;
      if (seen.has(rawId)) return;
      seen.add(rawId);
      top.push(entry);
      if (bucket === "anime") animeList.push(entry);
      else if (bucket === "movie") movieList.push(entry);
      else seriesList.push(entry);
    };

    const upgradeMeta = (item: SmartSearchItemV2): UnifiedSearchEntry => {
      const hydrated = hydratedById.get(item.hit.id);
      const live = liveMetaById.get(item.hit.id);
      const merged = live ? applyHydration(live, hydrated) : applyHydration(item.preview, hydrated);
      return { kind: "meta", id: `${merged.type}:${merged.id}`, item: merged, hit: item.hit, hydrated };
    };

    const upgradeAnime = (item: SmartSearchItemV2): UnifiedSearchEntry => {
      const hydrated = hydratedById.get(item.hit.id);
      const live = liveAnimeById.get(item.hit.id);
      if (live) return { kind: "anime", id: live.id, anime: live, hit: item.hit, hydrated };
      return entryFromSmart(item, hydrated);
    };

    // High-confidence local mode (SemanticVibe, FilterBrowse, PivotLike, FuzzyTitle, or while live hasn't arrived):
    // Keep exact Rust relevance order; Phase B ONLY hydrates art/ratings strictly in-place.
    if (!wantLiveText || !liveData) {
      for (const h of smartHits) {
        if (h.hit.mediaType === "anime") {
          if (!allowAnime) continue;
          pushEntry(upgradeAnime(h), "anime");
        } else if (!onlyAnimeSignal) {
          pushEntry(upgradeMeta(h), h.hit.mediaType === "movie" ? "movie" : "series");
        }
      }
      if (isPureGenreQuery && allowAnime && liveAnimeItems?.length) {
        for (const a of liveAnimeItems) {
          pushEntry({ kind: "anime", id: a.id, anime: a }, "anime");
        }
      }
      return { unifiedTop: top, movies: movieList, series: seriesList, animeItems: animeList };
    }

    // Navigational / ExactTitle / Person / LowConfidence with live TMDB + AniList results ready:
    // 1. Pin confirmed ExactTitle/FuzzyTitle anchor #1 if present.
    if (intent && (intent.kind === "exactTitle" || intent.kind === "fuzzyTitle")) {
      const anchor = smartHits.find((h) => h.hit.id === intent.anchorId) ?? smartHits.find((h) => h.hit.exactTitle);
      if (anchor) {
        if (anchor.hit.mediaType === "anime" && allowAnime) pushEntry(upgradeAnime(anchor), "anime");
        else if (anchor.hit.mediaType !== "anime" && !onlyAnimeSignal) {
          pushEntry(upgradeMeta(anchor), anchor.hit.mediaType === "movie" ? "movie" : "series");
        }
      }
    }

    // 2. Direct-title anime matches (so exact anime titles aren't buried below movies/series).
    const nq = foldTitle(activeFastQuery);
    const liveAnimeArr = allowAnime ? (liveAnimeItems ?? []) : [];
    const directAnime: AnimeItem[] = [];
    const otherAnime: AnimeItem[] = [];
    for (const a of liveAnimeArr) {
      const nt = foldTitle(animeItemName(a, animeTitles));
      if (nq.length >= 3 && (nt === nq || nt.startsWith(nq))) directAnime.push(a);
      else otherAnime.push(a);
    }
    for (const a of directAnime) {
      pushEntry({ kind: "anime", id: a.id, anime: a }, "anime");
    }

    // 3. Live TMDB movies & series (deduped against anime), interleaved for balanced movie/show discovery.
    const liveMoviesClean = withoutAnimeItems(liveData.movies, liveAnimeArr) ?? [];
    const liveSeriesClean = withoutAnimeItems(liveData.series, liveAnimeArr) ?? [];
    if (!onlyAnimeSignal) {
      for (const m of interleaveEntries(liveSeriesClean, liveMoviesClean)) {
        pushEntry({ kind: "meta", id: `${m.type}:${m.id}`, item: m }, m.type === "movie" ? "movie" : "series");
      }
    }

    // 4. Remaining live anime.
    for (const a of otherAnime) {
      pushEntry({ kind: "anime", id: a.id, anime: a }, "anime");
    }

    // 5. Append any strong Phase A local hits not already present (e.g. entity/alias/semantic tail).
    for (const h of smartHits) {
      if (h.hit.mediaType === "anime") {
        if (!allowAnime) continue;
        pushEntry(upgradeAnime(h), "anime");
      } else if (!onlyAnimeSignal) {
        pushEntry(upgradeMeta(h), h.hit.mediaType === "movie" ? "movie" : "series");
      }
    }

    return { unifiedTop: top, movies: movieList, series: seriesList, animeItems: animeList };
  }, [
    smartHits,
    hydratedById,
    liveMetaById,
    liveAnimeById,
    wantLiveText,
    liveData,
    allowAnime,
    onlyAnimeSignal,
    intent,
    activeFastQuery,
    liveAnimeItems,
    animeTitles,
    isPureGenreQuery,
  ]);

  // Dedicated "More Like <Title>" neighbors shelf preserved on ExactTitle / FuzzyTitle queries.
  const { neighbors, neighborsTitle } = useMemo(() => {
    if (!smartNeighbors.length) return { neighbors: [] as UnifiedSearchEntry[], neighborsTitle: null };
    const anchorTitle =
      intent?.kind === "exactTitle"
        ? intent.anchorTitle
        : intent?.kind === "fuzzyTitle"
          ? intent.correctedTitle
          : null;
    if (!anchorTitle) return { neighbors: [] as UnifiedSearchEntry[], neighborsTitle: null };

    const out: UnifiedSearchEntry[] = [];
    const seen = new Set<string>();
    for (const n of smartNeighbors) {
      if (seen.has(n.hit.id)) continue;
      if (n.hit.mediaType === "anime" && !allowAnime) continue;
      seen.add(n.hit.id);
      const hydrated = hydratedById.get(n.hit.id);
      out.push(entryFromSmart(n, hydrated));
    }
    return { neighbors: out, neighborsTitle: out.length ? `More Like ${anchorTitle}` : null };
  }, [smartNeighbors, intent, allowAnime, hydratedById]);

  const correctedTitle =
    intent?.kind === "fuzzyTitle"
      ? intent.correctedTitle
      : smartData?.mode === "fuzzy" && smartData.correctedTitle
        ? smartData.correctedTitle
        : null;

  const disambiguation =
    smartData?.disambiguationQuery && smartData?.disambiguationLabel
      ? { query: smartData.disambiguationQuery, label: smartData.disambiguationLabel }
      : null;

  const quickRefiners = useMemo(
    () => (isSemanticMode ? quickRefinersFor(signals, animeEnabled) : []),
    [isSemanticMode, signals, animeEnabled],
  );

  // Optical beam & aurora phase: settles immediately once Phase A finishes for semantic queries
  // (never blocked on background art hydration or irrelevant AniList/TMDB requests!).
  const lastDoneKey = useRef("");
  const isTyping = trimmed !== activeFastQuery;
  const stillWorking =
    hasQuery &&
    (isTyping || smartQuery.isFetching || (wantLiveText && (liveSearch.isFetching || (wantLiveAnime && animeLive.loading))));

  useEffect(() => {
    if (!publishPhase) return;
    if (!hasQuery || (!isSemanticMode && !correctedTitle)) {
      setSearchPhase("idle");
      return;
    }
    if (stillWorking) {
      setSearchPhase("searching");
      return;
    }
    const key = `${activeFastQuery.toLowerCase()}\0${activePivot?.anchorId ?? ""}`;
    const t = window.setTimeout(() => {
      const shouldSpin = key.length > 0 && lastDoneKey.current !== key;
      if (shouldSpin) lastDoneKey.current = key;
      setSearchPhase("settled", shouldSpin);
    }, 120);
    return () => window.clearTimeout(t);
  }, [publishPhase, hasQuery, isSemanticMode, correctedTitle, stillWorking, activeFastQuery, activePivot?.anchorId]);

  const dismissSignal = useCallback(
    (id: string) => {
      if (id.startsWith("pivot:") && activePivot) {
        clearSearchPivot();
        return;
      }
      setExcludeSignals((prev) => (prev.includes(id) ? prev : [...prev, id]));
    },
    [activePivot],
  );

  const applyRelaxation = useCallback(
    (dropSignalId: string) => {
      if (dropSignalId.startsWith("pivot:") && activePivot) {
        clearSearchPivot();
        return;
      }
      setExcludeSignals((prev) => (prev.includes(dropSignalId) ? prev : [...prev, dropSignalId]));
    },
    [activePivot],
  );

  const hasResults = unifiedTop.length > 0 || people.length > 0;
  const ready = hasResults || (phaseASettled && (!wantLiveText || !!liveData || liveSearch.isError));
  const loading = hasQuery && !ready;
  const isError = wantLiveText && liveSearch.isError && !hasResults;

  const refetch = useCallback(() => {
    void smartQuery.refetch();
    if (wantLiveText) void liveSearch.refetch();
    if (wantLiveAnime) animeLive.retry();
  }, [smartQuery, wantLiveText, liveSearch, wantLiveAnime, animeLive]);

  return {
    query: trimmed,
    hasQuery,
    fastQuery: activeFastQuery,
    liveQuery: deferredNet,
    intent,
    isSemanticMode,
    peopleLeads,
    ready,
    loading,
    animeLoading: wantLiveAnime && animeLive.loading,
    animeFailed: wantLiveAnime && animeLive.failed,
    animeTitle: animeLive.title,
    animeGenre: wantLiveAnime ? animeLive.genre : undefined,
    animeBrowse: wantLiveAnime ? animeLive.browse : undefined,
    isError,
    refetch,
    signals,
    dismissSignal,
    relaxations,
    applyRelaxation,
    quickRefiners,
    correctedTitle,
    disambiguation,
    pivot: activePivot,
    clearPivot: clearSearchPivot,
    unifiedTop,
    movies,
    series,
    animeItems,
    people,
    neighbors,
    neighborsTitle,
    allowAnime,
    liveFetching: wantLiveText && liveSearch.isFetching,
  };
}
