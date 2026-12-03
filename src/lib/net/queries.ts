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

export { keys };
export { queryClient };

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
    staleTime: 60 * 60_000,
    select: useWithinLimit((list: MetaPreview[], keep) => keep(list)),
  });

/** Films in a TMDB collection / franchise (`/collection/{id}`), kept within the profile's viewing limit. */
export const useCollection = (id: number | undefined, enabled = true) =>
  useQuery({
    queryKey: keys.collection(id ?? 0),
    queryFn: () => api.collection(id!),
    enabled: enabled && id != null,
    staleTime: 6 * 60 * 60_000,
    select: useWithinLimit((list: MetaPreview[], keep) => keep(list)),
  });

/**
 * A query's `select` leaving out titles over the profile's viewing limit (lib/catalog/viewingLimit.ts); what's
 * cached stays whole, so paging and other readers are unaffected.
 */
function useWithinLimit<T>(pick: (data: T, keep: <M extends MetaPreview>(list: M[]) => M[]) => T) {
  const viewing = useViewingLimit();
  // `pick` is written inline by each caller: the limit alone decides when the selection changes.
  // eslint-disable-next-line react-hooks/exhaustive-deps
  return useCallback((data: T) => (viewing.limit === null ? data : pick(data, (list) => keepWithinLimit(list, viewing))), [viewing]);
}

/** A person's page (TMDB): who they are and their titles (kept within the profile's viewing limit). */
export const usePerson = (id: number) =>
  useQuery({
    queryKey: keys.person(id),
    queryFn: () => api.person(id),
    staleTime: 6 * 60 * 60_000,
    retry: 1,
    select: useWithinLimit((p, keep) => ({
      ...p,
      acting: p.acting ? keep(p.acting) : p.acting,
      directing: p.directing ? keep(p.directing) : p.directing,
      writing: p.writing ? keep(p.writing) : p.writing,
    })),
  });

export const useMeta = (type: ContentType, id: string, enabled = true) => useQuery({ ...metaQuery(type, id), enabled });

/** The query behind {@link useMeta}, for asking several titles at once. */
export const metaQuery = (type: ContentType, id: string) => ({ queryKey: keys.meta(type, id), queryFn: () => api.meta(type, id), staleTime: 60 * 60_000 });

/** api's search and meta through the query cache: what a lookup fetched, useSearch and useMeta then reuse. */
export const cachedLookup = (qc: QueryClient) => ({
  search: (query: string) => qc.fetchQuery({ queryKey: keys.search(query), queryFn: () => api.search(query) }),
  meta: (type: ContentType, id: string) =>
    qc.fetchQuery({ queryKey: keys.meta(type, id), queryFn: () => api.meta(type, id), staleTime: 60 * 60_000 }),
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

/** Scores from the ratings services, once a key is set (re-asks when one is). */
export function useRatings(type: ContentType, id: string, enabled = true) {
  const { data: settings } = useSettings();
  const keyed = settings?.ratingsEnabled !== false && !!(settings?.mdblistKey?.trim() || settings?.omdbKey?.trim());
  return useQuery({
    queryKey: keys.ratings(type, id, settings?.mdblistKey ?? "", settings?.omdbKey ?? ""),
    queryFn: () => api.ratings(type, id),
    enabled: enabled && keyed && id.startsWith("tt"),
    staleTime: 6 * 60 * 60_000,
  });
}

/** A show's IMDb episode ratings (the Episode Ratings chart); none until the id is known. */
export const useImdbEpisodeRatings = (imdbId: string | undefined) =>
  useQuery({
    queryKey: keys.episodeRatings(imdbId ?? ""),
    queryFn: () => api.episodeRatings(imdbId!),
    enabled: !!imdbId,
    staleTime: 12 * 60 * 60_000,
  });

export const useProgress = (metaId: string) =>
  useQuery({ queryKey: keys.progress(metaId), queryFn: () => api.progressFor(metaId), staleTime: 0 });

/** Several titles' progress at once, flattened (the Downloads page's watched marks, #15); the same cache as useProgress. */
export const useProgressOf = (metaIds: string[]) => {
  const idKey = metaIds.join("\0");
  // eslint-disable-next-line react-hooks/exhaustive-deps
  const unique = useMemo(() => [...new Set(metaIds)], [idKey]);
  return useQueries({
    queries: unique.map((metaId) => ({ queryKey: keys.progress(metaId), queryFn: () => api.progressFor(metaId), staleTime: 0 })),
    combine: flatProgress,
  });
};

// Outside the hook, so the combined list keeps its identity until a result changes.
const flatProgress = (results: { data?: Progress[] }[]) => results.flatMap((r) => r.data ?? []);

export const useContinueWatching = () =>
  useQuery({ queryKey: keys.continue, queryFn: api.continueWatching, staleTime: 0 });

export const useWatchHistory = () =>
  useQuery({ queryKey: keys.history, queryFn: api.watchHistory, staleTime: 0 });

export const useLibrary = () => useQuery({ queryKey: keys.library, queryFn: api.library, staleTime: 0 });

/** Whether one title is in the Library; only re-renders when that title's membership flips. */
export function useInLibrary(id: string) {
  return useQuery({
    queryKey: keys.library,
    queryFn: api.library,
    staleTime: 0,
    select: useCallback((list: LibraryItem[]) => list.some((l) => l.id === id), [id]),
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

export const prefetchMeta = (type: ContentType, id: string) =>
  queryClient.prefetchQuery({
    queryKey: keys.meta(type, id),
    queryFn: () => api.meta(type, id),
    staleTime: 60 * 60_000,
  });

export const prefetchStreams = (type: ContentType, videoId: string) => queryClient.prefetchQuery(streamsQuery(type, videoId));
/** A video's sources, if they've been fetched already (prefetchStreams); never asks the add-ons. */
export const cachedStreams = (type: ContentType, videoId: string) =>
  queryClient.getQueryData<StreamsResult>(streamsQuery(type, videoId).queryKey)?.streams;

const preloaded = new LruSet<string>(1000);
export function preloadImage(src?: string) {
  if (!src || preloaded.has(src)) return;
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
