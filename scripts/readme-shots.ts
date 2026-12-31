#!/usr/bin/env bun
// Makes the pictures of the README: those of the website (scripts/web-shots.ts), smaller and with round corners.
//
//   bun scripts/readme-shots.ts
//
// It needs ffmpeg on the PATH.
import { join, resolve } from "node:path";

const root = resolve(import.meta.dir, "..");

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
    const height = width * 0.75;
    const round = width * 0.016;
    const away = `hypot(max(0,abs(X-${(width - 1) / 2})-${width / 2 - round}),max(0,abs(Y-${(height - 1) / 2})-${height / 2 - round}))`;
    const filter = `${crop}scale=${width}:${height}:flags=lanczos,format=rgba,geq=r='r(X,Y)':g='g(X,Y)':b='b(X,Y)':a='255*clip(${round}+0.5-${away},0,1)'`;
    const to = `readme-images/${name}.webp`;
    const { exitCode, stderr } = Bun.spawnSync(["ffmpeg", "-v", "error", "-y", "-i", join(root, `web/public/shots/${from}.avif`), "-vf", filter, "-frames:v", "1", "-c:v", "libwebp", "-quality", "90", "-compression_level", "6", join(root, to)]);
    if (exitCode) throw new Error(`${to}: ${stderr}`);
    console.log(to);
  }),
);
