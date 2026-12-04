import { useQuery, useQueryClient, type QueryClient } from "@tanstack/react-query";
import { api } from "../api";
import { call } from "../platform/bridge";
import { cachedLookup } from "../net/queries";
import { animeQuery, gql, type AnimeCard } from "./anilist";
import { airedEpisodes, airsWith, cachedAniZip, type AniZip, type AniZipEpisode } from "./anizip";
import { animeLinks } from "./links";
import { norm } from "./merge";
import { readCards, readPage } from "./responses";
import { keys } from "../net/queryKeys";

type Found = { name: string; genres?: string[] };
export type Lookup = { search: typeof api.search; meta: typeof api.meta };
export type Links = { listed: (anilist: number) => Promise<string | null>; stored: (anilist: number) => Promise<string | undefined> };
export type Titled = AnimeCard & { synonyms?: string[] };
export type AnimeImdb = { id: string; by: "mapping" | "stored" | "title" } | null;

const isAnimated = (genres?: string[]) => !!genres?.some((g) => /^anim(e|ation)$/i.test(g));
const releaseYear = (info?: string) => Number(info?.match(/\d{4}/)?.[0]);
const dedupeNorm = (titles: string[]) => titles.filter((t, i, ts) => ts.findIndex((u) => norm(u) === norm(t)) === i);

export const retryTitle = (series: Found[], movies: Found[]): string | undefined => ([...series, ...movies].find((m) => isAnimated(m.genres)) ?? series[0] ?? movies[0])?.name;
export const retryMatches = (items: AnimeCard[], retry: string): AnimeCard[] => {
  const q = norm(retry);
  return items.filter((a) => [a.title.romaji, a.title.english, a.title.native].some((t) => !!q && norm(t).startsWith(q)));
};

export const animeImdbQuery = (qc: QueryClient, a: AnimeCard | undefined, zip: AniZip | null | undefined) => ({
  queryKey: keys.anime.imdb(a?.id ?? 0), enabled: !!a && zip !== undefined, staleTime: 6 * 60 * 60_000,
  queryFn: async () => animeImdb("synonyms" in a! ? a! : await qc.fetchQuery(animeQuery(a!.id)).catch(() => a!), zip ?? null, cachedLookup(qc)),
});
export const useAnimeImdb = (a: AnimeCard, zip: AniZip | null | undefined) => useQuery(animeImdbQuery(useQueryClient(), a, zip));

const savedLinks: Links = {
  listed: (anilist) => call<{ imdb_id?: string | null } | null>("anime_ids", { key: "anilist_id", value: String(anilist) }).then((m) => m?.imdb_id || null).catch(() => null),
  stored: async (anilist) => (await animeLinks()).find((l) => l.anilist === anilist && l.canonical.startsWith("tt"))?.canonical,
};

/** Resolves the IMDb show an AniList entry plays from via ani.zip, stored links, or title search. */
export async function animeImdb(a: Titled, zip: AniZip | null, lookup: Lookup = api, links: Links = savedLinks): Promise<AnimeImdb> {
  if (!zip?.mappings.imdb_id && zip?.mappings.kitsu_id) return null;
  const linked = zip?.mappings.imdb_id || (await links.listed(a.id)) || undefined;
  const aired = a.format === "MOVIE" ? [] : airedEpisodes(zip);
  if (linked) {
    if (!aired.length) return { id: linked, by: "mapping" };
    const show = await lookup.meta("series", linked).catch(() => null);
    if (!show?.videos) return { id: linked, by: "mapping" };
    const alt = aired.some((e) => airsWith(e, show.videos))
      ? await ownSeries(a, aired, { id: linked, name: show.name }, lookup)
      : await findImdbId(a, aired, linked, lookup);
    return { id: alt ?? linked, by: "mapping" };
  }
  const stored = await links.stored(a.id);
  if (stored) return { id: stored, by: "stored" };
  const found = await findImdbId(a, aired, undefined, lookup);
  return found ? { id: found, by: "title" } : null;
}

export function lookupTitles(a: Pick<Titled, "title" | "synonyms">): string[] {
  const own = [a.title.english, a.title.romaji].filter((t): t is string => !!t);
  const other = [...(a.synonyms ?? []), a.title.native].filter((t): t is string => !!t);
  return dedupeNorm([...own, ...own.map(withoutPart), ...other].filter((t) => norm(t).length > 1));
}

export const withoutPart = (title: string): string =>
  title
    .replace(/(?:\s*[-–—:])?\s+\d+(?:st|nd|rd|th)(?:\s*(?:[-–—&]|and)\s*\d+(?:st|nd|rd|th))?\s+(?:stage|leg|part|cour|season)s?$/i, "")
    .replace(/\s+[-–—]\s+[^-–—]+$/, "")
    .replace(/[\s:]+(?:(?:part|cour|season)\s*\d+|\d+(?:st|nd|rd|th)\s+season)$/i, "")
    .trim();

async function ownSeries(a: Titled, aired: AniZipEpisode[], show: { id: string; name?: string }, lookup: Lookup): Promise<string | null> {
  const parts = [a.title.english, a.title.romaji].filter((t): t is string => !!t && norm(withoutPart(t)) !== norm(t)).map(withoutPart).filter((t) => norm(t).length > 1 && norm(t) !== norm(show.name));
  return parts.length ? findImdbId(a, aired, show.id, lookup, { titles: parts, dated: true }).catch(() => null) : null;
}

const sameNameRank = (m: { genres?: string[]; releaseInfo?: string }, year: number | undefined): number => {
  const y = releaseYear(m.releaseInfo);
  return (isAnimated(m.genres) ? 0 : 100) + (year && y ? Math.min(Math.abs(y - year), 99) : 50);
};

async function findImdbId(a: Titled, aired: AniZipEpisode[] = [], exclude?: string, lookup: Lookup = api, only: { titles?: string[]; dated?: boolean } = {}): Promise<string | null> {
  const [type, year] = [a.format === "MOVIE" ? "movies" : "series", a.seasonYear ?? a.startDate?.year ?? undefined] as const;
  const tried = new Set<string>(exclude ? [exclude] : []);
  const all = lookupTitles(a);
  const titles = dedupeNorm(only.titles ?? all).slice(0, 6);
  const names = new Set([...all, ...titles].map(norm));
  let [failed, answered]: [unknown, boolean] = [undefined, false];
  for (const t of titles) {
    const results = await lookup.search(t).catch((e: unknown) => ((failed ??= e), null));
    if (!results) continue;
    answered = true;
    const named = results[type].filter((m) => m.id.startsWith("tt") && names.has(norm(m.name))).map((m, i) => ({ m, i, rank: sameNameRank(m, year) })).sort((x, y) => x.rank - y.rank || x.i - y.i);
    for (const { m } of named) {
      if (tried.has(m.id)) continue;
      tried.add(m.id);
      const y = releaseYear(m.releaseInfo);
      const sameYear = !year || !y || Math.abs(y - year) <= 1;
      if (type === "series" && aired.length) {
        const videos = (await lookup.meta("series", m.id).catch(() => null))?.videos ?? [];
        if (aired.filter((e) => airsWith(e, videos)).length * 2 >= aired.length || (sameYear && !only.dated && !videos.some((v) => v.released))) return m.id;
      } else if (sameYear) return m.id;
    }
  }
  if (!answered && failed !== undefined) throw failed;
  return null;
}

const MAIN_FORMATS = { series: ["TV", "TV_SHORT", "ONA"], movie: ["MOVIE"] } as const;

export async function anilistForImdb(imdbId: string, title: { type: string; name: string; year?: number }): Promise<number | null> {
  const zip = await cachedAniZip({ imdb_id: imdbId });
  const id = zip?.mappings.anilist_id;
  if (!id) return null;
  const formats: readonly string[] = title.type === "movie" ? MAIN_FORMATS.movie : MAIN_FORMATS.series;
  if (!zip.mappings.type || formats.includes(zip.mappings.type)) return id;
  const data = await gql("query ($search: String, $formats: [MediaFormat]) { Page(perPage: 6) { media(type: ANIME, search: $search, format_in: $formats, sort: [SEARCH_MATCH, POPULARITY_DESC]) { id startDate { year } } } }", { search: title.name, formats }).catch(() => null);
  const candidates = readCards(data && readPage(data, "media").items).sort((a, b) => Number(a.startDate?.year !== title.year) - Number(b.startDate?.year !== title.year));
  for (const c of candidates.slice(0, 3)) if ((await cachedAniZip({ anilist_id: c.id }).catch(() => null))?.mappings.imdb_id === imdbId) return c.id;
  return null;
}
