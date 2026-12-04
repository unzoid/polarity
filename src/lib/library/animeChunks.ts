import type { AnimeSeasonMapping, Video } from "../types";
import { bySeasonEpisode } from "./_shared";
import type { OrderedGroup } from "./episodeOrder";

export const ANIME_CHUNK_SIZE = 100;
export const LONG_ANIME_EPISODE_THRESHOLD = 100;
export interface AnimeChunkView { groups: OrderedGroup[]; number: Map<string, number>; groupOf: Map<string, number>; }

const tvEntriesOf = (animeSeasons?: readonly AnimeSeasonMapping[]) =>
  (animeSeasons ?? []).filter((m) => !m.type || m.type === "TV" || m.type === "ONA");
const regularSorted = (videos: readonly Video[]) => videos.filter((v) => v.season > 0).sort(bySeasonEpisode);

export function isContinuousLongAnime(
  videos: readonly Video[],
  isAnime: boolean,
  animeSeasons?: readonly AnimeSeasonMapping[],
): boolean {
  const regular = isAnime ? videos.filter((v) => v.season > 0) : [];
  if (regular.length <= LONG_ANIME_EPISODE_THRESHOLD) return false;
  if (new Set(regular.map((v) => v.season)).size === 1) return true;
  const tvEntries = tvEntriesOf(animeSeasons);
  if (tvEntries.length <= 1) return true;
  return new Set(tvEntries.map((m) => m.season?.tmdb ?? m.season?.tvdb).filter((s): s is number => typeof s === "number" && s > 0)).size === 1;
}

export const absoluteEpisodeNumbers = (videos: readonly Video[]): Map<string, number> =>
  new Map(regularSorted(videos).map((v, idx) => [v.id, idx + 1]));

export function animeChunkGroups(videos: readonly Video[], chunkSize = ANIME_CHUNK_SIZE): AnimeChunkView {
  const regular = regularSorted(videos);
  const specials = videos.filter((v) => v.season === 0).sort((a, b) => a.episode - b.episode);
  const groups: OrderedGroup[] = [];
  const number = new Map<string, number>();
  const groupOf = new Map<string, number>();
  for (let start = 0; start < regular.length; start += chunkSize) {
    const slice = regular.slice(start, start + chunkSize);
    const [id, from, to] = [groups.length + 1, start + 1, start + slice.length];
    groups.push({ id, label: from === to ? `Episode ${from}` : `Episodes ${from}–${to}`, videos: slice });
    slice.forEach((v, i) => {
      number.set(v.id, from + i);
      groupOf.set(v.id, id);
    });
  }
  if (specials.length > 0) {
    groups.push({ id: 0, label: "Specials", videos: specials });
    for (const v of specials) {
      number.set(v.id, v.episode);
      groupOf.set(v.id, 0);
    }
  }
  return { groups, number, groupOf };
}

export function resolveAnimeSeasonContext(
  animeSeasons: readonly AnimeSeasonMapping[] | undefined,
  fallbackMalId: number | undefined,
  currentGroupId: number,
  continuous: boolean,
): { mapping?: AnimeSeasonMapping; malId?: number; useAbsolute: boolean } {
  if (currentGroupId === 0) return { mapping: undefined, malId: undefined, useAbsolute: false };
  const tvEntries = tvEntriesOf(animeSeasons);
  const first = tvEntries[0] ?? animeSeasons?.[0];
  if (continuous || tvEntries.length <= 1) return { mapping: first, malId: first?.mal_id ?? fallbackMalId, useAbsolute: true };
  const mapping =
    animeSeasons?.find((m) => (m.season?.tmdb ?? m.season?.tvdb) === currentGroupId) ??
    (currentGroupId === 1 ? first : undefined);
  return { mapping, malId: mapping?.mal_id ?? (currentGroupId === 1 ? fallbackMalId : undefined), useAbsolute: false };
}
