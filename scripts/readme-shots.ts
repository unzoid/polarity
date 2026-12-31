#!/usr/bin/env bun
// Makes the pictures of the README. The desktop app draws its own pages, filled with made-up titles (drawnArt.ts) and
// the open films of the Blender Foundation (CC BY 3.0; docs/screenshots.md). No other service hears of it.
//
//   cargo build -p polarity -p polarity-film --features polarity/picture     (in desktop/)
//   bun scripts/readme-shots.ts [home,show,player,library,settings,tvmode]
//
// It needs mpv on the PATH, for the film in the player and to turn the pictures into .webp.
import { spawn } from "node:child_process";
import { existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { app, fetchFilms, fill, films, kept, madeUp, root, serve, shows } from "./madeUpLibrary";

const work = mkdtempSync(join(tmpdir(), "polarity-readme-"));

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

await fetchFilms();
const { home, env, stop } = await serve();

try {
  for (const name of names) {
    const { size, scale, acts, tab, link, isTv = false, film } = SHOTS[name];
    const [data, shot] = [join(work, name), join(work, `${name}.bmp`)];
    const opened = film ? join(work, "Sintel.mkv") : link;
    fill(data, home, madeUp, isTv, film && opened ? { path: opened, position: 700, duration: 888, isOpen: true } : undefined);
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
  stop();
  rmSync(work, { recursive: true, force: true });
}
