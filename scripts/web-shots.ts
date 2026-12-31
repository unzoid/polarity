#!/usr/bin/env bun
// Makes the pictures of the website. The desktop app draws its own pages with two pixels or more for each point, filled
// with films, photographs and prints that anybody may show (openLibrary.ts, docs/screenshots.md).
//
//   cargo build -p polarity -p polarity-film --features polarity/picture     (in desktop/)
//   bun scripts/web-shots.ts [home,player,...] [--to <folder>]
//
// It needs ffmpeg on the PATH.
import { spawn } from "node:child_process";
import { copyFileSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { serveAccounts } from "./standInAccounts";
import { app, fill, pictures, root, serve } from "./madeUpLibrary";
import { BUNNY, EPISODE, fetchBunny, fetchEpisode, fetchStills, film as spring, open, show } from "./openLibrary";
import { searchIndex } from "./searchIndex";

type Playable = "flowers" | "film" | "walk" | "opening" | "line" | "lines" | "ending";
interface Shot {
  acts: string;
  /** The window. It is about as large as it stands on the page, so that the app has its own size there. */
  size?: [number, number];
  /** How many pixels a point of the window gets. The file has all of them, and a second one has half. */
  scale?: number;
  tab?: string;
  link?: string;
  isLight?: boolean;
  isTv?: boolean;
  plays?: Playable;
  /** Only this part of the window is kept: left, top, width and height. */
  part?: [number, number, number, number];
  /** It is only shown small, so it doesn't need a second file for screens with one pixel a point. */
  isOne?: boolean;
  /** The episode somebody is in the middle of has come to its credits. */
  isEnding?: boolean;
  /** Signs in first. */
  isIn?: boolean;
}
const EMAIL = "type:viewer@example.com key:enter wait:1100 type:123456 wait:1500";
/** What an iPad has on its screen, on its side and upright. */
const WIDE = { size: [1080, 810], scale: 2400 / 1080 } satisfies Partial<Shot>;
const TALL = { size: [810, 1080], scale: 2 } satisfies Partial<Shot>;
const find = (words: string): Shot => ({ ...WIDE, acts: `wait:1500 key:ctrl-f wait:500 type:${words.replaceAll(" ", "_")} wait:14000 shot:@` });
/** One of the tabs of the library, by where it is. */
const library = (x: number): Shot => ({ ...TALL, tab: "Library", acts: `wait:800 click:${x},100 wait:14000 shot:@` });
const SHOTS: Record<string, Shot> = {
  home: { ...WIDE, acts: "wait:14000 shot:@" },
  "search-rabbit": find("rabbit takes on three bullies"),
  "search-mystery": find("slow burn mystery movie"),
  "search-moon": find("first people to walk on the moon"),
  library: library(64),
  calendar: library(298),
  playlists: library(463),
  downloads: library(557),
  profiles: { ...TALL, isIn: true, acts: `wait:600 key:ctrl-, wait:900 click:75,163 wait:700 click:710,198 wait:900 ${EMAIL} shot:@` },
  ratings: { ...TALL, tab: "Shows", link: `stremio:///detail/series/${show.id}`, acts: "wait:3500 click:227,588 wait:2500 shot:@" },
  sources: { ...WIDE, link: `stremio:///detail/movie/${spring.id}`, acts: "wait:3500 click:548,481 wait:900 click:546,268 wait:5000 shot:@" },
  skip: { ...WIDE, plays: "opening", acts: "wait:4000 move:600,300 wait:900 shot:@" },
  again: { ...WIDE, plays: "line", acts: "wait:4000 key:r wait:900 shot:@" },
  two: { ...WIDE, plays: "lines", acts: "wait:9000 shot:@" },
  small: { isOne: true, scale: 2.5, plays: "walk", acts: "wait:4000 key:i wait:2500 move:200,120 wait:900 shot:@" },
  next: { ...WIDE, isEnding: true, link: `stremio:///detail/series/${show.id}`, acts: "wait:3500 click:315,481 wait:6000 move:500,400 wait:900 shot:@" },
  film: { ...WIDE, plays: "film", acts: "wait:4000 move:600,300 wait:900 shot:@" },
  party: { isIn: true, size: [1600, 900], part: [320, 120, 1120, 700], scale: 2, acts: `wait:600 key:ctrl-, wait:500 click:74,147 wait:400 click:1200,198 wait:900 ${EMAIL} click:444,424 wait:2500 click:873,545 wait:1500 key:escape wait:2500 click:122,740 wait:4000 move:700,500 wait:300 click:1303,850 wait:1000 click:1198,763 wait:1500 click:800,547 wait:5000 shot:@` },
  tv: { size: [1200, 675], scale: 2.4, isTv: true, tab: "Shows", acts: "wait:14000 shot:@" },
  anime: { ...WIDE, tab: "Anime", acts: "wait:14000 shot:@" },
};

const AT_ONCE = 3;
const args = process.argv.slice(2);
const to = args.includes("--to") ? resolve(args.splice(args.indexOf("--to"), 2)[1]) : join(root, "web/public/shots");
const names = args[0]?.split(",") ?? Object.keys(SHOTS);
const unknown = names.find((name) => !SHOTS[name]);
if (unknown) throw new Error(`There is no picture called ${unknown}, only ${Object.keys(SHOTS).join(", ")}.`);
if (!existsSync(app)) throw new Error(`${app} isn't there yet: the first lines of this file say how to build it.`);

const work = mkdtempSync(join(tmpdir(), "polarity-web-"));
mkdirSync(to, { recursive: true });

function run(command: string, args: string[], env: Record<string, string> = {}): Promise<void> {
  return new Promise((done, failed) => {
    const child = spawn(command, args, { env: { ...process.env, ...env }, stdio: ["ignore", "ignore", "pipe"], timeout: 90_000 });
    let said = "";
    child.stderr.on("data", (more) => (said += more));
    child.on("error", failed);
    child.on("close", (code) => (code === 0 ? done() : failed(new Error(`${command} ended with ${code}\n${said.slice(-1500)}`))));
  });
}
const ffmpeg = (...args: string[]) => run("ffmpeg", ["-v", "error", "-y", ...args]);

/** What the player shows, as blue, green, red and alpha after the width and height. mpv would write the words on it. */
async function painted(name: string, picture: string, words: string[] = [], height = 1620) {
  const width = 2880;
  const [raw, file] = [join(work, `${name}.raw`), join(work, `${name}.bgra`)];
  const font = join(root, "desktop/crates/app/fonts/PolaritySans-Medium.ttf").replaceAll("\\", "/").replace(":", "\\:");
  const written = words.map((line, i) => `,drawtext=fontfile='${font}':text='${line}':fontsize=88:fontcolor=white:borderw=5:bordercolor=black@0.75:x=(w-tw)/2:y=${height - 128 - 112 * (words.length - i)}`);
  await ffmpeg("-i", picture, "-vf", `scale=${width}:-2:flags=lanczos,pad=${width}:${height}:0:(oh-ih)/2:black${written.join("")}`, "-pix_fmt", "bgra", "-f", "rawvideo", raw);
  const about = Buffer.alloc(8);
  about.writeUInt32LE(width, 0);
  about.writeUInt32LE(height, 4);
  writeFileSync(file, Buffer.concat([about, readFileSync(raw)]));
  return file;
}

await fetchStills();
const [bunny, episode] = [await fetchBunny(), await fetchEpisode()];
const still = (name: string) => () => {
  const file = join(work, `${name}.jpg`);
  writeFileSync(file, pictures.get(`${name}.jpg`) as Buffer);
  return file;
};
/** How high a picture is that fills an iPad. */
const FULL = 2160;
/** What is on in the player. All of them are the file of Big Buck Bunny under another name. */
const PLAYS: Record<Playable, { called: string; picture: () => string; position: number; words?: string[]; height?: number }> = {
  flowers: { called: "Sintel", picture: still("sintel-flowers"), position: 402 },
  film: { called: "Sintel", picture: still("sintel-flowers"), position: 402, height: FULL },
  walk: { called: "Apollo.11", picture: still("apollo-11"), position: EPISODE.line },
  opening: { called: "Apollo.11", picture: still("earth-tall"), position: EPISODE.opening + 24, height: FULL },
  line: { called: "Apollo.11", picture: still("apollo-11-tall"), position: EPISODE.line, words: EPISODE.words, height: FULL },
  lines: { called: "Apollo.11", picture: still("apollo-11-tall"), position: EPISODE.line, words: [...EPISODE.words, ...EPISODE.translated], height: FULL },
  ending: { called: "Apollo.15", picture: still("apollo-15-tall"), position: EPISODE.credits, height: FULL },
};
const paintings = Object.fromEntries(await Promise.all(Object.entries(PLAYS).map(async ([name, { picture, words, height }]) => [name, await painted(name, picture(), words, height)])));
/** An add-on on this computer that knows one film, in invented files. */
const ADDON = { id: "com.example.shelf", version: "1.0.0", name: "Home server", description: "Films on this computer", resources: ["stream"], types: ["movie"], idPrefixes: ["tt"], catalogs: [] };
const FILES: [string, number][] = [
  ["Spring.2019.2160p.HDR.HEVC.English.mkv", 2.1], ["Spring.2019.2160p.HEVC.English.mkv", 1.8], ["Spring.2019.1080p.HEVC.English.Dutch.mkv", 0.7], ["Spring.2019.1080p.H264.English.mkv", 0.9], ["Spring.2019.720p.H264.English.mkv", 0.3],
];
const answers: Record<string, unknown> = { "manifest.json": ADDON };
const { home, env, stop } = await serve(answers);
answers[`stream/movie/${spring.id}.json`] = {
  streams: FILES.map(([filename, size], i) => ({ name: ADDON.name, description: filename, url: `${home}/${i}.mkv`, behaviorHints: { filename, videoSize: Math.round(size * 1e9) } })),
};
const index = join(work, "search.bin");
writeFileSync(index, searchIndex(open));

/** More of what the app keeps than the other pictures need. */
function add(data: string, isEnding: boolean) {
  const file = join(data, "polarity.json");
  const kept = JSON.parse(readFileSync(file, "utf8"));
  kept.addons = [{ manifestUrl: `${home}/manifest.json`, manifest: ADDON }];
  if (isEnding) {
    const now = Object.values(kept.spaces.local.progress as Record<string, Record<string, unknown>>).find(({ metaId }) => metaId === show.id)!;
    Object.assign(now, { position: EPISODE.credits + 4, duration: BUNNY.duration });
    copyFileSync(episode, join(data, "films", `${now.season}x${now.episode}.mkv`));
  }
  writeFileSync(file, JSON.stringify(kept));
}

async function shoot(name: string) {
  const { acts, part, isOne, tab, link, isLight, isTv = false, plays, isEnding = false, isIn, size = [1200, 750], scale = 1 } = SHOTS[name];
  const [data, shot] = [join(work, name), join(work, `${name}.bmp`)];
  mkdirSync(data);
  // A film of its own, for the app writes beside what it plays. The picture is put where mpv would draw.
  const { called, position } = PLAYS[plays ?? "flowers"];
  const film = join(data, `${called}.mkv`);
  copyFileSync(plays && called !== "Sintel" ? episode : bunny, film);
  const more: Record<string, string> = { POLARITY_BARE: "1", POLARITY_FILM: paintings[isEnding ? "ending" : (plays ?? "flowers")], POLAR_SMART_SEARCH_INDEX: index };
  fill(data, home, open, isTv, { path: film, position, duration: BUNNY.duration, isOpen: !!plays });
  add(data, isEnding);
  const accounts = isIn ? serveAccounts() : undefined;
  if (accounts) Object.assign(more, { POLARITY_ACCOUNTS: accounts.url, POLARITY_ACCOUNTS_KEY: "key", POLARITY_PASSKEYS: "http://localhost:1/passkey.html" });
  const opened = plays ? film : link;
  await run(app, ["--data", data, isLight ? "--light" : "--dark", "--size", size.join(","), "--scale", String(scale), "--picture", "", "--do", acts.replaceAll("shot:@", `shot:${shot}`), ...(tab ? ["--tab", tab] : []), ...(opened ? [opened] : [])], { ...env, ...more }).finally(() => accounts?.stop());
  const save = (file: string, ...filters: string[]) => ffmpeg("-i", shot, "-vf", [...filters, "scale=out_color_matrix=bt709:out_range=full,format=yuv444p"].join(), "-c:v", "libaom-av1", "-still-picture", "1", "-crf", "8", "-cpu-used", "4", "-colorspace", "bt709", "-color_primaries", "bt709", "-color_trc", "iec61966-2-1", "-color_range", "pc", join(to, `${file}.avif`));
  const cut = part ? [`crop=${part.slice(2).concat(part.slice(0, 2)).map((side) => 2 * Math.round((side * scale) / 2)).join(":")}`] : [];
  await Promise.all([save(name, ...cut), ...(isOne ? [] : [save(`${name}-half`, ...cut, "scale=iw/2:-2:flags=lanczos")])]);
  console.log(join(to, name));
}

const failures: string[] = [];
try {
  const waiting = [...names];
  await Promise.all(Array.from({ length: AT_ONCE }, async () => {
    for (let name = waiting.shift(); name; name = waiting.shift()) await shoot(name).catch((error) => failures.push(`${name}: ${error.message}`));
  }));
} finally {
  stop();
  rmSync(work, { recursive: true, force: true });
}
if (failures.length) throw new Error(failures.join("\n"));
