// Builds a signed Windows release here and publishes it on GitHub with latest.json, for when the Release
// workflow (.github/workflows/release.yml) can't.
// Usage: bun scripts/release.ts <x.y.z> <notes.md> [--draft] [--no-build] [--no-account]
import { copyFileSync, existsSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { basename, join } from "node:path";
import { spawnSync } from "node:child_process";
import { feedPlatforms, parseReleaseCli, releaseFile, releaseNotes, REPO, runCmd, signingEnv } from "./releaseAssets";
import { mpvVersion, vendoredMpvVersion } from "./windowsMpv";

const root = join(import.meta.dir, "..");
const { version, notes, flags } = parseReleaseCli(
  "Usage: bun scripts/release.ts <x.y.z> <notes.md> [--draft] [--no-build] [--no-account]",
  /^\d+\.\d+\.\d+$/,
);
const run = (cmd: string, args: string[], env?: Record<string, string>) => runCmd(root, cmd, args, env, process.platform === "win32");

// 1. One version everywhere.
for (const [file, pattern] of [
  ["Cargo.toml", /(\[workspace\.package\][^[]*?\nversion = )"[^"]+"/],
  ["package.json", /("version": )"[^"]+"/],
  ["src-tauri/tauri.conf.json", /("version": )"[^"]+"/],
  ["desktop/Cargo.toml", /(\[workspace\.package\][^[]*?\nversion = )"[^"]+"/],
  ["crates/uniffi-bindgen/Cargo.toml", /(\[package\][^[]*?\nversion = )"[^"]+"/],
  ["apple/project.yml", /(MARKETING_VERSION: )"[^"]+"/],
  ["apple-tv/project.yml", /(MARKETING_VERSION: )"[^"]+"/],
] as const) {
  const path = join(root, file);
  const before = readFileSync(path, "utf8");
  const after = before.replace(pattern, `$1"${version}"`);
  if (after === before && !before.includes(version)) throw new Error(`Couldn't set the version in ${file}`);
  writeFileSync(path, after);
}
// The lock files name it too, and a build with --locked wants them right.
for (const manifest of ["Cargo.toml", "desktop/Cargo.toml", "crates/uniffi-bindgen/Cargo.toml"]) run("cargo", ["update", "--workspace", "--offline", "--manifest-path", manifest]);

// 2. Build and sign.
if (!flags.has("--no-build")) run("bun", ["scripts/desktopBundle.ts", "release", ...(flags.has("--no-account") ? ["--no-account"] : [])], signingEnv());

// 3. The update feed.
const bundle = join(root, "desktop", "target", "bundle");
const setup = join(bundle, `Polarity_${version}_x64-setup.exe`);
for (const f of [setup, `${setup}.sig`]) {
  if (!existsSync(f)) {
    console.error(`Missing ${f}. Was it built with a signing key?`);
    process.exit(1);
  }
}
const mpv = vendoredMpvVersion(root);
if (mpv !== mpvVersion(root)) {
  console.error(
    mpv
      ? `src-tauri/vendor/mpv holds mpv build ${mpv}, not ${mpvVersion(root)}: delete src-tauri/vendor/mpv and build again.`
      : "src-tauri/vendor/mpv isn't a whole mpv build with its sources (empty stand-ins?): delete it and build again.",
  );
  process.exit(1);
}
const sourcesFrom = join(root, "src-tauri", "vendor", "mpv-sources", "polarity-windows-mpv-sources.tar");
const named = (from: string, built = basename(from)) => join(bundle, releaseFile(built, version)!.name);
const setupOut = named(setup);
copyFileSync(setup, setupOut);
const sources = named(sourcesFrom, `Polarity_${version}_x64_mpv-sources.tar`);
copyFileSync(sourcesFrom, sources);
const playerZip = named(join(bundle, `Polarity_${version}_x64_mpv.zip`));
rmSync(playerZip, { force: true });
const zipped = spawnSync(join(process.env.SystemRoot ?? "C:\\Windows", "System32", "tar.exe"), ["-a", "-cf", playerZip, "-C", join(root, "src-tauri", "vendor", "mpv"), "."], { stdio: "inherit" });
if (zipped.status !== 0) throw new Error("couldn't pack the player's zip");
const signatures: Record<string, string> = { [basename(setupOut)]: readFileSync(`${setup}.sig`, "utf8") };
const feedPath = join(bundle, "latest.json");
writeFileSync(
  feedPath,
  JSON.stringify({ version, notes, pub_date: new Date().toISOString(), platforms: feedPlatforms(Object.keys(signatures), version, (n) => signatures[n]) }, null, 2),
);

// 4. Publish.
const bodyPath = join(bundle, "release-body.md");
writeFileSync(bodyPath, releaseNotes(version, [setupOut, sources, playerZip].map((f) => basename(f)), notes));
run("gh", [
  "release", "create", `v${version}`, "-R", REPO, "--title", `"Polarity ${version}"`, "--notes-file", `"${bodyPath}"`,
  ...(flags.has("--draft") ? ["--draft"] : []),
  `"${setupOut}"`, `"${feedPath}"`, `"${sources}"`, `"${playerZip}"`,
]);
console.log(`\nReleased Polarity ${version}. Commit the version bump: git commit -am "Release ${version}"`);
