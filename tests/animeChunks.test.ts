import { expect, test } from "bun:test";
import { episodeFlagsSource, flagMap } from "../src/lib/anime/episodeFlags";
import {
  ANIME_CHUNK_SIZE,
  absoluteEpisodeNumbers,
  animeChunkGroups,
  isContinuousLongAnime,
  resolveAnimeSeasonContext,
} from "../src/lib/library/animeChunks";
import type { AnimeSeasonMapping, Video } from "../src/lib/types";

function makeSeries(countsPerSeason: number[], specials = 0): Video[] {
  const out: Video[] = [];
  for (let s = 1; s <= countsPerSeason.length; s++) {
    for (let e = 1; e <= countsPerSeason[s - 1]!; e++) {
      out.push({
        id: `tt0000001:${s}:${e}`,
        season: s,
        episode: e,
        title: `Episode S${s}E${e}`,
      });
    }
  }
  for (let e = 1; e <= specials; e++) {
    out.push({
      id: `tt0000001:0:${e}`,
      season: 0,
      episode: e,
      title: `Special ${e}`,
    });
  }
  return out;
}

test("isContinuousLongAnime detects single-series long-running anime (>100 eps) but not multi-season seasonal anime", () => {
  const continuousMultiImdbSeasons = makeSeries([61, 16, 15, 13, 38, 52, 35]); // 230 regular eps across 7 IMDb seasons
  const singleMal: AnimeSeasonMapping[] = [{ mal_id: 21, anilist_id: 21, type: "TV", episodes: 1100 }];
  expect(isContinuousLongAnime(continuousMultiImdbSeasons, true, singleMal)).toBe(true);
  // Non-anime long drama stays in regular seasons.
  expect(isContinuousLongAnime(continuousMultiImdbSeasons, false, singleMal)).toBe(false);
  // Short anime (<= 100 eps) stays in regular seasons.
  expect(isContinuousLongAnime(makeSeries([24, 24]), true, singleMal)).toBe(false);
  // Multi-season seasonal anime with distinct TV MAL entries stays in Seasons 1..N.
  const multiSeasonMal: AnimeSeasonMapping[] = [
    { season: { tmdb: 1 }, mal_id: 101, anilist_id: 101, type: "TV", episodes: 25 },
    { season: { tmdb: 2 }, mal_id: 102, anilist_id: 102, type: "TV", episodes: 25 },
    { season: { tmdb: 3 }, mal_id: 103, anilist_id: 103, type: "TV", episodes: 25 },
    { season: { tmdb: 4 }, mal_id: 104, anilist_id: 104, type: "TV", episodes: 25 },
    { season: { tmdb: 5 }, mal_id: 105, anilist_id: 105, type: "TV", episodes: 25 },
  ];
  expect(isContinuousLongAnime(makeSeries([25, 25, 25, 25, 25]), true, multiSeasonMal)).toBe(false);
  // Single huge regular season (>100 eps) is continuous even without Fribb mappings yet.
  expect(isContinuousLongAnime(makeSeries([150]), true, undefined)).toBe(true);
});

test("animeChunkGroups partitions regular episodes into 100-episode ranges with continuous numbering and Specials last", () => {
  const videos = makeSeries([61, 16, 15, 13, 125], 2); // 230 regular + 2 specials
  const { groups, number, groupOf } = animeChunkGroups(videos, ANIME_CHUNK_SIZE);

  expect(groups.map((g) => ({ id: g.id, label: g.label, count: g.videos.length }))).toEqual([
    { id: 1, label: "Episodes 1–100", count: 100 },
    { id: 2, label: "Episodes 101–200", count: 100 },
    { id: 3, label: "Episodes 201–230", count: 30 },
    { id: 0, label: "Specials", count: 2 },
  ]);

  // First episode of IMDb S4 (after 61 + 16 + 15 = 92) is absolute episode 93 in chunk 1.
  expect(number.get("tt0000001:4:1")).toBe(93);
  expect(groupOf.get("tt0000001:4:1")).toBe(1);
  // Episode 101 lands at the start of chunk 2, keeping its original video ID for playback/progress.
  expect(number.get("tt0000001:4:9")).toBe(101);
  expect(groupOf.get("tt0000001:4:9")).toBe(2);
  expect(groups[1]!.videos[0]!.id).toBe("tt0000001:4:9");
  // Specials keep their own episode numbers and group 0.
  expect(number.get("tt0000001:0:2")).toBe(2);
  expect(groupOf.get("tt0000001:0:2")).toBe(0);
});

test("absoluteEpisodeNumbers numbers regular episodes continuously across IMDb seasons", () => {
  const videos = makeSeries([12, 13], 1);
  const abs = absoluteEpisodeNumbers(videos);
  expect(abs.get("tt0000001:1:1")).toBe(1);
  expect(abs.get("tt0000001:1:12")).toBe(12);
  expect(abs.get("tt0000001:2:1")).toBe(13);
  expect(abs.get("tt0000001:2:13")).toBe(25);
  expect(abs.has("tt0000001:0:1")).toBe(false);
});

test("resolveAnimeSeasonContext resolves the single MAL ID and absolute flag lookup on every chunk/season", () => {
  const singleMal: AnimeSeasonMapping[] = [{ mal_id: 21, anilist_id: 21, type: "TV" }];
  // Chunk 1, Chunk 2, Chunk 11 all resolve to MAL 21 with absolute numbering.
  expect(resolveAnimeSeasonContext(singleMal, undefined, 1, true)).toMatchObject({ malId: 21, useAbsolute: true });
  expect(resolveAnimeSeasonContext(singleMal, undefined, 2, true)).toMatchObject({ malId: 21, useAbsolute: true });
  expect(resolveAnimeSeasonContext(singleMal, undefined, 11, true)).toMatchObject({ malId: 21, useAbsolute: true });
  // Even if continuous=false (e.g. a show with <=100 eps across 2 IMDb seasons but 1 MAL entry), season 2 still resolves!
  expect(resolveAnimeSeasonContext(singleMal, undefined, 2, false)).toMatchObject({ malId: 21, useAbsolute: true });
  // Specials never carry main-run filler flags.
  expect(resolveAnimeSeasonContext(singleMal, undefined, 0, true)).toMatchObject({ malId: undefined, useAbsolute: false });

  // Multi-season anime resolves each season's own MAL ID and uses season-relative numbers for Jikan.
  const seasonal: AnimeSeasonMapping[] = [
    { season: { tmdb: 1 }, mal_id: 301, anilist_id: 301, type: "TV" },
    { season: { tmdb: 2 }, mal_id: 302, anilist_id: 302, type: "TV" },
  ];
  expect(resolveAnimeSeasonContext(seasonal, undefined, 1, false)).toMatchObject({ malId: 301, useAbsolute: false });
  expect(resolveAnimeSeasonContext(seasonal, undefined, 2, false)).toMatchObject({ malId: 302, useAbsolute: false });
});

test("episodeFlagsSource tracks whether flags came from animefillerlist or jikan", () => {
  const afl = flagMap({ filler: [54, 55], recap: [], source: "animefillerlist" });
  const jikan = flagMap({ filler: [3], recap: [12], source: "jikan" });
  expect(episodeFlagsSource(afl)).toBe("animefillerlist");
  expect(episodeFlagsSource(jikan)).toBe("jikan");
});
