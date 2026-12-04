import { keepPreviousData, type QueryClient, useQueries, useQuery, useMutation, useQueryClient } from "@tanstack/react-query";
import { libraryToggled } from "../library/libraryEvents";
import { useCallback, useMemo } from "react";
import { api } from "../api";
import { errorCode } from "../errors";
import { LruSet } from "../lru";
import { sync } from "../account/sync";
import { aniZipLookup } from "../anime/anizip";
import { isKitsuId } from "../anime/kitsu";
import { usePref } from "../settings/prefs";
import { keys } from "./queryKeys";
import { searchMinLength } from "../catalog/searchQuery";
import { queryClient } from "./queryClient";
import { catalogBound, keepWithinLimit, useViewingLimit } from "../catalog/viewingLimit";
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
  SearchResults,
  Settings,
  SmartSearchRequest,
  SmartSearchResponse,
  StreamsResult,
} from "../types";

export { keys };
export { queryClient };

/** Local SQLite-backed queries: fresh across immediate tab/page switches; every mutation explicitly invalidates them. */
const LOCAL_STALE = 30_000;
const HOUR = 60 * 60_000;

/** `enabled` lets off-screen shelves wait until they're about to be seen. */
export const useCatalog = (type: ContentType, id: string, genre?: string, enabled = true) =>
  useQuery({
    queryKey: keys.catalog(type, id, genre),
    queryFn: () => api.catalog(type, id, 0, genre, catalogBound(type)),
    enabled,
    select: useWithinLimit((list: MetaPreview[], keep) => keep(list)),
  });

export const useRecommend = (type: ContentType, id: string, enabled = true) =>
  useQuery({
    queryKey: keys.recommend(type, id),
    queryFn: () => api.recommend(type, id),
    enabled,
    staleTime: HOUR,
    gcTime: 2 * HOUR,
    select: useWithinLimit((list: MetaPreview[], keep) => keep(list)),
  });

/** Films in a TMDB collection / franchise (`/collection/{id}`), kept within the profile's viewing limit. */
export const useCollection = (id: number | undefined, enabled = true) =>
  useQuery({
    queryKey: keys.collection(id ?? 0),
    queryFn: () => api.collection(id!),
    enabled: enabled && id != null,
    staleTime: 6 * HOUR,
    gcTime: 6 * HOUR,
    select: useWithinLimit((list: MetaPreview[], keep) => keep(list)),
  });

/**
 * A query's `select` leaving out titles over the profile's viewing limit (lib/catalog/viewingLimit.ts); what's
 * cached stays whole, so paging and other readers are unaffected. Returns `undefined` when unlimited so
 * TanStack Query skips selection work altogether.
 */
function useWithinLimit<T>(pick: (data: T, keep: <M extends MetaPreview>(list: M[]) => M[]) => T) {
  const viewing = useViewingLimit();
  // `pick` is written inline by each caller: the limit alone decides when the selection changes.
  // eslint-disable-next-line react-hooks/exhaustive-deps
  const select = useCallback((data: T) => pick(data, (list) => keepWithinLimit(list, viewing)), [viewing]);
  return viewing.limit === null ? undefined : select;
}

/** A person's page (TMDB): who they are and their titles (kept within the profile's viewing limit). */
export const usePerson = (id: number) =>
  useQuery({
    queryKey: keys.person(id),
    queryFn: () => api.person(id),
    staleTime: 6 * HOUR,
    gcTime: 6 * HOUR,
    retry: 1,
    select: useWithinLimit((p: PersonPage, keep) => ({
      ...p,
      acting: p.acting ? keep(p.acting) : p.acting,
      directing: p.directing ? keep(p.directing) : p.directing,
      writing: p.writing ? keep(p.writing) : p.writing,
    })),
  });

export const useMeta = (type: ContentType, id: string, enabled = true) => useQuery({ ...metaQuery(type, id), enabled });

/** The query behind {@link useMeta}, for asking several titles at once. */
export const metaQuery = (type: ContentType, id: string) => ({
  queryKey: keys.meta(type, id),
  queryFn: () => api.meta(type, id),
  staleTime: HOUR,
  gcTime: 2 * HOUR,
});

/** api's search and meta through the query cache: what a lookup fetched, useSearch and useMeta then reuse. */
export const cachedLookup = (qc: QueryClient) => ({
  search: (query: string) => qc.fetchQuery({ queryKey: keys.search(query), queryFn: () => api.search(query) }),
  meta: (type: ContentType, id: string) =>
    qc.fetchQuery({ queryKey: keys.meta(type, id), queryFn: () => api.meta(type, id), staleTime: HOUR, gcTime: 2 * HOUR }),
});

export function useStreams(type: ContentType, videoId: string | undefined) {
  const select = useStreamsSelect(videoId);
  return useQuery({
    ...streamsQuery(type, videoId ?? ""),
    enabled: !!videoId,
    select,
  });
}

/**
 * The sources found so far while a video's add-ons are still answering (`waiting` names the rest), for a list
 * that shows them as they come; undefined before the first answers and once all have. Nothing else should act
 * on it: a pick waits for every add-on.
 */
export function usePartialStreams(type: ContentType, videoId: string | undefined) {
  const select = useStreamsSelect(videoId);
  return useQuery({
    queryKey: keys.streamsPartial(type, videoId ?? ""),
    // Filled by streamsQuery, never fetched.
    queryFn: () => null as StreamsResult | null,
    enabled: false,
    select: (d) => (d && select ? select(d) : d ?? undefined),
  }).data ?? undefined;
}

/** What an anime's sources go through before they're shown (Settings → Anime); undefined for other titles. */
function useStreamsSelect(videoId: string | undefined) {
  const anime = useIsAnime(videoId);
  const animeNo4k = usePref("animeNo4k");
  const no4k = anime && animeNo4k;
  const select = useCallback(
    (d: StreamsResult): StreamsResult => {
      // Settings → Anime: 4K anime is nearly always an AI upscale. Counted as hidden, like Settings' other source filters.
      const kept = no4k ? d.streams.filter((r) => (r.quality.resolution ?? 0) < 2160) : d.streams;
      return {
        ...d,
        hidden: (d.hidden ?? 0) + d.streams.length - kept.length,
        // Sources that say nothing about their audio have the original's: fansub
        // releases never name their Japanese audio. (Settings → Anime's preferred
        // release groups count in Best Match: lib/playback/bestMatch.ts.)
        streams: kept.map((r) => (r.quality.languages?.length ? r : { ...r, quality: { ...r.quality, languages: ["ja"] } })),
      };
    },
    [no4k],
  );
  return anime ? select : undefined;
}

/**
 * A video's sources from the add-ons. An answer with sources stays fresh for 10 minutes; one with none at all
 * never does (#375): the next play asks again, so an add-on installed since (or an add-on that was down) counts.
 */
export const streamsQuery = (type: ContentType, videoId: string) => ({
  queryKey: keys.streams(type, videoId),
  queryFn: async () => {
    const partial = keys.streamsPartial(type, videoId);
    // A message that comes in after the whole answer is already out of date.
    let done = false;
    try {
      return await api.streams(type, videoId, (so) => void (!done && queryClient.setQueryData(partial, so)));
    } finally {
      done = true;
      queryClient.removeQueries({ queryKey: partial });
    }
  },
  staleTime: ({ state }: { state: { data?: StreamsResult } }) => (state.data && state.data.streams.length + (state.data.hidden ?? 0) > 0 ? 10 * 60_000 : 0),
});

/** Whether a video is anime: a Kitsu id, or an IMDb show ani.zip knows. */
export function useIsAnime(videoId: string | undefined) {
  const imdb = videoId?.startsWith("tt") ? videoId.split(":")[0] : undefined;
  const { data: anime } = useQuery({
    ...aniZipLookup({ imdb_id: imdb ?? "" }),
    select: (zip) => !!zip,
    enabled: !!imdb,
    staleTime: 24 * 60 * 60_000,
    retry: false,
  });
  return !!videoId && (isKitsuId(videoId) || !!anime);
}

const selectRatingsCreds = (s: Settings): string => {
  if (s.ratingsEnabled === false) return "";
  const hasKey = !!(s.mdblistKey?.trim() || s.omdbKey?.trim());
  return hasKey ? `${s.mdblistKey ?? ""}\0${s.omdbKey ?? ""}` : "";
};

/** Scores from the ratings services, once a key is set (re-asks when one is). */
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

/** A show's IMDb episode ratings (the Episode Ratings chart); none until the id is known. */
export const useImdbEpisodeRatings = (imdbId: string | undefined) =>
  useQuery({
    queryKey: keys.episodeRatings(imdbId ?? ""),
    queryFn: () => api.episodeRatings(imdbId!),
    enabled: !!imdbId,
    staleTime: 12 * HOUR,
    gcTime: 12 * HOUR,
  });

export const useProgress = (metaId: string) =>
  useQuery({ queryKey: keys.progress(metaId), queryFn: () => api.progressFor(metaId), staleTime: LOCAL_STALE });

/** Several titles' progress at once, flattened (the Downloads page's watched marks, #15); the same cache as useProgress. */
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

// Outside the hook, so the combined list keeps its identity until a result changes.
const flatProgress = (results: { data?: Progress[] }[]) => results.flatMap((r) => r.data ?? []);

export const useContinueWatching = () =>
  useQuery({ queryKey: keys.continue, queryFn: api.continueWatching, staleTime: LOCAL_STALE });

export const useWatchHistory = () =>
  useQuery({ queryKey: keys.history, queryFn: api.watchHistory, staleTime: LOCAL_STALE });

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
export function useInLibrary(id: string) {
  return useQuery({
    queryKey: keys.library,
    queryFn: api.library,
    staleTime: LOCAL_STALE,
    select: useCallback((list: LibraryItem[]) => libraryIdSet(list).has(id), [id]),
  }).data;
}

export const useAddons = () => useQuery({ queryKey: keys.addons, queryFn: api.addons, staleTime: Infinity });

export const useSettings = () => useQuery({ queryKey: keys.settings, queryFn: api.settings, staleTime: Infinity });

export const useSearch = (query: string) => {
  const select = useWithinLimit((r: SearchResults, keep) => ({ ...r, movies: keep(r.movies), series: keep(r.series) }));
  return useQuery({
    queryKey: keys.search(query),
    queryFn: () => api.search(query),
    enabled: query.trim().length >= searchMinLength(query.trim()),
    placeholderData: keepPreviousData,
    select,
  });
};

/** Instant (< 3 ms) local semantic & typo-tolerant search for zero-skeleton progressive results. */
export const useSmartSearch = (query: string) => {
  const select = useWithinLimit((r: SmartSearchResponse, keep) => {
    const allowed = new Set(keep(r.hits.map((h) => h.preview)).map((m) => m.id));
    return { ...r, hits: r.hits.filter((h) => allowed.has(h.preview.id)) };
  });
  return useQuery({
    queryKey: keys.smartSearch(query),
    queryFn: () => api.smartSearch(query, 36),
    enabled: query.trim().length >= searchMinLength(query.trim()),
    placeholderData: keepPreviousData,
    staleTime: 10 * 60_000,
    retry: false,
    select,
  });
};

/** Stable cache key for a Smart Search v2 request. */
export function smartSearchV2Key(req: SmartSearchRequest): string {
  const q = req.query.trim();
  const ex = req.excludeSignals?.length ? [...req.excludeSignals].sort().join(",") : "";
  const piv = req.pivot ? `${req.pivot.anchorId}:${req.pivot.modifier.trim()}` : "";
  return `${q}\0${req.limit ?? 36}\0${req.allowAnime === false ? 0 : 1}\0${req.certMax ?? ""}\0${req.hideUnrated ? 1 : 0}\0${ex}\0${piv}`;
}

/** Smart Search v2: Rust-authoritative intent, removable signals, relaxations, match reasons, and neighbors. */
export const useSmartSearchV2 = (req: SmartSearchRequest, enabled: boolean) => {
  const reqKey = smartSearchV2Key(req);
  return useQuery({
    queryKey: keys.smartSearchV2(reqKey),
    queryFn: () => api.smartSearchV2(req),
    enabled,
    placeholderData: keepPreviousData,
    staleTime: 10 * 60_000,
    retry: false,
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
    onMutate: async (item: MetaPreview) => {
      await qc.cancelQueries({ queryKey: keys.library });
      const previous = qc.getQueryData<LibraryItem[]>(keys.library);
      if (previous) {
        const exists = previous.some((l) => l.id === item.id);
        const next: LibraryItem[] = exists
          ? previous.filter((l) => l.id !== item.id)
          : [{ id: item.id, type: item.type, name: item.name, poster: item.poster, addedAt: Date.now() }, ...previous];
        qc.setQueryData(keys.library, next);
      }
      return { previous };
    },
    onError: (e: unknown, _item: MetaPreview, ctx: { previous?: LibraryItem[] } | undefined) => {
      if (errorCode(e) !== "save_failed" && ctx?.previous) qc.setQueryData(keys.library, ctx.previous);
    },
    onSuccess: (inLibrary, item) => {
      qc.invalidateQueries({ queryKey: keys.library });
      libraryToggled(item, inLibrary);
      sync.schedule();
    },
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

// --- Prefetch on intent ---------------------------------------------------
// Hovering a poster for ~120ms (or focusing it) is a strong signal the user is
// about to open it. Fetch detail then, so the page is ready on click.

export const prefetchMeta = (type: ContentType, id: string) => {
  const shed = loadCoordinator.shouldShed(TIER.bestEffort);
  // Warm progress in parallel so Detail (especially series hero) paints with 0ms wait.
  void queryClient
    .prefetchQuery({
      queryKey: keys.progress(id),
      queryFn: () => api.progressFor(id),
      staleTime: LOCAL_STALE,
    })
    .catch(() => {});

  // Warm external ratings when configured and playback isn't contending for the pipe.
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

  return queryClient
    .prefetchQuery({
      queryKey: keys.meta(type, id),
      queryFn: () => api.meta(type, id),
      staleTime: HOUR,
      gcTime: 2 * HOUR,
    })
    .then(() => {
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
/** A video's sources, if they've been fetched already (prefetchStreams); never asks the add-ons. */
export const cachedStreams = (type: ContentType, videoId: string) =>
  queryClient.getQueryData<StreamsResult>(streamsQuery(type, videoId).queryKey)?.streams;

const preloaded = new LruSet<string>(1000);
export function preloadImage(src?: string) {
  if (!src || typeof Image === "undefined" || preloaded.has(src)) return;
  preloaded.add(src);
  const img = new Image();
  img.decoding = "async";
  img.src = src;
}

/**
 * What `useUpdateSettings` runs, for a given cache. Optimistic: the UI reflects the change at once
 * and rolls back if it was refused. A change that only couldn't be written (`save_failed`) stays:
 * the native side keeps it until Polarity quits, and rolling back would flip new, old, new when the
 * settings are read again (re-test 3c).
 */
export function settingsMutation(qc: QueryClient) {
  return {
    mutationFn: async (patch: Partial<Settings>) => {
      const current = qc.getQueryData<Settings>(keys.settings) ?? (await api.settings());
      return api.saveSettings({ ...current, ...patch });
    },
    onMutate: async (patch: Partial<Settings>) => {
      await qc.cancelQueries({ queryKey: keys.settings });
      const previous = qc.getQueryData<Settings>(keys.settings);
      if (previous) qc.setQueryData(keys.settings, { ...previous, ...patch });
      return { previous };
    },
    onError: (e: unknown, _p: Partial<Settings>, ctx: { previous?: Settings } | undefined) => {
      if (errorCode(e) !== "save_failed" && ctx?.previous) qc.setQueryData(keys.settings, ctx.previous);
    },
    onSuccess: (saved: Settings) => qc.setQueryData(keys.settings, saved),
  };
}

/**
 * Change settings and save them right away (see `settingsMutation`). For toggles and pickers;
 * text fields that need an explicit Save use the form in Settings instead.
 */
export function useUpdateSettings() {
  const qc = useQueryClient();
  return useMutation(settingsMutation(qc));
}
