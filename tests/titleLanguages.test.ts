import { afterAll, beforeAll, describe, expect, test } from "bun:test";
import "./storageStub";
import { getPrefs } from "../src/lib/settings/prefs";
import { choicesOf, readSetting, settingDef } from "../src/lib/settings/schema";
import { autoPickOrder, defaultFilter } from "../src/lib/playback/sources";
import { NEUTRAL, scoreSources } from "../src/lib/playback/bestMatch";
import { rememberLanguage, settingsForTitle, titleIdOf, titleLanguages } from "../src/lib/playback/titleLanguages";
import type { RankedStream, Settings } from "../src/lib/types";

const g = globalThis as { window?: unknown };
const before = g.window;
beforeAll(() => { g.window ??= { screen: { width: 1920, height: 1080 }, devicePixelRatio: 1 }; });
afterAll(() => { if (before === undefined) delete g.window; else g.window = before; });

const BASE = { language: "en-US", animeAudioLanguage: "same", animeSubtitleLanguage: "same" } as Settings;
const split: Settings = { ...BASE, audioLanguage: "en", subtitleLanguage: "", animeAudioLanguage: "ja", animeSubtitleLanguage: "en" };
const same: Settings = { ...split, animeAudioLanguage: "same", animeSubtitleLanguage: "same" };
const orig: Settings = { ...same, audioLanguage: "original" };

const src = (name: string, languages: string[]): RankedStream => ({
  addon: "Open Films",
  stream: { url: `https://media.example.com/${name}.mkv`, name: "Open Films", title: name },
  quality: { resolution: 1080, hdr: false, dolbyVision: false, lowQualitySource: false, direct: true, languages, tags: [] },
  score: 0, label: name,
});
const dubbed = src("Tower.of.Glass.S01E01.1080p.DUB", ["en"]);
const original = src("Tower.of.Glass.S01E01.1080p", ["ja"]);
const italian = src("Night.Ferry.1080p.ITA", ["it"]);
const choices = (id: string, current: string) => {
  const c = settingDef(id).control;
  if (c?.kind !== "choice") throw new Error(id);
  return choicesOf(c, current).map((x) => x.value);
};
const best = (settings: Settings, anime: boolean, list: RankedStream[]) => {
  const scores = scoreSources(list, { ...NEUTRAL, audioLanguage: settingsForTitle(settings, anime)!.audioLanguage });
  return [...list].sort((a, b) => scores.get(b)!.score - scores.get(a)!.score)[0];
};

describe("titleLanguages & settingsForTitle", () => {
  test("resolves anime, general, same-as-other, original, explicit default, and legacy settings", () => {
    expect(titleLanguages(split, true)).toEqual({ audio: "ja", subtitle: "en" });
    expect(titleLanguages(split, false)).toEqual({ audio: "en", subtitle: "" });
    expect(titleLanguages({ ...split, audioLanguage: "it", subtitleLanguage: "it" }, false)).toEqual({ audio: "it", subtitle: "it" });
    expect(titleLanguages(same, true)).toEqual({ audio: "en", subtitle: "" });
    const older = { ...split } as Partial<Settings>;
    delete older.animeAudioLanguage;
    delete older.animeSubtitleLanguage;
    expect(titleLanguages(older as Settings, true)).toEqual({ audio: "en", subtitle: "" });
    expect(titleLanguages({ ...split, animeAudioLanguage: "original" }, true, "ko").audio).toBe("ko");
    expect(titleLanguages({ ...split, animeAudioLanguage: "original" }, true).audio).toBe("ja");
    expect(titleLanguages({ ...split, animeAudioLanguage: "", animeSubtitleLanguage: "" }, true)).toEqual({ audio: "", subtitle: "" });
    expect({ ...settingsForTitle(split, true)!, audioLanguage: "en", subtitleLanguage: "" }).toEqual(split);
    expect(settingsForTitle(split, false)).toBe(split);
  });

  test("Original language under Subtitles & Audio (#326)", () => {
    expect(choices("audioLanguage", "").slice(0, 3)).toEqual(["", "original", "en"]);
    expect(choices("audioLanguage", "original").filter((v) => v === "original")).toEqual(["original"]);
    expect(titleLanguages(orig, false, "it").audio).toBe("it");
    expect(settingsForTitle(orig, false, "it")!.audioLanguage).toBe("it");
    expect(titleLanguages(orig, false).audio).toBe("");
    expect(settingsForTitle(orig, false)!.audioLanguage).toBe("");
    expect(titleLanguages(orig, true, "ko").audio).toBe("ko");
    expect(titleLanguages(orig, true).audio).toBe("ja");
    expect(titleLanguages({ ...orig, animeAudioLanguage: "en" }, true, "ja").audio).toBe("en");
  });
});

describe("source list, auto-pick, Best Match, and rememberLanguage", () => {
  test("filter, auto-pick, and Best Match follow the active title language", () => {
    expect(defaultFilter([dubbed, original], settingsForTitle(split, true)).lang).toBe("ja");
    expect(autoPickOrder([dubbed, original], settingsForTitle(split, true))[0]).toBe(original);
    const it = { ...split, audioLanguage: "it" };
    expect(defaultFilter([dubbed, italian], settingsForTitle(it, false)).lang).toBe("it");
    expect(autoPickOrder([dubbed, italian], settingsForTitle(it, false))[0]).toBe(italian);
    expect(defaultFilter([original, italian], settingsForTitle({ ...same, audioLanguage: "it" }, true)).lang).toBe("it");

    expect(best(split, true, [dubbed, original])).toBe(original);
    expect(best(split, false, [original, dubbed])).toBe(dubbed);
    expect(best(same, true, [original, dubbed])).toBe(dubbed);

    const forFilm = settingsForTitle(orig, false, "it");
    expect(defaultFilter([dubbed, italian], forFilm).lang).toBe("it");
    expect(autoPickOrder([dubbed, italian], forFilm)[0]).toBe(italian);
    const scores = scoreSources([dubbed, italian], { ...NEUTRAL, audioLanguage: forFilm!.audioLanguage });
    expect(scores.get(italian)!.score).toBeGreaterThan(scores.get(dubbed)!.score);
  });

  test("rememberLanguage routes picks to anime or general settings without overwriting matching original", () => {
    expect(rememberLanguage(split, true, undefined, { audioLanguage: "en" })).toEqual({ animeAudioLanguage: "en" });
    expect(rememberLanguage(split, true, undefined, { subtitleLanguage: "" })).toEqual({ animeSubtitleLanguage: "" });
    expect(rememberLanguage(split, false, undefined, { audioLanguage: "ja" })).toEqual({ audioLanguage: "ja" });
    expect(rememberLanguage(same, true, undefined, { audioLanguage: "ja", subtitleLanguage: "en" })).toEqual({ audioLanguage: "ja", subtitleLanguage: "en" });
    const aOrig = { ...split, animeAudioLanguage: "original" };
    expect(rememberLanguage(aOrig, true, "ko", { audioLanguage: "ko" })).toEqual({});
    expect(rememberLanguage(aOrig, true, undefined, { audioLanguage: "ja" })).toEqual({});
    expect(rememberLanguage(aOrig, true, "ko", { audioLanguage: "en" })).toEqual({ animeAudioLanguage: "en" });
    expect(rememberLanguage(orig, false, "it", { audioLanguage: "it" })).toEqual({});
    expect(rememberLanguage(orig, false, "it", { audioLanguage: "it", subtitleLanguage: "en" })).toEqual({ subtitleLanguage: "en" });
    expect(rememberLanguage(orig, false, "it", { audioLanguage: "en" })).toEqual({ audioLanguage: "en" });
    expect(rememberLanguage(orig, false, undefined, { audioLanguage: "en" })).toEqual({ audioLanguage: "en" });
    expect(rememberLanguage(orig, true, undefined, { audioLanguage: "ja" })).toEqual({});
  });
});

test("Settings → Anime defaults, choice ordering, and titleIdOf", () => {
  const older = { ...BASE } as Partial<Settings>;
  delete older.animeAudioLanguage;
  delete older.animeSubtitleLanguage;
  for (const id of ["animeAudioLanguage", "animeSubtitleLanguage"]) {
    expect(readSetting(settingDef(id), BASE, getPrefs())).toBe("same");
    expect(readSetting(settingDef(id), older as Settings, getPrefs())).toBe("same");
  }
  const audioList = choices("animeAudioLanguage", "same");
  expect(audioList.slice(0, 7)).toEqual(["same", "original", "ja", "en", "zh", "ko", ""]);
  for (const pinned of ["ja", "en", "zh", "ko"]) expect(audioList.filter((v) => v === pinned)).toEqual([pinned]);
  expect(audioList.slice(7)).toContain("fr");
  expect(choices("animeSubtitleLanguage", "same").slice(0, 3)).toEqual(["same", "", "en"]);
  expect(choices("animeAudioLanguage", "tl").filter((v) => v === "tl")).toEqual(["tl"]);
  expect(choices("animeAudioLanguage", "original").filter((v) => v === "original")).toEqual(["original"]);
  expect([titleIdOf("tt0000000:1:2"), titleIdOf("kitsu:12:3"), titleIdOf("tt0000000")]).toEqual(["tt0000000", "kitsu:12", "tt0000000"]);
});
