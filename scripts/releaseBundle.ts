/**
 * Checks that a release build leaves out what only dev builds have (#425): the Database setting and
 * the connection code it reads (src/lib/account/devDatabase.ts, AdvancedPage's DatabaseCard), and the
 * watch log with its Copy Watch Log buttons (src/lib/playback/watchLog.ts). Those parts sit behind
 * `buildChannel === "dev"` and `WATCH_LOG`, which the bundler folds to constants, so in a release
 * bundle they are dropped, not just hidden.
 *
 *   bun scripts/releaseBundle.ts [folder] [--release-dir <path>] [--dev-dir <path>]
 *
 * builds the web app as a release (`VITE_POLAR_CHANNEL=release`) and as a dev build in parallel
 * into `folder` (default: a temporary one), or reuses existing build output via `--release-dir` /
 * `--dev-dir`, and fails if any marker below is in the release bundle, or if one is missing from
 * the dev bundle (a marker that no longer matches the code would check nothing).
 */
import { existsSync, mkdtempSync, readdirSync, readFileSync, rmSync, statSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, relative, sep } from "node:path";

/** Texts only the dev-only parts contain, each with the part it stands for. */
export const DEV_ONLY_MARKERS: { text: string; part: string }[] = [
  { text: "polarity-db:", part: "the connection code parser" },
  { text: "A connection code starts with", part: "the connection code parser" },
  { text: "polar.devdb", part: "the dev database kept in the keychain" },
  { text: "Paste a connection code", part: "the Database setting" },
  { text: "Dev builds have no database built in", part: "the Database setting" },
  { text: "No database connected", part: "the profile menu's dev database line" },
  { text: "Copy Watch Log", part: "the watch log's button" },
  { text: "Polarity watch log", part: "the watch log" },
];

const BUNDLED = /\.(js|mjs|html|css)$/;

function files(dir: string): string[] {
  return readdirSync(dir).flatMap((name) => {
    const path = join(dir, name);
    return statSync(path).isDirectory() ? files(path) : BUNDLED.test(name) ? [path] : [];
  });
}

/** Every marker found in the bundle in `dir`, with the file it is in. */
export function findMarkers(dir: string, markers = DEV_ONLY_MARKERS): { text: string; part: string; file: string }[] {
  const found: { text: string; part: string; file: string }[] = [];
  for (const file of files(dir)) {
    const body = readFileSync(file, "utf8");
    for (const m of markers) if (body.includes(m.text)) found.push({ ...m, file: relative(dir, file) });
  }
  return found;
}

/** What is wrong with a release bundle and a dev bundle of the same code, or an empty list. */
export function bundleProblems(releaseDir: string, devDir: string, markers = DEV_ONLY_MARKERS): string[] {
  const inRelease = findMarkers(releaseDir, markers).map((m) => `The release bundle has ${m.part}: "${m.text}" in ${m.file.split(sep).join("/")}`);
  const inDev = new Set(findMarkers(devDir, markers).map((m) => m.text));
  const stale = markers
    .filter((m) => !inDev.has(m.text))
    .map((m) => `The dev bundle lacks "${m.text}" (${m.part}): update the marker in scripts/releaseBundle.ts`);
  return [...inRelease, ...stale];
}

function viteCommand(outDir: string): string[] {
  const localVite = join(process.cwd(), "node_modules", "vite", "bin", "vite.js");
  const args = ["build", "--outDir", outDir, "--emptyOutDir", "--logLevel", "warn"];
  return existsSync(localVite) ? [process.execPath, localVite, ...args] : ["bunx", "vite", ...args];
}

async function build(channel: "release" | "dev", outDir: string) {
  const proc = Bun.spawn(viteCommand(outDir), {
    env: { ...process.env, VITE_POLAR_CHANNEL: channel },
    stdout: "pipe",
    stderr: "pipe",
  });
  const [stdout, stderr, exitCode] = await Promise.all([
    new Response(proc.stdout).text(),
    new Response(proc.stderr).text(),
    proc.exited,
  ]);
  if (stdout) process.stdout.write(stdout);
  if (stderr) process.stderr.write(stderr);
  if (exitCode !== 0) throw new Error(`The ${channel} build failed`);
}

export function parseCli(argv: string[]): { givenRoot?: string; givenReleaseDir?: string; givenDevDir?: string } {
  let givenRoot: string | undefined;
  let givenReleaseDir: string | undefined;
  let givenDevDir: string | undefined;
  for (let i = 0; i < argv.length; i++) {
    const arg = argv[i]!;
    if (arg === "--release-dir") {
      givenReleaseDir = argv[++i];
      if (!givenReleaseDir) throw new Error("--release-dir requires a path");
    } else if (arg.startsWith("--release-dir=")) {
      givenReleaseDir = arg.slice("--release-dir=".length);
      if (!givenReleaseDir) throw new Error("--release-dir requires a path");
    } else if (arg === "--dev-dir") {
      givenDevDir = argv[++i];
      if (!givenDevDir) throw new Error("--dev-dir requires a path");
    } else if (arg.startsWith("--dev-dir=")) {
      givenDevDir = arg.slice("--dev-dir=".length);
      if (!givenDevDir) throw new Error("--dev-dir requires a path");
    } else if (arg.startsWith("-")) {
      throw new Error(`Unknown option: ${arg}`);
    } else if (!givenRoot) {
      givenRoot = arg;
    }
  }
  return { givenRoot, givenReleaseDir, givenDevDir };
}

if (import.meta.main) {
  const { givenRoot, givenReleaseDir, givenDevDir } = parseCli(process.argv.slice(2));
  const needsTemp = !givenRoot && (!givenReleaseDir || !givenDevDir);
  const root = givenRoot ?? (needsTemp ? mkdtempSync(join(tmpdir(), "polar-bundles-")) : "");
  const releaseDir = givenReleaseDir ?? join(root, "release");
  const devDir = givenDevDir ?? join(root, "dev");
  try {
    const tasks: Promise<void>[] = [];
    if (!givenReleaseDir) tasks.push(build("release", releaseDir));
    if (!givenDevDir) tasks.push(build("dev", devDir));
    await Promise.all(tasks);
    const problems = bundleProblems(releaseDir, devDir);
    for (const p of problems) console.error(p);
    if (problems.length) process.exitCode = 1;
    else console.log(`The release bundle has none of the ${DEV_ONLY_MARKERS.length} dev-only markers; the dev bundle has them all.`);
  } finally {
    if (needsTemp) rmSync(root, { recursive: true, force: true });
  }
}
