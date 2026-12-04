// Rolling dev-channel release helper (.github/workflows/dev-build.yml).
// Usage: bun scripts/devChannel.ts version <run> | conf <version> <run> <pubkey> | publish <dir> <version> <run> <commit>
import { existsSync, readdirSync, readFileSync, renameSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { spawnSync } from "node:child_process";

export const REPO = "unzoid/polarity";
export const TAG = "dev";
export const KEEP = 11;
export const download = (file: string) => `https://github.com/${REPO}/releases/download/${TAG}/${file}`;
export const FEED = download("latest.json");

export function devVersion(tags: string[], run: number): string {
  if (!Number.isInteger(run) || run < 1) throw new Error(`Not a run number: ${run}`);
  let newest: [number, number, number] | null = null;
  for (const tag of tags) {
    const m = /^v(\d+)\.(\d+)\.(\d+)$/.exec(tag.trim());
    if (!m) continue;
    const v: [number, number, number] = [Number(m[1]), Number(m[2]), Number(m[3])];
    if (!newest || v[0] !== newest[0] ? v[0] > (newest?.[0] ?? -1) : v[1] !== newest[1] ? v[1] > newest[1] : v[2] > newest[2]) newest = v;
  }
  const [x, y, z] = newest ?? [0, 0, 0];
  return `${x}.${y}.${z + 1}-dev.${run}`;
}

export const DEV_APP = { productName: "Polarity Dev", mainBinaryName: "polarity-dev", identifier: "app.getpolar.desktop.dev", scheme: "polarity-dev" };

export function devConf(version: string, run: number, pubkey: string, platform: string = process.platform) {
  if (!pubkey.trim()) throw new Error("No dev updater public key");
  const { scheme, ...app } = DEV_APP;
  return {
    ...app,
    version,
    bundle: { macOS: { bundleVersion: String(run) } },
    plugins: {
      updater: { pubkey: pubkey.trim(), endpoints: [FEED] },
      "deep-link": { desktop: { schemes: platform === "darwin" ? [scheme, "stremio"] : [scheme] } },
    },
  };
}

export const padded = (run: number) => String(run).padStart(4, "0");

export function devFileName(file: string, run: number): string | null {
  const n = padded(run);
  const rules: [RegExp, string][] = [
    [/_x64-setup\.exe(\.sig)?$/, `Polarity-Dev-Windows-x64-${n}-setup.exe$1`],
    [/_x64_mpv-sources\.tar$/, `Sources-Polarity-Dev-Windows-x64-${n}-mpv.tar`],
    [/_aarch64\.dmg$/, `Polarity-Dev-macOS-arm64-${n}.dmg`],
    [/\.app\.tar\.gz(\.sig)?$/, `Polarity-Dev-macOS-arm64-${n}.app.tar.gz$1`],
    [/_aarch64_mpv-sources\.tar$/, `Sources-Polarity-Dev-macOS-arm64-${n}-mpv.tar`],
    [/\.AppImage(\.sig)?$/, `Polarity-Dev-Linux-x64-${n}.AppImage$1`],
    [/\.deb$/, `Polarity-Dev-Linux-x64-${n}.deb`],
  ];
  for (const [re, name] of rules) {
    const m = re.exec(file);
    if (m) return name.replace("$1", m[1] ?? "");
  }
  return null;
}

export const buildFeed = (run: number) => `Updates-Dev-${padded(run)}.json`;
export const legacyBuildFeed = (run: number) => `latest-dev.${run}.json`;
const isLegacy = (asset: string) => /^polarity-dev\.\d+-/.test(asset);

export function buildOf(asset: string): number | null {
  const m =
    /^(?:Sources-)?Polarity-Dev-[A-Za-z]+-[A-Za-z0-9]+-(\d+)[.-]/.exec(asset) ??
    /^Updates-Dev-(\d+)\.json$/.exec(asset) ??
    /^polarity-dev\.(\d+)-/.exec(asset) ??
    /^latest-dev\.(\d+)\.json$/.exec(asset);
  return m ? Number(m[1]) : null;
}

export function keptBuilds(assets: string[], current: number): number[] {
  const builds = new Set<number>([current]);
  for (const a of assets) {
    const b = buildOf(a);
    if (b !== null) builds.add(b);
  }
  return [...builds].sort((a, b) => b - a).slice(0, KEEP);
}

export function staleAssets(assets: string[], current: number): string[] {
  const kept = new Set(keptBuilds(assets, current));
  return assets.filter((a) => {
    const b = buildOf(a);
    return b !== null && (!kept.has(b) || a.endsWith(".sig"));
  });
}

export function needsLegacyFeed(assets: string[], current: number): boolean {
  const kept = new Set(keptBuilds(assets, current));
  return assets.some((a) => isLegacy(a) && kept.has(buildOf(a)!));
}

export interface DevBuild {
  build: number;
  version: string;
  commit: string;
  date: string;
  title: string;
}

export function prTitle(message: string): string {
  const lines = message.split(/\r?\n/).map((l) => l.trim());
  const m = /^Merge pull request (#\d+) from /.exec(lines[0] ?? "");
  if (m) {
    const title = lines.slice(1).find(Boolean);
    return title ? `${title} (${m[1]})` : m[1];
  }
  return lines[0] ?? "";
}

type Platforms = Record<string, { signature: string; url: string }>;

export function platformsOf(files: string[], run: number, signature: (file: string) => string): Platforms {
  const n = padded(run);
  const platforms: Platforms = {};
  const add = (keys: string[], file: string) => {
    if (!files.includes(file) || !files.includes(`${file}.sig`)) return;
    for (const k of keys) platforms[k] = { signature: signature(`${file}.sig`).trim(), url: download(file) };
  };
  add(["windows-x86_64", "windows-x86_64-nsis"], `Polarity-Dev-Windows-x64-${n}-setup.exe`);
  add(["darwin-aarch64", "darwin-aarch64-app"], `Polarity-Dev-macOS-arm64-${n}.app.tar.gz`);
  add(["linux-x86_64", "linux-x86_64-appimage"], `Polarity-Dev-Linux-x64-${n}.AppImage`);
  return platforms;
}

export function buildList(current: DevBuild, previous: unknown, kept: number[]): DevBuild[] {
  const old = previous && typeof previous === "object" && Array.isArray((previous as { builds?: unknown }).builds) ? (previous as { builds: unknown[] }).builds : [];
  const valid = old.filter(
    (b): b is DevBuild => !!b && typeof b === "object" && typeof (b as DevBuild).build === "number" && typeof (b as DevBuild).version === "string" && typeof (b as DevBuild).commit === "string",
  );
  return [current, ...valid.filter((b) => b.build !== current.build)].filter((b) => kept.includes(b.build)).sort((a, b) => b.build - a.build);
}

export const buildName = (b: Pick<DevBuild, "commit" | "version">) => `Dev build ${b.commit} (${b.version})`;

type DevPlatform = "Windows" | "macOS" | "Linux";
const DEV_PLATFORMS: DevPlatform[] = ["Windows", "macOS", "Linux"];
const INSTALLERS: { platform: DevPlatform; end: RegExp; label: string; text: string }[] = [
  { platform: "Windows", end: /-Windows-x64(?:-\d+)?-setup\.exe$/, label: "setup.exe", text: "the installer. It adds Microsoft's WebView2 if it's missing." },
  {
    platform: "macOS",
    end: /-macOS-arm64(?:-\d+)?\.dmg$/,
    label: "dmg",
    text: 'for Apple silicon. Open it and drag Polarity Dev to Applications. Not notarized: the first time, right-click it in Applications and choose **Open**. If macOS says it\'s damaged, run `xattr -cr "/Applications/Polarity Dev.app"`.',
  },
  { platform: "Linux", end: /-Linux-x64(?:-\d+)?\.AppImage$/, label: "AppImage", text: "runs on most distributions and updates itself. Playback uses your system's mpv." },
  { platform: "Linux", end: /-Linux-x64(?:-\d+)?\.deb$/, label: "deb", text: "for Debian, Ubuntu and their relatives; installs mpv with it." },
];
const SOURCES_TEXT: Record<DevPlatform, string> = {
  Windows: "mpv.exe and every library built into it, with the build scripts.",
  macOS: "libmpv and every library bundled with it, with Homebrew's build recipes.",
  Linux: "",
};

export function releaseNotes(builds: DevBuild[], assets: string[]): string {
  const [now, ...earlier] = builds;
  const day = (iso: string) => iso.slice(0, 10);
  const link = (name: string, text = `\`${name}\``) => `[${text}](${download(name)})`;
  const filesOf = (build: number) => assets.filter((a) => buildOf(a) === build && !a.endsWith(".sig"));
  const current = filesOf(now.build);
  const matchers = (files: string[], platform: DevPlatform) =>
    INSTALLERS.filter((i) => i.platform === platform).flatMap((i) => {
      const name = files.find((f) => !f.startsWith("Sources-") && i.end.test(f));
      return name ? [{ i, name }] : [];
    });
  const downloads = DEV_PLATFORMS.flatMap((platform) => {
    const lines = matchers(current, platform).map(({ i, name }) => `- ${link(name)}: ${i.text}`);
    return lines.length ? [`**${platform}**`, ...lines, ""] : [];
  });
  const cell = (files: string[], platform: DevPlatform) => matchers(files, platform).map(({ i, name }) => link(name, i.label)).join(" · ") || "–";
  const table = earlier.length
    ? `| Build | Commit | Date | Pull request | ${DEV_PLATFORMS.join(" | ")} |\n|---|---|---|---|${DEV_PLATFORMS.map(() => "---|").join("")}\n${earlier
        .map((b) => {
          const files = filesOf(b.build);
          return `| ${b.build} | \`${b.commit}\` | ${day(b.date)} | ${b.title.replace(/\|/g, "\\|")} | ${DEV_PLATFORMS.map((p) => cell(files, p)).join(" | ")} |`;
        })
        .join("\n")}`
    : "_None yet._";
  const sources = DEV_PLATFORMS.flatMap((platform) => {
    const name = current.find((f) => f.startsWith(`Sources-Polarity-Dev-${platform}-`));
    return name ? [`- ${platform}: ${link(name)}, ${SOURCES_TEXT[platform]}`] : [];
  });
  return `**${buildName(now)}**, build ${now.build}, ${day(now.date)}: ${now.title}

Development builds of the \`dev\` branch, for testing. Polarity Dev installs next to Polarity, updates from this entry only, never to or from a release, and has no database built in. The previous ${KEEP - 1} builds stay here for going back (Settings → About → Earlier builds).

## Downloads

${downloads.join("\n")}
## Earlier builds

${table}
${sources.length ? `\n## Source code for bundled components\n\nThe exact sources this build's mpv was made from; each earlier build's are kept here too, under \`Sources-\`.\n\n${sources.join("\n")}\n` : ""}`;
}

function run(cmd: string, args: string[], allowFail = false) {
  const r = spawnSync(cmd, args, { encoding: "utf8", stdio: ["ignore", "pipe", "inherit"] });
  if (r.status !== 0 && !allowFail) {
    console.error(`${cmd} ${args.join(" ")} failed`);
    process.exit(r.status ?? 1);
  }
  return r.status === 0 ? r.stdout : null;
}

function publish(dir: string, version: string, build: number, commit: string) {
  for (const f of readdirSync(dir)) {
    const name = devFileName(f, build);
    if (name) renameSync(join(dir, f), join(dir, name));
    else console.warn(`Not published: ${f}`);
  }
  const files = readdirSync(dir).filter((f) => buildOf(f) === build);
  const platforms = platformsOf(files, build, (f) => readFileSync(join(dir, f), "utf8"));
  if (!Object.keys(platforms).length) {
    console.error(`No signed installers in ${dir}: was the dev updater key set for the build?`);
    process.exit(1);
  }

  const exists = run("gh", ["release", "view", TAG, "-R", REPO, "--json", "assets", "--jq", ".assets[].name"], true);
  const assets = exists ? exists.split("\n").filter(Boolean) : [];
  let previous: unknown = null;
  if (assets.includes("latest.json")) {
    const prev = join(dir, "previous.json");
    run("gh", ["release", "download", TAG, "-R", REPO, "-p", "latest.json", "-O", prev, "--clobber"], true);
    try { previous = JSON.parse(readFileSync(prev, "utf8")); } catch {}
  }

  const sha = run("git", ["rev-parse", "HEAD"])!.trim();
  const current: DevBuild = { build, version, commit, date: new Date().toISOString(), title: prTitle(run("git", ["log", "-1", "--format=%B", sha])!) };
  const kept = keptBuilds(assets, build);
  const builds = buildList(current, previous, kept);
  const feed = (list: DevBuild[]) => ({ version, notes: `${buildName(current)}: ${current.title}`, pub_date: current.date, platforms, builds: list });
  const feeds = [buildFeed(build), ...(needsLegacyFeed(assets, build) ? [legacyBuildFeed(build)] : [])];
  for (const f of feeds) writeFileSync(join(dir, f), JSON.stringify(feed([current]), null, 2));
  writeFileSync(join(dir, "latest.json"), JSON.stringify(feed(builds), null, 2));
  const upload = [...files.filter((f) => !f.endsWith(".sig")), ...feeds];
  const stale = staleAssets(assets, build);
  const notes = join(dir, "notes.md");
  writeFileSync(notes, releaseNotes(builds, [...new Set([...assets.filter((a) => !stale.includes(a)), ...upload])]));

  const ref = `repos/${REPO}/git/refs/tags/${TAG}`;
  if (run("gh", ["api", ref, "--silent"], true) === null) run("gh", ["api", `repos/${REPO}/git/refs`, "-f", `ref=refs/tags/${TAG}`, "-f", `sha=${sha}`, "--silent"]);
  else run("gh", ["api", "-X", "PATCH", ref, "-f", `sha=${sha}`, "-F", "force=true", "--silent"]);
  if (exists === null) {
    run("gh", ["release", "create", TAG, "-R", REPO, "--verify-tag", "--prerelease", "--latest=false", "--title", "Dev build", "--notes-file", notes]);
  }
  run("gh", ["release", "upload", TAG, "-R", REPO, "--clobber", ...upload.map((f) => join(dir, f))]);
  run("gh", ["release", "upload", TAG, "-R", REPO, "--clobber", join(dir, "latest.json")]);
  for (const a of stale) run("gh", ["release", "delete-asset", TAG, a, "-R", REPO, "-y"]);
  run("gh", ["release", "edit", TAG, "-R", REPO, "--prerelease", "--latest=false", "--title", "Dev build", "--notes-file", notes]);
  console.log(`Published ${buildName(current)}; kept builds ${kept.join(", ")}.`);
}

if (import.meta.main) {
  const [cmd, ...args] = process.argv.slice(2);
  if (cmd === "version") console.log(devVersion((run("git", ["tag", "--list", "v*"]) ?? "").split("\n"), Number(args[0])));
  else if (cmd === "conf") console.log(JSON.stringify(devConf(args[0], Number(args[1]), args[2] ?? "")));
  else if (cmd === "publish" && args.length === 4 && existsSync(args[0])) publish(args[0], args[1], Number(args[2]), args[3]);
  else {
    console.error("Usage: bun scripts/devChannel.ts version <run> | conf <version> <run> <pubkey> | publish <dir> <version> <run> <commit>");
    process.exit(1);
  }
}
