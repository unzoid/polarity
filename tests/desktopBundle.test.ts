import { expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { buildEnv, channelOf, desktopEntry, fileName, fourNumbers, infoPlist, packageConfig, setupLists, versionOf, type ChannelName } from "../scripts/desktopBundle";
import { FEED, devFileName } from "../scripts/devChannel";
import { releaseFile } from "../scripts/releaseAssets";

const read = (path: string) => readFileSync(join(import.meta.dir, "..", path), "utf8").replaceAll("\r\n", "\n");
const conf = JSON.parse(read("src-tauri/tauri.conf.json"));
const channel = (name: ChannelName) => channelOf(read("desktop/crates/backend/src/channel.rs"), name);

test("the app has the names installed copies have, so an update takes their place and finds their data", () => {
  const [release, dev] = [channel("release"), channel("dev")];
  expect(release).toMatchObject({ name: "Polarity", id: "app.getpolar.desktop", folder: "app.getpolar.desktop", scheme: "polarity", program: "polar" });
  expect(dev).toMatchObject({ name: "Polarity Dev", id: "app.getpolar.desktop.dev", folder: "app.getpolar.desktop.dev", scheme: "polarity-dev", program: "polarity-dev" });
  // The Android app and the shell for working on its pages share them.
  expect(conf).toMatchObject({ productName: release.name, identifier: release.id });
  expect(conf.plugins["deep-link"].desktop.schemes).toEqual([release.scheme]);
  const shell = read("src-tauri/src/dev_channel.rs");
  for (const names of ["id", "scheme", "name"] as const) expect(shell).toContain(`if DEV { "${dev[names]}" } else { "${release[names]}" }`);
});

test("a build that somebody tries shares no name with an installed one", () => {
  const [release, dev, local] = [channel("release"), channel("dev"), channel("local")];
  for (const names of ["name", "id", "folder", "scheme", "program"] as const) expect(new Set([release[names], dev[names], local[names]]).size).toBe(3);
});

test("every app of a release has the same version", () => {
  const version = versionOf(read("desktop/Cargo.toml"));
  expect(version).toMatch(/^\d+\.\d+\.\d+$/);
  expect(versionOf(read("Cargo.toml"))).toBe(version);
  expect(read("crates/uniffi-bindgen/Cargo.toml")).toContain(`\nversion = "${version}"\n`);
  expect(conf.version).toBe(version);
  expect(JSON.parse(read("package.json")).version).toBe(version);
  for (const project of ["apple/project.yml", "apple-tv/project.yml"]) expect(read(project)).toContain(`MARKETING_VERSION: "${version}"`);
});

test("a release and the dev channel know every file by its name", () => {
  const ends = ["x64-setup.exe", "aarch64.dmg", "aarch64.app.tar.gz", "amd64.AppImage", "amd64.deb"];
  expect(ends.map((end) => releaseFile(fileName(channel("release"), "1.2.3", end), "1.2.3")?.name)).toEqual([
    "Polarity-1.2.3-Windows-x64-setup.exe",
    "Polarity-1.2.3-macOS-arm64.dmg",
    "Polarity-1.2.3-macOS-arm64.app.tar.gz",
    "Polarity-1.2.3-Linux-x64.AppImage",
    "Polarity-1.2.3-Linux-x64.deb",
  ]);
  expect(ends.map((end) => devFileName(fileName(channel("dev"), "1.2.4-dev.7", end), 7))).toEqual([
    "Polarity-Dev-Windows-x64-0007-setup.exe",
    "Polarity-Dev-macOS-arm64-0007.dmg",
    "Polarity-Dev-macOS-arm64-0007.app.tar.gz",
    "Polarity-Dev-Linux-x64-0007.AppImage",
    "Polarity-Dev-Linux-x64-0007.deb",
  ]);
});

test("a release updates from releases, a dev build from dev builds, and a local one not at all", () => {
  const text = JSON.stringify(conf);
  const { pubkey, endpoints } = conf.plugins.updater;
  expect(buildEnv("release", "1.2.3", text, {})).toEqual({ POLARITY_CHANNEL: "release", POLARITY_VERSION: "1.2.3", POLARITY_UPDATES: endpoints[0], POLARITY_UPDATES_KEY: pubkey });
  expect(endpoints).toEqual(["https://github.com/unzoid/polarity/releases/latest/download/latest.json"]);
  const dev = buildEnv("dev", "1.2.4-dev.7", text, { DEV_UPDATER_PUBLIC_KEY: " KEY\n", DEV_DISCORD_CLIENT_ID: "" });
  expect(dev).toEqual({ POLARITY_CHANNEL: "dev", POLARITY_VERSION: "1.2.4-dev.7", POLARITY_UPDATES: FEED, POLARITY_UPDATES_KEY: "KEY" });
  expect(() => buildEnv("dev", "1.2.4-dev.7", text, {})).toThrow("DEV_UPDATER_PUBLIC_KEY");
  expect(buildEnv("local", "1.2.3", text, { DEV_UPDATER_PUBLIC_KEY: "KEY" })).toEqual({});
});

test("the Windows setup goes through every file, folder and ending", () => {
  const lists = setupLists(["polar.exe", "licenses/mpv/COPYRIGHT.txt", "licenses/Polarity.txt"], ["mkv", "mp4"], "ABC", 2049);
  const items = (name: string) => [...new RegExp(`!macro ${name} WHAT\\n([\\s\\S]*?)!macroend`).exec(lists)![1].matchAll(/!insertmacro \$\{WHAT\} "([^"]+)"/g)].map((m) => m[1]);
  expect(items("EachFile")).toEqual(["polar.exe", "licenses\\mpv\\COPYRIGHT.txt", "licenses\\Polarity.txt"]);
  expect(items("EachFolder")).toEqual(["licenses", "licenses\\mpv"]);
  expect(items("EachFolderBack")).toEqual(["licenses\\mpv", "licenses"]);
  expect(items("EachKind")).toEqual(["mkv", "mp4"]);
  expect(lists).toContain('!define MPV "ABC"\n');
  expect(lists).toContain("!define KILOBYTES 3\n");
  expect([fourNumbers("0.26.0"), fourNumbers("0.26.1-dev.87")]).toEqual(["0.26.0.0", "0.26.1.87"]);
});

test("macOS knows the app by the names it had, with its links and films", () => {
  const plist = infoPlist(channel("dev"), "0.26.1-dev.87", "14.0");
  const value = (key: string) => new RegExp(`<key>${key}</key><string>([^<]*)</string>`).exec(plist)?.[1];
  expect([value("CFBundleIdentifier"), value("CFBundleName"), value("CFBundleExecutable")]).toEqual(["app.getpolar.desktop.dev", "Polarity Dev", "polarity-dev"]);
  expect([value("CFBundleShortVersionString"), value("CFBundleVersion"), value("LSMinimumSystemVersion")]).toEqual(["0.26.1-dev.87", "87", "14.0"]);
  expect(plist).toContain("<array><string>polarity-dev</string><string>stremio</string></array>");
  expect(plist).toContain("<string>public.movie</string>");
});

test("a Linux package takes the place of the one before it, and brings libmpv", () => {
  const from = { program: "p", icon: "i", entry: "e", licences: "l" };
  const release = packageConfig(channel("release"), "0.26.0", from);
  expect(release).toMatchObject({ name: "polarity", version: "0.26.0", maintainer: "getpolar" });
  expect(release.contents.map((file) => file.dst)).toEqual([
    "/usr/bin/polar",
    "/usr/share/icons/hicolor/512x512/apps/polar.png",
    "/usr/share/applications/Polarity.desktop",
    "/usr/share/doc/polarity/copyright",
  ]);
  expect(release.overrides.deb.depends[0]).toContain("libmpv2");
  expect(release.overrides.rpm.depends[0]).toContain("libmpv.so.2");
  expect(packageConfig(channel("dev"), "0.26.1-dev.87", from)).toMatchObject({ name: "polarity-dev", version: "0.26.1-dev.87" });
  const entry = desktopEntry(channel("release"));
  expect(entry).toContain("\nExec=polar %u\nIcon=polar\n");
  expect(entry).toContain("x-scheme-handler/polarity;");
});
