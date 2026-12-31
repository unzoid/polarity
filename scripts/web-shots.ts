#!/usr/bin/env bun
// Makes the pictures of the website. The desktop app draws its own pages at three times their size, filled with films,
// photographs and prints that anybody may show (openLibrary.ts, docs/screenshots.md).
//
//   cargo build -p polarity -p polarity-film --features polarity/picture     (in desktop/)
//   bun scripts/web-shots.ts [home,player,...] [--to <folder>]
//
// It needs ffmpeg on the PATH.
import { spawn } from "node:child_process";
import { copyFileSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { basename, join, resolve } from "node:path";
import { serveAccounts } from "./standInAccounts";
import { app, fill, pictures, root, serve } from "./madeUpLibrary";
import { BUNNY, EPISODE, fetchBunny, fetchEpisode, fetchStills, film as spring, open, show } from "./openLibrary";
import { searchIndex } from "./searchIndex";

type Playable = "bunny" | "fruit" | "sprite" | "opening" | "line" | "ending";
interface Shot {
  acts: string;
  size?: [number, number];
  tab?: string;
  link?: string;
  isLight?: boolean;
  isTv?: boolean;
  plays?: Playable;
  /** Only this part of the window is kept: left, top, width and height. */
  part?: [number, number, number, number];
  /** All of the window is kept, in the size of a close view. */
  isClose?: boolean;
  /** The episode somebody is in the middle of has come to its credits. */
  isEnding?: boolean;
  /** Signs in first. */
  isIn?: boolean;
}
const SIGN_IN = "wait:600 key:ctrl-, wait:500 click:74,147 wait:400 click:1200,198 wait:900 type:viewer@example.com key:enter wait:1100 type:123456 wait:1500";
const SHOTS: Record<string, Shot> = {
  home: { size: [1440, 870], acts: "wait:14000 shot:@" },
  anime: { tab: "Anime", acts: "wait:14000 shot:@" },
  library: { tab: "Library", acts: "wait:14000 shot:@" },
  calendar: { tab: "Library", part: [614, 170, 596, 353], acts: "wait:800 click:313,100 wait:14000 shot:@" },
  playlists: { size: [820, 640], tab: "Library", part: [12, 120, 532, 315], acts: "wait:800 click:477,100 wait:14000 shot:@" },
  downloads: { size: [860, 900], tab: "Library", part: [12, 508, 572, 338], acts: "wait:800 click:571,100 wait:14000 shot:@" },
  ratings: { tab: "Shows", part: [325, 452, 560, 331], link: `stremio:///detail/series/${show.id}`, acts: "wait:2500 click:478,657 wait:2500 wheel:700,600,3 wait:1200 shot:@" },
  subtitles: { plays: "sprite", part: [735, 404, 690, 408], acts: "wait:4000 move:700,500 wait:300 click:1260,850 wait:900 click:914,621 wait:900 click:962,777 wait:900 click:1058,680 wait:900 shot:@" },
  profiles: { isIn: true, part: [345, 200, 900, 533], acts: `${SIGN_IN} shot:@` },
  party: { isIn: true, part: [590, 233, 420, 476], acts: `${SIGN_IN} click:444,424 wait:2500 click:873,545 wait:1500 key:escape wait:2500 click:122,528 wait:4000 move:700,500 wait:300 click:1303,850 wait:1000 click:1198,763 wait:1500 click:800,547 wait:5000 shot:@` },
  player: { plays: "fruit", acts: "wait:4000 move:700,500 wait:600 shot:@" },
  seek: { plays: "bunny", acts: "wait:4000 move:700,500 wait:300 move:760,820 wait:1500 shot:@" },
  search: { acts: "wait:1500 key:ctrl-f wait:500 type:animated_rabbit_vs_three_bullies wait:14000 shot:@" },
  skip: { size: [960, 568], isClose: true, plays: "opening", acts: "wait:4000 move:600,300 wait:900 shot:@" },
  again: { size: [960, 568], isClose: true, plays: "line", acts: "wait:4000 key:r wait:900 shot:@" },
  small: { isClose: true, plays: "fruit", acts: "wait:4000 key:i wait:2500 move:200,120 wait:900 shot:@" },
  next: { isEnding: true, part: [840, 443, 760, 449], link: `stremio:///detail/series/${show.id}`, acts: "wait:3000 click:468,592 wait:6000 move:700,500 wait:900 shot:@" },
  sources: { part: [317, 52, 806, 477], link: `stremio:///detail/movie/${spring.id}`, acts: "wait:3000 click:665,551 wait:900 click:663,337 wait:5000 shot:@" },
  languages: { part: [500, 306, 680, 402], acts: "wait:600 key:ctrl-, wait:900 click:1077,199 wait:900 wheel:1040,350,20 move:300,850 wait:900 shot:@" },
  tv: { size: [1920, 1080], isTv: true, acts: "wait:14000 key:down wait:2500 shot:@" },
};

const SCALE = 3;
const WIDTHS = [1440, 2880];
/** No close view is shown larger than this. */
const WIDEST_PART = 1800;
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
async function painted(picture: string, words: string[] = []) {
  const [width, height] = [3840, 2160];
  const [raw, file] = [join(work, `${basename(picture)}.raw`), join(work, `${basename(picture)}.bgra`)];
  const font = join(root, "desktop/crates/app/fonts/PolaritySans-Medium.ttf").replaceAll("\\", "/").replace(":", "\\:");
  const written = words.map((line, i) => `,drawtext=fontfile='${font}':text='${line}':fontsize=118:fontcolor=white:borderw=7:bordercolor=black@0.75:x=(w-tw)/2:y=${height - 170 - 150 * (words.length - i)}`);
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
/** What is on in the player. All of them are the file of Big Buck Bunny under another name. */
const PLAYS: Record<Playable, { called: string; picture: () => string; position: number; words?: string[] }> = {
  bunny: { called: "Big.Buck.Bunny", picture: still("bunny-hand"), position: 201 },
  fruit: { called: "Big.Buck.Bunny", picture: still("bunny-fruit"), position: 195 },
  sprite: { called: "Sprite.Fright", picture: still("sprite"), position: 165 },
  opening: { called: "Cassini", picture: still("cassini"), position: EPISODE.opening + 24 },
  line: { called: "Apollo.11", picture: still("apollo-11"), position: EPISODE.line, words: EPISODE.words },
  ending: { called: "Apollo.15", picture: still("apollo-15"), position: EPISODE.credits },
};
const paintings = Object.fromEntries(await Promise.all(Object.entries(PLAYS).map(async ([name, { picture, words }]) => [name, await painted(picture(), words)])));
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
  const { acts, part, isClose, tab, link, isLight, isTv = false, plays, isEnding = false, isIn, size = plays || isEnding || isIn ? [1600, 900] : [1440, 900] } = SHOTS[name];
  const [data, shot] = [join(work, name), join(work, `${name}.bmp`)];
  mkdirSync(data);
  // A film of its own, for the app writes beside what it plays. The picture is put where mpv would draw.
  const { called, position } = PLAYS[plays ?? "bunny"];
  const film = join(data, `${called}.mkv`);
  copyFileSync(plays === "opening" || plays === "line" ? episode : bunny, film);
  const more: Record<string, string> = { POLARITY_FILM: paintings[isEnding ? "ending" : (plays ?? "bunny")], POLAR_SMART_SEARCH_INDEX: index };
  fill(data, home, open, isTv, { path: film, position, duration: BUNNY.duration, isOpen: !!plays });
  add(data, isEnding);
  const accounts = isIn ? serveAccounts() : undefined;
  if (accounts) Object.assign(more, { POLARITY_ACCOUNTS: accounts.url, POLARITY_ACCOUNTS_KEY: "key", POLARITY_PASSKEYS: "http://localhost:1/passkey.html" });
  const opened = plays ? film : link;
  await run(app, ["--data", data, isLight ? "--light" : "--dark", "--size", size.join(","), "--scale", String(SCALE), "--picture", "", "--do", acts.replaceAll("shot:@", `shot:${shot}`), ...(tab ? ["--tab", tab] : []), ...(opened ? [opened] : [])], { ...env, ...more }).finally(() => accounts?.stop());
  const save = (filter: string, file: string) => ffmpeg("-i", shot, "-vf", `${filter}:out_color_matrix=bt709:out_range=full,format=yuv444p10le`, "-c:v", "libaom-av1", "-still-picture", "1", "-crf", "12", "-cpu-used", "5", "-colorspace", "bt709", "-color_primaries", "bt709", "-color_trc", "iec61966-2-1", "-color_range", "pc", join(to, `${file}.avif`));
  if (part) {
    const [x, y, width, height] = part.map((side) => side * SCALE);
    await save(`crop=${width}:${height}:${x}:${y},scale='min(iw,${WIDEST_PART})':-2:flags=lanczos`, name);
  } else if (isClose) await save(`scale='min(iw,${WIDEST_PART})':-2:flags=lanczos`, name);
  else await Promise.all(WIDTHS.map((width) => save(`scale=${width}:-2:flags=lanczos`, `${name}-${width}`)));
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
