import type { Anime, AnimeCard, FuzzyDate } from "./anilist";
import { airDateOf, regularEpisodes, type AniZip, type AniZipEpisode } from "./anizip";

export const withoutPartName = (title: string | null | undefined): string => (title ?? "").replace(/\s+[-–—]\s+[^-–—]+$/, "").trim();
export const sameSplitEntry = (a: Pick<AnimeCard, "title">, b: Pick<AnimeCard, "title">): boolean =>
  (["english", "romaji"] as const).some((lang) => {
    const [x, y] = [a.title[lang], b.title[lang]];
    const base = withoutPartName(x);
    return !!x && !!y && base.length > 2 && base !== x && base === withoutPartName(y) && withoutPartName(y) !== y;
  });

const DAY = 86_400_000;
const dayOf = (d: FuzzyDate | null | undefined) => (d?.year && d.month && d.day ? Date.UTC(d.year, d.month - 1, d.day) : undefined);
const airedAt = (e: AniZipEpisode) => new Date(airDateOf(e) ?? NaN).getTime();

export function entryZip(anime: AnimeCard | Anime, own: AniZip | null | undefined, prequel?: AniZip | null): AniZip | null | undefined {
  const ended = "endDate" in anime ? dayOf(anime.endDate) : undefined;
  if (own && anime.status === "FINISHED" && anime.episodes && ended !== undefined) {
    const entries = Object.entries(own.episodes);
    const regular = entries.filter(([k]) => /^\d+$/.test(k));
    if (regular.length > anime.episodes) {
      const later = new Set(regular.filter(([, e]) => airedAt(e) > ended + 2 * DAY).map(([k]) => k));
      if (later.size && regular.length - later.size <= anime.episodes) return { ...own, episodes: Object.fromEntries(entries.filter(([k]) => !later.has(k))) };
    }
  }
  if (own === undefined || !knowsNothing(own) || !prequel) return own;
  const regular = regularEpisodes(prequel);
  const schedule = "airingSchedule" in anime ? anime.airingSchedule.nodes : [];
  const from = schedule.length ? undefined : dayOf(anime.startDate);
  const borrowed = schedule.length
    ? regular.flatMap((e) => { const s = schedule.find((x) => Math.abs(x.airingAt * 1000 - airedAt(e)) <= 1.5 * DAY); return s ? [{ ...e, episode: String(s.episode) }] : []; })
    : from !== undefined ? regular.filter((e) => airedAt(e) >= from - DAY).map((e, i) => ({ ...e, episode: String(i + 1) })) : [];
  if (!borrowed.length) return own;
  const { imdb_id, themoviedb_id, thetvdb_id, type } = prequel.mappings;
  return { ...own, mappings: { anilist_id: anime.id, imdb_id, themoviedb_id, thetvdb_id, type }, episodes: Object.fromEntries(borrowed.map((e) => [e.episode, e])) };
}

export const knowsNothing = (z: AniZip | null) => !z || (!z.mappings.imdb_id && !z.mappings.kitsu_id && !Object.keys(z.episodes).length);
export const borrowsFrom = (anime: AnimeCard | Anime, own: AniZip | null | undefined) => (own !== undefined && knowsNothing(own) ? prequelOf(anime) : undefined);
export const playedZip = (anime: AnimeCard | Anime, own: AniZip | null | undefined, prequel: { data: AniZip | null | undefined; failed: boolean }) =>
  borrowsFrom(anime, own) !== undefined && prequel.data === undefined && !prequel.failed ? undefined : entryZip(anime, own, prequel.data);
export const prequelOf = (anime: AnimeCard | Anime): number | undefined =>
  "relations" in anime ? anime.relations.edges.find((e) => e.relationType === "PREQUEL" && e.node.type !== "MANGA")?.node.id : undefined;
