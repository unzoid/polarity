import { useQueryClient, type QueryClient } from "@tanstack/react-query";
import { useCallback, useDeferredValue, useEffect, useMemo, useRef, useState } from "react";
import { ANIME_GENRES, ANIME_TAGS, animeItemName, useAnimeSearchCatalog, withoutAnimeItems } from "../anime";
import { useT } from "../i18n";
import { keys, smartSearchV2Key, useHydrateSmartHits, useSearch, useSmartSearchV2 } from "../net";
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
import { getSearchPhase, searchMinLength, setSearchPhase, setSearchText, useSearchPivot, clearSearchPivot } from "./searchQuery";
import {
  applyHydration,
  foldSearchTitle,
  hasWrappingQuotes,
  isTitleOrFranchiseSmartHit,
  quickRefinersFor,
  smartHitToAnimeItem,
  stripWrappingQuotes,
  titleMatchTier,
  viewingLimitToCertMax,
  type QuickRefiner,
} from "./smartSearch";
import { useViewingLimit, withinLimit, type ViewingLimit } from "./viewingLimit";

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
  /** Optional text setter when a surface manages local search state instead of `useSearchText()` (e.g. TV OSK). */
  onSetText?: (next: string) => void;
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
  /** Forces literal title search for the current disambiguation without injecting double quotes. */
  applyDisambiguation: () => void;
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
  /** True when the active profile has an age viewing limit that may hide mature titles. */
  hasViewingLimit: boolean;
}

const EMPTY_SIGNALS: SmartSignal[] = [];
const EMPTY_RELAXATIONS: SmartRelaxation[] = [];
const EMPTY_HITS: SmartSearchItemV2[] = [];
const EMPTY_PEOPLE: PersonHit[] = [];
const EMPTY_STRINGS: string[] = [];
const MAX_HYDRATE = 24;
const MAX_HYDRATED_CACHE = 600;
const SEMANTIC_JUMP_PULSE_MS = 460;
const SEMANTIC_TYPING_SETTLE_MS = 560;

const hydratedCacheByClient = new WeakMap<QueryClient, Map<string, HydratedMeta>>();
function getHydratedCache(qc: QueryClient): Map<string, HydratedMeta> {
  let map = hydratedCacheByClient.get(qc);
  if (!map) {
    map = new Map<string, HydratedMeta>();
    hydratedCacheByClient.set(qc, map);
  }
  return map;
}

function interleaveEntries<T>(a: readonly T[], b: readonly T[]): T[] {
  const out: T[] = [];
  for (let i = 0; i < Math.max(a.length, b.length); i++) {
    if (i < a.length) out.push(a[i]);
    if (i < b.length) out.push(b[i]);
  }
  return out;
}

interface RankedCandidate {
  rawId: string;
  entry: UnifiedSearchEntry;
  bucket: "movie" | "series" | "anime";
  tier: 0 | 1 | 2 | 3;
  lexicalTier: 0 | 1 | 2 | 3;
  isAnchor: boolean;
  notability: number;
  sourceOrder: number;
}

function sortTierNonAnime(list: RankedCandidate[]): RankedCandidate[] {
  if (list.length <= 1) return list;
  const movies = list.filter((c) => c.bucket === "movie");
  const series = list.filter((c) => c.bucket === "series");
  const byRank = (a: RankedCandidate, b: RankedCandidate) =>
    Number(b.isAnchor) - Number(a.isAnchor) ||
    b.notability - a.notability ||
    a.sourceOrder - b.sourceOrder;
  movies.sort(byRank);
  series.sort(byRank);
  // When both buckets have known notability, let higher-notability franchise parts lead cleanly
  // (e.g. Dune: Part Two before Dune: Prophecy); otherwise interleave series and movies cleanly.
  const anyNotability = list.some((c) => c.notability > 0);
  if (anyNotability) {
    return [...movies, ...series].sort(byRank);
  }
  return interleaveEntries(series, movies);
}

export function isUnifiedEntryWithinLimit(entry: UnifiedSearchEntry, viewing: ViewingLimit): boolean {
  if (viewing.limit === null) return true;
  if (entry.kind === "anime") return !entry.anime.mature && withinLimit(entry.anime, viewing);
  return withinLimit(entry.item, viewing);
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
export function useUnifiedSearch({
  text,
  pivot: pivotOverride,
  publishPhase = false,
  onSetText,
}: UseUnifiedSearchOptions): UnifiedSearchResult {
  const t = useT();
  const qc = useQueryClient();
  const sharedPivot = useSearchPivot();
  const activePivot = pivotOverride !== undefined ? pivotOverride : sharedPivot;
  const trimmed = text.trim();
  const cleanTrimmed = stripWrappingQuotes(trimmed);
  const hasPivot = !!activePivot;
  const hasQuery = hasPivot || cleanTrimmed.length >= searchMinLength(cleanTrimmed);

  const { animeEnabled, animeTitles } = usePrefs();
  const viewing = useViewingLimit();
  const viewingKey = `${viewing.limit ?? "none"}:${viewing.hideUnrated ? 1 : 0}`;
  const lastSettledViewingRef = useRef(viewingKey);
  const certMax = viewingLimitToCertMax(viewing.limit);

  // Dismissed Rust signal IDs & literal disambiguation state, synchronously keyed to the active query/pivot.
  const resetKey = `${trimmed}\0${activePivot?.anchorId ?? ""}`;
  const [session, setSession] = useState<{ key: string; excludeSignals: string[]; forceLiteral: boolean }>({
    key: resetKey,
    excludeSignals: [],
    forceLiteral: false,
  });
  const excludeSignals = session.key === resetKey ? session.excludeSignals : EMPTY_STRINGS;
  const forceLiteral = (session.key === resetKey ? session.forceLiteral : false) || hasWrappingQuotes(trimmed);

  // Adaptive debounce: 0ms on cache hit / paste / vibe-pill jump / pivot for Phase A; 35ms Phase A typing;
  // 0ms on live cache hit, 25ms on jump/mount (so <5ms Phase A settles before live search fires on vibe pills),
  // 110ms while typing character-by-character.
  // Compare raw `text` length delta >= 3 so typing `"fun "` + `"s"` isn't mistaken for a paste/pill jump.
  const prevRawText = useRef(text);
  const prevHasQuery = useRef(hasQuery);
  const [fastQuery, setFastQuery] = useState(trimmed);
  const [netQuery, setNetQuery] = useState(() =>
    hasQuery && !hasPivot && cleanTrimmed.length > 0 && !!qc.getQueryData(keys.search(cleanTrimmed)) ? trimmed : "",
  );

  const previewReq: SmartSearchRequest = useMemo(
    () => ({
      query: trimmed,
      limit: 36,
      excludeSignals,
      allowAnime: animeEnabled,
      certMax: certMax ?? null,
      hideUnrated: viewing.hideUnrated,
      pivot: activePivot ? { ...activePivot, modifier: trimmed } : null,
      ...(forceLiteral ? { forceLiteral: true } : {}),
    }),
    [trimmed, excludeSignals, animeEnabled, certMax, viewing.hideUnrated, activePivot, forceLiteral],
  );

  const cachedFast = hasQuery && !!qc.getQueryData(keys.smartSearchV2(smartSearchV2Key(previewReq)));
  const cachedNet = hasQuery && !hasPivot && cleanTrimmed.length > 0 && !!qc.getQueryData(keys.search(cleanTrimmed));
  const jumped =
    hasQuery && (!prevHasQuery.current || Math.abs(text.length - prevRawText.current.length) >= 3 || hasPivot);
  const immediateFast = hasQuery && (cachedFast || jumped || !fastQuery);
  const immediateNet = hasQuery && cachedNet;
  const activeFastQuery = !hasQuery ? "" : immediateFast ? trimmed : fastQuery;
  const activeNetQuery = !hasQuery ? "" : immediateNet ? trimmed : netQuery;

  // Phase A fast debounce: keyed only on query/pivot transitions so Phase A resolution or state updates never reset timers.
  const prevFastRef = useRef({ text, hasQuery });
  const lastJumpRef = useRef(false);
  useEffect(() => {
    const prev = prevFastRef.current;
    const didJump =
      hasQuery &&
      ((!prev.hasQuery && cleanTrimmed.length >= 4) ||
        Math.abs(text.length - prev.text.length) >= 3 ||
        hasPivot);
    lastJumpRef.current = didJump;
    prevFastRef.current = { text, hasQuery };
    prevRawText.current = text;
    prevHasQuery.current = hasQuery;
    if (!hasQuery) {
      setFastQuery((p) => (p ? "" : p));
      return;
    }
    if (didJump || !prev.hasQuery || cachedFast) {
      setFastQuery((p) => (p === trimmed ? p : trimmed));
      return;
    }
    const tFast = window.setTimeout(() => setFastQuery(trimmed), 35);
    return () => window.clearTimeout(tFast);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [text, trimmed, cleanTrimmed, hasQuery, hasPivot]);

  // Phase B live debounce: isolated from `fastQuery` / `cachedFast` so 25ms jump timers are never cancelled on re-render.
  const prevNetRef = useRef({ text, hasQuery, mounted: true });
  useEffect(() => {
    const prev = prevNetRef.current;
    const didJump =
      hasQuery &&
      ((!prev.hasQuery && cleanTrimmed.length >= 4) ||
        Math.abs(text.length - prev.text.length) >= 3 ||
        hasPivot);
    const isMount = prev.mounted;
    prevNetRef.current = { text, hasQuery, mounted: false };
    if (!hasQuery) {
      setNetQuery((p) => (p ? "" : p));
      return;
    }
    const isCachedNet = !hasPivot && cleanTrimmed.length > 0 && !!qc.getQueryData(keys.search(cleanTrimmed));
    if (isCachedNet) {
      setNetQuery((p) => (p === trimmed ? p : trimmed));
      return;
    }
    const delay = cleanTrimmed.length > 2 && (didJump || isMount) ? 25 : 110;
    const tNet = window.setTimeout(() => setNetQuery(trimmed), delay);
    return () => window.clearTimeout(tNet);
  }, [text, trimmed, cleanTrimmed, hasQuery, hasPivot, qc]);

  const deferredNet = useDeferredValue(activeNetQuery);
  const cleanFastQuery = stripWrappingQuotes(activeFastQuery);
  const cleanNetQuery = stripWrappingQuotes(deferredNet);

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
      ...(forceLiteral ? { forceLiteral: true } : {}),
    }),
    [activeFastQuery, excludeSignals, animeEnabled, certMax, viewing.hideUnrated, activePivot, forceLiteral],
  );

  const smartQuery = useSmartSearchV2(phaseAReq, hasQuery);

  // Strict race-free payload for Phase B gating (`phaseASettled` / `smartHighConfNonTitle`).
  const smartData = useMemo(() => {
    const d = smartQuery.data;
    if (!d || !hasQuery || smartQuery.isPlaceholderData) return undefined;
    if (d.query.trim() !== activeFastQuery.trim()) return undefined;
    lastSettledViewingRef.current = viewingKey;
    return d;
  }, [smartQuery.data, smartQuery.isPlaceholderData, hasQuery, activeFastQuery, viewingKey]);

  // Display-stable payload: while a new keystroke's <5ms Rust query is in flight, retain the
  // prior query's results/mode so cards, pills, and semantic glimmer never drop out or flash
  // skeletons mid-typing. Disambiguation (`forceLiteral`) and viewing-limit changes opt out.
  const displaySmartData = useMemo(() => {
    if (smartData) return smartData;
    if (!hasQuery || forceLiteral) return undefined;
    if (lastSettledViewingRef.current !== viewingKey) return undefined;
    const d = smartQuery.data;
    if (!d || !smartQuery.isPlaceholderData) return undefined;
    return d;
  }, [smartData, hasQuery, forceLiteral, viewingKey, smartQuery.data, smartQuery.isPlaceholderData]);

  const smartHits = displaySmartData?.hits ?? EMPTY_HITS;
  const smartNeighbors = displaySmartData?.neighbors ?? EMPTY_HITS;
  const signals = useMemo(() => {
    const raw = displaySmartData?.signals ?? EMPTY_SIGNALS;
    if (!excludeSignals.length) return raw;
    return raw.filter((s) => !excludeSignals.includes(s.id));
  }, [displaySmartData, excludeSignals]);
  const relaxations = displaySmartData?.relaxations ?? EMPTY_RELAXATIONS;
  const intent = displaySmartData?.intent ?? null;

  const strictSignals = smartData?.signals ?? EMPTY_SIGNALS;
  const strictNonEntitySignals = useMemo(() => strictSignals.filter((s) => s.kind !== "entity"), [strictSignals]);
  const strictIntent = smartData?.intent ?? null;

  // Determine whether non-anime media constraint is active (e.g. "media:movie" or "media:series").
  const hasNonAnimeMediaSignal = useMemo(
    () => signals.some((s) => s.kind === "media" && s.id !== "media:anime" && !s.id.startsWith("media:anime")),
    [signals],
  );
  const onlyAnimeSignal = useMemo(
    () => signals.some((s) => s.id === "media:anime" || s.id === "media:anime_movie" || s.id === "media:anime_series"),
    [signals],
  );
  const nonEntitySignals = useMemo(() => signals.filter((s) => s.kind !== "entity"), [signals]);
  const allowAnime = animeEnabled && !hasNonAnimeMediaSignal;

  const lowerTrimmed = cleanTrimmed.toLowerCase();
  const exactGenre = !hasPivot && cleanTrimmed.length >= searchMinLength(cleanTrimmed) ? genreOf(cleanTrimmed) : undefined;
  const exactAnimeGenre =
    !hasPivot && cleanTrimmed.length > 0
      ? (ANIME_GENRES.find((g) => g.toLowerCase() === lowerTrimmed) ?? ANIME_TAGS.find((t) => t.toLowerCase() === lowerTrimmed))
      : undefined;
  const isPureGenreQuery = !hasPivot && (!!exactGenre || !!exactAnimeGenre);

  // --- Phase B Gate ---
  // Only suppress live text search for explicit pivot or unmistakable high-confidence (>= 0.80)
  // non-title intents (`pivotLike`, `filterBrowse`, or constrained/long `semanticVibe` with `shouldFetchLiveText === false`).
  // Plain 1–3 word non-pivot queries never block behind cold-start `phaseASettled` (except while re-fetching
  // the same query after a signal dismissal / local filter change).
  const queryWordCount = cleanTrimmed ? cleanTrimmed.split(/\s+/).filter(Boolean).length : 0;
  const isRefreshingSameQuery =
    excludeSignals.length > 0 ||
    (smartQuery.isPlaceholderData && smartQuery.data?.query.trim() === activeFastQuery.trim());
  const isShortPlainQuery =
    hasQuery && !hasPivot && !isRefreshingSameQuery && queryWordCount >= 1 && queryWordCount <= 3;
  const phaseASettled = !!smartData || smartQuery.isError;
  const strictOnlyEntitySignals = strictSignals.length > 0 && strictNonEntitySignals.length === 0;
  const smartHighConfNonTitle =
    !forceLiteral &&
    !!smartData &&
    smartData.confidence >= 0.8 &&
    smartData.shouldFetchLiveText === false &&
    (strictIntent?.kind === "pivotLike" ||
      strictIntent?.kind === "filterBrowse" ||
      (strictIntent?.kind === "semanticVibe" && !strictOnlyEntitySignals));

  const shouldRunLiveText =
    hasQuery &&
    !hasPivot &&
    (isPureGenreQuery ||
      forceLiteral ||
      smartQuery.isError ||
      (phaseASettled ? !smartHighConfNonTitle : isShortPlainQuery));

  const wantLiveText = shouldRunLiveText && cleanNetQuery.length >= searchMinLength(cleanNetQuery);

  const liveSearch = useSearch(wantLiveText ? cleanNetQuery : "");
  const netAligned = cleanNetQuery.length >= searchMinLength(cleanNetQuery) && cleanNetQuery === cleanFastQuery;
  const liveMatchesQuery = wantLiveText && !!liveSearch.data && !liveSearch.isPlaceholderData && netAligned;
  const liveData = liveMatchesQuery ? liveSearch.data : undefined;
  const liveErrorMatchesQuery = wantLiveText && liveSearch.isError && !liveSearch.isPlaceholderData && netAligned;

  // Hit AniList/Jikan anime catalog search for pure genre queries or navigational live text searches.
  const wantLiveAnime =
    allowAnime &&
    hasQuery &&
    !hasPivot &&
    cleanNetQuery.length >= searchMinLength(cleanNetQuery) &&
    (isPureGenreQuery || (wantLiveText && strictIntent?.kind !== "person"));
  const animeLive = useAnimeSearchCatalog(wantLiveAnime ? cleanNetQuery : "");
  const liveAnimeItems = useMemo(() => {
    const raw = wantLiveAnime && netAligned ? animeLive.items : undefined;
    if (!raw || viewing.limit === null) return raw;
    return raw.filter((a) => !a.mature && withinLimit(a, viewing));
  }, [wantLiveAnime, netAligned, animeLive.items, viewing]);

  // Cumulative per-QueryClient hydration cache so cards staying on screen across keystrokes
  // NEVER revert their hydrated TMDB poster back to Metahub or trigger redundant hydration calls.
  const hydratedCache = getHydratedCache(qc);
  const hydrateItems = useMemo<HydrateRequestItem[]>(() => {
    if (!smartData) return [];
    const seen = new Set<string>();
    const out: HydrateRequestItem[] = [];
    for (const entry of [...smartData.hits, ...smartData.neighbors.slice(0, 6)]) {
      const h = entry.hit;
      if (seen.has(h.id) || hydratedCache.has(h.id)) continue;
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
  }, [smartData, hydratedCache]);

  const hydrateQuery = useHydrateSmartHits(hydrateItems, hasQuery && hydrateItems.length > 0);
  const hydratedById = useMemo(() => {
    if (hydrateQuery.data?.length) {
      for (const h of hydrateQuery.data) {
        if (hydratedCache.has(h.id)) hydratedCache.delete(h.id);
        hydratedCache.set(h.id, h);
      }
      while (hydratedCache.size > MAX_HYDRATED_CACHE) {
        const oldest = hydratedCache.keys().next().value;
        if (oldest === undefined) break;
        hydratedCache.delete(oldest);
      }
    }
    return new Map(hydratedCache);
  }, [hydrateQuery.data, hydratedCache]);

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

  // Live title dominance: if TMDB/Cinemeta/AniList returned an exact or word-boundary prefix title match
  // and the query has no explicit non-entity filter/pivot constraints, keep title search mode.
  const liveHasDirectTitleMatch = useMemo(() => {
    if (hasPivot || cleanFastQuery.length < searchMinLength(cleanFastQuery)) return false;
    const isDirect = (name: string) => titleMatchTier(name, cleanFastQuery) <= 1;
    if (liveData?.movies.some((m) => isDirect(m.name)) || liveData?.series.some((s) => isDirect(s.name))) {
      return true;
    }
    if (allowAnime && liveAnimeItems?.some((a) => isDirect(animeItemName(a, animeTitles)))) {
      return true;
    }
    return false;
  }, [hasPivot, cleanFastQuery, liveData, allowAnime, liveAnimeItems, animeTitles]);

  const hasExplicitConstraint =
    hasPivot ||
    intent?.kind === "pivotLike" ||
    intent?.kind === "filterBrowse" ||
    nonEntitySignals.length > 0;

  const liveSettledEmpty =
    shouldRunLiveText &&
    ((!!liveData &&
      liveData.movies.length === 0 &&
      liveData.series.length === 0 &&
      (liveData.people?.length ?? 0) === 0) ||
      liveErrorMatchesQuery) &&
    (!wantLiveAnime || (!animeLive.loading && (liveAnimeItems?.length ?? 0) === 0));

  const semanticFallbackOnEmptyLive =
    !isPureGenreQuery &&
    !forceLiteral &&
    liveSettledEmpty &&
    !!displaySmartData &&
    smartHits.length > 0 &&
    intent?.kind === "semanticVibe" &&
    displaySmartData.confidence >= 0.48 &&
    (queryWordCount >= 3 || signals.length > 0);

  const smartConfident =
    hasPivot ||
    semanticFallbackOnEmptyLive ||
    (!!displaySmartData &&
      displaySmartData.confidence >= 0.65 &&
      (smartHits.length > 0 || relaxations.length > 0 || nonEntitySignals.length > 0 || intent?.kind === "filterBrowse"));

  const rawSemanticIntent =
    !isPureGenreQuery &&
    !forceLiteral &&
    smartConfident &&
    (hasPivot ||
      intent?.kind === "semanticVibe" ||
      intent?.kind === "filterBrowse" ||
      intent?.kind === "pivotLike" ||
      (nonEntitySignals.length > 0 &&
        intent?.kind !== "exactTitle" &&
        intent?.kind !== "fuzzyTitle" &&
        intent?.kind !== "person"));

  const isSemanticMode =
    rawSemanticIntent && !(liveHasDirectTitleMatch && !hasExplicitConstraint && !smartHighConfNonTitle);

  const people = liveData?.people ?? EMPTY_PEOPLE;
  const peopleLeads =
    intent?.kind === "person" ||
    (people.length > 0 && !isSemanticMode && foldSearchTitle(people[0].name) === foldSearchTitle(cleanFastQuery));

  // Build unified results: strictly order-stable in semantic mode, cleanly tiered without neighbor pollution in title mode.
  const { unifiedTop, movies, series, animeItems } = useMemo(() => {
    const seen = new Set<string>();
    const top: UnifiedSearchEntry[] = [];
    const movieList: UnifiedSearchEntry[] = [];
    const seriesList: UnifiedSearchEntry[] = [];
    const animeList: UnifiedSearchEntry[] = [];

    const pushEntry = (entry: UnifiedSearchEntry, bucket: "movie" | "series" | "anime") => {
      if (!isUnifiedEntryWithinLimit(entry, viewing)) return;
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

    // High-confidence semantic / filter / pivot mode:
    // Keep exact Rust relevance order; Phase B ONLY hydrates art/ratings strictly in-place.
    if (isSemanticMode) {
      for (const h of smartHits) {
        if (h.hit.mediaType === "anime") {
          if (!allowAnime) continue;
          pushEntry(upgradeAnime(h), "anime");
        } else if (!onlyAnimeSignal) {
          pushEntry(upgradeMeta(h), h.hit.mediaType === "movie" ? "movie" : "series");
        }
      }
      return { unifiedTop: top, movies: movieList, series: seriesList, animeItems: animeList };
    }

    // Non-semantic mode while live catalog results haven't arrived yet:
    if (!liveData) {
      if (isPureGenreQuery) {
        for (const h of smartHits) {
          if (h.hit.mediaType === "anime") {
            if (!allowAnime) continue;
            pushEntry(upgradeAnime(h), "anime");
          } else if (!onlyAnimeSignal) {
            pushEntry(upgradeMeta(h), h.hit.mediaType === "movie" ? "movie" : "series");
          }
        }
        if (allowAnime && liveAnimeItems?.length) {
          for (const a of liveAnimeItems) {
            pushEntry({ kind: "anime", id: a.id, anime: a }, "anime");
          }
        }
        return { unifiedTop: top, movies: movieList, series: seriesList, animeItems: animeList };
      }

      // Only surface Phase A hits that actually match the title/franchise (never "Similar vibe" neighbors!).
      const isPersonIntent = intent?.kind === "person";
      for (const h of smartHits) {
        const keep = isPersonIntent ? h.hit.matchReasons.length > 0 : isTitleOrFranchiseSmartHit(h.hit, cleanFastQuery);
        if (!keep) continue;
        if (h.hit.mediaType === "anime") {
          if (!allowAnime) continue;
          pushEntry(upgradeAnime(h), "anime");
        } else if (!onlyAnimeSignal) {
          pushEntry(upgradeMeta(h), h.hit.mediaType === "movie" ? "movie" : "series");
        }
      }
      return { unifiedTop: top, movies: movieList, series: seriesList, animeItems: animeList };
    }

    // Navigational / ExactTitle / FuzzyTitle / Person / Live Title mode with live TMDB/Cinemeta + AniList ready:
    // Dedupe by rawId first, then rank cleanly in Tiers 0..3 without semantic-neighbor pollution.
    const smartById = new Map<string, SmartSearchItemV2>();
    for (const h of smartHits) smartById.set(h.hit.id, h);

    const anchorId = intent && (intent.kind === "exactTitle" || intent.kind === "fuzzyTitle") ? intent.anchorId : null;
    const isPersonIntent = intent?.kind === "person";

    const byId = new Map<string, RankedCandidate>();
    let seq = 0;

    const addCandidate = (
      rawId: string,
      entry: UnifiedSearchEntry,
      bucket: "movie" | "series" | "anime",
      title: string,
      hit?: SmartHit,
    ) => {
      if (byId.has(rawId) || !isUnifiedEntryWithinLimit(entry, viewing)) return;
      const lexicalTier = titleMatchTier(title, cleanFastQuery);
      let tier = lexicalTier;
      if (hit?.exactTitle) tier = 0;
      else if (rawId === anchorId) tier = (Math.min(tier, 1) as 0 | 1 | 2 | 3);
      else if (tier > 1 && hit?.matchReasons.some((r) => /franchise/i.test(r))) tier = 1;
      byId.set(rawId, {
        rawId,
        entry,
        bucket,
        tier,
        lexicalTier,
        isAnchor: rawId === anchorId,
        notability: hit?.notability ?? 0,
        sourceOrder: seq++,
      });
    };

    const liveAnimeArr = allowAnime ? (liveAnimeItems ?? []) : [];
    const liveMoviesClean = withoutAnimeItems(liveData.movies, liveAnimeArr) ?? [];
    const liveSeriesClean = withoutAnimeItems(liveData.series, liveAnimeArr) ?? [];

    if (!onlyAnimeSignal) {
      for (const m of interleaveEntries(liveSeriesClean, liveMoviesClean)) {
        const smart = smartById.get(m.id);
        const hydrated = hydratedById.get(m.id);
        const merged = applyHydration(m, hydrated);
        const bucket = m.type === "movie" ? "movie" : "series";
        addCandidate(m.id, { kind: "meta", id: `${merged.type}:${merged.id}`, item: merged, hit: smart?.hit, hydrated }, bucket, merged.name, smart?.hit);
      }
    }

    for (const a of liveAnimeArr) {
      const smart = smartById.get(a.id);
      const hydrated = hydratedById.get(a.id);
      addCandidate(a.id, { kind: "anime", id: a.id, anime: a, hit: smart?.hit, hydrated }, "anime", animeItemName(a, animeTitles), smart?.hit);
    }

    // Only merge local Phase A hits that lexically match the title/franchise (or person/genre browse);
    // keep "Similar vibe" / "Similar" neighbors strictly in the dedicated `neighbors` shelf.
    for (const h of smartHits) {
      if (byId.has(h.hit.id)) continue;
      const keep = isPersonIntent
        ? h.hit.matchReasons.length > 0
        : (isPureGenreQuery && intent?.kind === "filterBrowse") || isTitleOrFranchiseSmartHit(h.hit, cleanFastQuery);
      if (!keep) continue;
      if (h.hit.mediaType === "anime") {
        if (!allowAnime) continue;
        const entry = upgradeAnime(h);
        const title = entry.kind === "anime" ? animeItemName(entry.anime, animeTitles) : h.hit.title;
        addCandidate(h.hit.id, entry, "anime", title, h.hit);
      } else if (!onlyAnimeSignal) {
        const entry = upgradeMeta(h);
        const bucket = h.hit.mediaType === "movie" ? "movie" : "series";
        addCandidate(h.hit.id, entry, bucket, h.hit.title, h.hit);
      }
    }

    const candidates = [...byId.values()];
    const tier0 = candidates.filter((c) => c.tier === 0).sort(
      (a, b) =>
        Number(a.lexicalTier !== 0) - Number(b.lexicalTier !== 0) ||
        Number(b.isAnchor) - Number(a.isAnchor) ||
        b.notability - a.notability ||
        a.sourceOrder - b.sourceOrder,
    );
    const tier1NonAnime = sortTierNonAnime(candidates.filter((c) => c.tier === 1 && c.bucket !== "anime"));
    const tier1Anime = candidates.filter((c) => c.tier === 1 && c.bucket === "anime").sort((a, b) => b.notability - a.notability || a.sourceOrder - b.sourceOrder);
    const tier2NonAnime = sortTierNonAnime(candidates.filter((c) => c.tier === 2 && c.bucket !== "anime"));
    const tier2Anime = candidates.filter((c) => c.tier === 2 && c.bucket === "anime").sort((a, b) => b.notability - a.notability || a.sourceOrder - b.sourceOrder);
    const tier3Series = candidates.filter((c) => c.tier === 3 && c.bucket === "series");
    const tier3Movies = candidates.filter((c) => c.tier === 3 && c.bucket === "movie");
    const tier3Anime = candidates.filter((c) => c.tier === 3 && c.bucket === "anime");

    const ordered = [
      ...tier0,
      ...tier1NonAnime,
      ...tier1Anime,
      ...tier2NonAnime,
      ...tier2Anime,
      ...interleaveEntries(tier3Series, tier3Movies),
      ...tier3Anime,
    ];

    for (const c of ordered) {
      pushEntry(c.entry, c.bucket);
    }

    return { unifiedTop: top, movies: movieList, series: seriesList, animeItems: animeList };
  }, [
    smartHits,
    hydratedById,
    liveMetaById,
    liveAnimeById,
    isSemanticMode,
    liveData,
    allowAnime,
    onlyAnimeSignal,
    intent,
    cleanFastQuery,
    liveAnimeItems,
    animeTitles,
    isPureGenreQuery,
    viewing,
  ]);

  // Dedicated "More Like <Title>" neighbors shelf preserved on ExactTitle / FuzzyTitle queries
  // (excluding any franchise/title hits already displayed in `unifiedTop`).
  const topIds = useMemo(
    () => new Set(unifiedTop.map((e) => (e.kind === "anime" ? e.anime.id : e.item.id))),
    [unifiedTop],
  );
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
      if (seen.has(n.hit.id) || topIds.has(n.hit.id)) continue;
      if (n.hit.mediaType === "anime" && !allowAnime) continue;
      const hydrated = hydratedById.get(n.hit.id);
      const entry = entryFromSmart(n, hydrated);
      if (!isUnifiedEntryWithinLimit(entry, viewing)) continue;
      seen.add(n.hit.id);
      out.push(entry);
    }
    return { neighbors: out, neighborsTitle: out.length ? t("browse.search.moreLike", { title: anchorTitle }) : null };
  }, [smartNeighbors, intent, allowAnime, hydratedById, topIds, viewing, t]);

  const correctedTitle =
    intent?.kind === "fuzzyTitle"
      ? intent.correctedTitle
      : displaySmartData?.mode === "fuzzy" && displaySmartData.correctedTitle
        ? displaySmartData.correctedTitle
        : null;

  const disambiguation =
    !forceLiteral && displaySmartData?.disambiguationQuery && displaySmartData?.disambiguationLabel
      ? { query: stripWrappingQuotes(displaySmartData.disambiguationQuery), label: displaySmartData.disambiguationLabel }
      : null;

  const quickRefiners = useMemo(
    () => (isSemanticMode ? quickRefinersFor(signals, animeEnabled, t) : []),
    [isSemanticMode, signals, animeEnabled, t],
  );

  // Optical beam & aurora phase:
  // - Stays completely idle for regular title typing (never flashes on normal keystrokes).
  // - Engages `"searching"` immediately when semantic mode (or typo correction) is detected,
  //   stays continuously active across further keystrokes without resetting, and settles ONCE
  //   (firing the completion ring once) only after typing + queries have genuinely quieted.
  const lastDoneKey = useRef("");
  const wasSemanticRef = useRef(false);
  const lastSemanticKeyRef = useRef("");
  const lastEditAtRef = useRef(0);
  const semanticStartedByJumpRef = useRef(false);
  const isTyping = trimmed !== activeFastQuery;
  const stillWorking =
    hasQuery &&
    (isTyping || smartQuery.isFetching || (wantLiveText && (liveSearch.isFetching || (wantLiveAnime && animeLive.loading))));
  const excludeKey = excludeSignals.join(",");

  useEffect(() => {
    if (!publishPhase) return;
    const semanticActive = hasQuery && (isSemanticMode || !!correctedTitle);
    if (!semanticActive) {
      wasSemanticRef.current = false;
      lastSemanticKeyRef.current = "";
      lastDoneKey.current = "";
      semanticStartedByJumpRef.current = false;
      setSearchPhase("idle");
      return;
    }

    const key = `${trimmed.toLowerCase()}\0${activePivot?.anchorId ?? ""}\0${excludeKey}`;
    const justEntered = !wasSemanticRef.current;
    const keyChanged = lastSemanticKeyRef.current !== key;

    if (justEntered || keyChanged) {
      wasSemanticRef.current = true;
      lastSemanticKeyRef.current = key;
      lastEditAtRef.current = Date.now();
      semanticStartedByJumpRef.current = justEntered && (lastJumpRef.current || hasPivot);
      setSearchPhase("searching");
    } else if (stillWorking) {
      setSearchPhase("searching");
    }

    if (stillWorking) return;

    // Already settled for this exact query & signal set — do nothing (prevents random re-triggers).
    if (getSearchPhase() === "settled" && lastDoneKey.current === key) return;

    const targetDelay = semanticStartedByJumpRef.current ? SEMANTIC_JUMP_PULSE_MS : SEMANTIC_TYPING_SETTLE_MS;
    const remaining = Math.max(0, targetDelay - (Date.now() - lastEditAtRef.current));
    const t = window.setTimeout(() => {
      const wasSearching = getSearchPhase() === "searching";
      const shouldSpin = wasSearching && key.length > 0 && lastDoneKey.current !== key;
      if (shouldSpin) lastDoneKey.current = key;
      setSearchPhase("settled", shouldSpin);
    }, remaining);
    return () => window.clearTimeout(t);
  }, [publishPhase, hasQuery, isSemanticMode, correctedTitle, stillWorking, trimmed, activePivot?.anchorId, excludeKey, hasPivot]);

  const dismissSignal = useCallback(
    (id: string) => {
      if (id.startsWith("pivot:") && activePivot) {
        clearSearchPivot();
        return;
      }
      setSession((prev) => {
        const cur = prev.key === resetKey ? prev : { key: resetKey, excludeSignals: [], forceLiteral: false };
        if (cur.excludeSignals.includes(id)) return cur;
        return { ...cur, excludeSignals: [...cur.excludeSignals, id] };
      });
    },
    [activePivot, resetKey],
  );

  const applyRelaxation = useCallback(
    (dropSignalId: string) => {
      if (dropSignalId.startsWith("pivot:") && activePivot) {
        clearSearchPivot();
        return;
      }
      setSession((prev) => {
        const cur = prev.key === resetKey ? prev : { key: resetKey, excludeSignals: [], forceLiteral: false };
        if (cur.excludeSignals.includes(dropSignalId)) return cur;
        return { ...cur, excludeSignals: [...cur.excludeSignals, dropSignalId] };
      });
    },
    [activePivot, resetKey],
  );

  const applyDisambiguation = useCallback(() => {
    if (!disambiguation) return;
    clearSearchPivot();
    const target = stripWrappingQuotes(disambiguation.query);
    if (target && target.toLowerCase() !== cleanTrimmed.toLowerCase()) {
      (onSetText ?? setSearchText)(target);
      setSession({ key: `${target}\0`, excludeSignals: [], forceLiteral: true });
      return;
    }
    setSession({ key: `${trimmed}\0`, excludeSignals: [], forceLiteral: true });
  }, [disambiguation, cleanTrimmed, trimmed, onSetText]);

  const liveFetching = shouldRunLiveText && (liveSearch.isFetching || !netAligned);
  const hasResults = unifiedTop.length > 0 || people.length > 0;
  const ready =
    hasResults ||
    (!shouldRunLiveText && phaseASettled) ||
    (shouldRunLiveText && (!!liveData || liveErrorMatchesQuery));
  const loading = hasQuery && !ready;
  const isError = shouldRunLiveText && liveErrorMatchesQuery && !hasResults;

  const refetch = useCallback(() => {
    void smartQuery.refetch();
    if (wantLiveText) void liveSearch.refetch();
    if (wantLiveAnime) animeLive.retry();
  }, [smartQuery, wantLiveText, liveSearch, wantLiveAnime, animeLive]);

  return {
    query: cleanTrimmed,
    hasQuery,
    fastQuery: cleanFastQuery,
    liveQuery: cleanNetQuery,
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
    applyDisambiguation,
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
    liveFetching,
    hasViewingLimit: viewing.limit !== null,
  };
}
