import type { AnimeSeasonMapping, Video } from "../types";
import type { OrderedGroup } from "./episodeOrder";

/** Number of regular episodes per chunk for continuous long-running anime (One Piece, Naruto, Bleach…). */
export const ANIME_CHUNK_SIZE = 100;

/** Minimum regular episodes before an anime unlocks the compact numbered grid layout. */
export const LONG_ANIME_EPISODE_THRESHOLD = 100;

/**
 * Whether an anime is a continuous single-series run (like One Piece, Naruto, Bleach, Detective Conan)
 * rather than a seasonal anime split into distinct MAL/AniList seasons (like My Hero Academia).
 *
 * Continuous anime over 100 episodes are grouped into clean 100-episode ranges (`Episodes 1–100`,
 * `Episodes 101–200`, …) with continuous episode numbering instead of IMDb/Cinemeta's uneven seasons.
 */
export function isContinuousLongAnime(
  videos: readonly Video[],
  isAnime: boolean,
  animeSeasons?: readonly AnimeSeasonMapping[],
): boolean {
  if (!isAnime) return false;
  const regular = videos.filter((v) => v.season > 0);
  if (regular.length <= LONG_ANIME_EPISODE_THRESHOLD) return false;

  const regularSeasons = new Set(regular.map((v) => v.season));
  // Already a single giant season (>100 eps): chunk it into 100-episode ranges.
  if (regularSeasons.size === 1) return true;

  // Fribb/anime-lists maps each distinct MAL/AniList TV season separately.
  // Continuous shows (One Piece, Naruto, Bleach, HxH, Black Clover, DBZ, Conan…) have a single TV entry
  // without multi-season splits, whereas seasonal shows (MHA, Demon Slayer, etc.) have multiple TV entries.
  const tvEntries = (animeSeasons ?? []).filter((m) => !m.type || m.type === "TV" || m.type === "ONA");
  if (tvEntries.length <= 1) return true;

  const distinctMappedSeasons = new Set(
    tvEntries
      .map((m) => m.season?.tmdb ?? m.season?.tvdb)
      .filter((s): s is number => typeof s === "number" && s > 0),
  );
  return distinctMappedSeasons.size === 1;
}

/**
 * Continuous 1-based episode number for every regular (`season > 0`) episode, ordered by `(season, episode)`.
 * Used both for 100-episode chunk displays and for matching absolute filler lists (e.g. animefillerlist.com).
 */
export function absoluteEpisodeNumbers(videos: readonly Video[]): Map<string, number> {
  const regular = videos
    .filter((v) => v.season > 0)
    .sort((a, b) => a.season - b.season || a.episode - b.episode);
  const map = new Map<string, number>();
  regular.forEach((v, idx) => map.set(v.id, idx + 1));
  return map;
}

export interface AnimeChunkView {
  groups: OrderedGroup[];
  /** Continuous 1..N number for regular episodes; original `v.episode` for specials. */
  number: Map<string, number>;
  /** Group id each episode belongs to (`1..K` for regular chunks, `0` for specials). */
  groupOf: Map<string, number>;
}

/**
 * Splits a continuous long-running anime's regular episodes into `chunkSize`-episode ranges
 * (`Episodes 1–100`, `Episodes 101–200`, …), keeping Specials (`season === 0`) as a final group.
 * Every episode keeps its original `v.id`, so playback, streams, progress and downloads stay unchanged.
 */
export function animeChunkGroups(videos: readonly Video[], chunkSize = ANIME_CHUNK_SIZE): AnimeChunkView {
  const regular = videos
    .filter((v) => v.season > 0)
    .sort((a, b) => a.season - b.season || a.episode - b.episode);
  const specials = videos
    .filter((v) => v.season === 0)
    .sort((a, b) => a.episode - b.episode);

  const groups: OrderedGroup[] = [];
  const number = new Map<string, number>();
  const groupOf = new Map<string, number>();

  for (let start = 0; start < regular.length; start += chunkSize) {
    const slice = regular.slice(start, start + chunkSize);
    const id = groups.length + 1;
    const from = start + 1;
    const to = start + slice.length;
    groups.push({
      id,
      label: from === to ? `Episode ${from}` : `Episodes ${from}–${to}`,
      videos: slice,
    });
    slice.forEach((v, i) => {
      number.set(v.id, from + i);
      groupOf.set(v.id, id);
    });
  }

  if (specials.length > 0) {
    groups.push({
      id: 0,
      label: "Specials",
      videos: specials,
    });
    for (const v of specials) {
      number.set(v.id, v.episode);
      groupOf.set(v.id, 0);
    }
  }

  return { groups, number, groupOf };
}

/**
 * Resolves the MAL id, Fribb season mapping, and whether episode flags should be indexed by absolute
 * episode number (true for continuous single-MAL anime like One Piece across all chunks/seasons).
 */
export function resolveAnimeSeasonContext(
  animeSeasons: readonly AnimeSeasonMapping[] | undefined,
  fallbackMalId: number | undefined,
  currentGroupId: number,
  continuous: boolean,
): { mapping?: AnimeSeasonMapping; malId?: number; useAbsolute: boolean } {
  if (currentGroupId === 0) return { mapping: undefined, malId: undefined, useAbsolute: false };

  const tvEntries = (animeSeasons ?? []).filter((m) => !m.type || m.type === "TV" || m.type === "ONA");
  const singleEntry = tvEntries.length <= 1;

  if (continuous || singleEntry) {
    const mapping = tvEntries[0] ?? animeSeasons?.[0];
    const malId = mapping?.mal_id ?? fallbackMalId;
    return { mapping, malId, useAbsolute: true };
  }

  const mapping =
    animeSeasons?.find((m) => (m.season?.tmdb ?? m.season?.tvdb) === currentGroupId) ??
    (currentGroupId === 1 ? tvEntries[0] ?? animeSeasons?.[0] : undefined);
  const malId = mapping?.mal_id ?? (currentGroupId === 1 ? fallbackMalId : undefined);
  return { mapping, malId, useAbsolute: false };
}
