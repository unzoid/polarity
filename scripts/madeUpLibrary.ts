// A library of made-up titles and the open films of the Blender Foundation (CC BY 3.0; docs/screenshots.md), for the
// pictures of the README (readme-shots.ts) and of the website (web-shots.ts).
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { createServer } from "node:net";
import { join, resolve } from "node:path";
import { draw, type Palette, type Scene } from "./drawnArt";

export const root = resolve(import.meta.dir, "..");
export const app = join(root, "desktop/target/debug", process.platform === "win32" ? "polarity.exe" : "polarity");
/** Frames of the films stay here, so that they are only fetched once. */
export const kept = join(root, "desktop/target/readme");
const now = Date.now();

const PALETTES = {
  dusk: ["#1b1d4a", "#e2778a", "#ffd9a0", "#120f2a"],
  teal: ["#123a52", "#8fcabd", "#fff2c9", "#0a1d26"],
  amber: ["#4a2230", "#ee9a5a", "#fff0c4", "#1d0d12"],
  night: ["#060b1e", "#2a4f8f", "#dfe9ff", "#03060f"],
  fog: ["#24443c", "#a9c69c", "#f5f7d8", "#0c1a16"],
  crimson: ["#2a0a1c", "#c43b4c", "#ffb38a", "#12040c"],
  ice: ["#5d86ad", "#dce9f0", "#ffffff", "#223a4f"],
  sand: ["#b8734d", "#f2cf9b", "#fff6dd", "#4a251c"],
} satisfies Record<string, Palette>;

export interface Made {
  kind: "movie" | "series";
  id: string;
  name: string;
  year: number;
  rating: number;
  genres: string[];
  overview: string;
  picture: string;
  anime?: boolean;
  /** What it feels like, in the words of `TONE_AXES` in crates/index/src/smart_search.rs. */
  moods?: string[];
  /** Of a show, in the order they came out. */
  episodes?: Episode[];
}
export interface Episode {
  season: number;
  episode: number;
  name: string;
  overview: string;
  released: Date;
  picture: string;
  rating: number;
}
/** All that is on the shelves, and what somebody has watched of it: how much, of how many minutes, in which episode. */
export interface Library {
  movies: Made[];
  shows: Made[];
  anime: Made[];
  begun: [made: Made, part: number, minutes: number, at?: [season: number, episode: number]][];
  mine: Made[];
  playlists?: { name: string; titles: Made[] }[];
  /** Its last episodes are on this computer. */
  downloaded?: Made;
}

const made = (kind: Made["kind"], first: number, all: [string, number, number, string, Scene, keyof typeof PALETTES, string][], anime = false): Made[] =>
  all.map(([name, year, rating, genres, scene, colors, overview], i) => {
    const id = `tt${first + i}`;
    pictures.set(`${id}.png`, () => draw(scene, first + i * 7, PALETTES[colors], 1280, 720));
    return { kind, id, name, year, rating, genres: genres.split(", "), overview, picture: `${id}.png`, anime };
  });

/** Drawn when the app asks for it, and only once. */
export const pictures = new Map<string, (() => Buffer) | Buffer>();

/** Xiph has each frame of the films as a picture. */
const FRAMES = "https://media.xiph.org";
export const films: Made[] = [
  {
    kind: "movie", id: "tt1727587", name: "Sintel", year: 2010, rating: 7.4, genres: ["Animation", "Fantasy"], picture: `${FRAMES}/sintel/sintel-1080-png/00016800.png`,
    overview: "A young woman crosses snow, desert and city alone, searching for the baby dragon she once nursed back to health.",
  },
  {
    kind: "movie", id: "tt2285752", name: "Tears of Steel", year: 2012, rating: 5.4, genres: ["Sci-Fi", "Action"], picture: `${FRAMES}/tearsofsteel/tearsofsteel-1080-png/graded_edit_final_00960.png`,
    overview: "In a future Amsterdam, a band of scientists and soldiers stage one last scene to stop an army of robots.",
  },
  {
    kind: "movie", id: "tt1254207", name: "Big Buck Bunny", year: 2008, rating: 6.4, genres: ["Animation", "Comedy"], picture: `${FRAMES}/BBB/BBB-1080-png/big_buck_bunny_02880.png`,
    overview: "A large, gentle rabbit has had enough of the three rodents who torment the smaller animals of his meadow.",
  },
];
const movies = made("movie", 9100000, [
  ["The Glass Orchard", 2025, 7.8, "Drama, Mystery", "forest", "teal", "Two sisters inherit an orchard where nothing has grown for thirty years, and a key that fits none of its doors."],
  ["Copper Sky", 2024, 7.1, "Adventure, Western", "dunes", "amber", "A mapmaker follows a road that moves a little further west every night."],
  ["Night Ferry", 2026, 7.5, "Thriller, Crime", "sea", "night", "Eleven strangers board the last ferry of the year. Twelve get off."],
  ["Signal Fire", 2023, 6.9, "Drama, Adventure", "ridges", "crimson", "A lookout on a lonely ridge answers a light that nobody else can see."],
  ["Second Summer", 2025, 7.3, "Romance, Comedy", "sea", "sand", "An island gets three extra weeks of summer, and everyone knows what they would do with them."],
  ["Outer Reach", 2026, 8.0, "Sci-Fi, Adventure", "planet", "crimson", "The crew of a survey ship finds its own footprints on a moon nobody has landed on."],
  ["Lowlands", 2022, 7.0, "Drama, History", "ridges", "fog", "When the river leaves its bed, a village has one season to decide whether to follow it."],
  ["Meridian", 2024, 7.6, "Sci-Fi, Mystery", "city", "dusk", "A watchmaker notices that one street of the city is always four minutes ahead."],
]);
export const shows = made("series", 9200000, [
  ["Low Water Station", 2023, 8.4, "Drama, Mystery", "sea", "teal", "At the lowest tide in a century, a railway station comes out of the sea, and its clock is still running."],
  ["The Night Desk", 2024, 8.1, "Crime, Drama", "city", "amber", "Four reporters, one telephone and the hours in which nobody else is awake."],
  ["Quiet Machines", 2025, 8.3, "Sci-Fi, Drama", "city", "ice", "The machines of a factory stop all at once. They are waiting for someone to ask why."],
  ["Westerly", 2022, 7.7, "Adventure, Family", "ridges", "ice", "A weather station moves house, with everybody in it."],
  ["Blue Hour", 2024, 7.9, "Drama, Romance", "ridges", "night", "Two photographers meet for the same ten minutes every evening."],
  ["Lantern Street", 2021, 8.0, "Mystery, Fantasy", "city", "crimson", "There is one more house on the street than there are numbers."],
  ["Overland", 2025, 7.4, "Documentary, Adventure", "dunes", "sand", "A year on foot along a road that was given up a hundred years ago."],
]);
const anime = made("series", 9300000, [
  ["Paper Lanterns", 2026, 8.6, "Fantasy, Adventure", "forest", "dusk", "Each lantern in the wood keeps one memory. Somebody has begun to blow them out."],
  ["Fox and Ember", 2026, 8.2, "Fantasy, Comedy", "ridges", "dusk", "A fox that lost its fire goes to school to get it back."],
  ["Starwell", 2025, 8.4, "Sci-Fi, Drama", "planet", "night", "At the bottom of an old well, a girl finds the sky of another planet."],
  ["Harbor Lights", 2026, 7.9, "Slice of Life", "sea", "dusk", "Five friends keep a lighthouse that no ship needs any more."],
  ["Static Bloom", 2025, 8.0, "Mystery, Music", "forest", "crimson", "A song on the radio makes flowers grow. It has not been played since the war."],
], true);

const hash = (key: string) => {
  let sum = 0xcbf29ce484222325n;
  for (const byte of Buffer.from(key)) sum = BigInt.asUintN(64, (sum ^ BigInt(byte)) * 0x100000001b3n);
  return sum.toString(16).padStart(16, "0");
};
const own = (home: string, picture: string) => `${home}/${encodeURIComponent(picture)}`;

/** All that the app would have kept of what it asked for, and what somebody has watched. */
export function fill(data: string, home: string, { movies, shows, anime, begun: watched, mine, playlists = [], downloaded }: Library, isTv: boolean, film?: { path: string; position: number; duration: number; isOpen: boolean }) {
  const write = (path: string, value: unknown) => {
    mkdirSync(join(data, path, ".."), { recursive: true });
    writeFileSync(join(data, path), JSON.stringify(value));
  };
  const keep = (folder: string, key: string, value: unknown) => write(`cache/catalog/${folder}/${hash(`cinemeta ${key}`)}.json`, { saved: Math.floor(now / 1000), value });
  const title = (made: Made) => ({
    kind: made.kind, id: made.id, imdb: made.id, tmdb: null, name: made.name, year: made.year, rating: made.rating, genres: made.genres,
    overview: made.overview, certification: null, wide: [own(home, made.picture)], logo: null, anime: !!made.anime, note: null, season: null,
  });
  const turned = (all: Made[], by: number) => [...all.slice(by % all.length), ...all.slice(0, by % all.length)];
  const list = (of: unknown, all: Made[]) => keep("lists", JSON.stringify(of), { titles: all.map(title), next: null });
  for (const [i, shelf] of ["Trending", "Popular", "New", "TopRated", "Gems", "Classics"].entries())
    for (const genre of [null, "Action", "Comedy", "Thriller", "Sci-Fi", "Horror", "Family", "Crime", "Drama", "Documentary"]) {
      list({ Titles: { kind: "movie", shelf, genre } }, turned(movies, i * 3));
      list({ Titles: { kind: "series", shelf, genre } }, turned(shows, i * 2));
    }
  for (const [i, shelf] of ["Trending", "Season", "Upcoming", "Top", "Popular", "Movies"].entries()) list({ Anime: shelf }, turned(anime, i));

  const all = [...movies, ...shows, ...anime];
  for (const made of all) {
    const videos = (made.episodes ?? []).map(({ name, picture, released, rating, ...rest }) => ({
      ...rest, id: `${made.id}:${rest.season}:${rest.episode}`, title: name, released: released.toISOString(), thumbnail: own(home, picture), rating: rating.toFixed(1),
    }));
    keep("titles", `${made.kind} ${made.id}`, {
      id: made.id, type: made.kind, name: made.name, poster: own(home, made.picture), background: own(home, made.picture), description: made.overview,
      releaseInfo: `${made.year}${made.kind === "movie" ? "" : "-"}`, imdbRating: made.rating.toFixed(1), genres: made.genres, runtime: made.kind === "movie" ? "104 min" : "48 min", videos,
      people: CAST.map(([name, character]) => ({ name, character })), details: {},
    });
  }
  write("cache/catalog/art.json", Object.fromEntries(all.map((made) => [`${made.kind}/${made.id}`, { saved: Math.floor(now / 1000), value: { imdb: made.id, tmdb: null, wide: own(home, made.picture), logo: null, certification: null } }])));

  const begun = Object.fromEntries(watched.map(([made, part, minutes, at], i) => {
    const video = at ? `${made.id}:${at[0]}:${at[1]}` : made.id;
    const episode = at && made.episodes?.find((one) => one.season === at[0] && one.episode === at[1]);
    return [video, {
      metaId: made.id, videoId: video, type: made.kind, name: made.name, background: own(home, made.picture), poster: null, season: at?.[0] ?? null, episode: at?.[1] ?? null,
      episodeTitle: episode?.name ?? null, position: minutes * 60 * part, duration: minutes * 60, updatedAt: now - 3_600_000 * (i + 1),
    }];
  }));
  if (film?.isOpen) begun[`file:${film.path}`] = { ...begun[watched[0][0].id], metaId: `file:${film.path}`, videoId: `file:${film.path}`, position: film.position, duration: film.duration, updatedAt: now };
  const library = Object.fromEntries(mine.map((made, i) => [made.id, { id: made.id, type: made.kind, name: made.name, poster: own(home, made.picture), addedAt: now - 86_400_000 * i }]));
  const download = (made: Made, id: string, file: string, bytes: number, part: number, more = {}) => ({
    id, metaId: made.id, type: made.kind, name: made.name, poster: own(home, made.picture), background: own(home, made.picture), season: null, episode: null, episodeTitle: null,
    quality: "1080p · H.264", url: `${home}/film.mkv`, file, received: Math.round(bytes * part), total: bytes, state: part === 1 ? "done" : "paused", error: null, addedAt: now, ...more,
  });
  // Three episodes are there, and two are on their way.
  const fetched = (downloaded?.episodes ?? []).slice(-5).map(({ season, episode, name, picture }, i) => {
    const file = join(data, "films", `${season}x${episode}.mkv`);
    if (i < 3) {
      mkdirSync(join(data, "films"), { recursive: true });
      writeFileSync(file, "");
    }
    return download(downloaded!, `${downloaded!.id}:${season}:${episode}`, file, 2_100_000_000 + i * 73_000_000, [1, 1, 1, 0.62, 0.12][i], { season, episode, episodeTitle: name, thumbnail: own(home, picture) });
  });
  if (downloaded && film) fetched.push(download(watched[0][0], watched[0][0].id, film.path, 355_000_000, 1));
  write("downloads/downloads.json", fetched);
  const lists = playlists.map(({ name, titles }, i) => ({ id: `list-${i}`, name, updatedAt: now, items: titles.map((made) => ({ id: made.id, type: made.kind, name: made.name, poster: own(home, made.picture) })) }));
  write("playlists.json", { spaces: { local: { playlists: lists, dirty: [] } } });
  write("polarity.json", { version: 1, settings: { heroAutoplay: false }, addons: [], bundledAddons: ["org.stremio.opensubtitlesv3"], spaces: { local: { library, progress: begun } }, activeSpace: "local" });
  write("native.json", { is_muted: true, is_tv: isTv, knows_news: true });
}

const EPISODES = [
  ["Ebb", "The Timetable", "Platform Two", "Salt", "Lost Property", "The Stationmaster", "Undertow", "Departures"],
  ["The Second Clock", "Signals", "Low Light", "A Seat by the Window", "The Long Platform", "Tidewrack", "Return Tickets", "High Water"],
];
const ABOUT = [
  "The water goes back further than anyone remembers, and Nora is the first to walk out to what it leaves behind.",
  "A timetable from 1931 lists a train that is due tonight.",
  "Elias finds out who has been winding the clock.",
  "Everything that is carried ashore has to be carried back again.",
  "Somebody has claimed a suitcase that was never lost.",
];
const CAST = [["Ada Brennan", "Nora"], ["Tomas Okafor", "Elias"], ["Mei Lindqvist", "Captain Rhee"], ["Rafael Duarte", "Mateo"], ["June Halloway", "Clara"], ["Oskar Veldt", "The Ferryman"]];
const SCENES: Scene[] = ["sea", "city", "ridges", "sea", "forest", "city", "dunes", "ridges"];
for (const s of EPISODES.keys())
  for (const e of EPISODES[s].keys()) pictures.set(`still-${s}-${e}.png`, () => draw(SCENES[(e + s * 3) % 8], 500 + s * 40 + e, Object.values(PALETTES)[(e * 3 + s + 1) % 8], 640, 360));

const episodesOf = (made: Made): Episode[] => EPISODES.flatMap((season, s) => season.map((name, e) => ({
  season: s + 1, episode: e + 1, name, overview: ABOUT[(s * 3 + e) % ABOUT.length], released: new Date(Date.UTC(made.year + s, 2, 6 + 7 * e)),
  picture: `still-${s}-${e}.png`, rating: 7.6 + ((s * 5 + e * 3) % 14) / 10,
})));
for (const made of [...shows, ...anime]) made.episodes = episodesOf(made);

export const madeUp: Library = {
  movies: [films[0], ...movies, films[1], films[2]],
  shows,
  anime,
  begun: [[films[0], 0.32, 15], [shows[0], 0.44, 48, [2, 3]], [films[1], 0.58, 12], [shows[2], 0.2, 51, [1, 4]], [films[2], 0.4, 10], [anime[0], 0.7, 24, [1, 6]]],
  mine: [shows[1], movies[2], anime[2], movies[5], shows[0], movies[0], anime[1], shows[5], movies[7], anime[3], movies[1], shows[4], movies[3], shows[2], movies[4], anime[4], shows[3], movies[6], shows[6]],
};

/** Fetches the frames of the open films, once. */
export async function fetchFilms() {
  mkdirSync(kept, { recursive: true });
  for (const made of films) {
    const file = join(kept, `${made.id}.png`);
    if (!existsSync(file)) {
      const answer = await fetch(made.picture);
      if (!answer.ok) throw new Error(`${made.picture}: ${answer.status}`);
      writeFileSync(file, Buffer.from(await answer.arrayBuffer()));
    }
    made.picture = `${made.id}.png`;
    pictures.set(made.picture, readFileSync(file));
  }
}

/** Gives the app its pictures, and nothing else of what it asks for on the web. */
export async function serve(answers: Record<string, unknown> = {}) {
  const server = Bun.serve({
    hostname: "127.0.0.1",
    port: 0,
    fetch(request) {
      const name = decodeURIComponent(new URL(request.url).pathname.slice(1));
      if (answers[name]) return Response.json(answers[name]);
      const picture = pictures.get(name);
      if (!picture) return new Response(null, { status: 404 });
      const drawn = typeof picture === "function" ? picture() : picture;
      pictures.set(name, drawn);
      return new Response(new Uint8Array(drawn), { headers: { "content-type": name.endsWith(".jpg") ? "image/jpeg" : "image/png" } });
    },
  });
  // Whatever else the app asks for on the web ends here.
  const wall = createServer((socket) => socket.destroy()).listen(0, "127.0.0.1");
  await new Promise((ready) => wall.once("listening", ready));
  const env = { HTTPS_PROXY: `http://127.0.0.1:${(wall.address() as { port: number }).port}`, NO_PROXY: "127.0.0.1" };
  const stop = () => {
    server.stop(true);
    wall.close();
  };
  return { home: `http://127.0.0.1:${server.port}`, env, stop };
}
