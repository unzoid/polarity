import { keepPreviousData, type QueryClient, useQueries, useQuery, useMutation, useQueryClient } from "@tanstack/react-query";
import { libraryToggled } from "../library/libraryEvents";
import { startTransition, useCallback, useMemo } from "react";
import { api } from "../api";
import { errorCode } from "../errors";
import { LruSet } from "../lru";
import { sync } from "../account/sync";
import { isKitsuId } from "../anime/kitsu";
import { usePref } from "../settings/prefs";
import { keys } from "./queryKeys";
import { searchMinLength } from "../catalog/searchQuery";
import { queryClient } from "./queryClient";
import { catalogBound, keepWithinLimit, useViewingLimit, withinLimit } from "../catalog/viewingLimit";
import { loadCoordinator, TIER } from "./limiter";
import type { TabRoute } from "../router";
import type {
  ContentType,
  HydrateRequestItem,
  LibraryItem,
  Meta,
  MetaPreview,
  PersonPage,
  Progress,
  RankedStream,
  SearchResults,
  Settings,
  SmartSearchRequest,
  SmartSearchResponse,
  SmartSearchResponseV2,
  StreamsResult,
} from "../types";

export { keys, queryClient };

/** Local SQLite-backed queries: fresh across immediate tab/page switches; every mutation explicitly invalidates them. */
const LOCAL_STALE = 30_000;
const HOUR = 60 * 60_000;
const STREAMS_STALE = 20 * 60_000;
const STREAMS_PARTIAL_FAIL_STALE = 30_000;

function useWithinLimit<T>(pick: (data: T, keep: <M extends MetaPreview>(list: M[]) => M[]) => T) {
  const viewing = useViewingLimit();
  // eslint-disable-next-line react-hooks/exhaustive-deps
  const select = useCallback((data: T) => pick(data, (list) => keepWithinLimit(list, viewing)), [viewing]);
  return viewing.limit === null ? undefined : select;
}
const useListWithinLimit = () => useWithinLimit((list: MetaPreview[], keep) => keep(list));

export const useCatalog = (type: ContentType, id: string, genre?: string, enabled = true) =>
  useQuery({ queryKey: keys.catalog(type, id, genre), queryFn: () => api.catalog(type, id, 0, genre, catalogBound(type)), enabled, select: useListWithinLimit() });
export const useRecommend = (type: ContentType, id: string, enabled = true) =>
  useQuery({ queryKey: keys.recommend(type, id), queryFn: () => api.recommend(type, id), enabled, staleTime: HOUR, gcTime: 2 * HOUR, select: useListWithinLimit() });
export const useCollection = (id: number | undefined, enabled = true) =>
  useQuery({ queryKey: keys.collection(id ?? 0), queryFn: () => api.collection(id!), enabled: enabled && id != null, staleTime: 6 * HOUR, gcTime: 6 * HOUR, select: useListWithinLimit() });

export const usePerson = (id: number) =>
  useQuery({
    queryKey: keys.person(id), queryFn: () => api.person(id), staleTime: 6 * HOUR, gcTime: 6 * HOUR, retry: 1,
    select: useWithinLimit((p: PersonPage, keep) => ({
      ...p, acting: p.acting && keep(p.acting), directing: p.directing && keep(p.directing), writing: p.writing && keep(p.writing),
    })),
  });

export const metaQuery = (type: ContentType, id: string) => ({
  queryKey: keys.meta(type, id), queryFn: () => api.meta(type, id), staleTime: HOUR, gcTime: 2 * HOUR,
});
export const useMeta = (type: ContentType, id: string, enabled = true) => useQuery({ ...metaQuery(type, id), enabled });
export const cachedLookup = (qc: QueryClient) => ({
  search: (query: string) => qc.fetchQuery({ queryKey: keys.search(query), queryFn: () => api.search(query) }),
  meta: (type: ContentType, id: string) => qc.fetchQuery(metaQuery(type, id)),
});

const animeLangStreamCache = new WeakMap<RankedStream, RankedStream>();
const animeResultCacheAll = new WeakMap<StreamsResult, StreamsResult>();
const animeResultCacheNo4k = new WeakMap<StreamsResult, StreamsResult>();

function withAnimeDefaultLang(r: RankedStream): RankedStream {
  if (r.quality.languages?.length) return r;
  let cached = animeLangStreamCache.get(r);
  if (!cached) {
    cached = { ...r, quality: { ...r.quality, languages: ["ja"] } };
    animeLangStreamCache.set(r, cached);
  }
  return cached;
}

export function applyAnimeStreamsTransform(d: StreamsResult, anime: boolean, animeNo4k: boolean): StreamsResult {
  if (!anime) return d;
  const cache = animeNo4k ? animeResultCacheNo4k : animeResultCacheAll;
  const hit = cache.get(d);
  if (hit) return hit;

  let changed = false;
  const out: RankedStream[] = [];
  for (let i = 0; i < d.streams.length; i++) {
    const r = d.streams[i];
    if (animeNo4k && (r.quality.resolution ?? 0) >= 2160) {
      changed = true;
      continue;
    }
    const mapped = withAnimeDefaultLang(r);
    if (mapped !== r) changed = true;
    out.push(mapped);
  }
  const result = changed
    ? { ...d, hidden: (d.hidden ?? 0) + (d.streams.length - out.length), streams: out }
    : d;
  cache.set(d, result);
  return result;
}

function useStreamsSelect(videoId: string | undefined) {
  const anime = useIsAnime(videoId);
  const animeNo4k = usePref("animeNo4k");
  const select = useCallback((d: StreamsResult): StreamsResult => applyAnimeStreamsTransform(d, true, animeNo4k), [animeNo4k]);
  return anime ? select : undefined;
}

const partialTokens = new Map<string, number>();
let partialSeq = 0;
const bypassNextStreams = new Set<string>();

export const streamsQuery = (type: ContentType, videoId: string, opts?: { bypassCache?: boolean }) => ({
  queryKey: keys.streams(type, videoId),
  queryFn: async (ctx?: { client?: QueryClient }) => {
    const targetClient = ctx?.client ?? queryClient;
    const partial = keys.streamsPartial(type, videoId);
    const tokenKey = `${type}\0${videoId}`;
    const hadActiveToken = partialTokens.has(tokenKey);
    const token = ++partialSeq;
    partialTokens.set(tokenKey, token);
    const bypassCache = bypassNextStreams.delete(tokenKey) || !!opts?.bypassCache;
    if (bypassCache || hadActiveToken) targetClient.removeQueries({ queryKey: partial });
    let done = false;
    let sawFirstNonEmpty = false;
    try {
      return await api.streams(
        type,
        videoId,
        (so) => {
          if (done || partialTokens.get(tokenKey) !== token) return;
          if (!sawFirstNonEmpty && so.streams.length > 0) {
            sawFirstNonEmpty = true;
            targetClient.setQueryData(partial, so);
          } else {
            startTransition(() => {
              if (!done && partialTokens.get(tokenKey) === token) {
                targetClient.setQueryData(partial, so);
              }
            });
          }
        },
        bypassCache ? { bypassCache: true } : undefined,
      );
    } finally {
      done = true;
      if (partialTokens.get(tokenKey) === token) {
        partialTokens.delete(tokenKey);
        targetClient.removeQueries({ queryKey: partial });
      }
    }
  },
  retry: false,
  staleTime: ({ state }: { state: { data?: StreamsResult } }) => {
    const d = state.data;
    if (!d || d.streams.length + (d.hidden ?? 0) === 0) return 0;
    if ((d.failed?.length ?? 0) > 0) return STREAMS_PARTIAL_FAIL_STALE;
    return STREAMS_STALE;
  },
});

export function refreshStreams(qc: QueryClient, type: ContentType, videoId: string) {
  bypassNextStreams.add(`${type}\0${videoId}`);
  return qc.invalidateQueries({ queryKey: keys.streams(type, videoId), refetchType: "all" });
}

export const useStreams = (type: ContentType, videoId: string | undefined) =>
  useQuery({ ...streamsQuery(type, videoId ?? ""), enabled: !!videoId, select: useStreamsSelect(videoId) });

export function usePartialStreams(type: ContentType, videoId: string | undefined) {
  const select = useStreamsSelect(videoId);
  const selectPartial = useCallback(
    (d: StreamsResult | null): StreamsResult | undefined => (d ? (select ? select(d) : d) : undefined),
    [select],
  );
  return useQuery({
    queryKey: keys.streamsPartial(type, videoId ?? ""),
    queryFn: () => null as StreamsResult | null,
    enabled: false,
    select: selectPartial,
  }).data;
}

export const isAnimeQuery = (imdbId: string) => ({
  queryKey: ["anime", "is-anime", imdbId] as const,
  queryFn: () => api.isAnime(imdbId),
  staleTime: 24 * HOUR,
  gcTime: 24 * HOUR,
  retry: false,
});

export function useIsAnime(videoId: string | undefined) {
  const imdb = videoId?.startsWith("tt") ? videoId.split(":")[0] : undefined;
  const { data: anime } = useQuery({ ...isAnimeQuery(imdb ?? ""), enabled: !!imdb });
  return !!videoId && (isKitsuId(videoId) || !!anime);
}

const selectRatingsCreds = (s: Settings): string => {
  if (s.ratingsEnabled === false) return "";
  const hasKey = !!(s.mdblistKey?.trim() || s.omdbKey?.trim());
  return hasKey ? `${s.mdblistKey ?? ""}\0${s.omdbKey ?? ""}` : "";
};
export function useRatings(type: ContentType, id: string, enabled = true) {
  const { data: creds = "" } = useQuery({
    queryKey: keys.settings,
    queryFn: api.settings,
    staleTime: Infinity,
    select: selectRatingsCreds,
  });
  const sep = creds.indexOf("\0");
  const mdblistKey = sep >= 0 ? creds.slice(0, sep) : "";
  const omdbKey = sep >= 0 ? creds.slice(sep + 1) : "";
  return useQuery({
    queryKey: keys.ratings(type, id, mdblistKey, omdbKey),
    queryFn: () => api.ratings(type, id),
    enabled: enabled && sep >= 0 && id.startsWith("tt"),
    staleTime: 6 * HOUR,
    gcTime: 6 * HOUR,
  });
}

export const useImdbEpisodeRatings = (imdbId: string | undefined) =>
  useQuery({ queryKey: keys.episodeRatings(imdbId ?? ""), queryFn: () => api.episodeRatings(imdbId!), enabled: !!imdbId, staleTime: 12 * HOUR, gcTime: 12 * HOUR });
export const useProgress = (metaId: string) => useQuery({ queryKey: keys.progress(metaId), queryFn: () => api.progressFor(metaId), staleTime: 0 });

const flatProgress = (results: { data?: Progress[] }[]) => results.flatMap((r) => r.data ?? []);
export const useProgressOf = (metaIds: string[]) => {
  const idKey = metaIds.join("\0");
  // eslint-disable-next-line react-hooks/exhaustive-deps
  const queries = useMemo(() => {
    const unique = [...new Set(metaIds)];
    return unique.map((metaId) => ({ queryKey: keys.progress(metaId), queryFn: () => api.progressFor(metaId), staleTime: LOCAL_STALE }));
  }, [idKey]);
  return useQueries({
    queries,
    combine: flatProgress,
  });
};

export const useContinueWatching = () => useQuery({ queryKey: keys.continue, queryFn: api.continueWatching, staleTime: LOCAL_STALE });
export const useWatchHistory = () => useQuery({ queryKey: keys.history, queryFn: api.watchHistory, staleTime: LOCAL_STALE });
export const useLibrary = () => useQuery({ queryKey: keys.library, queryFn: api.library, staleTime: LOCAL_STALE });

const libraryIdsCache = new WeakMap<LibraryItem[], Set<string>>();
function libraryIdSet(list: LibraryItem[]): Set<string> {
  let set = libraryIdsCache.get(list);
  if (!set) {
    set = new Set<string>();
    for (let i = 0; i < list.length; i++) set.add(list[i].id);
    libraryIdsCache.set(list, set);
  }
  return set;
}

/** Whether one title is in the Library; O(1) lookup, only re-renders when that title's membership flips. */
export const useInLibrary = (id: string) =>
  useQuery({ queryKey: keys.library, queryFn: api.library, staleTime: LOCAL_STALE, select: useCallback((list: LibraryItem[]) => libraryIdSet(list).has(id), [id]) }).data;
export const useAddons = () => useQuery({ queryKey: keys.addons, queryFn: api.addons, staleTime: Infinity });
export const useSettings = () => useQuery({ queryKey: keys.settings, queryFn: api.settings, staleTime: Infinity });

export const useSearch = (query: string) =>
  useQuery({
    queryKey: keys.search(query),
    queryFn: () => api.search(query),
    enabled: query.trim().length >= searchMinLength(query.trim()),
    placeholderData: keepPreviousData,
    staleTime: ({ state }) => {
      const d = state.data;
      if (!d || (d.movies.length === 0 && d.series.length === 0 && (d.people?.length ?? 0) === 0)) return 0;
      return 5 * 60_000;
    },
    select: useWithinLimit((r: SearchResults, keep) => ({ ...r, movies: keep(r.movies), series: keep(r.series) })),
  });

export const useSmartSearch = (query: string) =>
  useQuery({
    queryKey: keys.smartSearch(query), queryFn: () => api.smartSearch(query, 36),
    enabled: query.trim().length >= searchMinLength(query.trim()), placeholderData: keepPreviousData, staleTime: 10 * 60_000, retry: false,
    select: useWithinLimit((r: SmartSearchResponse, keep) => {
      const allowed = new Set(keep(r.hits.map((h) => h.preview)).map((m) => m.id));
      return { ...r, hits: r.hits.filter((h) => allowed.has(h.preview.id)) };
    }),
  });

function optimisticCache<T, V>(qc: QueryClient, key: readonly unknown[], update: (prev: T, arg: V) => T) {
  return {
    onMutate: async (arg: V) => {
      await qc.cancelQueries({ queryKey: key });
      const previous = qc.getQueryData<T>(key);
      if (previous) qc.setQueryData(key, update(previous, arg));
      return { previous };
    },
    onError: (e: unknown, _arg: V, ctx: { previous?: T } | undefined) => {
      if (errorCode(e) !== "save_failed" && ctx?.previous) qc.setQueryData(key, ctx.previous);
    },
  };
}

/** Stable cache key for a Smart Search v2 request. */
export function smartSearchV2Key(req: SmartSearchRequest): string {
  const q = req.query.trim();
  const ex = req.excludeSignals?.length ? [...req.excludeSignals].sort().join(",") : "";
  const piv = req.pivot ? `${req.pivot.anchorId}:${req.pivot.modifier.trim()}` : "";
  return `${q}\0${req.limit ?? 36}\0${req.allowAnime === false ? 0 : 1}\0${req.certMax ?? ""}\0${req.hideUnrated ? 1 : 0}\0${ex}\0${piv}\0${req.forceLiteral ? 1 : 0}`;
}

/** Smart Search v2: Rust-authoritative intent, removable signals, relaxations, match reasons, and neighbors. */
export const useSmartSearchV2 = (req: SmartSearchRequest, enabled: boolean) => {
  const reqKey = smartSearchV2Key(req);
  const viewing = useViewingLimit();
  const select = useCallback(
    (r: SmartSearchResponseV2): SmartSearchResponseV2 => ({
      ...r,
      hits: r.hits.filter((h) => withinLimit(h.preview, viewing)),
      neighbors: r.neighbors.filter((h) => withinLimit(h.preview, viewing)),
    }),
    [viewing],
  );
  return useQuery({
    queryKey: keys.smartSearchV2(reqKey),
    queryFn: () => api.smartSearchV2(req),
    enabled,
    placeholderData: (prev, prevQuery) => {
      if (!prev || !prevQuery) return undefined;
      const prevKey = Array.isArray(prevQuery.queryKey) ? prevQuery.queryKey[1] : undefined;
      if (typeof prevKey === "string") {
        const prevParts = prevKey.split("\0");
        const curParts = reqKey.split("\0");
        if (prevParts[3] !== curParts[3] || prevParts[4] !== curParts[4]) return undefined;
      }
      return prev;
    },
    staleTime: ({ state }) => {
      const d = state.data;
      if (!d || (d.confidence === 0 && d.hits.length === 0)) return 0;
      return 10 * 60_000;
    },
    retry: false,
    select: viewing.limit === null ? undefined : select,
  });
};

/** Lightweight in-place art/rating/certification hydration for visible Phase A smart-search hits. */
export const useHydrateSmartHits = (items: HydrateRequestItem[], enabled: boolean) => {
  const idsKey = items.map((i) => i.id).join(",");
  return useQuery({
    queryKey: keys.hydrateSmartHits(idsKey),
    queryFn: () => api.hydrateSmartHits(items),
    enabled: enabled && items.length > 0,
    staleTime: 30 * 60_000,
    retry: false,
  });
};

export function useToggleLibrary() {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: (item: MetaPreview) => api.toggleLibrary(item),
    ...optimisticCache<LibraryItem[], MetaPreview>(qc, keys.library, (prev, item) =>
      prev.some((l) => l.id === item.id)
        ? prev.filter((l) => l.id !== item.id)
        : [{ id: item.id, type: item.type, name: item.name, poster: item.poster, addedAt: Date.now() }, ...prev],
    ),
    onSuccess: (inLibrary, item) => { qc.invalidateQueries({ queryKey: keys.library }); libraryToggled(item, inLibrary); sync.schedule(); },
  });
}

export function useSaveProgress() {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: (p: Progress) => api.saveProgress(p),
    onSuccess: (_, p) => {
      qc.invalidateQueries({ queryKey: keys.progress(p.metaId) });
      qc.invalidateQueries({ queryKey: keys.continue });
      qc.invalidateQueries({ queryKey: keys.history });
      sync.schedule();
    },
  });
}

export const prefetchMeta = (type: ContentType, id: string) => {
  const shed = loadCoordinator.shouldShed(TIER.bestEffort);
  void queryClient
    .prefetchQuery({ queryKey: keys.progress(id), queryFn: () => api.progressFor(id), staleTime: LOCAL_STALE })
    .catch(() => {});

  if (!shed && id.startsWith("tt")) {
    const settings = queryClient.getQueryData<Settings>(keys.settings);
    const creds = settings ? selectRatingsCreds(settings) : "";
    const sep = creds.indexOf("\0");
    if (sep >= 0) {
      const mdblistKey = creds.slice(0, sep);
      const omdbKey = creds.slice(sep + 1);
      void queryClient
        .prefetchQuery({
          queryKey: keys.ratings(type, id, mdblistKey, omdbKey),
          queryFn: () => api.ratings(type, id),
          staleTime: 6 * HOUR,
          gcTime: 6 * HOUR,
        })
        .catch(() => {});
    }
  }

  return queryClient.prefetchQuery(metaQuery(type, id)).then(() => {
    if (shed || typeof Image === "undefined") return;
    const meta = queryClient.getQueryData<Meta>(keys.meta(type, id));
    if (meta?.logo) preloadImage(meta.logo);
    if (meta?.background) preloadImage(meta.background);
  });
};

/** Warm a top-level tab's primary queries on hover/focus intent so switching tabs paints at 0ms. */
export function prefetchTab(route: TabRoute) {
  if (loadCoordinator.shouldShed(TIER.bestEffort)) return;
  switch (route.name) {
    case "discover": {
      const catalog = route.catalog ?? "trending";
      const genre = route.genre ?? "";
      void queryClient
        .prefetchInfiniteQuery({
          queryKey: keys.discover(route.type, catalog, genre),
          queryFn: ({ pageParam }) => api.catalog(route.type, catalog, pageParam, genre || undefined, catalogBound(route.type)),
          initialPageParam: 0,
        })
        .catch(() => {});
      break;
    }
    case "library":
      void queryClient.prefetchQuery({ queryKey: keys.library, queryFn: api.library, staleTime: LOCAL_STALE }).catch(() => {});
      void queryClient.prefetchQuery({ queryKey: keys.continue, queryFn: api.continueWatching, staleTime: LOCAL_STALE }).catch(() => {});
      void queryClient.prefetchQuery({ queryKey: keys.history, queryFn: api.watchHistory, staleTime: LOCAL_STALE }).catch(() => {});
      break;
    case "anime":
      void queryClient
        .prefetchQuery({ queryKey: keys.anime.catalogHome, queryFn: api.animeHome, staleTime: 30 * 60_000 })
        .catch(() => {});
      break;
    default:
      break;
  }
}
export const prefetchStreams = (type: ContentType, videoId: string) => queryClient.prefetchQuery(streamsQuery(type, videoId));
export const cachedStreams = (type: ContentType, videoId: string) => queryClient.getQueryData<StreamsResult>(streamsQuery(type, videoId).queryKey)?.streams;

const preloaded = new LruSet<string>(1000);
export function preloadImage(src?: string) {
  if (!src || typeof Image === "undefined" || preloaded.has(src)) return;
  preloaded.add(src);
  const img = new Image();
  img.decoding = "async";
  img.src = src;
}

interface SettingsMutationState {
  seq: number;
  inFlight: number;
  lastConfirmed: Settings | undefined;
  pending: { seq: number; patch: Partial<Settings> }[];
  chain: Promise<unknown>;
}
const settingsMutStates = new WeakMap<QueryClient, SettingsMutationState>();
function getSettingsMutState(qc: QueryClient): SettingsMutationState {
  let st = settingsMutStates.get(qc);
  if (!st) {
    st = { seq: 0, inFlight: 0, lastConfirmed: undefined, pending: [], chain: Promise.resolve() };
    settingsMutStates.set(qc, st);
  }
  return st;
}
function applyPendingPatches(base: Settings, pending: readonly { patch: Partial<Settings> }[]): Settings {
  return pending.reduce<Settings>((acc, p) => ({ ...acc, ...p.patch }), base);
}

export function settingsMutation(qc: QueryClient) {
  return {
    scope: { id: "settings" },
    mutationFn: (patch: Partial<Settings>) => {
      const st = getSettingsMutState(qc);
      st.inFlight++;
      const run = async () => {
        try {
          const base = st.lastConfirmed ?? qc.getQueryData<Settings>(keys.settings) ?? (await api.settings());
          const saved = await api.saveSettings({ ...base, ...patch });
          st.lastConfirmed = saved;
          return saved;
        } finally {
          st.inFlight--;
          if (st.inFlight === 0 && st.pending.length === 0) st.lastConfirmed = undefined;
        }
      };
      const next = st.chain.then(run, run);
      st.chain = next.catch(() => {});
      return next;
    },
    onMutate: async (patch: Partial<Settings>) => {
      await qc.cancelQueries({ queryKey: keys.settings });
      const st = getSettingsMutState(qc);
      const previous = qc.getQueryData<Settings>(keys.settings);
      if (st.pending.length === 0 && st.inFlight === 0) st.lastConfirmed = previous;
      const seq = ++st.seq;
      st.pending.push({ seq, patch });
      if (previous) qc.setQueryData(keys.settings, { ...previous, ...patch });
      return { seq, previous };
    },
    onSuccess: (saved: Settings, _patch: Partial<Settings>, ctx: { seq: number; previous?: Settings } | undefined) => {
      const st = getSettingsMutState(qc);
      if (ctx) st.pending = st.pending.filter((p) => p.seq !== ctx.seq);
      st.lastConfirmed = st.pending.length > 0 || st.inFlight > 0 ? saved : undefined;
      qc.setQueryData(keys.settings, st.pending.length ? applyPendingPatches(saved, st.pending) : saved);
    },
    onError: (e: unknown, patch: Partial<Settings>, ctx: { seq: number; previous?: Settings } | undefined) => {
      const st = getSettingsMutState(qc);
      if (ctx) st.pending = st.pending.filter((p) => p.seq !== ctx.seq);
      if (errorCode(e) === "save_failed") {
        if (st.lastConfirmed) st.lastConfirmed = { ...st.lastConfirmed, ...patch };
        if (st.pending.length === 0 && st.inFlight === 0) st.lastConfirmed = undefined;
        return;
      }
      const base = st.lastConfirmed ?? ctx?.previous;
      if (base) qc.setQueryData(keys.settings, st.pending.length ? applyPendingPatches(base, st.pending) : base);
      if (st.pending.length === 0 && st.inFlight === 0) st.lastConfirmed = undefined;
    },
  };
}

export const useUpdateSettings = () => useMutation(settingsMutation(useQueryClient()));
