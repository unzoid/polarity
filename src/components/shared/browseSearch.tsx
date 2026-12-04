import { useQuery } from "@tanstack/react-query";
import { useDeferredValue, useEffect, useMemo, useRef, useState, type RefObject } from "react";
import { animeItemName, animeItemToPreview, useAnimeSearchCatalog, withoutAnimeItems } from "../../lib/anime";
import { api } from "../../lib/api";
import {
  applySmartFilters, catalogBound, genreOf, keepWithinLimit, looksLikeTitle, parseSmartQuery,
  searchMinLength, setSearchPhase, setSearchText, trendingPicks, useAddonSearches, useTrending, useViewingLimit,
  type ParsedSmartQuery,
} from "../../lib/catalog";
import { useSearch, useSmartSearch } from "../../lib/net";
import { useNavigation } from "../../lib/router";
import { usePrefs } from "../../lib/settings";
import type { AnimeItem, ContentType, MetaPreview, SmartSearchItem } from "../../lib/types";
import { Img } from "../Img";

export type ResultScope = "all" | "series" | "movie" | "anime";
export type UnifiedSearchEntry = { kind: "meta"; id: string; item: MetaPreview } | { kind: "anime"; id: string; anime: AnimeItem };

export function useDebouncedValue<T>(value: T, delayMs: number): T {
  const [debounced, setDebounced] = useState(value);
  useEffect(() => { const t = window.setTimeout(() => setDebounced(value), delayMs); return () => window.clearTimeout(t); }, [value, delayMs]);
  return debounced;
}

export function dedupeById<T extends { id: string }>(items: readonly T[]): T[] {
  const seen = new Set<string>();
  return items.filter((item) => !seen.has(item.id) && seen.add(item.id));
}

export function interleave<T>(a: readonly T[], b: readonly T[]): T[] {
  const out: T[] = [];
  for (let i = 0; i < Math.max(a.length, b.length); i++) {
    if (i < a.length) out.push(a[i]);
    if (i < b.length) out.push(b[i]);
  }
  return out;
}

export const foldTitle = (s: string) => s.toLowerCase().replace(/[^a-z0-9]+/g, " ").trim();

export function useTrendingPicks(limit: number, requireBoth = false) {
  const { series, movies } = useTrending();
  return useMemo(() => (requireBoth && (!series || !movies) ? undefined : trendingPicks(series, movies, [], limit)), [series, movies, limit, requireBoth]);
}

export function useSearchInputFocus(active: boolean, input: RefObject<HTMLInputElement | null>) {
  useEffect(() => { active ? input.current?.focus({ preventScroll: true }) : input.current?.blur(); }, [active, input]);
}

export function smartHitToAnimeItem(hit: SmartSearchItem): AnimeItem {
  const p = hit.preview, yearMatch = p.releaseInfo?.match(/\d{4}/);
  return {
    id: p.id, type: p.type, titles: { english: p.name }, name: p.name, poster: p.poster, background: p.background,
    logo: p.logo, logos: p.logos, description: p.description, year: yearMatch ? Number(yearMatch[0]) : undefined,
    genres: p.genres, format: p.type === "movie" ? "MOVIE" : "TV",
  };
}

export function SearchClearGlyph({ stroke }: { stroke: string }) {
  return <svg width="18" height="18" viewBox="0 0 18 18" aria-hidden><circle cx="9" cy="9" r="9" fill="currentColor" /><path d="M6 6l6 6M12 6l-6 6" stroke={stroke} strokeWidth="1.8" strokeLinecap="round" /></svg>;
}

export function SearchClearButton({ className, stroke, inputRef }: { className: string; stroke: string; inputRef: RefObject<HTMLInputElement | null> }) {
  return (
    <button type="button" className={className} aria-label="Clear" onPointerDown={(e) => e.preventDefault()} onClick={() => { setSearchText(""); inputRef.current?.focus(); }}>
      <SearchClearGlyph stroke={stroke} />
    </button>
  );
}

export function AnimeSearchPoster({ prefix, anime }: { prefix: "dk" | "ph"; anime: AnimeItem }) {
  const { navigate } = useNavigation(), { animeTitles } = usePrefs(), [failed, setFailed] = useState(false);
  const title = animeItemName(anime, animeTitles);
  const src = prefix === "dk" ? anime.poster ?? anime.background : anime.poster;
  useEffect(() => setFailed(false), [src]);
  return (
    <button
      type="button" className={prefix === "dk" ? "dk-poster scheme-dark" : "ph-poster"} data-origin="4" aria-label={title}
      onClick={() => navigate({ name: "detail", type: anime.type, id: anime.id, preview: animeItemToPreview(anime, animeTitles), season: anime.seasonHint })}
    >
      {!failed && src
        ? <Img src={src} fallbacks={prefix === "dk" && anime.poster && anime.background ? [anime.background] : undefined} alt="" loading="lazy" decoding="async" draggable={false} onFail={() => setFailed(true)} />
        : <span className={`${prefix}-poster-name`}>{title}</span>}
    </button>
  );
}

export function useBasicSearch(query: string, { includeAddons = false }: { includeAddons?: boolean } = {}) {
  const { animeEnabled } = usePrefs(), hasQuery = query.length >= searchMinLength(query);
  const search = useSearch(hasQuery ? query : "");
  const anime = useAnimeSearchCatalog(animeEnabled && hasQuery ? query : "");
  const fromAddons = useAddonSearches(includeAddons && hasQuery ? query : "");
  return {
    ...search, hasQuery, animeEnabled, anime, fromAddons,
    movies: withoutAnimeItems(search.data?.movies, anime.items),
    series: withoutAnimeItems(search.data?.series, anime.items),
    people: search.data?.people ?? [],
    genre: hasQuery ? genreOf(query) : undefined,
  };
}

export function useSmartFilterChips(resetKey: string, query: string, stripChips = false) {
  const [dismissedChips, setDismissedChips] = useState<Set<string>>(() => new Set());
  useEffect(() => setDismissedChips(new Set()), [resetKey]);
  const smart = useMemo(() => parseSmartQuery(query), [query]);
  const parsed = useMemo(() => (stripChips ? { ...smart, chips: [], genres: [], textQuery: query.trim() } : smart), [stripChips, smart, query]);
  const activeChips = useMemo(() => parsed.chips.filter((c) => !dismissedChips.has(c.id)), [parsed.chips, dismissedChips]);
  return {
    smart, parsed, dismissedChips, activeChips,
    activeTypeChip: activeChips.find((c) => c.kind === "type")?.mediaType,
    activeGenreChip: activeChips.find((c) => c.kind === "genre")?.genre,
    dismissChip: (id: string) => setDismissedChips((prev) => new Set(prev).add(id)),
  };
}

function useSmartCatalog(parsed: ParsedSmartQuery, dismissed: ReadonlySet<string>, enabled: boolean) {
  const viewing = useViewingLimit();
  const activeChips = useMemo(() => parsed.chips.filter((c) => !dismissed.has(c.id)), [parsed.chips, dismissed]);
  const genres = activeChips.filter((c) => c.kind === "genre" && c.genre).map((c) => c.genre!);
  const mediaType = activeChips.find((c) => c.kind === "type")?.mediaType;
  const decade = activeChips.find((c) => c.kind === "decade")?.yearRange;
  const types: ContentType[] = mediaType === "movie" ? ["movie"] : mediaType === "series" ? ["series"] : ["movie", "series"];

  return useQuery({
    queryKey: ["smart-search-catalog", [genres.join(","), types.join(","), decade?.join("-") ?? ""].join("|")],
    enabled: enabled && (genres.length > 0 || !!decade || activeChips.some((c) => c.kind === "rating")),
    staleTime: 10 * 60_000,
    queryFn: async () => {
      const catalogs = decade && decade[0] < 2010 ? ["classics", "top_rated", "popular"] : ["popular", "top_rated"];
      const jobs = types.flatMap((ty) =>
        (genres.length ? genres.slice(0, 2) : [undefined]).flatMap((g) =>
          catalogs.flatMap((cat) =>
            (cat === "popular" ? [0, 20] : [0]).map((skip) =>
              api.catalog(ty, cat, skip, g, catalogBound(ty)).then((items) => ({ type: ty, items })).catch(() => ({ type: ty, items: [] as MetaPreview[] })),
            ),
          ),
        ),
      );
      const res = await Promise.all(jobs);
      return {
        movies: dedupeById(res.filter((r) => r.type === "movie").flatMap((r) => r.items)),
        series: dedupeById(res.filter((r) => r.type === "series").flatMap((r) => r.items)),
      };
    },
    select: (res) => ({ movies: keepWithinLimit(res.movies, viewing), series: keepWithinLimit(res.series, viewing) }),
  });
}

export function useDeskSearchController(text: string) {
  const fastQuery = useDebouncedValue(text, 65), query = useDebouncedValue(text, 220);
  const [scope, setScope] = useState<ResultScope>("all");
  useEffect(() => setScope("all"), [text]);

  const deferred = useDeferredValue(query);
  const { animeEnabled, animeTitles } = usePrefs();
  const rawSmart = useMemo(() => parseSmartQuery(deferred), [deferred]);
  const smartInstant = useSmartSearch(fastQuery);
  const smartData = smartInstant.data, smartHits = useMemo(() => smartData?.hits ?? [], [smartData?.hits]);

  const literal = useSearch(rawSmart.chips.length ? deferred : "");
  const literalSettled = !rawSmart.chips.length || (!!literal.data && !literal.isPlaceholderData) || literal.isError;
  const isTitle = !!rawSmart.chips.length && !!literal.data && !literal.isPlaceholderData && looksLikeTitle(deferred, [...literal.data.movies, ...literal.data.series]);
  const { parsed, dismissedChips, activeChips, activeTypeChip, dismissChip } = useSmartFilterChips(text, deferred, isTitle);
  const pureFilterQuery = activeChips.length > 0 && parsed.textQuery.length < searchMinLength(parsed.textQuery);

  const textSearch = useSearch(pureFilterQuery ? "" : deferred);
  const smartCatalog = useSmartCatalog(parsed, dismissedChips, pureFilterQuery);
  const rawMovies = pureFilterQuery ? smartCatalog.data?.movies : textSearch.data?.movies;
  const rawSeries = pureFilterQuery ? smartCatalog.data?.series : textSearch.data?.series;
  const isError = pureFilterQuery ? smartCatalog.isError : textSearch.isError;
  const liveReady = literalSettled && (pureFilterQuery ? !!smartCatalog.data : !!textSearch.data && !textSearch.isPlaceholderData);
  const refetch = pureFilterQuery ? smartCatalog.refetch : textSearch.refetch;

  const allowAnime = animeEnabled && activeTypeChip !== "movie" && activeTypeChip !== "series";
  const anime = useAnimeSearchCatalog(allowAnime && !pureFilterQuery ? deferred : allowAnime && activeTypeChip === "anime" ? (parsed.genres[0] ?? "anime") : "");
  const smartMoviePreviews = useMemo(() => smartHits.filter((h) => h.mediaType === "movie").map((h) => h.preview), [smartHits]);
  const smartSeriesPreviews = useMemo(() => smartHits.filter((h) => h.mediaType === "series").map((h) => h.preview), [smartHits]);
  const smartAnimeItems = useMemo(() => (allowAnime ? smartHits.filter((h) => h.mediaType === "anime").map(smartHitToAnimeItem) : []), [allowAnime, smartHits]);
  const liveMetaById = useMemo(() => new Map([...(rawMovies ?? []), ...(rawSeries ?? [])].map((m) => [m.id, m])), [rawMovies, rawSeries]);
  const liveAnimeById = useMemo(() => new Map((anime.items ?? []).map((a) => [a.id, a])), [anime.items]);

  const liveHasStrongTitle = useMemo(() => {
    const nq = foldTitle(deferred), words = nq.split(" ").filter((w) => w.length > 1);
    return !!words.length && [...(rawMovies ?? []).slice(0, 3), ...(rawSeries ?? []).slice(0, 3)].some((m) => {
      const nt = foldTitle(m.name);
      return nt === nq || words.every((w) => nt.includes(w));
    });
  }, [deferred, rawMovies, rawSeries]);

  const wordCount = fastQuery.trim().split(/\s+/).filter(Boolean).length;
  const isFuzzyMode = smartData?.mode === "fuzzy" && !!smartData.correctedTitle;
  const smartActive = !pureFilterQuery && smartHits.length > 0 && (isFuzzyMode || (smartData?.signals.length ?? 0) > 0 || (smartData?.mode === "semantic" && wordCount >= 3 && !liveHasStrongTitle));
  const smartLeads = !pureFilterQuery && smartHits.length > 0 && (isFuzzyMode || !liveReady || smartActive);

  const lastDoneQuery = useRef("");
  const stillWorking = !pureFilterQuery && (text !== query || !literalSettled || textSearch.isFetching || smartInstant.isFetching || (allowAnime && anime.loading));
  useEffect(() => {
    if (!smartActive) return setSearchPhase("idle");
    if (stillWorking) return setSearchPhase("searching");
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
    return dedupeById(smartLeads || !live.length ? [...smartAnimeItems.map((s) => liveAnimeById.get(s.id) ?? s), ...live] : [...live, ...smartAnimeItems]);
  }, [allowAnime, anime.items, smartAnimeItems, liveAnimeById, smartLeads]);

  const animeIdSet = useMemo(() => new Set(animeItems.map((a) => a.id)), [animeItems]);
  const movies = useMemo(() => applySmartFilters(withoutAnimeItems(liveReady ? rawMovies : smartMoviePreviews.length ? smartMoviePreviews : rawMovies, animeItems), parsed, dismissedChips) ?? [], [liveReady, rawMovies, smartMoviePreviews, animeItems, parsed, dismissedChips]);
  const series = useMemo(() => applySmartFilters(withoutAnimeItems(liveReady ? rawSeries : smartSeriesPreviews.length ? smartSeriesPreviews : rawSeries, animeItems), parsed, dismissedChips) ?? [], [liveReady, rawSeries, smartSeriesPreviews, animeItems, parsed, dismissedChips]);

  const unifiedTop = useMemo<UnifiedSearchEntry[]>(() => {
    const seen = new Set<string>(), out: UnifiedSearchEntry[] = [];
    const pushMeta = (m: MetaPreview) => !seen.has(m.id) && seen.add(m.id) && out.push({ kind: "meta", id: `${m.type}:${m.id}`, item: m });
    const pushAnime = (a: AnimeItem) => !seen.has(a.id) && seen.add(a.id) && out.push({ kind: "anime", id: a.id, anime: a });
    const onlyAnime = activeTypeChip === "anime";
    if (smartLeads) {
      for (const h of smartHits) {
        if (seen.has(h.preview.id)) continue;
        if (h.mediaType === "anime") { if (allowAnime) pushAnime(liveAnimeById.get(h.preview.id) ?? smartHitToAnimeItem(h)); }
        else if (!onlyAnime && !animeIdSet.has(h.preview.id)) {
          const upgraded = liveMetaById.get(h.preview.id) ?? h.preview;
          if ((applySmartFilters([upgraded], parsed, dismissedChips)?.length ?? 0) > 0) pushMeta(upgraded);
        }
      }
      if (!onlyAnime) interleave(series, movies).forEach(pushMeta);
      animeItems.forEach(pushAnime);
      return out;
    }
    const nq = foldTitle(deferred), direct: AnimeItem[] = [], rest: AnimeItem[] = [];
    for (const a of animeItems) { const nt = foldTitle(animeItemName(a, animeTitles)); (nq.length >= 3 && (nt === nq || nt.startsWith(nq)) ? direct : rest).push(a); }
    direct.forEach(pushAnime);
    if (!onlyAnime) interleave(series, movies).forEach(pushMeta);
    rest.forEach(pushAnime);
    return out;
  }, [smartLeads, smartHits, allowAnime, liveAnimeById, animeIdSet, liveMetaById, parsed, dismissedChips, activeTypeChip, series, movies, animeItems, deferred, animeTitles]);

  const hasInstantResults = !pureFilterQuery && unifiedTop.length > 0;
  const tabs: { id: ResultScope; label: string; count: number }[] = [
    { id: "all", label: "All", count: unifiedTop.length },
    ...(series.length ? [{ id: "series" as const, label: "Shows", count: series.length }] : []),
    ...(movies.length ? [{ id: "movie" as const, label: "Movies", count: movies.length }] : []),
    ...(allowAnime && (animeItems.length || anime.loading) ? [{ id: "anime" as const, label: "Anime", count: animeItems.length }] : []),
  ];
  return {
    deferred, pureFilterQuery, isFuzzyMode, correctedTitle: smartData?.correctedTitle, activeChips, dismissChip,
    isError, hasInstantResults, ready: hasInstantResults || liveReady, refetch, anime, smartLoading: smartInstant.isLoading,
    unifiedTop, series, movies, animeItems, tabs, activeScope: tabs.some((t) => t.id === scope) ? scope : "all", setScope,
  };
}
