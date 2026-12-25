// Builds what people install of the desktop app (desktop/), for the system it runs on:
//
//   Windows  <Name>_<version>_x64-setup.exe, made by desktop/installer/polarity.nsi
//   macOS    <Name>_<version>_aarch64.dmg, and the .app.tar.gz installed copies update from
//   Linux    <Name>_<version>_amd64.AppImage and .deb, and for a release <Name>-<version>-1.x86_64.rpm
//
// Usage: bun scripts/desktopBundle.ts <release|dev|local> [--version <v>] [--out <dir>] [--no-build] [--no-account]
//          [--mpv <dir>]    the player: mpv.exe on Windows, libmpv.2.dylib and what it needs on macOS.
//                           Without it, fetch-mpv.ts and bundle-libmpv.ts put it in src-tauri/vendor.
//          [--nsis <file>]  another makensis.exe than the pinned one
//
// `release` and `dev` take the place of the copies people have. `local` is for trying a build: it goes
// beside them under a name of its own and looks for no updates. Files that copies update from are signed
// when TAURI_SIGNING_PRIVATE_KEY is set.
import { spawnSync, type SpawnSyncOptions } from "node:child_process";
import { createHash } from "node:crypto";
import { chmodSync, copyFileSync, cpSync, existsSync, mkdirSync, readdirSync, readFileSync, rmSync, statSync, symlinkSync, writeFileSync } from "node:fs";
import { basename, dirname, join, resolve } from "node:path";
import { requireAccountEnv } from "./accountEnv";
import { FEED } from "./devChannel";

const root = join(import.meta.dir, "..");
const desktop = join(root, "desktop");
const vendor = join(root, "src-tauri", "vendor");

export type ChannelName = "release" | "dev" | "local";
const CHANNELS: ChannelName[] = ["release", "dev", "local"];

/** The names the app goes by in a channel. */
export interface Channel {
  name: string;
  id: string;
  scheme: string;
  folder: string;
  program: string;
  page: string;
}

/** Reads them from desktop/crates/backend/src/channel.rs, so the app and what installs it can't disagree. */
export function channelOf(source: string, channel: ChannelName): Channel {
  const block = new RegExp(`pub const ${channel.toUpperCase()}: Channel = Channel \\{\\n([\\s\\S]*?)\\n\\};`).exec(source)?.[1];
  if (!block) throw new Error(`channel.rs has no ${channel}`);
  const named = (field: string) => {
    // Where Linux has a name of its own, that of Windows and macOS comes last.
    const value = new RegExp(`^ *${field}: .*"([^"]+)"[^"]*$`, "m").exec(block)?.[1];
    if (!value) throw new Error(`channel.rs has no ${field} for ${channel}`);
    return value;
  };
  return { name: named("name"), id: named("id"), scheme: named("scheme"), folder: named("folder"), program: named("program"), page: named("page") };
}

/** The endings of the files the app opens as films, from desktop/crates/backend/src/files.rs. */
export function filmEndings(source: string): string[] {
  const list = /const FILMS: &\[&str\] = &\[([\s\S]*?)\];/.exec(source)?.[1] ?? "";
  const endings = [...list.matchAll(/"([^"]+)"/g)].map((m) => m[1]);
  if (!endings.length) throw new Error("files.rs has no FILMS");
  return endings;
}

export function versionOf(manifest: string): string {
  const version = /^\[workspace\.package\]\n(?:[^[].*\n)*?version = "([^"]+)"/m.exec(manifest.replaceAll("\r\n", "\n"))?.[1];
  if (!version) throw new Error("desktop/Cargo.toml has no version");
  return version;
}

/** The build number at the end of a dev version: 87 of 0.25.1-dev.87. */
const buildNumber = (version: string) => /-.*?(\d+)$/.exec(version)?.[1];

/** Windows wants four numbers. The last one is that of a dev build. */
export const fourNumbers = (version: string) => `${version.split("-")[0]}.${buildNumber(version) ?? 0}`;

/** What a built file is called, by the end of its name. scripts/releaseAssets.ts and devChannel.ts know these. */
export const fileName = (channel: Channel, version: string, end: string) => `${channel.name.replaceAll(" ", "-")}_${version}_${end}`;

/** What a build of the app is told, beside what cargo knows. */
export function buildEnv(name: ChannelName, version: string, tauriConf: string, env: Record<string, string | undefined>): Record<string, string> {
  if (name === "local") return {};
  const common = { POLARITY_CHANNEL: name, POLARITY_VERSION: version };
  if (name === "release") {
    const { pubkey, endpoints } = JSON.parse(tauriConf).plugins.updater;
    return { ...common, POLARITY_UPDATES: endpoints[0], POLARITY_UPDATES_KEY: pubkey };
  }
  const key = env.DEV_UPDATER_PUBLIC_KEY?.trim();
  if (!key) throw new Error("DEV_UPDATER_PUBLIC_KEY isn't set: installed dev builds would refuse every update");
  const discord = env.DEV_DISCORD_CLIENT_ID?.trim();
  return { ...common, POLARITY_UPDATES: FEED, POLARITY_UPDATES_KEY: key, ...(discord ? { POLARITY_DISCORD: discord } : {}) };
}

const FILMS = ["x-matroska", "mp4", "webm", "quicktime", "x-msvideo", "mpeg", "mp2t", "ogg", "x-ms-wmv", "x-flv"].map((kind) => `video/${kind}`);
const COMMENT = "A player and library for films, shows and anime";

/**
 * What desktop/installer/polarity.nsi goes through: every file, every folder and every ending. `hash` is
 * the SHA-256 of mpv.exe, which stays where it is when a copy has the same one.
 */
export function setupLists(files: string[], endings: string[], hash: string, bytes: number): string {
  const back = (path: string) => path.replaceAll("/", "\\");
  const folders = [...new Set(files.flatMap((file) => file.split("/").slice(0, -1).map((_, at, parts) => parts.slice(0, at + 1).join("/"))))].sort();
  const macro = (name: string, items: string[]) => `!macro ${name} WHAT\n${items.map((item) => `  !insertmacro \${WHAT} "${item}"\n`).join("")}!macroend\n`;
  return [
    macro("EachFile", files.map(back)),
    macro("EachFolder", folders.map(back)),
    macro("EachFolderBack", folders.map(back).reverse()),
    macro("EachKind", endings),
    `!define MPV "${hash}"\n!define KILOBYTES ${Math.ceil(bytes / 1024)}\n`,
  ].join("");
}

const xml = (text: string) => text.replaceAll("&", "&amp;").replaceAll("<", "&lt;");

export function infoPlist(channel: Channel, version: string, minimum: string): string {
  const texts: Record<string, string> = {
    CFBundleIdentifier: channel.id,
    CFBundleName: channel.name,
    CFBundleDisplayName: channel.name,
    CFBundleExecutable: channel.program,
    CFBundleIconFile: "polarity",
    CFBundleInfoDictionaryVersion: "6.0",
    CFBundlePackageType: "APPL",
    CFBundleShortVersionString: version,
    CFBundleVersion: buildNumber(version) ?? version,
    LSApplicationCategoryType: "public.app-category.entertainment",
    LSMinimumSystemVersion: minimum,
  };
  return `<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
${Object.entries(texts)
  .map(([key, value]) => `<key>${key}</key><string>${xml(value)}</string>`)
  .join("\n")}
<key>NSHighResolutionCapable</key><true/>
<key>CFBundleURLTypes</key><array><dict>
<key>CFBundleURLName</key><string>${channel.id}</string>
<key>CFBundleURLSchemes</key><array><string>${channel.scheme}</string><string>stremio</string></array>
</dict></array>
<key>CFBundleDocumentTypes</key><array><dict>
<key>CFBundleTypeName</key><string>Film</string>
<key>CFBundleTypeRole</key><string>Viewer</string>
<key>LSHandlerRank</key><string>Alternate</string>
<key>LSItemContentTypes</key><array><string>public.movie</string><string>org.matroska.mkv</string></array>
</dict></array>
</dict></plist>
`;
}

export const desktopEntry = (channel: Channel) => `[Desktop Entry]
Type=Application
Name=${channel.name}
Comment=${COMMENT}
Exec=${channel.program} %u
Icon=${channel.program}
Terminal=false
StartupWMClass=${channel.id}
Categories=AudioVideo;Video;Player;
MimeType=${FILMS.join(";")};x-scheme-handler/${channel.scheme};
`;

/**
 * What nfpm makes a .deb and a .rpm of. The package, its program, its icon and its entry in the menu have
 * the names they had before, so a new one takes the place of the old one.
 */
export function packageConfig(channel: Channel, version: string, from: { program: string; icon: string; entry: string; licences: string }) {
  const name = channel.name.toLowerCase().replaceAll(" ", "-");
  return {
    name,
    arch: "amd64",
    platform: "linux",
    version,
    // Dev builds count on after the ones before, which 0.25.1~dev.87 would not.
    version_schema: "none",
    section: "video",
    priority: "optional",
    maintainer: "getpolar",
    vendor: "getpolar",
    description: COMMENT,
    homepage: channel.page,
    license: "MIT",
    contents: [
      { src: from.program, dst: `/usr/bin/${channel.program}`, file_info: { mode: 0o755 } },
      { src: from.icon, dst: `/usr/share/icons/hicolor/512x512/apps/${channel.program}.png`, file_info: { mode: 0o644 } },
      { src: from.entry, dst: `/usr/share/applications/${channel.name}.desktop`, file_info: { mode: 0o644 } },
      { src: from.licences, dst: `/usr/share/doc/${name}/copyright`, file_info: { mode: 0o644 } },
    ],
    overrides: {
      deb: { depends: ["libmpv2 | libmpv1", "libfontconfig1", "libudev1", "libxkbcommon0", "libxkbcommon-x11-0", "libvulkan1 | libegl1"] },
      rpm: { depends: ["libmpv.so.2()(64bit)", "libfontconfig.so.1()(64bit)", "libudev.so.1()(64bit)", "libxkbcommon.so.0()(64bit)", "libxkbcommon-x11.so.0()(64bit)"] },
    },
    rpm: { group: "Applications/Multimedia" },
  };
}

// ---- From here on, what only the build itself does.

/** Tools of others, at the versions they were checked with. */
const TOOLS = {
  nsis: { url: "https://github.com/tauri-apps/binary-releases/releases/download/nsis-3.13/nsis-3.13.zip", sha256: "ba63dffc4410ee89193e1cb5a41989991bd77c61068da17e3156d136b7b0b3d8" },
  nfpm: { url: "https://github.com/goreleaser/nfpm/releases/download/v2.49.2/nfpm_2.49.2_Linux_x86_64.tar.gz", sha256: "494554fc9105c0bcea5c5e8e6cb9b4ac155ff5b22f27501c9e9e8d8803ca1c15" },
  linuxdeploy: {
    url: "https://github.com/linuxdeploy/linuxdeploy/releases/download/1-alpha-20251107-1/linuxdeploy-x86_64.AppImage",
    sha256: "c20cd71e3a4e3b80c3483cef793cda3f4e990aca14014d23c544ca3ce1270b4d",
  },
  appImage: { url: "https://github.com/AppImage/type2-runtime/releases/download/20251108/runtime-x86_64", sha256: "2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d" },
};

const fail: (why: string) => never = (why) => {
  console.error(`\ndesktopBundle: ${why}\n`);
  return process.exit(1) as never;
};

function run(program: string, args: string[], options: SpawnSyncOptions = {}): string {
  const done = spawnSync(program, args, { cwd: desktop, encoding: "utf8", maxBuffer: 1 << 28, stdio: ["ignore", "pipe", "inherit"], ...options });
  if (done.error || done.status !== 0) fail(`${basename(program)} ${args[0] ?? ""} failed${done.error ? `: ${done.error.message}` : ""}${done.stdout ? `\n${`${done.stdout}`.slice(-2000)}` : ""}`);
  return `${done.stdout ?? ""}`;
}

const hashOf = (bytes: Uint8Array) => createHash("sha256").update(bytes).digest("hex");

async function tool(name: keyof typeof TOOLS): Promise<string> {
  const { url, sha256 } = TOOLS[name];
  const file = join(desktop, "target", "tools", basename(url));
  if (existsSync(file) && hashOf(readFileSync(file)) === sha256) return file;
  for (let attempt = 1; ; attempt++) {
    const bytes = await fetch(url).then(
      async (r) => (r.ok ? new Uint8Array(await r.arrayBuffer()) : undefined),
      () => undefined,
    );
    if (bytes && hashOf(bytes) === sha256) {
      mkdirSync(dirname(file), { recursive: true });
      writeFileSync(file, bytes);
      chmodSync(file, 0o755);
      return file;
    }
    if (attempt === 3) fail(bytes ? `${url} isn't the file that was checked` : `${url} can't be fetched`);
    await Bun.sleep(attempt * 3000);
  }
}

/** Unpacks an archive into a folder of its own beside it. */
function unpack(archive: string): string {
  const into = `${archive}.d`;
  rmSync(into, { recursive: true, force: true });
  mkdirSync(into, { recursive: true });
  // Windows' own tar also reads zips. The one of Git does not.
  run(process.platform === "win32" ? join(process.env.SystemRoot ?? "C:\\Windows", "System32", "tar.exe") : "tar", ["-xf", archive, "-C", into]);
  return into;
}

/** The licence of everything that is built into the app, each text once. */
export function licences(): string {
  const target = /^host: (.+)$/m.exec(run("rustc", ["-vV"]))![1];
  const tree = run("cargo", ["tree", "--locked", "-p", "polarity", "--target", target, "-e", "normal", "--prefix", "none", "--format", "{p}"]);
  const used = new Set(tree.split(/\r?\n/).map((line) => line.split(" ").slice(0, 2).join(" ")));
  const { packages } = JSON.parse(run("cargo", ["metadata", "--locked", "--format-version", "1", "--filter-platform", target])) as {
    packages: { name: string; version: string; license?: string; repository?: string; manifest_path: string; source?: string }[];
  };
  const texts = new Map<string, Set<string>>();
  const add = (text: string, who: string) => {
    const plain = text.replaceAll("\r\n", "\n").trim();
    texts.set(plain, (texts.get(plain) ?? new Set()).add(who));
  };
  const inside = (folder: string) => readdirSync(folder).filter((file) => /^(licen[cs]e|copying|notice|ofl|copyright)/i.test(file) && statSync(join(folder, file)).isFile());
  for (const own of packages.filter((own) => used.has(`${own.name} v${own.version}`))) {
    let folder = dirname(own.manifest_path);
    // Those of this repository share the licence of a folder above them.
    while (!own.source && !inside(folder).length && resolve(folder) !== resolve(root) && dirname(folder) !== folder) folder = dirname(folder);
    const who = `${own.name} ${own.version} (${own.license ?? "see below"})`;
    const files = inside(folder);
    for (const file of files) add(readFileSync(join(folder, file), "utf8"), who);
    if (!files.length) add(`Under ${own.license ?? "its own licence"}. ${own.repository ?? ""}`, who);
  }
  add(readFileSync(join(desktop, "vendor/glass/crates/uiui_shaders/wgsl/ipr/LICENSE"), "utf8"), "UiUi shaders");
  add(readFileSync(join(desktop, "vendor/glass/crates/uiui/fonts/LICENSE.txt"), "utf8"), "Inter");
  add(readFileSync(join(desktop, "crates/app/fonts/PolaritySans-OFL.txt"), "utf8"), "Polarity Sans");
  add(readFileSync(join(desktop, "crates/app/fonts/PolaritySans-FONTLOG.txt"), "utf8"), "Polarity Sans");
  add(readFileSync(join(root, "src-tauri/fonts/OFL.txt"), "utf8"), "OpenDyslexic");
  const line = "=".repeat(100);
  return [...texts].map(([text, who]) => `${line}\n${[...who].join("\n")}\n${line}\n\n${text}\n`).join("\n\n");
}

/** Every file under a folder, as paths with slashes. */
const filesIn = (folder: string, under = ""): string[] =>
  readdirSync(join(folder, under), { withFileTypes: true }).flatMap((entry) => {
    const path = under ? `${under}/${entry.name}` : entry.name;
    return entry.isDirectory() ? filesIn(folder, path) : [path];
  });

/** Copies the player: its programs and libraries beside the app, and its licences to theirs. */
function putPlayer(from: string, beside: string, licencesTo: string) {
  mkdirSync(licencesTo, { recursive: true });
  for (const file of readdirSync(from)) {
    if (/\.(exe|dll|dylib)$/.test(file)) copyFileSync(join(from, file), join(beside, file));
    else if (/\.(txt|md)$/.test(file)) copyFileSync(join(from, file), join(licencesTo, file));
  }
  if (existsSync(join(from, "licenses"))) cpSync(join(from, "licenses"), licencesTo, { recursive: true });
}

interface Build {
  channel: Channel;
  version: string;
  /** Where cargo puts what it built. */
  built: string;
  /** A folder for what lies between. */
  work: string;
  out: string;
  icon: string;
  licences: string;
  options: Options;
}

interface Options {
  name: ChannelName;
  version?: string;
  out?: string;
  mpv?: string;
  nsis?: string;
  builds: boolean;
  hasAccounts: boolean;
}

/**
 * Packs all files of a folder into a setup for Windows. `more` overrides what desktop/installer/polarity.nsi is
 * told, such as its places in a test.
 */
export async function makeSetup(files: string, channel: Channel, version: string, out: string, more: Record<string, string>, nsis?: string) {
  const listed = filesIn(files);
  const bytes = listed.reduce((sum, file) => sum + statSync(join(files, file)).size, 0);
  const endings = filmEndings(readFileSync(join(desktop, "crates/backend/src/files.rs"), "utf8"));
  const lists = `${files}.nsh`;
  writeFileSync(lists, setupLists(listed, endings, hashOf(readFileSync(join(files, "mpv.exe"))), bytes));
  const defines = {
    NAME: channel.name,
    ID: channel.id,
    PROGRAM: channel.program,
    SCHEME: channel.scheme,
    FOLDER: channel.folder,
    PLACE: `$LOCALAPPDATA\\${channel.name}`,
    VERSION: version,
    NUMBERS: fourNumbers(version),
    FILES: files,
    LISTS: lists,
    ICON: join(desktop, "crates/app/windows/polarity.ico"),
    OUT: out,
    ...more,
  };
  const program = nsis ?? join(unpack(await tool("nsis")), "nsis-3.13", "makensis.exe");
  run(program, ["/V2", ...Object.entries(defines).map(([key, value]) => `/D${key}=${value}`), join(desktop, "installer", "polarity.nsi")]);
}

async function bundleWindows({ channel, version, built, work, out, licences, options }: Build): Promise<string[]> {
  const files = join(work, "files");
  mkdirSync(join(files, "licenses"), { recursive: true });
  copyFileSync(join(built, "polarity.exe"), join(files, `${channel.program}.exe`));
  copyFileSync(join(built, "polarity_film.dll"), join(files, "polarity_film.dll"));
  putPlayer(options.mpv ?? join(vendor, "mpv"), files, join(files, "licenses", "mpv"));
  writeFileSync(join(files, "licenses", "Polarity.txt"), licences);
  const player = join(files, "mpv.exe");
  if (!existsSync(player) || statSync(player).size < 1 << 20) fail("there is no real mpv.exe: see scripts/fetch-mpv.ts");

  const setup = join(out, fileName(channel, version, "x64-setup.exe"));
  // The usual place of a local build is already where its cache goes.
  const place = options.name === "local" ? { PLACE: `$LOCALAPPDATA\\Programs\\${channel.name}` } : {};
  await makeSetup(files, channel, version, setup, place, options.nsis);
  return [setup];
}

function bundleMac({ channel, version, built, work, out, licences, options }: Build): string[] {
  const player = options.mpv ?? join(vendor, "libmpv");
  if (!existsSync(join(player, "libmpv.2.dylib"))) fail("there is no libmpv.2.dylib: see scripts/bundle-libmpv.ts");
  const app = join(work, `${channel.name}.app`);
  const contents = join(app, "Contents");
  const [programs, libraries, resources] = ["MacOS", "Frameworks", "Resources"].map((folder) => join(contents, folder));
  for (const folder of [programs, libraries, join(resources, "licenses")]) mkdirSync(folder, { recursive: true });
  copyFileSync(join(built, "polarity"), join(programs, channel.program));
  chmodSync(join(programs, channel.program), 0o755);
  copyFileSync(join(desktop, "crates/app/icons/polarity.icns"), join(resources, "polarity.icns"));
  putPlayer(player, libraries, join(resources, "licenses", "mpv"));
  writeFileSync(join(resources, "licenses", "Polarity.txt"), licences);
  writeFileSync(join(contents, "Info.plist"), infoPlist(channel, version, minimumMac(player)));

  // Without an identity the app runs elsewhere once its user allows it. The entitlement lets it load libmpv.
  const identity = process.env.APPLE_SIGNING_IDENTITY?.trim() || "-";
  const sign = ["--force", "--sign", identity, ...(identity === "-" ? [] : ["--options", "runtime", "--timestamp"])];
  for (const file of readdirSync(libraries)) run("codesign", [...sign, join(libraries, file)]);
  run("codesign", [...sign, "--entitlements", join(root, "src-tauri/entitlements.plist"), app]);
  run("codesign", ["--verify", "--deep", "--strict", app]);

  const arch = process.arch === "arm64" ? "aarch64" : "x64";
  const update = join(out, fileName(channel, version, `${arch}.app.tar.gz`));
  // Without this, tar adds a file of macOS' own for every one that has more to say about itself.
  run("tar", ["-czf", update, "-C", work, basename(app)], { env: { ...process.env, COPYFILE_DISABLE: "1" } });

  const image = join(out, fileName(channel, version, `${arch}.dmg`));
  const stage = join(work, "image");
  mkdirSync(stage);
  run("cp", ["-R", app, stage]);
  symlinkSync("/Applications", join(stage, "Applications"));
  const create = ["create", "-volname", channel.name, "-srcfolder", stage, "-fs", "HFS+", "-format", "UDZO", "-ov", image];
  // macOS sometimes still looks at what was just copied, and says it is busy.
  for (let attempt = 1; spawnSync("hdiutil", create, { stdio: "inherit" }).status !== 0; attempt++) {
    if (attempt === 5) fail("hdiutil can't make the disk image");
    Bun.sleepSync(attempt * 2000);
  }
  return [update, image];
}

/** The oldest macOS the bundled libraries run on, which bundle-libmpv.ts found out. */
export function minimumMac(player: string): string {
  const conf = join(player, "tauri.conf.json");
  return (existsSync(conf) && JSON.parse(readFileSync(conf, "utf8")).bundle?.macOS?.minimumSystemVersion) || "12.0";
}

async function bundleLinux({ channel, version, built, work, out, icon, licences, options }: Build): Promise<string[]> {
  const from = { program: join(work, channel.program), icon: join(work, `${channel.program}.png`), entry: join(work, `${channel.name}.desktop`), licences: join(work, "copyright") };
  copyFileSync(join(built, "polarity"), from.program);
  chmodSync(from.program, 0o755);
  copyFileSync(icon, from.icon);
  writeFileSync(from.entry, desktopEntry(channel));
  writeFileSync(from.licences, licences);

  const config = join(work, "package.json");
  writeFileSync(config, JSON.stringify(packageConfig(channel, version, from), null, 2));
  const nfpm = join(unpack(await tool("nfpm")), "nfpm");
  const deb = join(out, fileName(channel, version, "amd64.deb"));
  run(nfpm, ["package", "--config", config, "--packager", "deb", "--target", deb]);
  // A version with a dash is none for a .rpm, and dev builds never had one.
  const rpm = join(out, `${channel.name}-${version}-1.x86_64.rpm`);
  if (options.name === "release") run(nfpm, ["package", "--config", config, "--packager", "rpm", "--target", rpm]);

  const image = join(out, fileName(channel, version, "amd64.AppImage"));
  const folder = join(work, "AppDir");
  mkdirSync(join(folder, "usr/share/doc/polarity"), { recursive: true });
  copyFileSync(from.licences, join(folder, "usr/share/doc/polarity/copyright"));
  // libmpv is left to the system, as it draws on the graphics drivers there. All else that is missing on some
  // systems goes along.
  run(await tool("linuxdeploy"), ["--appdir", folder, "--executable", from.program, "--desktop-file", from.entry, "--icon-file", from.icon, "--output", "appimage"], {
    env: { ...process.env, APPIMAGE_EXTRACT_AND_RUN: "1", ARCH: "x86_64", NO_STRIP: "1", LDAI_OUTPUT: image, LDAI_RUNTIME_FILE: await tool("appImage"), LDAI_NO_APPSTREAM: "1" },
  });
  return [image, deb, ...(options.name === "release" ? [rpm] : [])];
}

/** The ends of the files that installed copies update from. */
const UPDATES = /(-setup\.exe|\.app\.tar\.gz|\.AppImage)$/;

async function main(options: Options) {
  const { platform } = process;
  if (options.name === "release" && options.builds) requireAccountEnv(root, new Set(options.hasAccounts ? [] : ["--no-account"]));
  const channel = channelOf(readFileSync(join(desktop, "crates/backend/src/channel.rs"), "utf8"), options.name);
  const version = options.version ?? versionOf(readFileSync(join(desktop, "Cargo.toml"), "utf8"));

  // The player first: without it there is nothing to build.
  if (!options.mpv && platform === "win32") run(process.execPath, [join(root, "scripts/fetch-mpv.ts"), ...(options.name === "local" ? ["--dev"] : [])], { cwd: root, stdio: "inherit" });
  if (!options.mpv && platform === "darwin" && !existsSync(join(vendor, "libmpv/libmpv.2.dylib"))) run(process.execPath, [join(root, "scripts/bundle-libmpv.ts")], { cwd: root, stdio: "inherit" });

  if (options.builds) {
    const env = { ...process.env, ...buildEnv(options.name, version, readFileSync(join(root, "src-tauri/tauri.conf.json"), "utf8"), process.env) };
    if (platform === "darwin") env.MACOSX_DEPLOYMENT_TARGET ??= minimumMac(options.mpv ?? join(vendor, "libmpv"));
    run("cargo", ["build", "--release", "--locked", "-p", "polarity", "-p", "polarity-film"], { env, stdio: "inherit" });
  }

  const target = process.env.CARGO_TARGET_DIR ? resolve(desktop, process.env.CARGO_TARGET_DIR) : join(desktop, "target");
  const [work, out] = [join(target, "bundle", "work"), resolve(options.out ?? join(target, "bundle"))];
  rmSync(work, { recursive: true, force: true });
  for (const folder of [work, out]) mkdirSync(folder, { recursive: true });
  const build: Build = { channel, version, work, out, options, built: join(target, "release"), icon: join(desktop, "crates/app/icons/polarity.png"), licences: licences() };
  const files = platform === "win32" ? await bundleWindows(build) : platform === "darwin" ? bundleMac(build) : await bundleLinux(build);
  rmSync(work, { recursive: true, force: true });

  const signs = !!process.env.TAURI_SIGNING_PRIVATE_KEY;
  for (const file of files) {
    if (signs && UPDATES.test(file)) run(process.execPath, ["x", "tauri", "signer", "sign", "--app-version", version, file], { cwd: root });
    console.log(`${file} (${(statSync(file).size / 1e6).toFixed(1)} MB)`);
  }
  if (!signs && options.name !== "local") console.warn("TAURI_SIGNING_PRIVATE_KEY isn't set: no installed copy will update to this build.");
}

function parse(args: string[]): Options | undefined {
  const [name, ...rest] = args;
  if (!CHANNELS.includes(name as ChannelName)) return undefined;
  const options: Options = { name: name as ChannelName, builds: true, hasAccounts: true };
  while (rest.length) {
    const flag = rest.shift()!;
    if (flag === "--no-build") options.builds = false;
    else if (flag === "--no-account") options.hasAccounts = false;
    else if (["--version", "--out", "--mpv", "--nsis"].includes(flag) && rest.length) options[flag.slice(2) as "version" | "out" | "mpv" | "nsis"] = rest.shift()!;
    else return undefined;
  }
  return options;
}

if (import.meta.main) {
  const options = parse(process.argv.slice(2));
  if (!options) fail("Usage: bun scripts/desktopBundle.ts <release|dev|local> [--version <v>] [--out <dir>] [--no-build] [--no-account] [--mpv <dir>] [--nsis <file>]");
  await main(options);
}
