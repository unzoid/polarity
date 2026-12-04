import { expect, test } from "bun:test";
import type { Anime, AnimeCard } from "../src/lib/anime/anilist";
import type { AniZip } from "../src/lib/anime/anizip";
import { animeEpisodes, progressByVideo, upNext, upNextLabel, type AnimeEpisode } from "../src/lib/anime/episodes";
import { distinctLabels } from "../src/lib/anime/seasonLabels";
import type { Progress, Video } from "../src/lib/types";

const NOW = Date.parse("2026-11-04T12:00:00Z");
const show = (over: Partial<AnimeCard> = {}) => ({ id: 1, format: "TV", episodes: 3, ...over }) as AnimeCard;
const video = (episode: number, released: string, season = 1): Video => ({ id: `tt1:${season}:${episode}`, title: `E${episode}`, season, episode, released });
const zip = (eps: [number, string][], imdb = "tt1"): AniZip => ({
  mappings: { imdb_id: imdb, kitsu_id: 7 },
  episodes: Object.fromEntries(eps.map(([n, d]) => [String(n), { episode: String(n), airDateUtc: d, title: { en: `Ep ${n}` } }])),
});
const progress = (videoId: string, position: number, updatedAt: number, duration = 1440) => ({ videoId, position, duration, updatedAt }) as Progress;
const ep = (n: number, upcoming = false): AnimeEpisode => ({ number: n, upcoming, video: upcoming ? undefined : video(n, "") });

test("animeEpisodes matches by air date, Kitsu fallback, AniList schedule, and skips movies", () => {
  const matched = animeEpisodes({
    anime: show(),
    zip: zip([[1, "2026-10-01T15:00:00Z"], [2, "2026-10-08T15:00:00Z"], [3, "2026-11-20T15:00:00Z"]]),
    videos: [video(1, "2026-10-01"), video(2, "2026-10-08")],
    imdb: "tt1", titles: "english", now: NOW,
  });
  expect(matched.map((e) => [e.number, e.video?.id, e.upcoming, e.title])).toEqual([[1, "tt1:1:1", false, "Ep 1"], [2, "tt1:1:2", false, "Ep 2"], [3, undefined, true, "Ep 3"]]);

  const kitsuVideos: Video[] = [1, 2].map((n) => ({ id: `kitsu:7:${n}`, title: "", season: 1, episode: n }));
  expect(animeEpisodes({ anime: show({ episodes: 2 }), zip: null, videos: kitsuVideos, titles: "english", now: NOW }).map((e) => e.video?.id)).toEqual(["kitsu:7:1", "kitsu:7:2"]);

  const scheduled = { ...show(), airingSchedule: { nodes: [{ episode: 2, airingAt: Date.parse("2026-11-11T15:00:00Z") / 1000 }] } } as unknown as Anime;
  expect(animeEpisodes({ anime: scheduled, zip: zip([[1, "2026-11-01T15:00:00Z"]]), videos: [], imdb: "tt1", titles: "english", now: NOW }).map((e) => [e.number, e.upcoming])).toEqual([[1, false], [2, true]]);
  expect(animeEpisodes({ anime: show({ format: "MOVIE" }), zip: null, videos: [], titles: "english" })).toEqual([]);
});

test("progressByVideo, upNext, upNextLabel, and distinctLabels", () => {
  const eps = [ep(1), ep(2), ep(3), ep(4, true)];
  expect(progressByVideo([progress("kitsu:7:2", 100, 5), progress("tt1:1:2", 50, 3)], { episodes: eps, imdb: "tt1", kitsu: 7, isMovie: false }).get("tt1:1:2")?.position).toBe(100);
  expect(progressByVideo([progress("kitsu:7:2", 100, 1), progress("tt1:1:2", 50, 3)], { episodes: eps, imdb: "tt1", kitsu: 7, isMovie: false }).get("tt1:1:2")?.position).toBe(50);

  const next = (p: Progress[]) => upNext({ episodes: eps, byVideo: new Map(p.map((x) => [x.videoId, x])), isMovie: false, metaId: "tt1", watched: 0.9 });
  expect(next([])).toMatchObject({ kind: "start", ep: { number: 1 } });
  expect(next([progress("tt1:1:2", 600, 1)])).toMatchObject({ kind: "resume", resumeAt: 600, ep: { number: 2 } });
  expect(next([progress("tt1:1:2", 10, 1)])).toMatchObject({ kind: "next", ep: { number: 2 } });
  expect(next([progress("tt1:1:2", 1400, 1)])).toMatchObject({ kind: "next", ep: { number: 3 } });
  expect(next([progress("tt1:1:3", 1400, 1)])).toMatchObject({ kind: "start", ep: { number: 1 } });

  const film = upNext({ episodes: [], byVideo: new Map([["tt9", progress("tt9", 754, 1, 6000)]]), isMovie: true, metaId: "tt9", watched: 0.9 });
  expect(film).toEqual({ resumeAt: 754, kind: "resume" });
  expect([upNextLabel(film, true), upNextLabel({ kind: "start", ep: ep(1) }, false), upNextLabel({ kind: "resume", ep: ep(5), resumeAt: 60 }, false), upNextLabel({ kind: "start" }, false)])
    .toEqual(["Resume · 12:34", "Play First Episode", "Resume Episode 5", "Play"]);

  expect(distinctLabels(["Tower of Glass", "Tower of Glass Season 2", "Tower of Glass Season 3 Part 2", "Tower of Glass"], ["Season 1", "Season 2", "Season 3", "Season 4"]))
    .toEqual(["Season 1", "Season 2", "Season 3 Part 2", "Season 4"]);
  expect(distinctLabels(["Paleblade", "Paleblade: Hundred-Night Ash War", "Paleblade: Hundred-Night Ash War - The Parting"], ["Season 1", "Season 2", "Season 3"]))
    .toEqual(["Season 1", "Hundred-Night Ash War", "The Parting"]);
  expect(distinctLabels(["Kazeori", "Kazeori: Arashi-hen", "Hayato: Kazeori Next Generations", "HAYATO: TWO RED TIDES"], ["Season 1", "Season 2", "Season 3", "Season 4"]))
    .toEqual(["Season 1", "Arashi-hen", "Hayato: Kazeori Next Generations", "HAYATO: TWO RED TIDES"]);
  expect(distinctLabels([
    ["Ember Hunter: Hikari no Tsurugi", "Hikari no Tsurugi"],
    ["Ember Hunter: Hikari no Tsurugi Endless Keep", "Hikari no Tsurugi: Mugenkyo-hen"],
    ["Ember Hunter: Hikari no Tsurugi Endless Keep Part 2", "Hikari no Tsurugi: Mugenkyo-hen Part 2"],
    ["Hikari no Tsurugi: Mugenkyo-hen Movie 3", "Hikari no Tsurugi: Mugenkyo-hen Movie 3"],
  ], ["Season 1", "Movie", "Movie", "Movie"])).toEqual(["Season 1", "Endless Keep", "Endless Keep Part 2", "Mugenkyo-hen Movie 3"]);
});
