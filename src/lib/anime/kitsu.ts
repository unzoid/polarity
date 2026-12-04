import type { ContentType, Meta, Video } from "../types";
import { getPrefs } from "../settings/prefs";
import { queryClient } from "../net/queryClient";
import { animeQuery } from "./anilist";
import { airDateOf, animeArt, cachedAniZip, episodeTitle, regularEpisodes, type AniZipEpisode } from "./anizip";
import { cleanDescription, pickTitle } from "./format";

export const isKitsuId = (id: string) => id.startsWith("kitsu:");
export const kitsuParts = (id: string) => {
  const [, kitsu, episode] = id.split(":");
  return { kitsu: Number(kitsu), episode: episode ? Number(episode) : undefined };
};

export async function kitsuMeta(type: ContentType, id: string): Promise<Meta> {
  const zip = await cachedAniZip({ kitsu_id: kitsuParts(id).kitsu });
  const anilistId = zip?.mappings.anilist_id;
  if (!zip || !anilistId) throw new Error("This anime isn't known to ani.zip");
  const anime = await queryClient.fetchQuery(animeQuery(anilistId));
  const lang = getPrefs().animeTitles;
  const listed = regularEpisodes(zip);
  const episodes = listed.length
    ? listed
    : Array.from({ length: anime.episodes ?? Math.max(0, (anime.nextAiringEpisode?.episode ?? 1) - 1) }, (_, i) => ({ episode: String(i + 1) }) as AniZipEpisode);
  const videos: Video[] = type === "movie" ? [] : episodes.map((e) => {
    const n = Number(e.episode);
    return {
      id: `${id}:${n}`, title: episodeTitle(e, lang) ?? `Episode ${n}`, season: 1, episode: n,
      released: airDateOf(e), thumbnail: e.image, overview: e.overview ?? e.summary, rating: e.rating,
    };
  });
  return {
    id, type, name: pickTitle(anime.title, lang),
    poster: anime.coverImage.extraLarge ?? anime.coverImage.large ?? undefined,
    ...animeArt(anime, zip),
    description: cleanDescription(anime.description).join("\n\n") || undefined,
    releaseInfo: String(anime.seasonYear ?? anime.startDate?.year ?? "") || undefined,
    genres: anime.genres,
    runtime: anime.duration ? `${anime.duration} min` : undefined,
    trailerYtId: anime.trailer?.site === "youtube" ? anime.trailer.id : undefined,
    videos,
  };
}
