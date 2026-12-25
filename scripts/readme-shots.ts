#!/usr/bin/env bun
// Makes the pictures of the README. The desktop app draws its own pages, filled with made-up titles (drawnArt.ts) and
// the open films of the Blender Foundation (CC BY 3.0; docs/screenshots.md). No other service hears of it.
//
//   cargo build -p polarity -p polarity-film --features polarity/picture     (in desktop/)
//   bun scripts/readme-shots.ts [home,show,player,library,settings,tvmode]
//
// It needs mpv on the PATH, for the film in the player and to turn the pictures into .webp.
import { spawn } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { createServer } from "node:net";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { draw, type Palette, type Scene } from "./drawnArt";

const root = resolve(import.meta.dir, "..");
const app = join(root, "desktop/target/debug", process.platform === "win32" ? "polarity.exe" : "polarity");
const work = mkdtempSync(join(tmpdir(), "polarity-readme-"));
const kept = join(root, "desktop/target/readme");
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

interface Made {
  kind: "movie" | "series";
  id: string;
  name: string;
  year: number;
  rating: number;
  genres: string[];
  overview: string;
  picture: string;
  anime?: boolean;
}

const made = (kind: Made["kind"], first: number, all: [string, number, number, string, Scene, keyof typeof PALETTES, string][], anime = false): Made[] =>
  all.map(([name, year, rating, genres, scene, colors, overview], i) => {
    const id = `tt${first + i}`;
    pictures.set(`${id}.png`, () => draw(scene, first + i * 7, PALETTES[colors], 1280, 720));
    return { kind, id, name, year, rating, genres: genres.split(", "), overview, picture: `${id}.png`, anime };
  });

/** Drawn when the app asks for it, and only once. */
const pictures = new Map<string, (() => Buffer) | Buffer>();

/** Xiph has each frame of the films as a picture. */
const FRAMES = "https://media.xiph.org";
const films: Made[] = [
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
const shows = made("series", 9200000, [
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
function fill(data: string, home: string, isTv: boolean, film?: string) {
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
      list({ Titles: { kind: "movie", shelf, genre } }, i ? turned(movies, i * 3) : [...films.slice(0, 1), ...movies, ...films.slice(1)]);
      list({ Titles: { kind: "series", shelf, genre } }, turned(shows, i * 2));
    }
  for (const [i, shelf] of ["Trending", "Season", "Upcoming", "Top", "Popular", "Movies"].entries()) list({ Anime: shelf }, turned(anime, i));

  const all = [...films, ...movies, ...shows, ...anime];
  for (const made of all) {
    const videos = made.kind === "movie" ? [] : EPISODES.flatMap((season, s) => season.map((name, e) => ({
      id: `${made.id}:${s + 1}:${e + 1}`, title: name, season: s + 1, episode: e + 1, released: new Date(Date.UTC(made.year + s, 2, 6 + 7 * e)).toISOString(),
      thumbnail: own(home, `still-${s}-${e}.png`), overview: ABOUT[(s * 3 + e) % ABOUT.length], rating: (7.6 + ((s * 5 + e * 3) % 14) / 10).toFixed(1),
    })));
    keep("titles", `${made.kind} ${made.id}`, {
      id: made.id, type: made.kind, name: made.name, poster: own(home, made.picture), background: own(home, made.picture), description: made.overview,
      releaseInfo: `${made.year}${made.kind === "movie" ? "" : "-"}`, imdbRating: made.rating.toFixed(1), genres: made.genres, runtime: made.kind === "movie" ? "104 min" : "48 min", videos,
      people: CAST.map(([name, character]) => ({ name, character })), details: {},
    });
  }
  write("cache/catalog/art.json", Object.fromEntries(all.map((made) => [`${made.kind}/${made.id}`, { saved: Math.floor(now / 1000), value: { imdb: made.id, tmdb: null, wide: null, logo: null, certification: null } }])));

  const progress = (made: Made, part: number, minutes: number, at?: [number, number]) => {
    const video = at ? `${made.id}:${at[0]}:${at[1]}` : made.id;
    begun[video] = {
      metaId: made.id, videoId: video, type: made.kind, name: made.name, background: own(home, made.picture), poster: null, season: at?.[0] ?? null, episode: at?.[1] ?? null,
      episodeTitle: at ? EPISODES[at[0] - 1][at[1] - 1] : null, position: minutes * 60 * part, duration: minutes * 60, updatedAt: now - 3_600_000 * (1 + Object.keys(begun).length),
    };
  };
  const begun: Record<string, unknown> = {};
  progress(films[0], 0.32, 15);
  progress(shows[0], 0.44, 48, [2, 3]);
  progress(films[1], 0.58, 12);
  progress(shows[2], 0.2, 51, [1, 4]);
  progress(films[2], 0.4, 10);
  progress(anime[0], 0.7, 24, [1, 6]);
  if (film) begun[`file:${film}`] = { ...(begun[films[0].id] as object), metaId: `file:${film}`, videoId: `file:${film}`, position: 700, duration: 888, updatedAt: now };
  const mine = [shows[1], movies[2], anime[2], movies[5], shows[0], movies[0], anime[1], shows[5], movies[7], anime[3], movies[1], shows[4], movies[3], shows[2], movies[4], anime[4], shows[3], movies[6], shows[6]];
  const library = Object.fromEntries(mine.map((made, i) => [made.id, { id: made.id, type: made.kind, name: made.name, poster: own(home, made.picture), addedAt: now - 86_400_000 * i }]));
  write("polarity.json", { version: 1, settings: {}, addons: [], bundledAddons: ["org.stremio.opensubtitlesv3"], spaces: { local: { library, progress: begun } }, activeSpace: "local" });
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

function run(command: string, args: string[], env: Record<string, string> = {}): Promise<void> {
  return new Promise((done, failed) => {
    const child = spawn(command, args, { env: { ...process.env, ...env }, stdio: ["ignore", "ignore", "inherit"], timeout: 120_000 });
    child.on("error", failed);
    child.on("close", (code) => (code === 0 ? done() : failed(new Error(`${command} ended with ${code}`))));
  });
}
const mpv = (...args: string[]) => run("mpv", ["--no-config", "--no-terminal", ...args]);

interface Shot {
  size: [number, number];
  scale: number;
  acts: string;
  tab?: string;
  link?: string;
  isTv?: boolean;
  /** A frame that fills the window of the player. */
  film?: string;
}
const SHOTS: Record<string, Shot> = {
  home: { size: [1280, 800], scale: 1.5, acts: "wait:2500 shot:@" },
  show: { size: [1440, 900], scale: 1, tab: "Shows", link: `stremio:///detail/series/${shows[0].id}`, acts: "wait:2500 shot:@" },
  player: { size: [1280, 800], scale: 1, film: films[0].picture, acts: "wait:4000 move:640,500 wait:600 shot:@" },
  library: { size: [1280, 800], scale: 1, acts: "key:ctrl-5 wait:2500 shot:@" },
  settings: { size: [1280, 800], scale: 1, acts: "key:ctrl-, wait:800 click:70,271 wait:1500 shot:@" },
  tvmode: { size: [1920, 1080], scale: 1, isTv: true, acts: "wait:2500 key:down wait:1500 shot:@" },
};

const names = process.argv[2]?.split(",") ?? Object.keys(SHOTS);
const unknown = names.find((name) => !SHOTS[name]);
if (unknown) throw new Error(`There is no picture called ${unknown}, only ${Object.keys(SHOTS).join(", ")}.`);
if (!existsSync(app)) throw new Error(`${app} isn't there yet: the first lines of this file say how to build it.`);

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
const server = Bun.serve({
  hostname: "127.0.0.1",
  port: 0,
  fetch(request) {
    const name = decodeURIComponent(new URL(request.url).pathname.slice(1));
    const picture = pictures.get(name);
    if (!picture) return new Response(null, { status: 404 });
    const drawn = typeof picture === "function" ? picture() : picture;
    pictures.set(name, drawn);
    return new Response(new Uint8Array(drawn), { headers: { "content-type": "image/png" } });
  },
});
// Whatever else the app asks for on the web ends here.
const wall = createServer((socket) => socket.destroy()).listen(0, "127.0.0.1");
await new Promise((ready) => wall.once("listening", ready));
const env = { HTTPS_PROXY: `http://127.0.0.1:${(wall.address() as { port: number }).port}`, NO_PROXY: "127.0.0.1" };

try {
  for (const name of names) {
    const { size, scale, acts, tab, link, isTv = false, film } = SHOTS[name];
    const [data, shot] = [join(work, name), join(work, `${name}.bmp`)];
    const opened = film ? join(work, "Sintel.mkv") : link;
    fill(data, `http://127.0.0.1:${server.port}`, isTv, film && opened);
    const more: Record<string, string> = {};
    if (film) {
      // The app only needs a film of the right name and length. Its picture is put where mpv would draw.
      await mpv("av://lavfi:color=c=black:s=64x36:r=4:d=888", "--ovc=libx264", `--o=${opened}`);
      more.POLARITY_FILM = join(work, "film.rgba");
      const [width, height] = [size[0] * 1.5, size[1] * 1.5];
      const raw = join(work, "film.raw");
      await mpv(join(kept, `${films[0].id}.png`), "--frames=1", `--vf=lavfi=[scale=-2:${height}:flags=lanczos,crop=${width}:${height}:iw-${width}-60],format=bgra`, "--ovc=rawvideo", "--of=rawvideo", `--o=${raw}`);
      const about = Buffer.alloc(8);
      about.writeUInt32LE(width, 0);
      about.writeUInt32LE(height, 4);
      writeFileSync(more.POLARITY_FILM, Buffer.concat([about, readFileSync(raw)]));
    }
    await run(app, ["--data", data, "--dark", "--size", size.join(","), "--scale", String(scale), "--picture", "", "--do", acts.replaceAll("@", shot), ...(tab ? ["--tab", tab] : []), ...(opened ? [opened] : [])], { ...env, ...more });
    await mpv(shot, "--vo=image", "--vo-image-format=webp", "--vo-image-webp-quality=88", "--vo-image-webp-compression=6", `--vo-image-outdir=${data}`);
    writeFileSync(join(root, "readme-images", `${name}.webp`), readFileSync(join(data, "00000001.webp")));
    console.log(`readme-images/${name}.webp`);
  }
} finally {
  server.stop(true);
  wall.close();
  rmSync(work, { recursive: true, force: true });
}
