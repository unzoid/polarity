// The library in the pictures of the website: films, photographs and prints that anybody may show. Where each comes
// from stands beside it, and web/src/components/home/Footnotes.tsx and docs/screenshots.md give the credits.
import { spawn } from "node:child_process";
import { createReadStream, createWriteStream, existsSync, mkdirSync, openSync, readFileSync, readSync, renameSync, writeFileSync } from "node:fs";
import { basename, join } from "node:path";
import { pipeline } from "node:stream/promises";
import { createInflateRaw } from "node:zlib";
import { pictures, root, type Episode, type Library, type Made } from "./madeUpLibrary";

/** What was fetched stays here. */
const cache = join(root, "desktop/target/open-library");

interface Still {
  url: string;
  /** The second of a film. */
  at?: number;
  /** Which part is kept where the sides differ, from 0 (left or top) to 1. */
  x?: number;
  y?: number;
  /** How far in, to leave out the margin of a print. */
  zoom?: number;
  /** It fills a whole page somewhere, so it is kept larger. A wide one keeps the shape of the film, a tall one fills an iPad. */
  size?: "large" | "wide" | "tall";
}
const commons = (file: string) => `https://commons.wikimedia.org/wiki/Special:Redirect/file/${file}`;
/** The frames of these films as they were made. A copy as a video has lost the grain and the fine lines. */
const xiph = (path: string) => `https://media.xiph.org/${path}`;
const sintelFrame = (frame: number) => xiph(`sintel/sintel-4k-png/${String(frame).padStart(8, "0")}.png`);
const steelFrame = (frame: number) => xiph(`tearsofsteel/tearsofsteel-4k-tiff/graded_edit_${String(frame).padStart(5, "0")}.tif`);
const nasa = (id: string, size = "large") => `https://images-assets.nasa.gov/image/${id}/${id}~${size}.jpg`;
const cleveland = (id: string) => `https://openaccess-cdn.clevelandart.org/${id}/${id}_print.jpg`;
const print = (id: string, y = 0.62): Still => ({ url: cleveland(id), y, zoom: 1.16 });

// CC BY 4.0
const SPRING = commons("Spring_-_Blender_Open_Movie.webm");
const SPRITE = commons("Sprite_Fright_-_Open_Movie_by_Blender_Studio.webm");
const COFFEE = commons("Coffee_Run_-_Blender_Open_Movie-full_movie.webm");
const WING = commons("WING_IT!_-_Blender_Open_Movie-full_movie.webm");
// CC BY 3.0
const LLAMA = commons("Caminandes-_Llama_Drama_-_Short_Movie.ogv");
const BUNNY_4K = "https://download.blender.org/demo/movies/BBB/bbb_sunflower_2160p_30fps_normal.mp4.zip";

const STILLS: Record<string, Still> = {
  bunny: { url: xiph("BBB/BBB-1080-png/big_buck_bunny_04291.png") },
  spring: { url: SPRING, at: 400 },
  sprite: { url: SPRITE, at: 165 },
  coffee: { url: COFFEE, at: 50 },
  wing: { url: WING, at: 156, y: 0.3 },
  sintel: { url: sintelFrame(16800), size: "wide" },
  "sintel-flowers": { url: sintelFrame(17500), size: "large", x: 0.9 },
  steel: { url: steelFrame(1680), size: "wide" },
  // CC BY 2.5
  elephants: { url: xiph("ED/ED-1080-png/10000.png") },
  llama: { url: LLAMA, at: 16 },
  "llama-2": { url: LLAMA, at: 56 },
  "llama-3": { url: LLAMA, at: 70 },
  // Photographs by NASA, in the public domain. Some pictures on its site are by others: look at the credit of each.
  "apollo-7": { url: nasa("as07-03-1545"), y: 0.45 },
  "apollo-8": { url: nasa("as08-14-2383", "orig"), y: 0.65 },
  "apollo-9": { url: nasa("as09-20-3064"), y: 0.6 },
  "apollo-10": { url: nasa("as10-34-5026"), y: 0.35 },
  "apollo-11": { url: nasa("as11-40-5903", "orig"), y: 0.05, zoom: 1.05, size: "large" },
  "earth-tall": { url: nasa("as08-14-2383", "orig"), y: 0.65, size: "tall" },
  "apollo-11-tall": { url: nasa("as11-40-5903", "orig"), y: 0.05, zoom: 1.05, size: "tall" },
  "apollo-15-tall": { url: nasa("as15-88-11866", "orig"), y: 0.4, size: "tall" },
  "apollo-12": { url: nasa("AS12-48-7134"), y: 0.7 },
  "apollo-13": { url: nasa("as13-60-8588"), y: 0.5 },
  "apollo-14": { url: nasa("as14-66-9306"), y: 0.35 },
  "apollo-15": { url: nasa("as15-88-11866", "orig"), y: 0.4, size: "large" },
  "apollo-16": { url: nasa("as16-113-18339"), y: 0.35 },
  "apollo-17": { url: nasa("as17-147-22526", "orig"), y: 0.36, size: "large" },
  cassini: { url: nasa("PIA11141", "orig"), size: "large" },
  curiosity: { url: nasa("PIA24543", "orig"), y: 0.35 },
  juno: { url: nasa("PIA04866", "orig"), y: 0.62 },
  voyager: { url: nasa("PIA00340", "orig"), y: 0.9 },
  // Prints by Hiroshige and Hokusai at the Cleveland Museum of Art (CC0)
  hakone: print("1940.982"),
  kanbara: print("1985.317"),
  nissaka: print("1985.323"),
  mitsuke: print("1940.985"),
  okazaki: print("1916.939"),
  shono: print("1948.306"),
  seki: print("1930.186"),
  shinagawa: print("1942.146"),
  hiratsuka: print("1985.237"),
  fuji: print("1930.189", 0.7),
  rain: { ...print("1940.1002", 0.5), size: "large" },
  misaka: { ...print("1985.325", 0.55), zoom: 1.25 },
  // Paintings there (CC0): by Heade, Church, Harnett, Homer, Inness, Ryder, Church and Martin
  bay: { url: cleveland("1970.161"), y: 0.4, zoom: 1.04 },
  dusk: { url: cleveland("1965.233"), y: 0.6, zoom: 1.04 },
  skull: { url: cleveland("1965.235"), y: 0.5, zoom: 1.06 },
  surf: { url: cleveland("1924.195"), y: 0.5, zoom: 1.04 },
  thaw: { url: cleveland("1927.388"), y: 0.6, zoom: 1.04 },
  rider: { url: cleveland("1928.8"), y: 0.6, zoom: 1.04 },
  monastery: { url: cleveland("1915.684"), y: 0.4, zoom: 1.04 },
  columns: { url: cleveland("1981.13"), y: 0.5, zoom: 1.04 },
};

const run = (args: string[]) => new Promise<void>((done, failed) => {
  const child = spawn("ffmpeg", ["-v", "error", "-y", ...args], { stdio: ["ignore", "ignore", "inherit"], timeout: 60_000 });
  child.on("error", failed);
  child.on("close", (code) => (code === 0 ? done() : failed(new Error(`ffmpeg ended with ${code}`))));
});

/** The one film inside a zip. */
async function unzipped(zip: string) {
  const film = zip.replace(/\.zip$/, "");
  if (existsSync(film)) return film;
  const head = Buffer.alloc(30);
  readSync(openSync(zip, "r"), head, 0, 30, 0);
  const [packed, start] = [head.readUInt16LE(8) === 8, 30 + head.readUInt16LE(26) + head.readUInt16LE(28)];
  const [from, to] = [createReadStream(zip, { start }), createWriteStream(`${film}.part`)];
  await (packed ? pipeline(from, createInflateRaw(), to) : pipeline(from, to));
  renameSync(`${film}.part`, film);
  return film;
}

/** One at a time, for the museums and archives don't like to be asked for much at once. */
async function fetched(url: string) {
  const file = join(cache, decodeURIComponent(url.split("/").slice(-2).join("-")));
  if (!existsSync(file)) {
    console.log(`Fetching ${url}`);
    const answer = await fetch(url, { headers: { "user-agent": "picture-script/1.0" } });
    if (!answer.ok) throw new Error(`${url}: ${answer.status}`);
    writeFileSync(file, Buffer.from(await answer.arrayBuffer()));
    await Bun.sleep(1000);
  }
  return file.endsWith(".zip") ? unzipped(file) : file;
}

export async function fetchStills() {
  mkdirSync(cache, { recursive: true });
  for (const [name, { url, at, x = 0.5, y = 0.5, zoom = 1, size }] of Object.entries(STILLS)) {
    const from = await fetched(url);
    const [W, H] = { wide: [2880, 1204], large: [2880, 1620], tall: [2880, 2160], small: [1920, 1080] }[size ?? "small"];
    const to = join(cache, `still-${basename(from)}-${[at, x, y, zoom, W, H].join("-")}.jpg`);
    if (!existsSync(to)) {
      const [width, height] = [W, H].map((side) => 2 * Math.round((side * zoom) / 2));
      const fit = `scale=${width}:${height}:force_original_aspect_ratio=increase:flags=lanczos,crop=${W}:${H}:(iw-${W})*${x}:(ih-${H})*${y}`;
      await run([...(at === undefined ? [] : ["-ss", String(at)]), "-i", from, "-frames:v", "1", "-vf", fit, "-pix_fmt", "yuvj444p", "-q:v", "2", to]);
    }
    pictures.set(`${name}.jpg`, readFileSync(to));
  }
}

/** Big Buck Bunny as an episode, with the parts an episode has and the words of Apollo 11 from the Moon. */
export const EPISODE = { opening: 60, line: 201, credits: 500, words: ["Houston, Tranquility Base here.", "The Eagle has landed."], translated: ["Houston, hier Tranquility Base.", "De Eagle is geland."] };
export async function fetchEpisode() {
  const film = join(cache, "Episode.mkv");
  if (existsSync(film)) return film;
  const parts = [["Before", 0, EPISODE.opening], ["Opening", EPISODE.opening, 140], ["Part 1", 140, EPISODE.credits], ["Credits", EPISODE.credits, BUNNY.duration]];
  const [marks, lines] = [join(cache, "episode.txt"), join(cache, "episode.srt")];
  writeFileSync(marks, `;FFMETADATA1\n${parts.map(([name, from, to]) => `[CHAPTER]\nTIMEBASE=1/1\nSTART=${from}\nEND=${to}\ntitle=${name}\n`).join("")}`);
  writeFileSync(lines, `1\n00:03:18,000 --> 00:03:30,000\n${EPISODE.words.join("\n")}\n`);
  await run(["-i", await fetchBunny(), "-i", marks, "-i", lines, "-map", "0:v", "-map", "2:s", "-map_metadata", "1", "-map_chapters", "1", "-metadata:s:s:0", "language=eng", "-c:v", "copy", "-c:s", "srt", film]);
  return film;
}

/** Big Buck Bunny with a picture every five seconds, which is all that the player needs for the timeline. */
export const BUNNY = { duration: 595 };
export async function fetchBunny() {
  const film = join(cache, "Big Buck Bunny.mkv");
  if (existsSync(film)) return film;
  await run([
    "-skip_frame", "nokey", "-t", String(BUNNY.duration), "-i", await fetched(BUNNY_4K), "-map", "0:v",
    "-vf", "fps=4,scale=640:360,format=yuv420p", "-g", "4", "-c:v", "libx264", "-crf", "16", film,
  ]);
  return film;
}

let count = 9400000;
const made = (kind: Made["kind"], still: string, name: string, year: number, rating: number, genres: string, overview: string): Made => ({
  kind, id: `tt${count++}`, name, year, rating, genres: genres.split(", "), overview, picture: `${still}.jpg`,
});
const DAY = 86_400_000;
const today = new Date().setUTCHours(18, 0, 0, 0);

const bigBuckBunny = made("movie", "bunny", "Big Buck Bunny", 2008, 6.4, "Animation, Comedy", "A large, gentle rabbit has had enough of the three rodents who bully everyone smaller than him.");
const spring = made("movie", "spring", "Spring", 2019, 7.4, "Animation, Fantasy", "A shepherd girl and her dog face ancient spirits to let winter end.");
const sprite = made("movie", "sprite", "Sprite Fright", 2021, 7.0, "Animation, Horror", "A group of rowdy teenagers camps in a forest that belongs to some very peaceful mushroom people.");
const coffee = made("movie", "coffee", "Coffee Run", 2020, 7.1, "Animation, Romance", "Fuelled by caffeine, a woman runs through the good and bad memories of a relationship.");
const wing = made("movie", "wing", "Wing It!", 2023, 7.2, "Animation, Comedy", "A cat has a careful plan to fly. A dog has a big red button.");
const sintel = made("movie", "sintel", "Sintel", 2010, 7.4, "Animation, Fantasy", "A young woman crosses snow, desert and city alone, searching for the baby dragon she once nursed back to health.");
const steel = made("movie", "steel", "Tears of Steel", 2012, 5.4, "Sci-Fi, Action", "In a future Amsterdam, a band of scientists and soldiers stage one last scene to stop an army of robots.");
const elephants = made("movie", "elephants", "Elephants Dream", 2006, 6.6, "Animation, Sci-Fi", "Two men explore a strange machine, and only one of them believes what he sees.");
/** Films that somebody finds by their mood. */
const mystery = (still: string, name: string, year: number, rating: number, genres: string, overview: string): Made => ({ ...made("movie", still, name, year, rating, genres, overview), moods: ["slow_burn", "dark"] });
const mysteries = [
  mystery("bay", "Low Water", 2021, 7.8, "Mystery, Drama", "The lighthouse goes dark for one night, and nobody in the village wants to say why."),
  mystery("monastery", "The Fourth Letter", 2018, 7.6, "Mystery", "A letter is answered from a monastery that has been empty for forty years."),
  mystery("skull", "A Borrowed Candle", 2016, 7.7, "Mystery, Thriller", "A bookseller buys the diary of a man who hasn’t died yet."),
  mystery("dusk", "The Long Red Evening", 2023, 7.5, "Mystery, Sci-Fi", "Two rangers count the minutes in a valley where the sun sets too slowly."),
  mystery("thaw", "What the River Kept", 2019, 7.4, "Mystery, Drama", "The ice melts, and there is a boat under it that isn’t from here."),
  mystery("rider", "One More Lap", 2014, 7.2, "Mystery, Horror", "Somebody rides the closed track every night, always in the wrong direction."),
  mystery("surf", "Nine Days Out", 2020, 7.3, "Mystery, Drama", "A ship comes home without a scratch, and without the last page of its log."),
  mystery("columns", "The Seventh Column", 2017, 7.1, "Mystery, Adventure", "A temple has one column more than it had last year."),
];

const apollo = made("series", "apollo-17", "Apollo", 1968, 8.9, "Documentary, History", "Eleven crews, four years, and the first people to walk on the Moon.");
const MISSIONS: [number, string, string, number][] = [
  [7, "1968-10-11", "The first crew spends eleven days in orbit, and all three of them catch a cold.", 8.1],
  [8, "1968-12-21", "Three people see the whole Earth for the first time, and take its picture.", 9.2],
  [9, "1969-03-03", "The lunar module flies with people in it, close to home.", 7.9],
  [10, "1969-05-18", "A dress rehearsal that stops fifteen kilometres above the Moon.", 8.3],
  [11, "1969-07-16", "The Eagle lands with less than a minute of fuel to spare.", 9.6],
  [12, "1969-11-14", "Lightning strikes the rocket twice on its way up.", 8.6],
  [13, "1970-04-11", "An oxygen tank fails three days from home.", 9.5],
  [14, "1971-01-31", "Alan Shepard brings a golf club.", 8.0],
  [15, "1971-07-26", "The first crew with a car drives to the edge of a canyon.", 8.8],
  [16, "1972-04-16", "The crew expects volcanic rock in the highlands and finds none.", 8.2],
  [17, "1972-12-07", "The last crew stays three days and finds orange soil.", 9.1],
];
apollo.episodes = MISSIONS.map(([number, day, overview, rating], i): Episode => ({
  season: i < 5 ? 1 : 2, episode: i < 5 ? i + 1 : i - 4, name: `Apollo ${number}`, overview, released: new Date(day), picture: `apollo-${number}.jpg`, rating,
}));

/** Comes out once a week, with one episode `days` from today. */
const weekly = (one: Made, days: number, episodes: [name: string, still: string, overview: string][], next: number) => {
  one.episodes = episodes.map(([name, still, overview], i) => ({
    season: 1, episode: i + 1, name, overview, released: new Date(today + DAY * (days + 7 * (i + 1 - next))), picture: `${still}.jpg`, rating: 7.8 + ((i * 3) % 13) / 10,
  }));
  return one;
};
const caminandes = made("series", "llama", "Caminandes", 2013, 7.5, "Animation, Comedy", "Koro the llama wants to cross the road. The road has other ideas.");
const KORO: [string, string, string, string][] = [
  ["Llama Drama", "2013-09-01", "llama", "Koro has trouble crossing an apparently desolate road."],
  ["Gran Dillama", "2013-11-22", "llama-2", "Koro hunts for food on the other side of a fence."],
  ["Llamigos", "2016-01-30", "llama-3", "Koro meets a penguin who likes the same berries."],
];
caminandes.episodes = KORO.map(([name, day, still, overview], i) => ({ season: 1, episode: i + 1, name, overview, released: new Date(day), picture: `${still}.jpg`, rating: 7.4 + i / 10 }));
const cassini = weekly(made("series", "cassini", "Cassini", 2024, 8.7, "Documentary", "Thirteen years around Saturn, told by the people who flew there from a desk."), 2, [["Arrival", "cassini", "One burn of 96 minutes decides everything."], ["Rings", "cassini", "What looks like a disc is mostly gaps."], ["Titan", "cassini", "A probe lands where it rains methane."]], 3);
const curiosity = weekly(made("series", "curiosity", "Curiosity", 2023, 8.5, "Documentary", "A car-sized laboratory climbs a mountain on Mars."), -1, [["Seven Minutes", "curiosity", "The landing that sounded like a joke."], ["Gale Crater", "curiosity", "There was a lake here."], ["Mount Sharp", "curiosity", "The wheels are not doing well."]], 3);
const juno = weekly(made("series", "juno", "Juno", 2025, 8.4, "Documentary", "Every 53 days, a small spacecraft dives under the radiation of Jupiter."), 3, [["Under the Clouds", "juno", "The Great Red Spot goes much deeper than anyone thought."], ["Poles", "juno", "Eight storms stand in a ring around a ninth."]], 2);
const voyager = weekly(made("series", "voyager", "Voyager", 2022, 8.8, "Documentary, History", "Two spacecraft left in 1977 and are still calling home."), -3, [["Neptune", "voyager", "Twelve years for a few hours of looking."], ["Triton", "voyager", "A moon that goes round the wrong way."]], 2);

const ROAD: [string, string, string][] = [
  ["Shinagawa", "shinagawa", "The road leaves the city along the water."],
  ["Hiratsuka", "hiratsuka", "A ferry, a mountain and a letter that has to arrive first."],
  ["The Lake at Hakone", "hakone", "Nobody crosses the pass without papers."],
  ["Evening Snow at Kanbara", "kanbara", "Snow falls where it never snows."],
  ["The Night-Weeping Stone", "nissaka", "Travellers walk around it. One of them stops."],
  ["The Tenryu River", "mitsuke", "Two boats, and the fog is coming in."],
  ["Yahagi Bridge", "okazaki", "The longest bridge on the road, in the wrong company."],
  ["Driving Rain at Shono", "shono", "Five strangers run for the same roof."],
  ["Seki", "seki", "The gate is open and nobody is there."],
];
const road = weekly(made("series", "hakone", "Fifty-Three Stations", 2026, 8.8, "Adventure, Historical", "A young messenger walks from Edo to Kyoto. There are fifty-three places to stop, and somebody waits at each of them."), 0, ROAD, 8);
const snow = weekly(made("series", "kanbara", "Evening Snow", 2026, 8.3, "Drama, Mystery", "A village wakes up under snow in the middle of summer."), 1, ROAD.slice(3), 5);
const fuji = weekly(made("series", "fuji", "South Wind, Clear Sky", 2025, 8.1, "Slice of Life", "One mountain, seen from thirty-six kitchens."), 3, ROAD, 6);
const rain = weekly(made("series", "rain", "Rain Below the Summit", 2026, 8.6, "Fantasy, Action", "The storm lives halfway up, and it has a name."), -2, ROAD, 4);
const lake = weekly(made("series", "misaka", "The Lake at Misaka", 2025, 7.9, "Romance, Fantasy", "The mountain in the water is not the same as the one above it."), 2, ROAD, 3);
const bridge = weekly(made("series", "okazaki", "Yahagi Bridge", 2024, 8.0, "Historical, Drama", "A carpenter is asked to build the longest bridge in the country, again."), -3, ROAD, 9);

export const open: Library = {
  movies: [steel, sintel, spring, bigBuckBunny, wing, sprite, coffee, elephants, ...mysteries],
  shows: [apollo, curiosity, caminandes, cassini, juno, voyager],
  anime: [road, rain, fuji, snow, lake, bridge].map((one) => ({ ...one, anime: true })),
  begun: [[sintel, 0.62, 15], [apollo, 0.44, 52, [2, 4]], [sprite, 0.58, 11], [road, 0.7, 24, [1, 6]], [spring, 0.25, 8], [curiosity, 0.6, 48, [1, 2]]],
  mine: [apollo, spring, rain, sprite, curiosity, wing, road, coffee, cassini, bigBuckBunny, fuji, caminandes, elephants, snow, juno, sintel, lake, steel, voyager, bridge],
  playlists: [
    { name: "Blender films", titles: [bigBuckBunny, spring, sintel, wing, sprite, coffee, elephants, steel, caminandes] },
    { name: "Space", titles: [apollo, cassini, curiosity, juno, voyager] },
    { name: "With Bo", titles: [road, rain, snow, fuji] },
    { name: "Sunday", titles: [rain, bigBuckBunny, coffee, spring] },
    { name: "Short ones", titles: [wing, coffee, caminandes] },
  ],
  downloaded: apollo,
};
export const show = apollo;
export const film = spring;
