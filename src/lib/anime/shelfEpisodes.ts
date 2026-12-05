import type { EpisodeFlags } from "./episodeFlags";
import type { AnimeEpisode } from "./episodes";
import { ownEpisodeName } from "../format";
import { downloadableEpisodes } from "../library/batchDownloads";
import type { Video } from "../types";

export const PENDING_EPISODE = "anime-pending:";

const stills = new Map<string, string>();
export const rememberStill = (videoId: string, image: string) => stills.set(videoId, image);
export const stillFor = (videoId: string) => stills.get(videoId);

export function shelfEpisodes(episodes: AnimeEpisode[], flags: Map<number, EpisodeFlags> | undefined, hideRecaps: boolean): Video[] {
  const answered = episodes.some((e) => e.video);
  return episodes
    .filter((e) => (e.video || e.upcoming || answered) && !(hideRecaps && flags?.get(e.number)?.recap))
    .map((e) => {
      const f = flags?.get(e.number);
      return {
        id: e.video?.id ?? `${PENDING_EPISODE}${e.number}`,
        title: e.title ?? ownEpisodeName(e.video?.title) ?? `Episode ${e.number}`,
        season: e.video?.season ?? 1,
        episode: e.number,
        released: e.airDate ?? e.video?.released,
        thumbnail: e.image ?? e.video?.thumbnail ?? (e.video && stillFor(e.video.id)),
        overview: e.overview ?? e.video?.overview,
        tag: f?.filler ? "Filler" : f?.recap ? "Recap" : undefined,
      };
    });
}

export const partDownloads = (shelf: Video[]) => downloadableEpisodes(shelf.filter((v) => !v.id.startsWith(PENDING_EPISODE)));
