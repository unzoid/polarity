import { keepPreviousData, useQuery, useQueryClient, type QueryClient } from "@tanstack/react-query";
import { useCallback, useEffect, useMemo } from "react";
import { usePrefs } from "../settings/prefs";
import { keys } from "../net/queryKeys";
import { anilistLimiter, limitedFetch, PRIORITY, type Priority } from "../net/limiter";
import { readCached, writeCached } from "../net/deviceCache";
import { isRecord, listOf, str } from "../parse";
import { id as idOf, readAnime, readChained, readLinked, readPage, readRecommendations, readSlot } from "./responses";
import { walkSeasons, type SeasonWalk } from "./seasons";
import { createBatcher, isTooComplex, mediaBatchQuery, priorityLevel, SplitBatch, TooComplex } from "./batch";
import { cardsShown } from "./franchise";

const ENDPOINT = "https://graphql.anilist.co";
const HOUR = 60 * 60_000;
const [ROWS_ON_DEVICE, PAGE_ON_DEVICE, AIRING_ON_DEVICE, LINK_ON_DEVICE] = [12 * HOUR, 24 * HOUR, HOUR, 24 * HOUR];

function deviceKey(query: string, variables: Record<string, unknown>) {
  let h = 0x811c9dc5;
  for (let i = 0; i < query.length; i++) h = Math.imul(h ^ query.charCodeAt(i), 0x01000193);
  return `anilist.${(h >>> 0).toString(36)}.${JSON.stringify(variables)}`;
}

export interface Ask { priority?: Priority; keep?: boolean; partial?: boolean }

/** Sends a GraphQL request to AniList through the shared rate limiter. */
export async function gql(
  query: string,
  variables: Record<string, unknown> = {},
  signal?: AbortSignal,
  { priority, keep = false, partial = false }: Ask = {},
): Promise<Record<string, unknown>> {
  const res = await limitedFetch(
    anilistLimiter, ENDPOINT,
    { method: "POST", headers: { "Content-Type": "application/json", Accept: "application/json" }, body: JSON.stringify({ query, variables }), signal },
    { priority },
  );
  const json: unknown = await res.json().catch(() => null);
  const data = isRecord(json) && isRecord(json.data) ? json.data : undefined;
  const error = isRecord(json) && Array.isArray(json.errors) && isRecord(json.errors[0]) ? str(json.errors[0].message) : undefined;
  if (error && isTooComplex(error)) throw new TooComplex(error);
  if (!data || (!res.ok && !partial)) throw new Error(error ?? `AniList answered ${res.status}`);
  if (keep) writeCached(deviceKey(query, variables), data);
  return data;
}

function fromDevice<T>(query: string, variables: Record<string, unknown>, maxAge: number, read: (data: Record<string, unknown>) => T | undefined) {
  let seed: { data: T | undefined; at: number | undefined } | undefined;
  const get = () => (seed ??= (() => {
    const kept = readCached(deviceKey(query, variables), maxAge);
    const data = kept && isRecord(kept.data) ? read(kept.data) : undefined;
    return { data, at: data === undefined ? undefined : kept?.at };
  })());
  return { initialData: () => get().data, initialDataUpdatedAt: () => get().at };
}

const mediaBatcher = (fields: string, max: number) =>
  createBatcher<Record<string, unknown>>({
    max, wait: 20,
    send: async (ids, priority) => {
      const data = await gql(mediaBatchQuery(ids, fields), {}, undefined, { priority, partial: true });
      const out = new Map<number, Record<string, unknown>>();
      for (const id of ids) if (isRecord(data[`m${id}`])) out.set(id, data[`m${id}`] as Record<string, unknown>);
      if (ids.length > 1 && out.size === 0) throw new SplitBatch("AniList left out the whole batch");
      return out;
    },
  });

async function fetchBatched<T>(
  batch: ReturnType<typeof mediaBatcher>,
  id: number,
  read: (raw: unknown) => T | undefined,
  priority: Priority | undefined,
  cacheKey: string,
  wrap?: (raw: unknown) => unknown,
): Promise<T> {
  const raw = await batch.ask(id, priority);
  const value = read(raw);
  if (!value) throw new Error(`AniList has no anime ${id}`);
  writeCached(cacheKey, wrap ? wrap(raw) : raw);
  return value;
}

export type MediaFormat = "TV" | "TV_SHORT" | "MOVIE" | "SPECIAL" | "OVA" | "ONA" | "MUSIC" | "MANGA" | "NOVEL" | "ONE_SHOT";
export type MediaStatus = "FINISHED" | "RELEASING" | "NOT_YET_RELEASED" | "CANCELLED" | "HIATUS";
export type MediaSeason = "WINTER" | "SPRING" | "SUMMER" | "FALL";
export type RelationType =
  | "ADAPTATION" | "PREQUEL" | "SEQUEL" | "PARENT" | "SIDE_STORY" | "CHARACTER"
  | "SUMMARY" | "ALTERNATIVE" | "SPIN_OFF" | "OTHER" | "SOURCE" | "COMPILATION" | "CONTAINS";
export type BrowseSort = "TRENDING_DESC" | "POPULARITY_DESC" | "SCORE_DESC" | "START_DATE_DESC" | "TITLE_ROMAJI";

export interface FuzzyDate { year?: number | null; month?: number | null; day?: number | null }
export interface AnimeTitle { romaji?: string | null; english?: string | null; native?: string | null }
export interface Person { id: number; name: { full: string; native?: string | null }; image?: { large?: string | null } | null }
export interface CharacterEdge { role: "MAIN" | "SUPPORTING" | "BACKGROUND"; node: Person; ja: Person[]; en: Person[] }
export interface AnimeTag { name: string; rank: number; description?: string | null; isMediaSpoiler: boolean; isGeneralSpoiler: boolean; category?: string | null }
export interface AiringSlot { id: number; episode: number; airingAt: number; media: AnimeCard & { isAdult?: boolean; countryOfOrigin?: string | null } }
export interface BrowseFilters { search: string; genre: string; tag: string; season: MediaSeason | ""; year: number | 0; format: MediaFormat | ""; status: MediaStatus | ""; sort: BrowseSort }

export interface AnimeCard {
  id: number; idMal?: number | null; type?: "ANIME" | "MANGA"; title: AnimeTitle;
  coverImage: { extraLarge?: string | null; large?: string | null; color?: string | null };
  bannerImage?: string | null; format?: MediaFormat | null; status?: MediaStatus | null;
  episodes?: number | null; duration?: number | null; season?: MediaSeason | null; seasonYear?: number | null;
  averageScore?: number | null; popularity?: number | null; genres?: string[]; startDate?: FuzzyDate;
  nextAiringEpisode?: { episode: number; airingAt: number; timeUntilAiring: number } | null;
  description?: string | null; externalLinks?: { site: string; url: string }[]; chain?: number[];
}

export interface Anime extends AnimeCard {
  synonyms?: string[]; source?: string | null; hashtag?: string | null; endDate?: FuzzyDate;
  meanScore?: number | null; favourites?: number | null; isAdult?: boolean; countryOfOrigin?: string | null;
  trailer?: { id: string; site: string } | null;
  studios: { edges: { isMain: boolean; node: { id: number; name: string; isAnimationStudio: boolean } }[] };
  tags: AnimeTag[];
  relations: { edges: { relationType: RelationType; node: AnimeCard }[] };
  characters: { edges: CharacterEdge[] };
  staff: { edges: { role: string; node: Person }[] };
  recommendations: { nodes: { rating: number; mediaRecommendation: AnimeCard | null }[]; hasNextPage?: boolean };
  externalLinks: { site: string; url: string; type?: string | null; color?: string | null; icon?: string | null; language?: string | null }[];
  rankings: { rank: number; type: "RATED" | "POPULAR"; context: string; allTime: boolean; season?: MediaSeason | null; year?: number | null }[];
  airingSchedule: { nodes: { episode: number; airingAt: number }[] };
}

export interface ChainLink extends AnimeCard {
  relations: { edges: { relationType: RelationType; node: { id: number; type?: string | null; format?: MediaFormat | null; full?: ChainLink } }[] };
}

const CARD = "id idMal type title { romaji english native } coverImage { extraLarge large color } bannerImage format status episodes duration season seasonYear averageScore popularity genres startDate { year month day } nextAiringEpisode { episode airingAt timeUntilAiring }";
const DESC = "description(asHtml: false)";
const PERSON = "id name { full native } image { large }";
const REL = (node: string) => `relations { edges { relationType(version: 2) node { ${node} } } }`;
const RECS_PER_PAGE = 16;
const RECS = `pageInfo { hasNextPage } nodes { rating mediaRecommendation { ${CARD} ${REL("id")} } }`;
const LISTED = `${CARD} ${DESC} ${REL("id")}`;
const LINK_FIELDS = `${CARD} ${DESC} ${REL(`${CARD} ${DESC} ${REL("id type format")}`)}`;
const ANIME_FIELDS = `${CARD} ${DESC} synonyms source hashtag meanScore favourites isAdult countryOfOrigin endDate { year month day } trailer { id site }
  studios { edges { isMain node { id name isAnimationStudio } } } tags { name rank description isMediaSpoiler isGeneralSpoiler category }
  ${REL(`${CARD} externalLinks { site url }`)}
  characters(sort: [ROLE, RELEVANCE, ID], perPage: 25) { edges { role node { ${PERSON} } voiceActors(sort: [RELEVANCE, ID]) { ${PERSON} languageV2 } } }
  staff(sort: [RELEVANCE, ID], perPage: 12) { edges { role node { ${PERSON} } } }
  recommendations(sort: [RATING_DESC, ID], perPage: ${RECS_PER_PAGE}) { ${RECS} }
  externalLinks { site url type color icon language } rankings { rank type context allTime season year } airingSchedule(perPage: 50) { nodes { episode airingAt } }`;
const ANIME_QUERY = `query ($id: Int) { Media(id: $id, type: ANIME) { ${ANIME_FIELDS} } }`;
const SCHEDULE_QUERY = `query ($page: Int, $from: Int, $to: Int) { Page(page: $page, perPage: 50) { pageInfo { hasNextPage } airingSchedules(airingAt_greater: $from, airingAt_lesser: $to, sort: TIME) { id episode airingAt media { ${LISTED} isAdult countryOfOrigin } } } }`;

const [PAGE_MOST, LINK_MOST] = [2, 6];
const [pageBatch, linkBatch] = [mediaBatcher(ANIME_FIELDS, PAGE_MOST), mediaBatcher(LINK_FIELDS, LINK_MOST)];
const SEASON_ORDER: MediaSeason[] = ["WINTER", "SPRING", "SUMMER", "FALL"];
const opened = new Map<number, number>();

export function useCardsShown() {
  const { animeSeparateEntries } = usePrefs();
  return useCallback(<T extends AnimeCard>(items: T[]) => cardsShown(items, animeSeparateEntries), [animeSeparateEntries]);
}

/** Northern-hemisphere anime seasons, as AniList uses them. */
export const seasonOf = (date = new Date()): { season: MediaSeason; year: number } => ({ season: SEASON_ORDER[Math.floor(date.getMonth() / 3)], year: date.getFullYear() });
export function nextSeason({ season, year } = seasonOf()): { season: MediaSeason; year: number } {
  const i = SEASON_ORDER.indexOf(season);
  return i === 3 ? { season: "WINTER", year: year + 1 } : { season: SEASON_ORDER[i + 1], year };
}

export const GENRE_FIRST = 8;
const GENRE_ALL = 24;
const genreQuery = (perPage: number) => `query ($genre: String) { Page(perPage: ${perPage}) { media(type: ANIME, isAdult: false, genre: $genre, sort: TRENDING_DESC) { ${LISTED} } } }`;
const readShelf = (data: Record<string, unknown>) => listOf(isRecord(data.Page) ? data.Page.media : undefined, readChained);

export const genreShelf = async (genre: string, perPage: number, signal?: AbortSignal, priority?: Priority): Promise<AnimeCard[] | undefined> =>
  readShelf(await gql(genreQuery(perPage), { genre }, signal, { priority, keep: perPage === GENRE_ALL }));

export const rowPriority = (place: "in" | "near" | "far") => (place === "in" ? PRIORITY.visible : place === "near" ? PRIORITY.near : PRIORITY.background);
export const pageWhenOpened = (id: number, priority: Priority): Priority => () => (opened.has(id) ? PRIORITY.page : priorityLevel(priority));
export const reprioritiseAniList = () => anilistLimiter.wake();

export function useAnimeGenre(genre: string, enabled: boolean, priority: Priority = PRIORITY.visible) {
  const qc = useQueryClient();
  const shown = useCardsShown();
  const select = useCallback((cards: AnimeCard[] | undefined) => cards && shown(cards), [shown]);
  const seed = useMemo(() => fromDevice(genreQuery(GENRE_ALL), { genre }, ROWS_ON_DEVICE, readShelf), [genre]);
  const haveAll = seed.initialData() !== undefined || qc.getQueryData(keys.anime.genre(genre)) !== undefined;
  const first = useQuery({
    queryKey: keys.anime.genreFirst(genre), staleTime: HOUR, enabled: enabled && !haveAll, select,
    queryFn: async ({ signal }) => {
      if (!anilistLimiter.reduced) return genreShelf(genre, GENRE_FIRST, signal, priority);
      const all = await genreShelf(genre, GENRE_ALL, signal, priority);
      if (all) qc.setQueryData(keys.anime.genre(genre), all);
      return all;
    },
  });
  const all = useQuery({
    queryKey: keys.anime.genre(genre), staleTime: ROWS_ON_DEVICE, enabled: enabled && (haveAll || first.isFetched), select, ...seed,
    queryFn: ({ signal }) => genreShelf(genre, GENRE_ALL, signal, () => priorityLevel(priority) + 0.5),
  });
  return { data: all.data ?? first.data, isError: first.isError && all.isError };
}

export const useAnimeGenreArt = (names: string[], enabled = true) =>
  useQuery({
    queryKey: keys.anime.genreArt(names), staleTime: PAGE_ON_DEVICE, enabled: enabled && names.length > 0,
    queryFn: async ({ signal }) => {
      const params = names.map((_, i) => `$n${i}: String`).join(", ");
      const pages = names.map((n, i) => `g${i}: Page(perPage: 4) { media(type: ANIME, isAdult: false, ${ANIME_TAGS.includes(n) ? "tag" : "genre"}: $n${i}, sort: POPULARITY_DESC) { bannerImage coverImage { extraLarge } } }`);
      const data = await gql(`query (${params}) { ${pages.join(" ")} }`, Object.fromEntries(names.map((n, i) => [`n${i}`, n])), signal, { priority: PRIORITY.visible });
      const art: Record<string, string> = {};
      names.forEach((n, i) => {
        const media = listOf(isRecord(data[`g${i}`]) ? (data[`g${i}`] as Record<string, unknown>).media : undefined, (m) => (isRecord(m) ? m : undefined));
        const pick = media.map((m) => str(m.bannerImage)).find(Boolean) ?? media.map((m) => (isRecord(m.coverImage) ? str(m.coverImage.extraLarge) : undefined)).find(Boolean);
        if (pick) art[n] = pick;
      });
      return art;
    },
  });

export const useAnimeSeasons = (anime: Anime | undefined) => useQuery(seasonsQuery(useQueryClient(), anime));

export const seasonsQuery = (client: QueryClient, anime: Anime | undefined, priority?: Priority, id = anime?.id) => ({
  queryKey: keys.anime.seasons(id), enabled: !!anime, staleTime: 6 * HOUR,
  refetchInterval: (q: { state: { data?: SeasonWalk } }) => (q.state.data && !q.state.data.complete ? 60_000 : false),
  queryFn: () =>
    walkSeasons(anime!, (linkId) =>
      client.fetchQuery({
        queryKey: keys.anime.link(linkId), staleTime: LINK_ON_DEVICE,
        queryFn: async () => {
          const key = `anilist.link.${linkId}`;
          const linked = readLinked(readCached(key, LINK_ON_DEVICE)?.data) ?? (await fetchBatched(linkBatch, linkId, readLinked, priority, key));
          for (const e of linked.relations.edges) if (e.node.full) client.setQueryData(keys.anime.link(e.node.id), e.node.full);
          return linked;
        },
      }),
    ),
});

export function useAnime(id: number, { keepPrevious = false } = {}) {
  useEffect(() => {
    opened.set(id, (opened.get(id) ?? 0) + 1);
    anilistLimiter.wake();
    return () => { const n = (opened.get(id) ?? 1) - 1; n ? opened.set(id, n) : opened.delete(id); };
  }, [id]);
  return useQuery({ ...animeQuery(id), placeholderData: keepPrevious ? keepPreviousData : undefined });
}

const pageAge = (q: { state: { data?: Anime } }) =>
  q.state.data?.status === "RELEASING" || q.state.data?.status === "NOT_YET_RELEASED" ? AIRING_ON_DEVICE : PAGE_ON_DEVICE;

export const animeQuery = (id: number, priority: Priority = PRIORITY.page) => ({
  queryKey: keys.anime.media(id), staleTime: pageAge,
  queryFn: ({ signal }: { signal: AbortSignal }) => fetchAnime(id, signal, priority),
  ...fromDevice(ANIME_QUERY, { id }, PAGE_ON_DEVICE, (data) => readAnime(data.Media)),
});

export const prefetchAnime = (qc: QueryClient, id: number) =>
  qc.prefetchQuery(animeQuery(id, () => (opened.has(id) ? PRIORITY.page : PRIORITY.background)));

export async function anilistForMal(mal: number, signal?: AbortSignal): Promise<number | null> {
  try {
    const data = await gql("query ($mal: Int) { Media(idMal: $mal, type: ANIME) { id } }", { mal }, signal, { priority: PRIORITY.page });
    return idOf(isRecord(data.Media) ? data.Media.id : undefined) ?? null;
  } catch (e) { if ((e as Error).message === "Not Found.") return null; throw e; }
}

export const fetchAnime = (id: number, _signal?: AbortSignal, priority: Priority = PRIORITY.page): Promise<Anime> =>
  fetchBatched(pageBatch, id, readAnime, priority, deviceKey(ANIME_QUERY, { id }), (Media) => ({ Media }));

/** Batch query shapes for complexity checks (`tests/dom/anilistComplexity.test.ts`). */
export const batchShapes = () => ({ page: { fields: ANIME_FIELDS, most: PAGE_MOST }, link: { fields: LINK_FIELDS, most: LINK_MOST } });

export const useMoreRecommendations = (id: number, enabled: boolean) =>
  useQuery({
    queryKey: keys.anime.moreRecommendations(id), staleTime: 30 * 60_000, enabled,
    queryFn: async ({ signal }) => {
      const data = await gql(`query ($id: Int) { Media(id: $id, type: ANIME) { recommendations(sort: [RATING_DESC, ID], page: 2, perPage: ${RECS_PER_PAGE}) { ${RECS} } } }`, { id }, signal, { priority: PRIORITY.near });
      return readRecommendations(isRecord(data.Media) ? data.Media.recommendations : undefined);
    },
  });

export function useAiringSchedule(from: number, to: number, enabled = true) {
  const { animeScheduleAll } = usePrefs();
  const seed = useMemo(() => fromDevice("airingSchedules", { from, to }, AIRING_ON_DEVICE, (d) => (Array.isArray(d.items) ? listOf(d.items, readSlot) : undefined)), [from, to]);
  return useQuery({
    queryKey: keys.anime.schedule(from, to), staleTime: AIRING_ON_DEVICE, enabled, ...seed,
    select: (slots: AiringSlot[]) => slots.filter((s) => !s.media.isAdult && (animeScheduleAll || (s.media.popularity ?? 0) >= 500)),
    queryFn: async ({ signal }) => {
      const [out, kept]: [AiringSlot[], unknown[]] = [[], []];
      for (let page = 1; page <= 6; page++) {
        const { items, hasNextPage } = readPage(await gql(SCHEDULE_QUERY, { page, from, to }, signal), "airingSchedules");
        out.push(...listOf(items, readSlot));
        if (Array.isArray(items)) kept.push(...items);
        if (!hasNextPage) break;
      }
      writeCached(deviceKey("airingSchedules", { from, to }), { items: kept });
      return out;
    },
  });
}

export const ANIME_TAGS = [
  "Isekai", "Shounen", "Seinen", "Shoujo", "Josei", "Iyashikei", "Super Power", "Martial Arts", "Military",
  "School", "Reincarnation", "Time Loop", "Vampire", "Cyberpunk", "Historical", "Survival", "Idol",
];
export const ANIME_GENRES = [
  "Action", "Adventure", "Comedy", "Drama", "Fantasy", "Horror", "Mahou Shoujo", "Mecha", "Music",
  "Mystery", "Psychological", "Romance", "Sci-Fi", "Slice of Life", "Sports", "Supernatural", "Thriller",
];
