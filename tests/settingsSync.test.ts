import { afterAll, beforeAll, describe, expect, mock, test } from "bun:test";
import type { AccountBackend } from "../src/lib/account/backend";
import { setDefaultRoundsForTests } from "../src/lib/account/secrets";

interface Device { storage: Map<string, string>; keychain: Map<string, string>; settings: Record<string, unknown>; addons: string[] }
const device = (keys: Record<string, string> = {}, addons: string[] = []): Device => ({
  storage: new Map(), keychain: new Map(), settings: { seekStep: 10, tmdbKey: null, omdbKey: null, ...keys }, addons,
});
let dev = device();
const on = (d: Device) => (dev = d);

const g = globalThis as { window?: unknown; localStorage?: unknown };
const before = { window: g.window, localStorage: g.localStorage };
g.localStorage = { getItem: (k: string) => dev.storage.get(k) ?? null, setItem: (k: string, v: string) => void dev.storage.set(k, v), removeItem: (k: string) => void dev.storage.delete(k) };

const native: Record<string, (args: Record<string, unknown>) => unknown> = {
  settings_get: () => ({ ...dev.settings }),
  settings_defaults: () => ({ seekStep: 10, tmdbKey: null, omdbKey: null }),
  settings_set: ({ settings }) => (dev.settings = { ...(settings as Record<string, unknown>) }),
  addons_list: () => dev.addons.map((u) => ({ manifestUrl: u, manifest: { id: u } })),
  addon_install: ({ url }) => void dev.addons.push(url as string),
  addon_remove: ({ id }) => void (dev.addons = dev.addons.filter((u) => u !== id)),
  addons_bundled: () => ["https://subtitles.example.org/manifest.json"],
};
let restoreRounds: (() => void) | undefined;
afterAll(() => {
  restoreRounds?.();
  for (const k of ["window", "localStorage"] as const) if (before[k] === undefined) delete g[k]; else g[k] = before[k];
});

let stored: { data: Record<string, unknown>; updatedAt: number } | null = null;
const server = {
  settings: {
    get: async () => stored && structuredClone(stored),
    put: async (_: string, doc: { data: Record<string, unknown>; updatedAt: number }) =>
      stored && doc.updatedAt <= stored.updatedAt ? null : ((stored = structuredClone(doc)), doc.updatedAt),
  },
} as unknown as AccountBackend;

let s: typeof import("../src/lib/account/settingsSync");
beforeAll(async () => {
  restoreRounds = setDefaultRoundsForTests(1_000);
  s = await import("../src/lib/account/settingsSync");
  g.window = { __TAURI_INTERNALS__: { invoke: async (cmd: string, args: Record<string, unknown> = {}) => { if (!native[cmd]) throw { code: "unknown", message: cmd }; return native[cmd](args); } } };
  const { setPrivateStorage } = await import("../src/lib/account/localSecrets");
  setPrivateStorage({
    getItem: async (k) => dev.keychain.get(k) ?? null, setItem: async (k, v) => void dev.keychain.set(k, v),
    removeItem: async (k) => void dev.keychain.delete(k), peek: (k) => dev.keychain.get(k) ?? null,
  });
});

const P = "profile";
const round = () => s.syncSettings(P, server, () => true);

describe("keys, passphrases and keychain storage (#89, #195)", () => {
  const a = device({ tmdbKey: "key-a" }, ["https://addon.example.com/manifest.json"]);
  const b = device({ omdbKey: "key-b" });

  test("plain sync, passphrase sealing/unlocking/rotation/removal and legacy passphrase guard", async () => {
    const { onFirstPlainSync } = await import("../src/lib/account/secretsNotice");
    const told: string[] = [];
    const stopPlain = onFirstPlainSync((space) => told.push(space));
    on(a); await round(); expect(told).toEqual([P]);
    await round(); expect(told).toEqual([P]);
    expect(stored!.data.secrets).toEqual({ keys: { tmdbKey: "key-a" }, addons: ["https://addon.example.com/manifest.json"] });
    on(b); await round();
    expect([b.settings.tmdbKey, b.settings.omdbKey, b.addons, s.secretsState(P), told]).toEqual(["key-a", "key-b", ["https://addon.example.com/manifest.json"], "plain", [P, P]]);
    stopPlain();

    on(a); await round(); s.setSecretsPassphrase(P, "correct horse"); await round();
    expect(typeof stored!.data.sealed).toBe("string");
    expect(stored!.data.secrets).toBeUndefined();
    expect(JSON.stringify(stored)).not.toContain("key-a");
    expect(s.secretsState(P)).toBe("sealed");

    on(b); b.settings.omdbKey = "key-b2";
    const seal = stored!.data.sealed;
    let lockedEvents = 0;
    const stopLock = s.onSecretsLockedChange(() => lockedEvents++);
    await round();
    expect([s.secretsState(P), lockedEvents, stored!.data.sealed, b.settings.omdbKey]).toEqual(["locked", 1, seal, "key-b2"]);
    s.unlockSecrets(P, "wrong"); await round();
    expect([s.secretsState(P), lockedEvents]).toEqual(["locked", 1]);
    s.unlockSecrets(P, "correct horse"); await round();
    expect([s.secretsState(P), lockedEvents, b.settings.omdbKey]).toEqual(["sealed", 2, "key-b"]);
    stopLock();

    on(a); s.setSecretsPassphrase(P, "battery staple"); await round();
    expect(s.secretsState(P)).toBe("sealed");
    on(b); await round(); expect(s.secretsState(P)).toBe("locked");
    s.unlockSecrets(P, "battery staple"); await round();
    expect(s.secretsState(P)).toBe("sealed");

    on(a); a.settings.tmdbKey = "key-a2"; s.removeSecretsPassphrase(P);
    expect(s.secretsState(P)).toBe("plain");
    await round();
    expect(stored!.data.sealed).toBeUndefined();
    expect((stored!.data.secrets as { keys: Record<string, string> }).keys.tmdbKey).toBe("key-a2");
    expect(a.storage.has(`polar.secretsPassphrase.${P}`)).toBe(false);
    on(b); await round();
    expect([s.secretsState(P), b.settings.tmdbKey, b.storage.has(`polar.secretsPassphrase.${P}`)]).toEqual(["plain", "key-a2", false]);
    b.settings.omdbKey = "key-b3"; await round();
    expect((stored!.data.secrets as { keys: Record<string, string> }).keys.omdbKey).toBe("key-b3");

    const c = device(); on(c); c.storage.set(`polar.secretsPassphrase.${P}`, "old phrase"); await round();
    expect(stored!.data.sealed).toBeUndefined();
    expect(s.secretsState(P)).toBe("plain");
  });

  test("device secrets stay in keychain and legacy web-storage copies migrate cleanly", async () => {
    stored = null;
    const d = device({ tmdbKey: "key-d" }, ["https://addon.example.com/TOKEN/manifest.json"]);
    on(d); s.setSecretsPassphrase(P, "staple"); await round();
    const web = JSON.stringify([...d.storage]);
    expect(web).not.toContain("key-d"); expect(web).not.toContain("TOKEN"); expect(web).not.toContain("staple");
    expect(d.storage.has(`polar.settingsSync.${P}`)).toBe(true);
    const kept = d.keychain.get(`polar.sync.${P}`)!;
    expect(kept).toContain("key-d"); expect(kept).toContain("staple");
    expect(s.secretsState(P)).toBe("sealed");

    const e = device({ tmdbKey: "key-e" }); on(e);
    const doc = { settings: {}, keybinds: {}, prefs: {}, secrets: { keys: { tmdbKey: "key-e" }, addons: [] } };
    e.storage.set("polar.settingsSync.legacy", JSON.stringify({ doc, at: 5, missing: ["https://addon.example.com/TOKEN/manifest.json"] }));
    e.storage.set("polar.secretsPassphrase.legacy", JSON.stringify({ passphrase: "old" }));
    await s.restoreSettings("legacy");
    const webE = JSON.stringify([...e.storage]);
    expect(webE).not.toContain("key-e"); expect(webE).not.toContain("TOKEN");
    expect(e.storage.has("polar.secretsPassphrase.legacy")).toBe(false);
    expect(JSON.parse(e.storage.get("polar.settingsSync.legacy")!).at).toBe(5);
    const keptE = JSON.parse(e.keychain.get("polar.sync.legacy")!);
    expect([keptE.secrets.keys.tmdbKey, keptE.lock.passphrase, s.secretsState("legacy")]).toEqual(["key-e", "old", "sealed"]);
  });

  test("a server without the settings table is logged once and cleared when sync recovers (#16)", async () => {
    const { AccountError } = await import("../src/lib/account/backend");
    const missing = { settings: { get: async () => { throw new AccountError("not_set_up", "Could not find the table 'public.profile_settings'"); } } } as unknown as AccountBackend;
    const warn = mock(() => {}), orig = console.warn;
    console.warn = warn;
    try {
      on(device());
      await s.syncSettings(P, missing, () => true);
      await s.syncSettings(P, missing, () => true);
      expect(s.settingsSyncProblem()).toBe("not_set_up");
      expect(warn).toHaveBeenCalledTimes(1);
      expect(String((warn.mock.calls[0] as unknown[])[0])).toContain("profile_settings");
      await round();
      expect(s.settingsSyncProblem()).toBeNull();
    } finally { console.warn = orig; }
  });
});

describe("per-profile isolation, shareSetup modes, cancellation and phone restarts (#80, #429)", () => {
  const subtitles = "https://subtitles.example.org/manifest.json";
  const guestAddon = "https://addon.example.com/guest.json";

  test("new profile isolation, copySetup, sign-out restore and shareSetup modes", async () => {
    const gDev = device({ tmdbKey: "guest-key" }, [subtitles, guestAddon]);
    on(gDev); stored = null; gDev.storage.set("polar.settingsOwner", "local");
    await s.keepDeviceSettings("Q");
    expect(await s.startProfile("Q")).toBe(true);
    expect([gDev.settings.tmdbKey, gDev.addons]).toEqual([null, [subtitles]]);
    await s.syncSettings("Q", server, () => true);
    expect(JSON.stringify(stored)).not.toContain("guest-key");
    expect(JSON.stringify(stored)).not.toContain("guest.json");
    expect(s.setupSources("Q", ["Q", "other"])).toEqual([{ id: "local", keys: 1, addons: 2 }]);
    await s.copySetup("local");
    expect([gDev.settings.tmdbKey, gDev.addons.sort()]).toEqual(["guest-key", [guestAddon, subtitles]]);
    gDev.settings.tmdbKey = "changed-by-q";
    await s.restoreDeviceSettings();
    expect([gDev.settings.tmdbKey, gDev.addons.sort()]).toEqual(["guest-key", [guestAddon, subtitles]]);
    expect(await s.startProfile("Q")).toBe(false);

    const { getPrefs, setPrefs } = await import("../src/lib/settings/prefs");
    expect(getPrefs().shareSetup).toBe("account");
    const h = device({ tmdbKey: "shared-key" }, [guestAddon]);
    on(h); setPrefs({ shareSetup: "device" });
    try {
      expect(await s.startProfile("R", "someone-else", ["R"])).toBe(false);
      expect([h.settings.tmdbKey, h.addons]).toEqual(["shared-key", [guestAddon]]);
    } finally { setPrefs({ shareSetup: "account" }); }

    const addonA = "https://addon.example.com/a.json", addonX = "https://addon.example.com/x.json";
    const d = device({}, [subtitles]); on(d); d.storage.set("polar.settingsOwner", "local");
    const enter = async (id: string, siblings: string[]) => s.startProfile(id, await s.keepDeviceSettings(id), siblings);
    const synced = async (id: string, key: string, addon: string) => { d.settings.tmdbKey = key; d.addons.push(addon); stored = null; await s.syncSettings(id, server, () => true); };
    expect(await enter("A1", ["A1", "B1", "C1"])).toBe(false);
    await synced("A1", "a-key", addonA);
    expect(await enter("X2", ["X2"])).toBe(true);
    expect([d.settings.tmdbKey, d.addons]).toEqual([null, [subtitles]]);
    await synced("X2", "x-key", addonX);
    expect(await enter("B1", ["A1", "B1", "C1"])).toBe(true);
    expect([d.settings.tmdbKey, d.addons.sort()]).toEqual(["a-key", [addonA, subtitles]]);
    expect(await enter("C1", ["A1", "B1", "C1"])).toBe(false);
    expect(d.settings.tmdbKey).toBe("a-key");
    setPrefs({ shareSetup: "none" });
    try {
      expect(await enter("D1", ["A1", "B1", "C1", "D1"])).toBe(true);
      expect([d.settings.tmdbKey, d.addons]).toEqual([null, [subtitles]]);
    } finally { setPrefs({ shareSetup: "account" }); }

    const empty = device({}, [subtitles]); on(empty);
    expect(await s.startProfile("S")).toBe(false);
    expect(empty.addons).toEqual([subtitles]);
  });

  test("rounds abort when profile is left or signed out, and unsynced phone changes survive restarts", async () => {
    const counting = (onPut: () => void = () => {}) => {
      const calls = { put: 0 };
      const wrapper = {
        settings: {
          get: async (space: string) => server.settings.get(space),
          put: async (space: string, doc: { data: Record<string, unknown>; updatedAt: number }) => (calls.put++, onPut(), server.settings.put(space, doc)),
        },
      } as unknown as AccountBackend;
      return { calls, wrapper };
    };
    const changed = async (space: string) => {
      stored = null;
      const d = device({ tmdbKey: "key-a" }); on(d);
      await s.syncSettings(space, server, () => true);
      d.settings.seekStep = 20;
      return d;
    };

    await changed("left1");
    let asked = 0; const c1 = counting();
    await s.syncSettings("left1", c1.wrapper, () => asked++ === 0);
    expect(c1.calls.put).toBe(0);

    stored = null;
    const a2 = device({ tmdbKey: "key-a" }); a2.settings.seekStep = 30; on(a2);
    await s.syncSettings("left2", server, () => true);
    const b2 = device(); on(b2); const beforeB2 = structuredClone(b2.settings);
    let calls2 = 0; const c2 = counting();
    await s.syncSettings("left2", c2.wrapper, () => calls2++ === 0);
    expect(b2.settings).toEqual(beforeB2);
    expect(c2.calls.put).toBe(0);

    const d3 = await changed("left3");
    let active = true;
    const c3 = counting(() => { active = false; s.forgetSettings("left3"); });
    await s.syncSettings("left3", c3.wrapper, () => active);
    expect([...d3.keychain.keys()].filter((k) => k.includes("left3")).length).toBe(0);
    expect([...d3.storage.keys()].filter((k) => k.includes("left3")).length).toBe(0);

    await changed("left4");
    const c4 = counting();
    await s.syncSettings("left4", c4.wrapper, () => true);
    expect(c4.calls.put).toBe(1);

    const dT = device(); on(dT); stored = null;
    await s.keepDeviceSettings("T"); await s.restoreSettings("T"); await s.syncSettings("T", server, () => true);
    dT.settings.seekStep = 30;
    await s.restoreSettings("T", await s.keepDeviceSettings("T"));
    expect(dT.settings.seekStep).toBe(30);
    await s.syncSettings("T", server, () => true);
    expect((stored!.data.settings as Record<string, unknown>).seekStep).toBe(30);

    const dU = device(); on(dU); stored = null;
    await s.keepDeviceSettings("U"); await s.syncSettings("U", server, () => true);
    await s.keepDeviceSettings("V"); dU.settings.seekStep = 45;
    await s.restoreSettings("U", await s.keepDeviceSettings("U"));
    expect(dU.settings.seekStep).toBe(10);
  });
});
