#!/usr/bin/env bun
// Makes the pictures of the README: those of the website (scripts/web-shots.ts) on the iPad that stands there too.
//
//   bun scripts/readme-shots.ts
//
// It needs ffmpeg on the PATH.
import { join, resolve } from "node:path";

const root = resolve(import.meta.dir, "..");
const frame = join(root, "web/public/devices/ipad-wide-silver-2400.webp");

/** The name in the README, the one on the website, how wide it gets, and what part of a picture that isn't 4:3 is shown. */
const SHOTS: [name: string, from: string, width: number, crop?: string][] = [
  ["home", "home", 1800],
  ["search", "search-mystery", 1200],
  ["player", "film", 1200],
  ["anime", "anime", 1200],
  ["party", "party", 1200, "crop=1866:1400:28:0,"],
];

await Promise.all(
  SHOTS.map(async ([name, from, width, crop = ""]) => {
    // Where the screen is: `.ipad-screen` in web/src/styles.css.
    const [across, down] = [Math.round(width * 0.931), Math.round(width * 0.931 * 0.75)];
    const [left, top] = [Math.round(width * 0.03357), Math.round(width * (1841 / 2400) * 0.04566)];
    const round = across * 0.0132;
    const away = `hypot(max(0,abs(X-${(across - 1) / 2})-${across / 2 - round}),max(0,abs(Y-${(down - 1) / 2})-${down / 2 - round}))`;
    const filter = [
      `[0]scale=${width}:-2:flags=lanczos,format=rgba[frame]`,
      `[1]${crop}scale=${across}:${down}:flags=lanczos,format=rgba,geq=r='r(X,Y)':g='g(X,Y)':b='b(X,Y)':a='255*clip(${round}+0.5-${away},0,1)'[screen]`,
      `[frame][screen]overlay=${left}:${top}:format=rgb`,
    ].join(";");
    const to = `readme-images/${name}.webp`;
    const { exitCode, stderr } = Bun.spawnSync(["ffmpeg", "-v", "error", "-y", "-i", frame, "-i", join(root, `web/public/shots/${from}.avif`), "-filter_complex", filter, "-frames:v", "1", "-c:v", "libwebp", "-quality", "90", "-compression_level", "6", join(root, to)]);
    if (exitCode) throw new Error(`${to}: ${stderr}`);
    console.log(to);
  }),
);
