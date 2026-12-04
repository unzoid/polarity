// Builds the Apple Silicon macOS app with libmpv bundled and publishes it as a GitHub pre-release.
// Usage: bun scripts/release-mac.ts <x.y.z[-pre]> <notes.md> [--draft] [--no-build] [--no-account]
import { copyFileSync, existsSync, readFileSync, writeFileSync } from "node:fs";
import { basename, join } from "node:path";
import { spawnSync } from "node:child_process";
import { requireAccountEnv } from "./accountEnv";
import { packMacSources } from "./macSources";
import { parseReleaseCli, releaseFile, REPO, runCmd, signingEnv } from "./releaseAssets";

const root = join(import.meta.dir, "..");
const { version, notes, flags } = parseReleaseCli(
  "On a Mac: bun scripts/release-mac.ts <x.y.z[-pre]> <notes.md> [--draft] [--no-build] [--no-account]",
  /^\d+\.\d+\.\d+(-[\w.]+)?$/,
  process.platform === "darwin",
);
const run = (cmd: string, args: string[], env?: Record<string, string>) => runCmd(root, cmd, args, env);
const git = (...a: string[]) => spawnSync("git", a, { cwd: root, encoding: "utf8" }).stdout.trim();

if (git("status", "--porcelain", "--untracked-files=no")) {
  console.error("Commit your changes first: the release is tagged at HEAD.");
  process.exit(1);
}
const head = git("rev-parse", "HEAD");
if (!git("branch", "-r", "--contains", head)) {
  console.error("Push HEAD first: GitHub needs the commit to tag it.");
  process.exit(1);
}
if (!flags.has("--no-build")) {
  requireAccountEnv(root, flags);
  run("bun", ["scripts/bundle-libmpv.ts"]);
  run(
    "bunx",
    [
      "tauri", "build", "--bundles", "app,dmg",
      "-c", "src-tauri/vendor/libmpv/tauri.conf.json",
      "-c", JSON.stringify({ version, bundle: { macOS: { signingIdentity: "-", hardenedRuntime: false } } }),
    ],
    signingEnv({ CI: "true" }),
  );
}

const bundle = join(root, "target", "release", "bundle");
const dmg = join(bundle, "dmg", `Polarity_${version}_aarch64.dmg`);
const update = join(bundle, "macos", "Polarity.app.tar.gz");
const formulae = join(root, "src-tauri", "vendor", "libmpv", "formulae.json");
for (const f of [dmg, update, `${update}.sig`, formulae]) {
  if (!existsSync(f)) {
    console.error(`Missing ${f}.`);
    process.exit(1);
  }
}
const sources = join(bundle, releaseFile(`Polarity_${version}_aarch64_mpv-sources.tar`, version)!.name);
console.log("> packing the bundled libraries' sources");
packMacSources(formulae, sources, join(bundle, "mpv-sources"));
const dmgOut = join(bundle, releaseFile(`Polarity_${version}_aarch64.dmg`, version)!.name);
const updateOut = join(bundle, releaseFile(`Polarity_${version}_aarch64.app.tar.gz`, version)!.name);
copyFileSync(dmg, dmgOut);
copyFileSync(update, updateOut);
copyFileSync(`${update}.sig`, `${updateOut}.sig`);
const minos = readFileSync(join(bundle, "macos", "Polarity.app", "Contents", "Info.plist"), "utf8").match(/LSMinimumSystemVersion<\/key>\s*<string>([^<]+)/)?.[1];
const bodyPath = join(bundle, "release-body-mac.md");
writeFileSync(
  bodyPath,
  `Polarity for macOS (Apple Silicon${minos ? `, macOS ${minos} or later` : ""}). A preview of the Mac app.

**Install:** download \`${basename(dmgOut)}\`, open it and drag Polarity to Applications. The app isn't notarized yet, so the first time, right-click Polarity in Applications and choose **Open**, then **Open** again. If macOS says it's damaged, run \`xattr -cr /Applications/Polarity.app\` in Terminal.

mpv is built in (no Homebrew needed).

### What's new
${notes}

mpv and its libraries are bundled (GPLv2+). Their licences are in \`Polarity.app/Contents/Resources/licenses/mpv\`; their exact source code, with Homebrew's build recipes, is \`${basename(sources)}\` below.
`,
);
run("gh", [
  "release", "create", `v${version}`, "-R", REPO, "--target", head, "--title", `Polarity ${version} for Mac`,
  "--notes-file", bodyPath, "--prerelease", ...(flags.has("--draft") ? ["--draft"] : []),
  dmgOut, updateOut, `${updateOut}.sig`, sources,
]);
console.log(`\nPublished Polarity ${version} for Mac (pre-release).`);
