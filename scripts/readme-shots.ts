#!/usr/bin/env bun
// Generates README screenshots from Blender Foundation open films (CC BY 3.0; docs/screenshots.md)
// or made-up feature-table shots (`--only show,library,party,settings`).
import { createServer as httpServer } from "node:http";
import { createReadStream, realpathSync, statSync, writeFileSync } from "node:fs";
import { resolve } from "node:path";
import { chromium, type Page } from "@playwright/test";
import { createServer } from "vite";
import { serveMedia } from "../e2e/media";

const FRAMES: Record<string, { backdrop: number; poster: [number, number] }> = {
  sintel: { backdrop: 270, poster: [300, 0.44] },
  "tears-of-steel": { backdrop: 40, poster: [200, 0.3] },
  "big-buck-bunny": { backdrop: 120, poster: [240, 0.4] },
};
const SHOTS = ["home", "tvmode", "show", "library", "party", "settings"];
const args = process.argv.slice(2);
const onlyAt = args.indexOf("--only");
const only = onlyAt < 0 ? SHOTS : (args[onlyAt + 1] ?? "").split(",");
if (only.some((name) => !SHOTS.includes(name))) {
  console.error(`--only takes some of ${SHOTS.join(",")}.`);
  process.exit(1);
}
const needFilms = only.includes("home") || only.includes("tvmode");
const files: Record<string, string> = {};
for (const key of needFilms ? Object.keys(FRAMES) : []) {
  const at = args.indexOf(`--${key}`);
  if (at < 0 || !args[at + 1]) {
    console.error(`Missing --${key} <file>.`);
    process.exit(1);
  }
  files[key] = resolve(args[at + 1]);
}

const root = resolve(import.meta.dir, "..");
const pictures = new Map<string, Buffer>();

const films = httpServer((req, res) => {
  const file = files[decodeURIComponent(req.url?.slice(1) ?? "")];
  if (!file) return void res.writeHead(404).end();
  const size = statSync(file).size;
  const range = /bytes=(\d+)-(\d*)/.exec(req.headers.range ?? "");
  const start = range ? Number(range[1]) : 0;
  const end = range?.[2] ? Number(range[2]) : size - 1;
  res.writeHead(range ? 206 : 200, {
    "content-type": file.endsWith(".mkv") ? "video/x-matroska" : "video/mp4",
    "content-length": end - start + 1,
    "accept-ranges": "bytes",
    ...(range && { "content-range": `bytes ${start}-${end}/${size}` }),
  });
  createReadStream(file, { start, end }).pipe(res);
}).listen(0, "127.0.0.1");
await new Promise((r) => films.once("listening", r));
const filmsUrl = `http://127.0.0.1:${(films.address() as { port: number }).port}`;

const vite = await createServer({
  root,
  server: { port: 5198, host: "127.0.0.1", fs: { allow: [root, realpathSync(resolve(root, "node_modules"))] } },
  logLevel: "warn",
});
await vite.listen();
const app = vite.resolvedUrls?.local[0] ?? "http://127.0.0.1:5198/";
const executablePath = process.env.POLAR_E2E_CHROMIUM;
const browser = await chromium.launch(
  executablePath ? { executablePath, args: ["--no-sandbox", "--disable-gpu", "--no-proxy-server"] } : { channel: "chrome" },
);

try {
  if (needFilms) {
    const page = await browser.newPage();
    await page.goto(`${filmsUrl}/none`);
    for (const [key, { backdrop, poster }] of Object.entries(FRAMES)) {
      pictures.set(`${key}-backdrop.jpg`, await frame(page, key, backdrop, 1280, 720, 0.5));
      pictures.set(`${key}-poster.jpg`, await frame(page, key, poster[0], 342, 513, poster[1]));
    }
    await page.close();
  }
  const small = { width: 1280, height: 800 };
  const nav = (p: Page, section: string) => p.getByRole("navigation", { name: "Primary" }).getByRole("button", { name: section, exact: true }).click();
  const open = async (p: Page, section: string, title: string) => {
    await nav(p, section);
    await p.getByRole("button", { name: new RegExp(`^${title}\\b`) }).first().click();
    await p.getByRole("heading", { level: 1, name: title }).waitFor();
  };
  const plan: [string, { width: number; height: number }, ShotOptions, (p: Page) => Promise<void>][] = [
    ["home", { width: 1440, height: 900 }, { films: true }, async (p) => { await p.locator(".hero-card").waitFor(); await p.getByRole("tab", { name: "Sintel" }).click(); }],
    ["tvmode", { width: 1920, height: 1080 }, { films: true, tv: true }, async (p) => { await p.waitForFunction(() => document.activeElement?.getAttribute("aria-label") === "Sintel"); }],
    ["show", small, { scale: 0.5 }, async (p) => { await open(p, "Series", "The Understudies"); await p.mouse.wheel(0, 330); }],
    ["library", small, { scale: 0.5 }, async (p) => { await nav(p, "Library"); await p.getByRole("heading", { level: 1, name: "Library" }).waitFor(); }],
    ["party", small, { scale: 0.5, account: true }, async (p) => {
      await open(p, "Movies", "The Glass Orchard");
      await p.getByRole("button", { name: "Play", exact: true }).click();
      await p.locator(".player[data-started=true]").waitFor();
      await p.getByRole("button", { name: "Watch Party", exact: true }).click();
      await p.getByRole("button", { name: "Start a Watch Party" }).click();
      await p.getByRole("button", { name: "End Party" }).waitFor();
    }],
    ["settings", small, { scale: 0.5, pictures: false }, async (p) => {
      await p.getByRole("button", { name: /^Profile/ }).click();
      await p.getByRole("menuitem", { name: "Settings" }).click();
      await p.getByRole("dialog", { name: /^Settings/ }).getByRole("button", { name: /^Subtitles/ }).click();
    }],
  ];
  for (const [id, vp, opts, ready] of plan) if (only.includes(id)) await shot(`${id}.webp`, vp, opts, ready);
} finally {
  await browser.close();
  await vite.close();
  films.close();
}

async function frame(page: Page, key: string, seconds: number, w: number, h: number, cx: number): Promise<Buffer> {
  const data = await page.evaluate(
    async ({ src, seconds, w, h, cx }) => {
      const video = Object.assign(document.createElement("video"), { muted: true, src });
      await new Promise((ok, fail) => {
        video.onloadedmetadata = ok;
        video.onerror = () => fail(new Error(`can't play ${src}: ${video.error?.message}`));
      });
      video.currentTime = seconds;
      await new Promise((ok) => (video.onseeked = ok));
      const { videoWidth: vw, videoHeight: vh } = video;
      const scale = Math.max(w / vw, h / vh);
      const [sw, sh] = [w / scale, h / scale];
      const sx = Math.min(Math.max(vw * cx - sw / 2, 0), vw - sw);
      const canvas = Object.assign(document.createElement("canvas"), { width: w, height: h });
      canvas.getContext("2d")!.drawImage(video, sx, (vh - sh) / 2, sw, sh, 0, 0, w, h);
      video.removeAttribute("src");
      video.load();
      return canvas.toDataURL("image/jpeg", 0.88);
    },
    { src: `${filmsUrl}/${key}`, seconds, w, h, cx },
  );
  return Buffer.from(data.split(",")[1], "base64");
}

type ShotOptions = { films?: boolean; tv?: boolean; account?: boolean; scale?: number; pictures?: boolean };

async function shot(name: string, viewport: { width: number; height: number }, options: ShotOptions, ready: (p: Page) => Promise<void>) {
  const { films = false, tv = false, account = false, scale = 1, pictures: waitPics = true } = options;
  const page = await browser.newPage({ viewport });
  await page.route("**/readme-shots/*", (route) => {
    const body = pictures.get(route.request().url().split("/").pop()!);
    return body ? route.fulfill({ body, contentType: "image/jpeg" }) : route.fulfill({ status: 404 });
  });
  await serveMedia(page);
  await page.addInitScript((isTv) => { if (isTv) localStorage.setItem("polar.tvMode", "1"); }, tv);
  await page.goto(`${app}fake.html?heroAutoplay=${films ? "&films=1" : ""}${account ? "&account=1" : ""}`);
  await ready(page);
  if (!tv) await page.mouse.move(viewport.width - 2, viewport.height - 2);
  if (waitPics) {
    await page.waitForFunction(() =>
      [...document.images].every((i) => {
        const r = i.getBoundingClientRect();
        return i.complete || r.bottom < 0 || r.top > innerHeight || r.right < 0 || r.left > innerWidth;
      }),
    );
  }
  await page.waitForTimeout(1500);
  const png = await page.screenshot();
  const webp = await page.evaluate(
    async ({ b64, scale }) => {
      const img = Object.assign(new Image(), { src: `data:image/png;base64,${b64}` });
      await img.decode();
      const canvas = Object.assign(document.createElement("canvas"), { width: Math.round(img.width * scale), height: Math.round(img.height * scale) });
      const g = canvas.getContext("2d")!;
      g.imageSmoothingQuality = "high";
      g.drawImage(img, 0, 0, canvas.width, canvas.height);
      return canvas.toDataURL("image/webp", scale < 1 ? 0.86 : 0.9);
    },
    { b64: png.toString("base64"), scale },
  );
  writeFileSync(resolve(root, "readme-images", name), Buffer.from(webp.split(",")[1], "base64"));
  console.log(`readme-images/${name}`);
  await page.close();
}
