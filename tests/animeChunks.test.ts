import { expect, test } from "bun:test";
import { episodeFlagsSource, flagMap } from "../src/lib/anime/episodeFlags";
import { ANIME_CHUNK_SIZE, absoluteEpisodeNumbers, animeChunkGroups, isContinuousLongAnime, resolveAnimeSeasonContext } from "../src/lib/library/animeChunks";
import type { AnimeSeasonMapping, Video } from "../src/lib/types";

function makeSeries(countsPerSeason: number[], specials = 0): Video[] {
  const out: Video[] = [];
  countsPerSeason.forEach((n, idx) => {
    for (let e = 1; e <= n; e++) out.push({ id: `tt0000001:${idx + 1}:${e}`, season: idx + 1, episode: e, title: `Episode S${idx + 1}E${e}` });
  });
  for (let e = 1; e <= specials; e++) out.push({ id: `tt0000001:0:${e}`, season: 0, episode: e, title: `Special ${e}` });
  return out;
}

test("isContinuousLongAnime, animeChunkGroups, and absoluteEpisodeNumbers", () => {
  const continuous = makeSeries([61, 16, 15, 13, 38, 52, 35]);
  const singleMal: AnimeSeasonMapping[] = [{ mal_id: 21, anilist_id: 21, type: "TV", episodes: 1100 }];
  const multiMal: AnimeSeasonMapping[] = [1, 2, 3, 4, 5].map((t) => ({ season: { tmdb: t }, mal_id: 100 + t, anilist_id: 100 + t, type: "TV", episodes: 25 }));
  expect([
    isContinuousLongAnime(continuous, true, singleMal), isContinuousLongAnime(continuous, false, singleMal),
    isContinuousLongAnime(makeSeries([24, 24]), true, singleMal), isContinuousLongAnime(makeSeries([25, 25, 25, 25, 25]), true, multiMal),
    isContinuousLongAnime(makeSeries([150]), true, undefined),
  ]).toEqual([true, false, false, false, true]);

  const { groups, number, groupOf } = animeChunkGroups(makeSeries([61, 16, 15, 13, 125], 2), ANIME_CHUNK_SIZE);
  expect(groups.map((g) => ({ id: g.id, label: g.label, count: g.videos.length }))).toEqual([
    { id: 1, label: "Episodes 1–100", count: 100 }, { id: 2, label: "Episodes 101–200", count: 100 },
    { id: 3, label: "Episodes 201–230", count: 30 }, { id: 0, label: "Specials", count: 2 },
  ]);
  expect([number.get("tt0000001:4:1"), groupOf.get("tt0000001:4:1"), number.get("tt0000001:4:9"), groupOf.get("tt0000001:4:9"), groups[1]!.videos[0]!.id, number.get("tt0000001:0:2"), groupOf.get("tt0000001:0:2")])
    .toEqual([93, 1, 101, 2, "tt0000001:4:9", 2, 0]);

  const abs = absoluteEpisodeNumbers(makeSeries([12, 13], 1));
  expect([abs.get("tt0000001:1:1"), abs.get("tt0000001:1:12"), abs.get("tt0000001:2:1"), abs.get("tt0000001:2:13"), abs.has("tt0000001:0:1")])
    .toEqual([1, 12, 13, 25, false]);
});

test("resolveAnimeSeasonContext and episodeFlagsSource", () => {
  const singleMal: AnimeSeasonMapping[] = [{ mal_id: 21, anilist_id: 21, type: "TV" }];
  for (const [s, cont] of [[1, true], [2, true], [11, true], [2, false]] as const) {
    expect(resolveAnimeSeasonContext(singleMal, undefined, s, cont)).toMatchObject({ malId: 21, useAbsolute: true });
  }
  expect(resolveAnimeSeasonContext(singleMal, undefined, 0, true)).toMatchObject({ malId: undefined, useAbsolute: false });

  const seasonal: AnimeSeasonMapping[] = [{ season: { tmdb: 1 }, mal_id: 301, anilist_id: 301, type: "TV" }, { season: { tmdb: 2 }, mal_id: 302, anilist_id: 302, type: "TV" }];
  expect(resolveAnimeSeasonContext(seasonal, undefined, 1, false)).toMatchObject({ malId: 301, useAbsolute: false });
  expect(resolveAnimeSeasonContext(seasonal, undefined, 2, false)).toMatchObject({ malId: 302, useAbsolute: false });
  expect(episodeFlagsSource(flagMap({ filler: [54, 55], recap: [], source: "animefillerlist" }))).toBe("animefillerlist");
  expect(episodeFlagsSource(flagMap({ filler: [3], recap: [12], source: "jikan" }))).toBe("jikan");
});
