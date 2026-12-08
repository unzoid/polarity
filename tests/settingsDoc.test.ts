import { afterAll, beforeAll, describe, expect, test } from "bun:test";
import { setDefaultRoundsForTests } from "../src/lib/account/secrets";
import { changedFrom, firstDoc, fromWire, mergeDocs, sameDoc, sealing, synced, toWire, withDefaults, withUnknown, type Doc } from "../src/lib/account/settingsDoc";

let restoreRounds: (() => void) | undefined;
beforeAll(() => { restoreRounds = setDefaultRoundsForTests(1_000); });
afterAll(() => { restoreRounds?.(); });

const defaults = { autoplayNext: true, seekStep: 10, subtitleStyle: { size: 1, color: "#FFFFFF" }, tmdbKey: null, metadataSource: "cinemeta" };
const read = (v: Record<string, unknown>) => ({
  settings: (v.settings ?? {}) as Record<string, unknown>,
  keybinds: (v.keybinds ?? {}) as Record<string, string[]>,
  prefs: (v.prefs ?? {}) as Record<string, unknown>,
});
const doc = (settings: Record<string, unknown>, more: Partial<Doc> = {}): Doc => ({ settings, keybinds: {}, prefs: {}, ...more });
const secrets = (addons: string[], keys: Record<string, string> = {}) => ({ keys, addons });

describe("settings document wire format & sealing (I-009, #89)", () => {
  test("diffs against defaults, restores defaults, strips legacy secrets, and compares order-independently", async () => {
    const now = { autoplayNext: true, seekStep: 30, subtitleStyle: { color: "#FFFFFF", size: 1 }, tmdbKey: "secret", metadataSource: "tmdb" };
    expect(changedFrom(now, defaults, synced)).toEqual({ seekStep: 30 });
    expect(changedFrom({ ...now, subtitleStyle: { size: 2, color: "#FFFFFF" } }, defaults, synced)).toEqual({ seekStep: 30, subtitleStyle: { size: 2, color: "#FFFFFF" } });
    expect(withDefaults({ seekStep: 30, unknown: 1 }, defaults, synced)).toEqual({ autoplayNext: true, seekStep: 30, subtitleStyle: { size: 1, color: "#FFFFFF" } });

    const legacy = await fromWire({ settings: { seekStep: 5, tmdbKey: "k", omdbKey: "o", metadataSource: "tmdb" }, addons: ["https://a/manifest.json"], keybinds: {}, prefs: {} }, null, read);
    expect(legacy.settings).toEqual({ seekStep: 5 });
    expect("addons" in legacy).toBe(false);
    expect(legacy.secrets).toBeUndefined();

    const a = doc({ a: 1, b: { x: 1, y: 2 } }), b = doc({ b: { y: 2, x: 1 }, a: 1 }, { unopened: "s1.x.y.z" });
    expect(sameDoc(a, b)).toBe(true);
    expect(sameDoc(a, { ...a, prefs: { matureContent: "hide" } })).toBe(false);

    expect(synced("displayLanguage")).toBe(true);
    const langDefaults = { displayLanguage: "", language: "en-US" };
    expect(changedFrom({ displayLanguage: "ar", language: "en-US" }, langDefaults, synced)).toEqual({ displayLanguage: "ar" });
    expect(changedFrom({ displayLanguage: "", language: "en-US" }, langDefaults, synced)).toEqual({});
    expect(withDefaults({}, langDefaults, synced)).toEqual(langDefaults);
  });

  test("seals secrets with passphrase, passes plain without passphrase, and supports passphrase rotation", async () => {
    const withSec = doc({ seekStep: 5 }, { secrets: secrets(["https://a/manifest.json"], { tmdbKey: "k" }) });
    const wire = await toWire(withSec, "pass phrase");
    expect(Object.keys(wire).sort()).toEqual(["keybinds", "prefs", "sealed", "settings"]);
    expect(JSON.stringify(wire).includes("a/manifest")).toBe(false);
    expect(await fromWire(wire, "pass phrase", read)).toEqual(withSec);

    const locked = await fromWire(wire, null, read);
    expect([locked.secrets, locked.unopened, (await toWire(locked, null)).sealed, (await fromWire(wire, "other", read)).unopened])
      .toEqual([undefined, wire.sealed, wire.sealed, wire.sealed]);

    const plainDoc = doc({}, { secrets: secrets(["https://a/manifest.json"], { tmdbKey: "k" }) });
    const plainWire = await toWire(plainDoc, null);
    expect(plainWire).toEqual({ settings: {}, keybinds: {}, prefs: {}, secrets: { keys: { tmdbKey: "k" }, addons: ["https://a/manifest.json"] } });
    expect(await fromWire(plainWire, null, read)).toEqual(plainDoc);
    expect((await fromWire({ secrets: { keys: { tmdbKey: 1, omdbKey: "o" }, addons: ["b", 2, "a"] } }, null, read)).secrets).toEqual({ keys: { omdbKey: "o" }, addons: ["a", "b"] });
    expect((await fromWire({ secrets: "x" }, null, read)).secrets).toBeUndefined();

    const rot = await toWire(doc({}, { secrets: secrets([], { tmdbKey: "k" }) }), "old");
    expect((await fromWire(rot, ["new", "old"], read)).secrets).toEqual({ keys: { tmdbKey: "k" }, addons: [] });
    expect((await fromWire(rot, ["new"], read)).unopened).toBe(rot.sealed as string);
  });

  test("sealing() transitions across plain, sealed, set, and remove", () => {
    const plain = { settings: {}, secrets: { keys: {}, addons: [] } }, sealed = { settings: {}, sealed: "s1.x.y.z" }, neither = { settings: {} };
    expect(sealing({}, plain)).toEqual({ seal: null, forget: false });
    expect(sealing({}, null)).toEqual({ seal: null, forget: false });
    expect(sealing({ passphrase: "p" }, sealed)).toEqual({ seal: "p", forget: false });
    expect(sealing({ passphrase: "p" }, neither)).toEqual({ seal: null, forget: true });
    expect(sealing({ passphrase: "p" }, null)).toEqual({ seal: null, forget: true });
    expect(sealing({ passphrase: "p", pending: "set" }, plain)).toEqual({ seal: "p", forget: false });
    expect(sealing({ passphrase: "p", pending: "set" }, null)).toEqual({ seal: "p", forget: false });
    expect(sealing({ passphrase: "p", pending: "remove" }, sealed)).toEqual({ seal: null, forget: false });
    expect(sealing({ passphrase: "p" }, plain)).toEqual({ seal: null, forget: true });
  });
});

describe("merging two devices' edits (critique H3)", () => {
  test("3-way merge, conflict resolution, add-on set merge, firstDoc, sealed preservation, and unknown keys", async () => {
    expect(mergeDocs(doc({ seekStep: 30, autoplayNext: false }), doc({ seekStep: 5, autoplayNext: false }), doc({ seekStep: 30, subtitleSize: 2 })))
      .toEqual(doc({ seekStep: 5, subtitleSize: 2 }));
    expect(mergeDocs(doc({}, { prefs: { animeTitles: "romaji" } }), doc({}, { prefs: { animeTitles: "english" } }), doc({ seekStep: 5 }, { prefs: { animeTitles: "native" }, keybinds: { play: ["K"] } })))
      .toEqual(doc({ seekStep: 5 }, { prefs: { animeTitles: "english" }, keybinds: { play: ["K"] } }));
    expect(mergeDocs(doc({}, { secrets: secrets(["a", "b"], { tmdbKey: "1" }) }), doc({}, { secrets: secrets(["a", "b", "c"], { tmdbKey: "1" }) }), doc({}, { secrets: secrets(["a"], { tmdbKey: "2" }) })).secrets)
      .toEqual(secrets(["a", "c"], { tmdbKey: "2" }));

    expect(firstDoc(doc({ seekStep: 5 }, { secrets: secrets(["mine"]) }), doc({ seekStep: 30 }, { secrets: secrets(["theirs"]) })))
      .toEqual(doc({ seekStep: 30 }, { secrets: secrets(["mine", "theirs"]) }));
    expect(firstDoc(doc({}, { secrets: secrets([], { tmdbKey: "mine", omdbKey: "mine" }) }), doc({}, { secrets: secrets([], { tmdbKey: "theirs" }) })).secrets)
      .toEqual(secrets([], { tmdbKey: "theirs", omdbKey: "mine" }));

    const unopened = mergeDocs(doc({ seekStep: 5 }, { secrets: secrets(["mine"]) }), doc({ seekStep: 5 }, { secrets: secrets(["mine"]) }), doc({}, { unopened: "s1.other" }));
    expect(unopened.unopened).toBe("s1.other");
    expect((await toWire(unopened, "my phrase")).sealed).toBe("s1.other");

    const saved = doc({ seekStep: 5, futureThing: 1 }, { prefs: { futurePref: true }, keybinds: { futureAction: ["X"] } });
    const here = withUnknown(doc({ seekStep: 10 }), saved, { settings: (k) => k === "seekStep", keybinds: () => false, prefs: () => false });
    expect(here).toEqual(doc({ futureThing: 1, seekStep: 10 }, { prefs: { futurePref: true }, keybinds: { futureAction: ["X"] } }));
    expect(mergeDocs(saved, here, doc({ seekStep: 5, futureThing: 2 })).settings).toEqual({ seekStep: 10, futureThing: 2 });
  });
});
