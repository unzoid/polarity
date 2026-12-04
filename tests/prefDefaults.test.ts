import { expect, test } from "bun:test";
import { memoryStorage } from "./helpers/stubs";

async function loadPrefs(entries: Record<string, string>, tag: string) {
  (globalThis as { localStorage?: unknown }).localStorage = memoryStorage(Object.entries(entries));
  return ((await import(`../src/lib/settings/prefs?${tag}`)) as typeof import("../src/lib/settings/prefs")).getPrefs();
}

test("shareSetup defaults & migration from shareAddonsAndKeys (#429)", async () => {
  expect((await loadPrefs({}, "share-new")).shareSetup).toBe("account");
  expect((await loadPrefs({ "polar.prefs": JSON.stringify({ shareAddonsAndKeys: false }), "polar.settingsOwner": "p1" }, "share-off")).shareSetup).toBe("none");
  expect((await loadPrefs({ "polar.prefs": JSON.stringify({ shareAddonsAndKeys: true }) }, "share-on")).shareSetup).toBe("account");
  expect((await loadPrefs({ "polar.settingsOwner": "local" }, "share-owner")).shareSetup).toBe("account");
  expect((await loadPrefs({ "polar.prefs": JSON.stringify({ uiSounds: false }) }, "share-before80")).shareSetup).toBe("account");
  for (const v of ["none", "account", "device"]) {
    expect((await loadPrefs({ "polar.prefs": JSON.stringify({ shareSetup: v, shareAddonsAndKeys: false }) }, `share-chosen-${v}`)).shareSetup).toBe(v);
  }
});

test("discordPresence and stremioLinks defaults and persisted overrides (#150, #428)", async () => {
  expect((await loadPrefs({}, "discord-new")).discordPresence).toBe("app");
  expect((await loadPrefs({ "polar.prefs": JSON.stringify({ uiSounds: false }) }, "discord-before")).discordPresence).toBe("app");
  expect((await loadPrefs({ "polar.prefs": JSON.stringify({ discordPresence: "off" }) }, "discord-off")).discordPresence).toBe("off");
  expect((await loadPrefs({ "polar.prefs": JSON.stringify({ discordPresence: "title" }) }, "discord-title")).discordPresence).toBe("title");

  expect((await loadPrefs({}, "links-new")).stremioLinks).toBe(true);
  expect((await loadPrefs({ "polar.prefs": JSON.stringify({ uiSounds: false }) }, "links-before163")).stremioLinks).toBe(true);
  expect((await loadPrefs({ "polar.prefs": JSON.stringify({ uiSounds: true, stremioLinks: false }) }, "links-off")).stremioLinks).toBe(false);
  expect((await loadPrefs({ "polar.prefs": JSON.stringify({ stremioLinks: true }) }, "links-on")).stremioLinks).toBe(true);
});
