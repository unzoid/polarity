// Fetches the Windows mpv build (and sources for non-dev builds) into src-tauri/vendor/.
// Usage: bun scripts/fetch-mpv.ts [--from <dir>] [--dev]
import { spawn, spawnSync } from "node:child_process";
import { copyFileSync, createWriteStream, existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { PLAYER_ZIP, REPO } from "./releaseAssets";
import { mpvVersion, vendoredMpvVersion } from "./windowsMpv";

const root = join(import.meta.dir, "..");
const vendor = join(root, "src-tauri", "vendor");
const args = process.argv.slice(2);
const dev = args.includes("--dev");
const fromAt = args.indexOf("--from");
let from = fromAt >= 0 ? args[fromAt + 1] : undefined;

const fail: (message: string) => never = (message) => {
  console.error(`\nfetch-mpv: ${message}\n`);
  return process.exit(1) as never;
};
if (fromAt >= 0 && !from) fail("--from needs the out folder of a scripts/windows-mpv.sh build");

function bundledFilesPresent(): boolean {
  const conf = JSON.parse(readFileSync(join(root, "src-tauri", "tauri.windows.conf.json"), "utf8"));
  const resources: string[] = Object.keys(conf.bundle?.resources ?? {}).filter((p) => p.startsWith("vendor/"));
  return resources.length > 0 && resources.every((p) => existsSync(join(root, "src-tauri", p)));
}

if (process.platform !== "win32" && !from) process.exit(0);
if (dev && !from && bundledFilesPresent()) process.exit(0);
const version = mpvVersion(root);
if (vendoredMpvVersion(root) === version) process.exit(0);
if (process.env.CI && existsSync(join(vendor, "mpv", "mpv.exe"))) process.exit(0);

const SIGN_IN =
  "The Windows player comes from CI and needs the GitHub CLI, installed and signed in: https://cli.github.com, then `gh auth login`. " +
  "Or build it yourself with scripts/windows-mpv.sh and pass --from <its out folder>.";
class Unavailable extends Error {}

function gh(ghArgs: string[]): string {
  const r = spawnSync("gh", ghArgs, { encoding: "utf8", stdio: ["ignore", "pipe", "pipe"] });
  if (r.error) throw new Unavailable(`the GitHub CLI (gh) isn't installed or isn't on PATH. ${SIGN_IN}`);
  if (r.status !== 0) throw new Unavailable(`gh ${ghArgs[0]} failed: ${r.stderr.trim() || "no output"}\n${SIGN_IN}`);
  return r.stdout.trim();
}

type Artifact = { id: number; size: number };
function newestArtifact(name: string): Artifact | undefined {
  const line = gh(["api", `repos/${REPO}/actions/artifacts?name=${name}&per_page=20`, "--jq", '.artifacts[] | select(.expired | not) | "\\(.id) \\(.size_in_bytes)"'])
    .split("\n")
    .find(Boolean);
  if (!line) return undefined;
  const [id, size] = line.split(" ").map(Number);
  return { id, size };
}

const mb = (bytes: number) => `${Math.round(bytes / 1e6)} MB`;
const progress = (size: number, got: () => number) =>
  setInterval(() => {
    const pct = size ? ` (${Math.min(99, Math.floor((got() / size) * 100))}%)` : "";
    console.log(`  ${mb(got())} of ${mb(size)}${pct}…`);
  }, 3000);

function downloadZip(artifact: Artifact, file: string): Promise<void> {
  return new Promise((resolve, reject) => {
    const out = createWriteStream(file);
    const child = spawn("gh", ["api", `repos/${REPO}/actions/artifacts/${artifact.id}/zip`], { stdio: ["ignore", "pipe", "pipe"] });
    let got = 0;
    let err = "";
    const tick = progress(artifact.size, () => got);
    child.stdout.on("data", (chunk: Buffer) => { got += chunk.length; out.write(chunk); });
    child.stderr.on("data", (chunk: Buffer) => (err += chunk));
    child.on("error", () => { clearInterval(tick); reject(new Unavailable(`the GitHub CLI (gh) isn't installed or isn't on PATH. ${SIGN_IN}`)); });
    child.on("close", (code) => {
      clearInterval(tick);
      const failed = new Unavailable(`downloading the player failed: ${err.trim() || `gh exited with ${code}`}\n${SIGN_IN}`);
      out.end(() => (code === 0 ? resolve() : reject(failed)));
    });
  });
}

async function releasedPlayer(): Promise<{ name: string; url: string; size: number } | undefined> {
  const r = await fetch(`https://api.github.com/repos/${REPO}/releases/latest`, { headers: { Accept: "application/vnd.github+json" } }).catch(() => undefined);
  if (!r?.ok) return undefined;
  const asset = ((await r.json()) as { assets?: { name: string; browser_download_url: string; size: number }[] }).assets?.find((a) => PLAYER_ZIP.test(a.name));
  return asset && { name: asset.name, url: asset.browser_download_url, size: asset.size };
}

async function downloadPublic(url: string, size: number, file: string): Promise<void> {
  const r = await fetch(url).catch(() => undefined);
  if (!r?.ok || !r.body) fail(`downloading ${url} failed${r ? ` (HTTP ${r.status})` : ""}`);
  const out = createWriteStream(file);
  let got = 0;
  const tick = progress(size, () => got);
  try {
    for await (const chunk of r.body) { got += chunk.length; out.write(chunk); }
  } finally {
    clearInterval(tick);
  }
  await new Promise<void>((resolve) => out.end(resolve));
}

function unzipAndClean(zip: string, into: string) {
  const tar = join(process.env.SystemRoot ?? "C:\\Windows", "System32", "tar.exe");
  if (spawnSync(tar, ["-xf", zip, "-C", into], { stdio: "inherit" }).status !== 0) fail(`couldn't unpack ${zip}`);
  rmSync(zip, { force: true });
}

async function fromCi(into: string) {
  const full = `windows-mpv-${version}`;
  let name = dev ? `windows-mpv-bin-${version}` : full;
  let artifact = newestArtifact(name);
  if (!artifact && dev) artifact = newestArtifact((name = full));
  if (!artifact) {
    throw new Unavailable(
      `CI hasn't built ${full} (or it expired): wait for the workflow windows-mpv.yml on a commit with this scripts/windows-mpv.lock, ` +
        "or build it with scripts/windows-mpv.sh and pass --from <its out folder>",
    );
  }
  console.log(`Downloading the Windows player (mpv ${version}, ${mb(artifact.size)}) from CI. This can take a few minutes; it's kept for later runs.`);
  const zip = join(into, `${name}.zip`);
  await downloadZip(artifact, zip);
  unzipAndClean(zip, into);
}

async function fromRelease(into: string, why: string) {
  const asset = await releasedPlayer();
  if (!asset) fail(`${why}\n\nNo published release has the player (Tools-Polarity-<version>-Windows-x64-mpv.zip) to fall back on either.`);
  console.log(`CI's copy of the Windows player isn't available here: ${why.split("\n")[0]}`);
  console.log(`Downloading it from the newest release instead (${asset.name}, ${mb(asset.size)}), no sign-in needed. It's kept for later runs.`);
  const zip = join(into, asset.name);
  await downloadPublic(asset.url, asset.size, zip);
  unzipAndClean(zip, into);
}

let download: string | undefined;
let released = false;
if (!from) {
  download = mkdtempSync(join(tmpdir(), "polarity-mpv-"));
  try {
    await fromCi(download);
  } catch (e) {
    if (!(e instanceof Unavailable)) throw e;
    if (!dev) fail(e.message);
    await fromRelease(download, e.message);
    released = true;
  }
  from = download;
}

const player = existsSync(join(from, "mpv", "VERSION")) ? join(from, "mpv") : from;
const sources = join(from, "polarity-windows-mpv-sources.tar");
if (!existsSync(join(player, "VERSION"))) fail(`${from} doesn't hold an mpv build (no mpv/VERSION)`);
const built = readFileSync(join(player, "VERSION"), "utf8").trim();
if (built !== version && !released) fail(`${from} holds mpv build ${built}, not ${version} (scripts/windows-mpv.sh and its lock)`);
if (built !== version) console.log(`That release has mpv build ${built}, not ${version}: fine for development; builds and releases fetch ${version}.`);
if (!dev && !existsSync(sources)) fail(`${from} has no polarity-windows-mpv-sources.tar, which builds and releases attach`);

rmSync(join(vendor, "mpv"), { recursive: true, force: true });
mkdirSync(join(vendor, "mpv"), { recursive: true });
for (const f of readdirSync(player)) if (f !== "polarity-windows-mpv-sources.tar") copyFileSync(join(player, f), join(vendor, "mpv", f));
if (existsSync(sources)) {
  rmSync(join(vendor, "mpv-sources"), { recursive: true, force: true });
  mkdirSync(join(vendor, "mpv-sources"), { recursive: true });
  copyFileSync(sources, join(vendor, "mpv-sources", "polarity-windows-mpv-sources.tar"));
}
if (download) rmSync(download, { recursive: true, force: true });
console.log(`mpv ${version} ready in src-tauri/vendor/mpv`);
