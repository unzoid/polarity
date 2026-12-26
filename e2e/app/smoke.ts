/**
 * Starts the built desktop app with a data folder of its own and checks that its window draws: at the first start,
 * and once more with what that left behind.
 *
 *   cargo build -p polarity --features picture   (in desktop/)
 *   bun run e2e:app
 *
 * POLARITY_APP=<path> takes another build. e2e/app/out keeps its log and a picture, to look at the app on a system
 * nobody has at hand.
 */
import { spawn } from "node:child_process";
import { copyFileSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, statSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";

const { platform } = process;
const bin = platform === "win32" ? "polarity.exe" : "polarity";
const candidates = [join("desktop", "target", "debug", bin), join("desktop", "target", "ci", bin)];

function resolveApp(): string {
  const envApp = process.env.POLARITY_APP?.trim();
  if (envApp) return resolve(envApp);
  const existing = candidates.filter((p) => existsSync(p));
  if (existing.length > 1) existing.sort((a, b) => statSync(b).mtimeMs - statSync(a).mtimeMs);
  return resolve(existing[0] ?? candidates[0]!);
}

const app = resolveApp();
const out = join("e2e", "app", "out");
const data = mkdtempSync(join(tmpdir(), "polarity-smoke-"));
const log = join(data, "logs", "polarity.log");

/** Runs the app until it ends by itself, and gives what it printed. */
async function run(what: string, args: string[], meanwhile?: () => Promise<void>): Promise<string> {
  const child = spawn(app, ["--data", data, ...args], { stdio: ["ignore", "pipe", "inherit"], timeout: 120_000 });
  let printed = "";
  child.stdout.on("data", (part: Buffer) => (printed += part));
  const ended = new Promise<string>((done, failed) => {
    child.on("error", failed);
    child.on("close", (code, signal) => (code === 0 ? done(printed) : failed(new Error(`${what}: the app ended with ${code ?? signal}`))));
  });
  const [printedAll] = await Promise.all([ended, meanwhile?.()]);
  return printedAll;
}

/** Opens the window for a while. The app prints when it drew each frame. */
async function open(what: string, args: string[], meanwhile?: () => Promise<void>) {
  const frames = JSON.parse((await run(what, ["--seconds", "10", ...args], meanwhile)).trim()) as number[];
  console.log(`${what}: ${frames.length} frames`);
  if (frames.length < 2) throw new Error(`${what}: the window stayed empty`);
}

// A page without artwork of films, for the pictures that are kept.
const PLAIN = ["--tab", "Library"];

/** How many colours a picture of the app has. */
function colours(file: string): number {
  const bytes = readFileSync(file);
  const seen = new Set<number>();
  for (let at = bytes.readUInt32LE(10); at + 4 <= bytes.length; at += 4) seen.add(bytes.readUInt32LE(at));
  return seen.size;
}

rmSync(out, { recursive: true, force: true });
mkdirSync(out, { recursive: true });
try {
  await open("first start", []);
  await open("second start", PLAIN, async () => {
    // Pictures the app draws without a window have no glass on macOS.
    if (platform !== "darwin") return;
    await new Promise((done) => setTimeout(done, 7000));
    spawn("screencapture", ["-x", join(out, "screen.png")]);
  });
  if (platform !== "darwin") {
    const picture = join(out, "window.bmp");
    await run("picture", ["--picture", picture, "--do", "wait:3000", ...PLAIN]);
    const count = colours(picture);
    console.log(`picture: ${count} colours`);
    if (count < 100) throw new Error("the picture shows nothing");
  }
  if (readFileSync(log, "utf8").includes("panicked")) throw new Error("something panicked");
  console.log("smoke test passed");
} catch (error) {
  console.error(`smoke test failed: ${error instanceof Error ? error.message : error}`);
  if (existsSync(log)) console.error(readFileSync(log, "utf8"));
  process.exitCode = 1;
} finally {
  if (existsSync(log)) copyFileSync(log, join(out, "polarity.log"));
  rmSync(data, { recursive: true, force: true, maxRetries: 5 });
}
