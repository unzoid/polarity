import type { Meta, Video } from "../../types";

/** Invented anime fixtures for performance and franchise e2e/unit tests (#397, #352, #426, #427, #436). */
export const LONG_ANIME = { anilist: 990_001, imdb: "tt9901200", episodes: 1200, name: "Lanternfield Chronicle" };
export const SHORT_ANIME = { anilist: 990_002, imdb: "tt9900012", episodes: 12, name: "Lanternfield Prelude" };
export type InventedAnime = typeof LONG_ANIME & { kitsu?: number; missing?: number[] };
export const GAP_ANIME: InventedAnime = { anilist: 990_005, imdb: "tt9901150", episodes: 150, name: "Lanternfield Ferry", kitsu: 4243, missing: [100, 101] };
export const ONE_SEASON = { imdb: "tt9901201", episodes: 1200, name: "Lanternfield Ledger" };
export const inventedAnime = (anilist: number): InventedAnime | undefined => [LONG_ANIME, SHORT_ANIME, GAP_ANIME].find((a) => a.anilist === anilist);

const WEEK = 7 * 86_400_000;
const START = Date.UTC(2001, 3, 4, 14);
const seasonOf = (n: number) => Math.ceil(n / 50);
const inSeason = (n: number) => ((n - 1) % 50) + 1;
const airs = (n: number) => START + (n - 1) * WEEK;

export function longAnimeVideos(show: InventedAnime = LONG_ANIME): Video[] {
  return Array.from({ length: show.episodes }, (_, i) => i + 1)
    .filter((n) => !show.missing?.includes(n))
    .map((n) => ({
      id: `${show.imdb}:${seasonOf(n)}:${inSeason(n)}`,
      title: `Episode #${seasonOf(n)}.${inSeason(n)}`,
      season: seasonOf(n),
      episode: inSeason(n),
      released: `${new Date(airs(n)).toISOString().slice(0, 10)}T00:00:00.000Z`,
    }));
}

export function longAnimeMeta(imdb: string): Meta | null {
  if (imdb === ONE_SEASON.imdb) {
    const videos = longAnimeVideos({ ...LONG_ANIME, ...ONE_SEASON }).map((v, i) => ({ ...v, id: `${imdb}:1:${i + 1}`, title: `Ledger ${i + 1}`, season: 1, episode: i + 1 }));
    return { id: imdb, type: "series", name: ONE_SEASON.name, videos };
  }
  const show = [LONG_ANIME, SHORT_ANIME, GAP_ANIME].find((a) => a.imdb === imdb);
  return show ? { id: show.imdb, type: "series", name: show.name, videos: longAnimeVideos(show) } : null;
}

export function longAnimeZip(show: InventedAnime = LONG_ANIME) {
  const episodes: Record<string, unknown> = {};
  for (let n = 1; n <= show.episodes; n++) {
    const iso = new Date(airs(n)).toISOString();
    episodes[n] = {
      episode: String(n), seasonNumber: seasonOf(n), episodeNumber: inSeason(n), absoluteEpisodeNumber: n,
      title: { en: `The Lantern's Road, Part ${n}`, "x-jat": `Tourou no Michi ${n}` },
      airDate: iso.slice(0, 10), airDateUtc: iso, runtime: 24,
      overview: `Part ${n} of the long walk: the lantern-keepers cross another valley, and someone is left behind at the ford.`,
      image: `https://media.example/still/${n}.jpg`,
    };
  }
  return {
    titles: { en: show.name, "x-jat": "Tourou Senki" },
    episodeCount: show.episodes, specialCount: 0, images: [],
    mappings: { anilist_id: show.anilist, imdb_id: show.imdb, ...(show.kitsu && { kitsu_id: show.kitsu }), type: "TV" },
    episodes,
  };
}

const makeNode = (id: number, format: "TV" | "MOVIE", episodes: number, romaji: string, english: string, year: number) => ({
  id, type: "ANIME", format, status: "FINISHED", episodes,
  title: { romaji, english, native: null },
  coverImage: { extraLarge: null, large: null, color: "#4a6fa5" },
  startDate: { year, month: 4, day: 4 }, season: "SPRING", seasonYear: year,
});

export function longAnimeMedia(show: InventedAnime = LONG_ANIME) {
  return {
    ...makeNode(show.anilist, "TV", show.episodes, "Tourou Senki", show.name, 2001),
    duration: 24, description: "Lantern-keepers walk a road that has no end.", bannerImage: null,
    endDate: { year: 2024, month: 3, day: 1 }, genres: ["Adventure"], averageScore: 80,
    relations: { edges: [] }, characters: { edges: [] }, staff: { edges: [] }, studios: { edges: [] },
    tags: [], recommendations: { nodes: [] }, airingSchedule: { nodes: [] }, nextAiringEpisode: null,
  };
}

export const FRANCHISE = {
  show: { ...SHORT_ANIME, anilist: 990_003, name: "Lanternfield Crossing" },
  film: { anilist: 990_004, imdb: "tt9100003", name: "Lanternfield: The Last Ford", duration: 104 },
};

const franchiseNode = (id: number) =>
  id === FRANCHISE.film.anilist
    ? makeNode(id, "MOVIE", 1, "Tourou Senki Gekijouban", FRANCHISE.film.name, 2003)
    : makeNode(id, "TV", FRANCHISE.show.episodes, "Tourou Watari", FRANCHISE.show.name, 2002);

export function franchiseMedia(id: number) {
  if (id !== FRANCHISE.show.anilist && id !== FRANCHISE.film.anilist) return undefined;
  const film = id === FRANCHISE.film.anilist;
  return {
    ...longAnimeMedia(FRANCHISE.show), ...franchiseNode(id),
    duration: film ? FRANCHISE.film.duration : 24,
    description: film ? "The lantern-keepers' last crossing, at the ford where the road ends." : "Lantern-keepers learn the crossings.",
    relations: { edges: [{ relationType: film ? "PREQUEL" : "SEQUEL", node: franchiseNode(film ? FRANCHISE.show.anilist : FRANCHISE.film.anilist) }] },
  };
}

export function franchiseZip(id: number) {
  if (id === FRANCHISE.show.anilist) return { ...longAnimeZip(FRANCHISE.show), mappings: { ...longAnimeZip(FRANCHISE.show).mappings, anilist_id: id } };
  if (id !== FRANCHISE.film.anilist) return undefined;
  return { titles: { en: FRANCHISE.film.name }, episodeCount: 1, specialCount: 0, images: [], mappings: { anilist_id: id, imdb_id: FRANCHISE.film.imdb, type: "MOVIE" }, episodes: {} };
}

export const SAGA = {
  first: { ...SHORT_ANIME, anilist: 990_006, name: "Lanternfield Watch" },
  second: { ...LONG_ANIME, anilist: 990_007, name: "Lanternfield Watch: The Long Road" },
};
export const SAGA_FILLER = { mal: 990_017, filler: [40, 41, 42] };

const sagaEntry = (id: number) => (id === SAGA.first.anilist ? SAGA.first : id === SAGA.second.anilist ? SAGA.second : undefined);
const sagaNode = (id: number) => {
  const e = sagaEntry(id)!;
  const first = e === SAGA.first;
  return makeNode(id, "TV", e.episodes, first ? "Tourou Mamori" : "Tourou Mamori Nagaki Michi", e.name, first ? 2002 : 2003);
};

export function sagaMedia(id: number) {
  const entry = sagaEntry(id);
  if (!entry) return undefined;
  const first = entry === SAGA.first;
  return {
    ...longAnimeMedia(entry), ...sagaNode(id),
    relations: { edges: [{ relationType: first ? "SEQUEL" : "PREQUEL", node: sagaNode(first ? SAGA.second.anilist : SAGA.first.anilist) }] },
  };
}

export function sagaZip(id: number) {
  const entry = sagaEntry(id);
  if (!entry) return undefined;
  const zip = longAnimeZip(entry);
  return { ...zip, mappings: { ...zip.mappings, anilist_id: id, ...(entry === SAGA.second && { mal_id: SAGA_FILLER.mal }) } };
}
