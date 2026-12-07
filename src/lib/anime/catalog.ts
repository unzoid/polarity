import { type InfiniteData, useInfiniteQuery, useQuery } from "@tanstack/react-query";
import { useCallback, useMemo } from "react";
import { api } from "../api";
import { keepWithinLimit, useViewingLimit, type ViewingLimit } from "../catalog/viewingLimit";
import { keys } from "../net/queryKeys";
import { usePref } from "../settings/prefs";
import type { AnimeBrowsePage, AnimeBrowseQuery, AnimeHomeCatalog, AnimeItem, AnimeShowInfo, MetaPreview } from "../types";
import { ANIME_GENRES, ANIME_TAGS } from "./anilist";
import { animeItemName, animeItemToPreview, formatAnimeItemScore, todayWeekday, withoutAnimeItems } from "./catalogModel";
import { animeEntries, type EntryAt } from "./entries";
import { pickTitle } from "./format";

export { animeItemName, animeItemToPreview, formatAnimeItemScore, todayWeekday, withoutAnimeItems };

const HOUR = 60 * 60_000;
const NOT_ANIME: AnimeShowInfo = { isAnime: false };

export function keepAnimeWithinLimit(items: AnimeItem[], viewing: ViewingLimit): AnimeItem[] {
  if (viewing.limit === null) return items;
  return keepWithinLimit(items.filter((item) => !item.mature), viewing);
}

export function filterAnimeHomeWithinLimit(home: AnimeHomeCatalog, viewing: ViewingLimit): AnimeHomeCatalog {
  if (viewing.limit === null) return home;
  return {
    season: keepAnimeWithinLimit(home.season, viewing),
    trending: keepAnimeWithinLimit(home.trending, viewing),
    upcoming: keepAnimeWithinLimit(home.upcoming, viewing),
    top: keepAnimeWithinLimit(home.top, viewing),
    popular: keepAnimeWithinLimit(home.popular, viewing),
    movies: keepAnimeWithinLimit(home.movies, viewing),
  };
}

export const useAnimeHomeCatalog = () => {
  const viewing = useViewingLimit();
  const select = useCallback((home: AnimeHomeCatalog) => filterAnimeHomeWithinLimit(home, viewing), [viewing]);
  return useQuery({
    queryKey: keys.anime.catalogHome, staleTime: HOUR / 2, queryFn: () => api.animeHome(),
    select: viewing.limit === null ? undefined : select,
  });
};
export const useAnimeGenreShelf = (genre: string, enabled = true) => {
  const viewing = useViewingLimit();
  const select = useCallback((items: AnimeItem[]) => keepAnimeWithinLimit(items, viewing), [viewing]);
  return useQuery({
    queryKey: keys.anime.catalogShelf("genre", genre, 1), staleTime: HOUR, enabled: enabled && !!genre,
    queryFn: async () => (await api.animeShelf("genre", genre, 1)).items,
    select: viewing.limit === null ? undefined : select,
  });
};
export const useAnimeSchedule = (day?: string, enabled = true) => {
  const viewing = useViewingLimit();
  const select = useCallback((items: AnimeItem[]) => keepAnimeWithinLimit(items, viewing), [viewing]);
  return useQuery({
    queryKey: keys.anime.catalogSchedule(day ?? "all"), staleTime: HOUR / 2, enabled,
    queryFn: () => api.animeSchedule(day),
    select: viewing.limit === null ? undefined : select,
  });
};
export const useAnimeToday = (enabled = true) => useAnimeSchedule(todayWeekday(), enabled);

export const useAnimeBrowseCatalog = (filters: Omit<AnimeBrowseQuery, "page">, enabled = true) => {
  const viewing = useViewingLimit();
  const select = useCallback(
    (data: InfiniteData<AnimeBrowsePage, number>): InfiniteData<AnimeBrowsePage, number> => ({
      ...data,
      pages: data.pages.map((p) => ({ ...p, items: keepAnimeWithinLimit(p.items, viewing) })),
    }),
    [viewing],
  );
  return useInfiniteQuery({
    queryKey: keys.anime.catalogBrowse(filters), staleTime: 15 * 60_000, enabled, initialPageParam: 1,
    queryFn: ({ pageParam }) => api.animeBrowse({ ...filters, page: pageParam }),
    getNextPageParam: (last, pages) => (last.hasNextPage ? pages.length + 1 : undefined),
    select: viewing.limit === null ? undefined : select,
  });
};

export const useAnimeShowInfo = (id: string | undefined, enabled = true) =>
  useQuery({ queryKey: keys.anime.showInfo(id ?? ""), staleTime: Infinity, enabled: enabled && !!id && /^(tt|kitsu:|mal:|anilist:)/.test(id), queryFn: () => api.animeShowInfo(id!).catch(() => NOT_ANIME) });

export function useAnimeDetails(anilistId: number | undefined, malId: number | undefined, enabled = true) {
  const [al, mal] = [anilistId && anilistId > 0 ? anilistId : 0, malId && malId > 0 ? malId : 0];
  return useQuery({ queryKey: keys.anime.details(al, mal), staleTime: 24 * HOUR, enabled: enabled && (al > 0 || mal > 0), queryFn: () => api.animeDetails(al || undefined, mal || undefined) });
}

export function useAnimeSearchCatalog(query: string) {
  const trimmed = query.trim();
  const lower = trimmed.toLowerCase();
  const genre = ANIME_GENRES.find((g) => g.toLowerCase() === lower);
  const tag = genre ? undefined : ANIME_TAGS.find((t) => t.toLowerCase() === lower);
  const q = useAnimeBrowseCatalog(genre ? { genre, sort: "POPULARITY_DESC" } : tag ? { tag, sort: "POPULARITY_DESC" } : { search: trimmed, sort: "POPULARITY_DESC" }, trimmed.length > 0);
  return {
    title: genre || tag ? `Popular ${genre ?? tag} Anime` : "Anime",
    genre: genre ?? tag,
    browse: genre ? { genre } : tag ? { tag } : undefined,
    items: q.data?.pages[0]?.items,
    loading: !!trimmed && q.isLoading,
    failed: !!trimmed && q.isError,
    retry: () => void q.refetch(),
  };
}

/** Resolves a stored title card to its AniList entry when seasons are shown as separate shows. */
export function useEntryShown(item: MetaPreview, videoId: string | undefined): { item: MetaPreview; entry?: EntryAt; opens: string } {
  const [animeEnabled, animeSeparateEntries, animeTitles] = [usePref("animeEnabled"), usePref("animeSeparateEntries"), usePref("animeTitles")];
  return useMemo(() => {
    const entry = animeEnabled && animeSeparateEntries && videoId ? animeEntries.entryAt(videoId) : undefined;
    if (!entry) return { item, opens: item.id };
    return { item: { ...item, name: pickTitle(entry.title, animeTitles) || item.name, poster: entry.cover ?? item.poster, logo: undefined }, entry, opens: `anilist:${entry.anilist}` };
  }, [item, videoId, animeEnabled, animeSeparateEntries, animeTitles]);
}
