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
import type { ContentType, LibraryItem, MetaPreview, Progress, SearchResults, Settings, SmartSearchResponse, StreamsResult } from "../types";

export { keys, queryClient };

function useWithinLimit<T>(pick: (data: T, keep: <M extends MetaPreview>(list: M[]) => M[]) => T) {
  const viewing = useViewingLimit();
  // eslint-disable-next-line react-hooks/exhaustive-deps
  return useCallback((data: T) => (viewing.limit === null ? data : pick(data, (list) => keepWithinLimit(list, viewing))), [viewing]);
}
const useListWithinLimit = () => useWithinLimit((list: MetaPreview[], keep) => keep(list));

export const useCatalog = (type: ContentType, id: string, genre?: string, enabled = true) =>
  useQuery({ queryKey: keys.catalog(type, id, genre), queryFn: () => api.catalog(type, id, 0, genre, catalogBound(type)), enabled, select: useListWithinLimit() });
export const useRecommend = (type: ContentType, id: string, enabled = true) =>
  useQuery({ queryKey: keys.recommend(type, id), queryFn: () => api.recommend(type, id), enabled, staleTime: 60 * 60_000, select: useListWithinLimit() });
export const useCollection = (id: number | undefined, enabled = true) =>
  useQuery({ queryKey: keys.collection(id ?? 0), queryFn: () => api.collection(id!), enabled: enabled && id != null, staleTime: 6 * 60 * 60_000, select: useListWithinLimit() });

export const usePerson = (id: number) =>
  useQuery({
    queryKey: keys.person(id), queryFn: () => api.person(id), staleTime: 6 * 60 * 60_000, retry: 1,
    select: useWithinLimit((p, keep) => ({
      ...p, acting: p.acting && keep(p.acting), directing: p.directing && keep(p.directing), writing: p.writing && keep(p.writing),
    })),
  });

export const metaQuery = (type: ContentType, id: string) => ({ queryKey: keys.meta(type, id), queryFn: () => api.meta(type, id), staleTime: 60 * 60_000 });
export const useMeta = (type: ContentType, id: string, enabled = true) => useQuery({ ...metaQuery(type, id), enabled });
export const cachedLookup = (qc: QueryClient) => ({
  search: (query: string) => qc.fetchQuery({ queryKey: keys.search(query), queryFn: () => api.search(query) }),
  meta: (type: ContentType, id: string) => qc.fetchQuery(metaQuery(type, id)),
});

function useStreamsSelect(videoId: string | undefined) {
  const anime = useIsAnime(videoId);
  const no4k = anime && usePref("animeNo4k");
  const select = useCallback((d: StreamsResult): StreamsResult => {
    const kept = no4k ? d.streams.filter((r) => (r.quality.resolution ?? 0) < 2160) : d.streams;
    return {
      ...d, hidden: (d.hidden ?? 0) + d.streams.length - kept.length,
      streams: kept.map((r) => (r.quality.languages?.length ? r : { ...r, quality: { ...r.quality, languages: ["ja"] } })),
    };
  }, [no4k]);
  return anime ? select : undefined;
}

export const streamsQuery = (type: ContentType, videoId: string) => ({
  queryKey: keys.streams(type, videoId),
  queryFn: async () => {
    const partial = keys.streamsPartial(type, videoId);
    let done = false;
    try { return await api.streams(type, videoId, (so) => void (!done && queryClient.setQueryData(partial, so))); }
    finally { done = true; queryClient.removeQueries({ queryKey: partial }); }
  },
  staleTime: ({ state }: { state: { data?: StreamsResult } }) => (state.data && state.data.streams.length + (state.data.hidden ?? 0) > 0 ? 10 * 60_000 : 0),
});

export const useStreams = (type: ContentType, videoId: string | undefined) =>
  useQuery({ ...streamsQuery(type, videoId ?? ""), enabled: !!videoId, select: useStreamsSelect(videoId) });

export function usePartialStreams(type: ContentType, videoId: string | undefined) {
  const select = useStreamsSelect(videoId);
  return useQuery({
    queryKey: keys.streamsPartial(type, videoId ?? ""), queryFn: () => null as StreamsResult | null, enabled: false,
    select: (d) => (d && select ? select(d) : d ?? undefined),
  }).data ?? undefined;
}

export function useIsAnime(videoId: string | undefined) {
  const imdb = videoId?.startsWith("tt") ? videoId.split(":")[0] : undefined;
  const { data: anime } = useQuery({ ...aniZipLookup({ imdb_id: imdb ?? "" }), select: (zip) => !!zip, enabled: !!imdb, staleTime: 24 * 60 * 60_000, retry: false });
  return !!videoId && (isKitsuId(videoId) || !!anime);
}

export function useRatings(type: ContentType, id: string, enabled = true) {
  const { data: settings } = useSettings();
  const keyed = settings?.ratingsEnabled !== false && !!(settings?.mdblistKey?.trim() || settings?.omdbKey?.trim());
  return useQuery({
    queryKey: keys.ratings(type, id, settings?.mdblistKey ?? "", settings?.omdbKey ?? ""),
    queryFn: () => api.ratings(type, id), enabled: enabled && keyed && id.startsWith("tt"), staleTime: 6 * 60 * 60_000,
  });
}

export const useImdbEpisodeRatings = (imdbId: string | undefined) =>
  useQuery({ queryKey: keys.episodeRatings(imdbId ?? ""), queryFn: () => api.episodeRatings(imdbId!), enabled: !!imdbId, staleTime: 12 * 60 * 60_000 });
export const useProgress = (metaId: string) => useQuery({ queryKey: keys.progress(metaId), queryFn: () => api.progressFor(metaId), staleTime: 0 });

const flatProgress = (results: { data?: Progress[] }[]) => results.flatMap((r) => r.data ?? []);
export const useProgressOf = (metaIds: string[]) => {
  const idKey = metaIds.join("\0");
  // eslint-disable-next-line react-hooks/exhaustive-deps
  const unique = useMemo(() => [...new Set(metaIds)], [idKey]);
  return useQueries({
    queries: unique.map((metaId) => ({ queryKey: keys.progress(metaId), queryFn: () => api.progressFor(metaId), staleTime: 0 })),
    combine: flatProgress,
  });
};

export const useContinueWatching = () => useQuery({ queryKey: keys.continue, queryFn: api.continueWatching, staleTime: 0 });
export const useWatchHistory = () => useQuery({ queryKey: keys.history, queryFn: api.watchHistory, staleTime: 0 });
export const useLibrary = () => useQuery({ queryKey: keys.library, queryFn: api.library, staleTime: 0 });
export const useInLibrary = (id: string) =>
  useQuery({ queryKey: keys.library, queryFn: api.library, staleTime: 0, select: useCallback((list: LibraryItem[]) => list.some((l) => l.id === id), [id]) }).data;
export const useAddons = () => useQuery({ queryKey: keys.addons, queryFn: api.addons, staleTime: Infinity });
export const useSettings = () => useQuery({ queryKey: keys.settings, queryFn: api.settings, staleTime: Infinity });

export const useSearch = (query: string) =>
  useQuery({
    queryKey: keys.search(query), queryFn: () => api.search(query),
    enabled: query.trim().length >= searchMinLength(query.trim()), placeholderData: keepPreviousData,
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

export const prefetchMeta = (type: ContentType, id: string) => queryClient.prefetchQuery(metaQuery(type, id));
export const prefetchStreams = (type: ContentType, videoId: string) => queryClient.prefetchQuery(streamsQuery(type, videoId));
export const cachedStreams = (type: ContentType, videoId: string) => queryClient.getQueryData<StreamsResult>(streamsQuery(type, videoId).queryKey)?.streams;

const preloaded = new LruSet<string>(1000);
export function preloadImage(src?: string) {
  if (!src || preloaded.has(src)) return;
  preloaded.add(src);
  const img = new Image();
  img.decoding = "async";
  img.src = src;
}

export function settingsMutation(qc: QueryClient) {
  return {
    mutationFn: async (patch: Partial<Settings>) => api.saveSettings({ ...(qc.getQueryData<Settings>(keys.settings) ?? (await api.settings())), ...patch }),
    ...optimisticCache<Settings, Partial<Settings>>(qc, keys.settings, (prev, patch) => ({ ...prev, ...patch })),
    onSuccess: (saved: Settings) => qc.setQueryData(keys.settings, saved),
  };
}

export const useUpdateSettings = () => useMutation(settingsMutation(useQueryClient()));
