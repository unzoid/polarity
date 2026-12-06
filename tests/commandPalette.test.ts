import { describe, expect, test } from "bun:test";
import "./storageStub";
import { memoryStorage } from "./helpers/stubs";
import {
  buildPaletteCommands,
  clearRecentCommands,
  formatEpisodeTag,
  formatProgressPercent,
  fuzzyMatchToken,
  MAX_RECENT_COMMANDS,
  nextColorScheme,
  nextReduceMotion,
  nextScope,
  queryPaletteCommands,
  readRecentCommands,
  recordRecentCommand,
  scoreCommand,
  type PaletteDataInput,
} from "../src/lib/commands/palette";
import { isMac, MOD } from "../src/lib/platform/device";
import { actionFor, ACTIONS, comboOf, DEFAULT_BINDINGS, fromPortable, toPortable } from "../src/lib/settings/keybinds";
import { SETTINGS } from "../src/lib/settings/schema";
import type { Download } from "../src/lib/library/downloads";
import type { Playlist } from "../src/lib/library/playlists";
import type { LibraryItem, Progress } from "../src/lib/types";

const sampleProgress: Progress[] = [
  {
    metaId: "tt9200001",
    videoId: "tt9200001:2:4",
    type: "series",
    name: "Low Water Station",
    season: 2,
    episode: 4,
    episodeTitle: "High Tide",
    position: 1500,
    duration: 2400,
    updatedAt: 2000,
  },
  {
    metaId: "tt9100002",
    videoId: "tt9100002",
    type: "movie",
    name: "Northbound",
    position: 3600,
    duration: 7200,
    updatedAt: 1000,
  },
];

const sampleLibrary: LibraryItem[] = [
  { id: "tt9100001", type: "movie", name: "The Glass Orchard", addedAt: 500 },
  { id: "tt9200002", type: "series", name: "Blue Hour", addedAt: 400 },
];

const samplePlaylists: Playlist[] = [
  { id: "pl-1", name: "Rainy Night Films", items: [{ id: "tt9100001", type: "movie", name: "The Glass Orchard" }], updatedAt: 900 },
  { id: "pl-2", name: "Sci-Fi Queue", items: [], updatedAt: 800 },
];

const sampleDownloads: Download[] = [
  {
    id: "tt9200001:2:5",
    metaId: "tt9200001",
    type: "series",
    name: "Low Water Station",
    season: 2,
    episode: 5,
    episodeTitle: "Aftermath",
    quality: "1080p",
    file: "/offline/low-water-s2e5.mkv",
    received: 1_200_000_000,
    total: 1_200_000_000,
    state: "done",
    addedAt: 100,
  },
  {
    id: "tt9100003",
    metaId: "tt9100003",
    type: "movie",
    name: "Paper Lanterns",
    quality: "4K",
    file: "/offline/paper-lanterns.mkv",
    received: 450_000_000,
    total: 1_000_000_000,
    state: "downloading",
    addedAt: 90,
  },
];

const sampleInput: PaletteDataInput = {
  continueWatching: sampleProgress,
  library: sampleLibrary,
  playlists: samplePlaylists,
  downloads: sampleDownloads,
  settings: { colorScheme: "dark", hideEpisodeThumbs: false, reduceMotion: "system" },
  prefs: { animeEnabled: true, hideWatched: false, animeSkipFiller: true },
  tvModeAvailable: true,
  canOpenFiles: true,
  shortcuts: { search: ["Ctrl", "K"], toggleTv: ["F10"], openFile: ["Ctrl", "O"] },
};

describe("command palette keybinds", () => {
  const key = (k: string, mods: Partial<KeyboardEvent> = {}) =>
    ({ key: k, ctrlKey: false, altKey: false, shiftKey: false, metaKey: false, ...mods }) as KeyboardEvent;

  test("registers commandPalette under app group with Mod+p and normalized Mod+Shift+k without clashing with search", () => {
    const modShiftK = isMac ? "Shift+Meta+k" : "Ctrl+Shift+k";
    expect(ACTIONS.some((a) => a.id === "commandPalette" && a.group === "app")).toBe(true);
    expect(DEFAULT_BINDINGS.commandPalette).toEqual([`${MOD}+p`, modShiftK]);

    const modFlag = MOD === "Meta" ? { metaKey: true } : { ctrlKey: true };
    expect(comboOf(key("p", modFlag))).toBe(`${MOD}+p`);
    expect(comboOf(key("K", { ...modFlag, shiftKey: true }))).toBe(modShiftK);
    expect(comboOf(key("k", modFlag))).toBe(`${MOD}+k`);

    // macOS Shift+Meta ordering matches comboOf and portable round-trips cleanly across platforms
    expect(comboOf(key("K", { metaKey: true, shiftKey: true }))).toBe("Shift+Meta+k");
    expect(toPortable("Shift+Meta+k", "Meta")).toBe("Mod+Shift+k");
    expect(toPortable("Ctrl+Shift+k", "Ctrl")).toBe("Mod+Shift+k");
    expect(fromPortable("Mod+Shift+k", "Meta")).toBe("Shift+Meta+k");
    expect(fromPortable("Shift+Mod+k", "Meta")).toBe("Shift+Meta+k");
    expect(fromPortable("Mod+Shift+k", "Ctrl")).toBe("Ctrl+Shift+k");
    expect(fromPortable("Shift+Mod+k", "Ctrl")).toBe("Ctrl+Shift+k");

    expect(actionFor(key("p", modFlag), "app")).toBe("commandPalette");
    expect(actionFor(key("K", { ...modFlag, shiftKey: true }), "app")).toBe("commandPalette");
    expect(actionFor(key("k", modFlag), "app")).toBe("search");
    // Plain shifted punctuation (no chord modifier) stays unaffected
    expect(comboOf(key("?", { shiftKey: true }))).toBe("?");
  });
});

describe("fuzzy matching & ranking", () => {
  test("ranks exact > prefix > word boundary > substring > subsequence", () => {
    const exact = fuzzyMatchToken("Home", "home")!;
    const prefix = fuzzyMatchToken("Home Screen", "home")!;
    const wordStart = fuzzyMatchToken("Go Home Now", "home")!;
    const midSubstring = fuzzyMatchToken("Unshome", "home")!;
    const subseq = fuzzyMatchToken("Hardware Output Mode", "home")!;

    expect(exact).not.toBeNull();
    expect(prefix).not.toBeNull();
    expect(wordStart).not.toBeNull();
    expect(midSubstring).not.toBeNull();
    expect(subseq).not.toBeNull();

    expect(exact.score).toBeGreaterThan(prefix.score);
    expect(prefix.score).toBeGreaterThan(wordStart.score);
    expect(wordStart.score).toBeGreaterThan(midSubstring.score);
    expect(midSubstring.score).toBeGreaterThan(subseq.score);
  });

  test("returns accurate title character indices for highlighting", () => {
    const hit = fuzzyMatchToken("Skip Filler Episodes", "sfe")!;
    expect(hit).not.toBeNull();
    expect(hit.matches.map((i) => "Skip Filler Episodes"[i].toLowerCase())).toEqual(["s", "f", "e"]);
    expect(hit.matches).toEqual([0, 5, 12]);
  });

  test("rejects non-matching tokens and supports multi-token queries", () => {
    expect(fuzzyMatchToken("Downloads", "xyz")).toBeNull();
    const commands = buildPaletteCommands(sampleInput);
    const blur = commands.find((c) => c.id === "action:toggle-blur-thumbs")!;
    const hit = scoreCommand(blur, "blur thumb");
    expect(hit).not.toBeNull();
    expect(hit!.matches.length).toBeGreaterThan(0);
    expect(scoreCommand(blur, "blur nonexistent")).toBeNull();
  });

  test("exact navigation match outranks keyword-only setting matches", () => {
    const commands = buildPaletteCommands(sampleInput);
    const { flat } = queryPaletteCommands(commands, "home", "all");
    expect(flat[0].item.id).toBe("nav:home");
  });
});

describe("command building & formatting", () => {
  test("formats episode codes and progress percentages accurately", () => {
    expect(formatEpisodeTag(2, 4)).toBe("S2:E4");
    expect(formatEpisodeTag(undefined, 4)).toBeNull();
    expect(formatProgressPercent(1500, 2400)).toBe("63%");
    expect(formatProgressPercent(0, 0)).toBeNull();
    expect(nextColorScheme("dark")).toBe("light");
    expect(nextColorScheme("light")).toBe("system");
    expect(nextColorScheme("system")).toBe("dark");
    expect(nextReduceMotion("system")).toBe("on");
    expect(nextReduceMotion("on")).toBe("off");
    expect(nextReduceMotion("off")).toBe("system");
  });

  test("builds Continue Watching, Library, Playlists, Downloads, Navigation, Actions, and all Settings", () => {
    const commands = buildPaletteCommands(sampleInput);

    const cwSeries = commands.find((c) => c.id === "cw:tt9200001:tt9200001:2:4")!;
    expect(cwSeries.meta).toBe("S2:E4");
    expect(cwSeries.progress).toBeCloseTo(0.625, 3);
    expect(cwSeries.subtitle).toContain("High Tide");

    const cwMovie = commands.find((c) => c.id === "cw:tt9100002:tt9100002")!;
    expect(cwMovie.meta).toBeUndefined();
    expect(cwMovie.progress).toBe(0.5);
    expect(cwMovie.subtitle).toBe("Resume watching");

    // Library & Playlists
    expect(commands.find((c) => c.id === "lib:tt9100001")?.title).toBe("The Glass Orchard");
    expect(commands.find((c) => c.id === "pl:pl-1")?.meta).toBe("1 title");
    expect(commands.find((c) => c.id === "pl:pl-2")?.meta).toBe("0 titles");

    // Downloads: done plays offline, downloading navigates to downloads screen
    expect(commands.find((c) => c.id === "dl:tt9200001:2:5")?.payload.kind).toBe("playDownload");
    expect(commands.find((c) => c.id === "dl:tt9100003")?.payload.kind).toBe("navDownloads");
    expect(commands.find((c) => c.id === "dl:tt9100003")?.subtitle).toContain("Downloading 45%");

    // Anime nav respects animeEnabled
    expect(commands.some((c) => c.id === "nav:anime")).toBe(true);
    const noAnime = buildPaletteCommands({ ...sampleInput, prefs: { animeEnabled: false } });
    expect(noAnime.some((c) => c.id === "nav:anime")).toBe(false);

    // Shortcuts preserved
    expect(commands.find((c) => c.id === "nav:search")?.shortcut).toEqual(["Ctrl", "K"]);
    expect(commands.find((c) => c.id === "nav:tv-mode")?.shortcut).toEqual(["F10"]);
    expect(commands.find((c) => c.id === "action:open-file")?.shortcut).toEqual(["Ctrl", "O"]);

    // Every setting in SETTINGS is indexed
    const settingCommands = commands.filter((c) => c.group === "settings");
    expect(settingCommands.length).toBe(SETTINGS.length);
  });

  test("indexes settings by title and keywords for deep-linking", () => {
    const commands = buildPaletteCommands(sampleInput);
    const hwdec = queryPaletteCommands(commands, "hwdec", "settings");
    expect(hwdec.flat[0]?.item.id).toBe("set:hwdec");
    expect(hwdec.flat[0]?.item.payload).toEqual({ kind: "openSettings", page: "advanced", settingId: "hwdec" });

    const sdh = queryPaletteCommands(commands, "sdh", "all");
    expect(sdh.flat.some((r) => r.item.id === "set:preferSdh" && r.item.settingsPage === "subtitles")).toBe(true);
  });
});

describe("scope filtering & recent command ordering", () => {
  test("cycles scopes forward and backward cleanly", () => {
    expect(nextScope("all")).toBe("library");
    expect(nextScope("library")).toBe("navigate");
    expect(nextScope("navigate")).toBe("settings");
    expect(nextScope("settings")).toBe("actions");
    expect(nextScope("actions")).toBe("all");
    expect(nextScope("all", true)).toBe("actions");
    expect(nextScope("library", true)).toBe("all");
  });

  test("shows Recent first when empty, followed by Continue Watching and Navigate without duplicates", () => {
    const commands = buildPaletteCommands(sampleInput);
    const res = queryPaletteCommands(commands, "", "all", ["nav:downloads", "cw:tt9200001:tt9200001:2:4"]);

    expect(res.sections[0].id).toBe("recent");
    expect(res.sections[0].items.map((x) => x.entry.item.id)).toEqual([
      "nav:downloads",
      "cw:tt9200001:tt9200001:2:4",
    ]);
    expect(res.sections[1].id).toBe("continue");
    // Already in Recent -> not duplicated in Continue Watching or Navigate
    expect(res.sections[1].items.some((x) => x.entry.item.id === "cw:tt9200001:tt9200001:2:4")).toBe(false);
    const navSec = res.sections.find((s) => s.id === "navigate")!;
    expect(navSec.items.some((x) => x.entry.item.id === "nav:downloads")).toBe(false);
  });

  test("filters results strictly within active scope", () => {
    const commands = buildPaletteCommands(sampleInput);
    const onlyNav = queryPaletteCommands(commands, "down", "navigate");
    expect(onlyNav.flat.every((r) => r.item.scope === "navigate")).toBe(true);
    expect(onlyNav.flat[0].item.id).toBe("nav:downloads");

    const onlySettings = queryPaletteCommands(commands, "", "settings");
    expect(onlySettings.flat.length).toBe(SETTINGS.length);
    expect(onlySettings.sections.length).toBeGreaterThan(5);
  });

  test("records, deduplicates, caps, and clears recent commands in storage", () => {
    const store = memoryStorage();
    for (let i = 0; i < MAX_RECENT_COMMANDS + 3; i++) {
      recordRecentCommand(`cmd:${i}`, store);
    }
    const list = readRecentCommands(store);
    expect(list.length).toBe(MAX_RECENT_COMMANDS);
    expect(list[0]).toBe(`cmd:${MAX_RECENT_COMMANDS + 2}`);

    recordRecentCommand("cmd:5", store);
    const promoted = readRecentCommands(store);
    expect(promoted[0]).toBe("cmd:5");
    expect(promoted.filter((x) => x === "cmd:5").length).toBe(1);

    clearRecentCommands(store);
    expect(readRecentCommands(store)).toEqual([]);
  });
});
