/** Syncs a profile's settings, keybinds, prefs, API keys and add-on links per key (settingsDoc.ts). */
import { useSyncExternalStore } from "react";
import { storeLocal } from "../errors";
import { api } from "../api";
import { queryClient } from "../net/queries";
import { applyBindingOverrides, bindingOverrides, DEFAULT_BINDINGS } from "../settings/keybinds";
import { isRecord, likeTemplate, storedJson, strings } from "../parse";
import { getPrefs, PREF_DEFAULTS, readPrefs, setPrefs, SYNCED_PREFS } from "../settings/prefs";
import { createListeners, createStore } from "../store";
import type { Settings } from "../types";
import { AccountError, type AccountBackend } from "./backend";
import { keys } from "../net/queryKeys";
import {
  changedFrom, firstDoc, fromWire, mergeDocs, openedDoc, sameDoc, sealing, SECRET_KEYS,
  stable, synced, toWire, withDefaults, withUnknown, type Doc, type Lock,
} from "./settingsDoc";
import type { Secrets } from "./secrets";
import { forgetNotices, noteFirstPlainSync, secretsExposed } from "./secretsNotice";
import { forgetPrivate, privateOf, ready, setPrivate } from "./localSecrets";

type Rec = Record<string, unknown>;
type Saved = { doc: Doc; at: number; missing: string[]; draft?: Doc };

const asRec = (v: unknown) => v as Rec;
const storageKey = (space: string) => `polar.settingsSync.${space}`;
const readLock = (space: string): Lock => privateOf(space).lock;
const writeLock = (space: string, lock: Lock) => {
  setPrivate(space, { ...privateOf(space), lock: lock.passphrase || lock.pending ? lock : {} });
  secretsListeners.emit();
};
const installedUrls = async () => (await api.addons()).map((a) => a.manifestUrl);

export const setSecretsPassphrase = (space: string, value: string) => {
  const was = readLock(space);
  writeLock(space, { passphrase: value, previous: was.passphrase ?? was.previous, pending: "set" });
};
export const unlockSecrets = (space: string, value: string) => writeLock(space, { passphrase: value });
export const removeSecretsPassphrase = (space: string) => writeLock(space, { ...readLock(space), pending: "remove" });
export const resetSecrets = (space: string) => writeLock(space, { pending: "reset" });

const secretsListeners = createListeners();
const locked = createStore<ReadonlySet<string>>(new Set());
const setLocked = (space: string, yes: boolean) => {
  if (locked.get().has(space) === yes) return;
  locked.set((s) => new Set(yes ? [...s, space] : [...s].filter((x) => x !== space)));
  secretsListeners.emit();
};

export const onSecretsLockedChange = locked.subscribe;
export const useSecretsLocked = (space: string | null | undefined): boolean =>
  useSyncExternalStore(locked.subscribe, () => !!space && locked.get().has(space));

export function secretsState(space: string): "plain" | "sealed" | "locked" {
  if (locked.get().has(space)) return "locked";
  const lock = readLock(space);
  return lock.passphrase && lock.pending !== "remove" ? "sealed" : "plain";
}
export const onSecretsStateChange = secretsListeners.subscribe;
export const useSecretsState = (space: string | null | undefined): "plain" | "sealed" | "locked" =>
  useSyncExternalStore(secretsListeners.subscribe, () => (space ? secretsState(space) : "plain"));

const refused = new Map<string, string>();
const lastError = new Map<string, unknown>();
const seeded = new Set<string>();
let notSetUp = false;
const problem = createStore<{ notSetUp: boolean; tooLarge: ReadonlySet<string> }>({ notSetUp: false, tooLarge: new Set() });

function problemFor(space?: string | null): "not_set_up" | "too_large" | null {
  const p = problem.get();
  if (p.notSetUp) return "not_set_up";
  if (space) return p.tooLarge.has(space) ? "too_large" : null;
  return p.tooLarge.size > 0 ? "too_large" : null;
}

export const settingsSyncProblem = (space?: string | null) => problemFor(space);
export const useSettingsSyncProblem = (space?: string | null) =>
  useSyncExternalStore(problem.subscribe, () => problemFor(space));
export const settingsSyncError = (space: string): unknown => lastError.get(space);

function setProblem(next: { notSetUp?: boolean; refused?: { space: string; sent: string | null } }) {
  if (next.notSetUp !== undefined) notSetUp = next.notSetUp;
  if (next.refused) {
    if (next.refused.sent === null) refused.delete(next.refused.space);
    else refused.set(next.refused.space, next.refused.sent);
  }
  problem.set((cur) => {
    const sameSet = cur.tooLarge.size === refused.size && [...refused.keys()].every((k) => cur.tooLarge.has(k));
    return cur.notSetUp === notSetUp && sameSet ? cur : { notSetUp, tooLarge: new Set(refused.keys()) };
  });
}

const knows = {
  settings: (k: string) => !!defaultsNow && k in defaultsNow,
  keybinds: (k: string) => k in DEFAULT_BINDINGS,
  prefs: (k: string) => (SYNCED_PREFS as readonly string[]).includes(k),
};

function readDoc(v: Rec): Doc {
  const [prefs, keybinds] = [isRecord(v.prefs) ? v.prefs : {}, isRecord(v.keybinds) ? v.keybinds : {}];
  return {
    settings: isRecord(v.settings) ? v.settings : {},
    keybinds: Object.fromEntries(Object.entries(keybinds).flatMap(([a, c]) => (Array.isArray(c) ? [[a, strings(c)]] : []))),
    prefs: { ...Object.fromEntries(Object.entries(prefs).filter(([k]) => !knows.prefs(k))), ...readPrefs(prefs) },
  };
}

function load(space: string): Saved | null {
  const v = storedJson(localStorage, storageKey(space));
  if (!isRecord(v) || !isRecord(v.doc)) return null;
  const [doc, own] = [readDoc(v.doc), privateOf(space)];
  if (own.secrets) doc.secrets = own.secrets;
  if (typeof v.doc.unopened === "string") doc.unopened = v.doc.unopened;
  let draft: Doc | undefined;
  if (isRecord(v.draft)) {
    draft = readDoc(v.draft);
    if (own.draftSecrets) draft.secrets = own.draftSecrets;
    if (typeof v.draft.unopened === "string") draft.unopened = v.draft.unopened;
  }
  return { doc, at: typeof v.at === "number" ? v.at : 0, missing: own.missing, ...(draft && { draft }) };
}

function save(space: string, { doc: { secrets, ...doc }, at, missing, draft }: Saved) {
  const { secrets: draftSecrets, ...draftRest } = draft ?? {};
  setPrivate(space, { ...privateOf(space), secrets, draftSecrets, missing });
  storeLocal(storageKey(space), JSON.stringify({ doc, at, ...(draft && { draft: draftRest }) }));
}

export function forgetSettings(space: string) {
  localStorage.removeItem(storageKey(space));
  localStorage.removeItem(`polar.secretsPassphrase.${space}`);
  forgetPrivate(space);
  forgetNotices(space);
  seeded.delete(space);
  lastError.delete(space);
  setLocked(space, false);
  setProblem({ refused: { space, sent: null } });
  secretsListeners.emit();
}

export let applying = false;
async function withApplying<T>(fn: () => Promise<T>): Promise<T> {
  applying = true;
  try { return await fn(); } finally { applying = false; }
}

let defaults: Promise<Rec> | null = null;
let defaultsNow: Rec | null = null;
const settingsDefaults = () => (defaults ??= api.settingsDefaults().then((d) => (defaultsNow = asRec(d))));
const syncedPrefsFrom = (src: Rec) => Object.fromEntries(SYNCED_PREFS.map((k) => [k, src[k]]));
const saveCachedSettings = async (s: Settings) => queryClient.setQueryData(["settings"], await api.saveSettings(s));

async function current(saved: Saved | null, missing = saved?.missing ?? []): Promise<Doc> {
  const [settings, base] = await Promise.all([api.settings(), settingsDefaults()]);
  const doc: Doc = withUnknown(
    {
      settings: changedFrom(asRec(settings), base, synced),
      keybinds: bindingOverrides() as Record<string, string[]>,
      prefs: changedFrom(syncedPrefsFrom(asRec(getPrefs())), asRec(PREF_DEFAULTS)),
    },
    saved?.doc, knows,
  );
  const own = asRec(settings);
  doc.secrets = {
    keys: Object.fromEntries(SECRET_KEYS.flatMap((k) => (typeof own[k] === "string" && own[k] ? [[k, own[k] as string]] : []))),
    addons: [...new Set([...(await installedUrls()), ...missing])].sort(),
  };
  if (saved?.doc.unopened) doc.unopened = saved.doc.unopened;
  return doc;
}

const apply = (doc: Doc) =>
  withApplying(async () => {
    queryClient.setQueryData(["settings"], await saveSynced(doc.settings, doc.secrets));
    applyBindingOverrides(doc.keybinds);
    setPrefs(withDefaults(doc.prefs, syncedPrefsFrom(asRec(PREF_DEFAULTS))), { quiet: true });
    return doc.secrets ? applyAddons(doc.secrets.addons) : [];
  });

async function applyAddons(urls: string[]): Promise<string[]> {
  const [wanted, installed] = [new Set(urls), await api.addons()];
  let changed = false;
  for (const a of installed) if (!wanted.has(a.manifestUrl)) { await api.removeAddon(a.manifest.id); changed = true; }
  const have = new Set(installed.map((a) => a.manifestUrl));
  const missing: string[] = [];
  for (const url of wanted) {
    if (have.has(url)) continue;
    try { await api.installAddon(url); changed = true; } catch { missing.push(url); }
  }
  if (changed) [keys.addons, keys.streamsAll].forEach((queryKey) => queryClient.invalidateQueries({ queryKey }));
  return missing;
}

async function saveSynced(changed: Rec, secrets: Secrets | undefined): Promise<Settings> {
  const [local, base] = await Promise.all([api.settings(), settingsDefaults()]);
  const all = withDefaults(changed, base, synced);
  if (secrets) for (const k of SECRET_KEYS) all[k] = secrets.keys[k] ?? null;
  const wanted = Object.entries(likeTemplate(local, all));
  try { return await api.saveSettings({ ...local, ...Object.fromEntries(wanted) }); }
  catch {
    let saved = local;
    for (const [k, v] of wanted) saved = await api.saveSettings({ ...saved, [k]: v }).catch(() => saved);
    return saved;
  }
}

const resetNonSecretSettings = () =>
  withApplying(async () => {
    queryClient.setQueryData(["settings"], await saveSynced({}, undefined));
    applyBindingOverrides({});
    setPrefs(syncedPrefsFrom(asRec(PREF_DEFAULTS)), { quiet: true });
  });

const restoring = new Map<string, Promise<void>>();

export function restoreSettings(space: string, before: string | null = null): Promise<void> {
  const run = (async () => {
    await ready(space);
    secretsListeners.emit();
    const saved = load(space);
    if (!saved) {
      setLocked(space, false);
      if (before !== space) await resetNonSecretSettings();
      return;
    }
    const target = saved.draft ?? saved.doc;
    setLocked(space, !!target.unopened);
    if (before !== space) save(space, { ...saved, missing: await apply(target) });
  })().finally(() => restoring.get(space) === run && restoring.delete(space));
  restoring.set(space, run);
  return run;
}

const [OWNER_KEY, DEVICE] = ["polar.settingsOwner", "local"];
export const markDeviceSettings = () => localStorage.getItem(OWNER_KEY) === null && storeLocal(OWNER_KEY, DEVICE);

export async function keepDeviceSettings(space: string): Promise<string | null> {
  const before = localStorage.getItem(OWNER_KEY);
  const readyIds = before && before !== space ? [DEVICE, space, before] : [DEVICE, space];
  await Promise.all(readyIds.map(ready));
  if (before && before !== space) {
    const prev = load(before);
    if (before === DEVICE) {
      const missing = prev?.missing ?? [];
      save(DEVICE, { doc: await current(null, missing), at: 0, missing });
    } else if (prev || !seeded.has(before)) {
      const missing = prev?.missing ?? [];
      const cur = await current(prev, missing);
      if (prev) {
        const draft = sameDoc(cur, prev.doc) ? undefined : cur;
        save(before, { ...prev, missing, draft });
      } else {
        save(before, { doc: { settings: {}, keybinds: {}, prefs: {} }, at: 0, missing, draft: cur });
      }
    }
  }
  storeLocal(OWNER_KEY, space);
  return before;
}

export async function restoreDeviceSettings() {
  if (localStorage.getItem(OWNER_KEY) !== DEVICE) await restoreSettings(DEVICE);
  storeLocal(OWNER_KEY, DEVICE);
}

export async function startProfile(space: string, before: string | null = null, siblings: string[] = []): Promise<boolean> {
  await ready(space);
  const share = getPrefs().shareSetup;
  if (load(space) || share === "device") return false;
  const mine = siblings.filter((id) => id !== space && id !== DEVICE);
  if (share === "account" && before !== null && mine.includes(before)) {
    seeded.add(space);
    return false;
  }
  const cleared = await clearSetup();
  if (share !== "account") return cleared;
  await setupSourcesReady(space, mine);
  const from = setupSources(space, mine).find((s) => s.id !== DEVICE);
  if (!from) return cleared;
  await copySetup(from.id);
  seeded.add(space);
  return true;
}

async function clearSetup(): Promise<boolean> {
  const [settings, urls, bundled] = await Promise.all([api.settings(), installedUrls(), api.bundledAddons().catch(() => [] as string[])]);
  const keyed = SECRET_KEYS.some((k) => asRec(settings)[k]);
  const keep = urls.filter((u) => bundled.includes(u));
  if (!keyed && keep.length === urls.length) return false;
  await withApplying(async () => {
    if (keyed) await saveCachedSettings({ ...settings, ...Object.fromEntries(SECRET_KEYS.map((k) => [k, null])) });
    if (keep.length < urls.length) await applyAddons(keep);
  });
  return true;
}

export interface SetupSource { id: string; keys: number; addons: number; }

export const setupSources = (space: string, others: string[]): SetupSource[] =>
  [DEVICE, ...others.filter((id) => id !== space && id !== DEVICE)].flatMap((id) => {
    const saved = load(id);
    const secrets = (saved?.draft ?? saved?.doc)?.secrets;
    const [keys, addons] = [secrets ? Object.values(secrets.keys).filter(Boolean).length : 0, secrets?.addons.length ?? 0];
    return keys || addons ? [{ id, keys, addons }] : [];
  });

export const setupSourcesReady = async (space: string, others: string[]): Promise<true> =>
  (await Promise.all([DEVICE, ...others.filter((id) => id !== space)].map(ready)), true);

export async function copySetup(from: string): Promise<string[]> {
  await ready(from);
  const saved = load(from);
  const secrets = (saved?.draft ?? saved?.doc)?.secrets;
  if (!secrets) return [];
  const settings = await api.settings();
  const fill = Object.fromEntries(SECRET_KEYS.flatMap((k) => (!asRec(settings)[k] && secrets.keys[k] ? [[k, secrets.keys[k]]] : [])));
  if (Object.keys(fill).length) await saveCachedSettings({ ...settings, ...fill });
  return applyAddons([...new Set([...(await installedUrls()), ...secrets.addons])]);
}

export async function syncSettings(space: string, backend: AccountBackend, isActive: () => boolean) {
  await restoring.get(space)?.catch(() => {});
  await ready(space);
  lastError.delete(space);
  for (let tries = 0; tries < 3; tries++) {
    let remote;
    try { remote = await backend.settings.get(space); }
    catch (e) {
      lastError.set(space, e);
      if (e instanceof AccountError && e.code === "not_set_up") {
        if (!notSetUp) console.warn("sync: the server has no profile_settings table; settings and add-ons stay on this device");
        return setProblem({ notSetUp: true });
      }
      throw e;
    }
    setProblem({ notSetUp: false });
    if (!isActive()) return;
    const saved = load(space);
    const local = await current(saved);
    if (!isActive()) return;
    let lock = readLock(space);
    const resetting = lock.pending === "reset";
    if (resetting) delete local.unopened;
    const theirs = remote && (await fromWire(remote.data, [lock.passphrase, lock.previous].filter((p): p is string => !!p), readDoc));
    if (!isActive()) return;
    const { seal, forget } = sealing(lock, remote?.data ?? null);
    if (forget) writeLock(space, (lock = {}));

    const fromSeed = !saved && seeded.has(space);
    const next = resetting
      ? (remote && theirs ? mergeDocs(saved?.doc ?? local, local, { ...theirs, unopened: undefined }) : local)
      : !remote || !theirs ? local
      : !saved ? (fromSeed ? theirs : firstDoc(local, theirs))
      : saved.doc.unopened && !theirs.unopened ? openedDoc(saved.doc, local, theirs)
      : remote.updatedAt > saved.at ? mergeDocs(saved.doc, local, theirs)
      : !sameDoc(local, saved.doc) || lock.pending ? local
      : null;
    if (!next) {
      seeded.delete(space);
      return;
    }

    if (!saved && !seal && !next.unopened && secretsExposed(next.secrets)) noteFirstPlainSync(space);
    let missing = saved?.missing ?? [];
    if (theirs && (fromSeed || !sameDoc(next, local))) {
      if (fromSeed && !next.secrets) await clearSetup();
      if (!isActive()) return;
      missing = await apply(next);
    }
    if (!isActive()) return;
    setLocked(space, !!next.unopened);
    const finish = (at: number) => {
      seeded.delete(space);
      save(space, { doc: next, at, missing });
      if (lock.pending) writeLock(space, lock.pending === "set" ? { passphrase: lock.passphrase } : {});
    };
    const sealsNow = !!next.unopened || (!!next.secrets && !!seal);
    if (remote && theirs && sameDoc(next, theirs) && next.unopened === theirs.unopened && (typeof remote.data.sealed === "string") === sealsNow && !lock.pending) {
      return finish(remote.updatedAt);
    }

    const data = await toWire(next, seal);
    if (!isActive()) return;
    const sent = stable(data);
    if (sent === refused.get(space)) return;
    let stored;
    try { stored = await backend.settings.put(space, { data, updatedAt: Math.max(Date.now(), (remote?.updatedAt ?? 0) + 1) }); }
    catch (e) {
      lastError.set(space, e);
      if (e instanceof AccountError && e.code === "settings_too_large") return setProblem({ refused: { space, sent } });
      throw e;
    }
    if (!isActive()) return;
    setProblem({ refused: { space, sent: null } });
    if (stored !== null) return finish(stored);
  }
}
