/** Syncs a profile's settings, keybinds, prefs, API keys and add-on links per key (settingsDoc.ts). */
import { useSyncExternalStore } from "react";
import { storeLocal } from "../errors";
import { api } from "../api";
import { queryClient } from "../net/queries";
import { applyBindingOverrides, bindingOverrides, DEFAULT_BINDINGS } from "../settings/keybinds";
import { isRecord, likeTemplate, storedJson, strings } from "../parse";
import { getPrefs, PREF_DEFAULTS, readPrefs, setPrefs, SYNCED_PREFS } from "../settings/prefs";
import { createStore } from "../store";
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
type Saved = { doc: Doc; at: number; missing: string[] };

const asRec = (v: unknown) => v as Rec;
const storageKey = (space: string) => `polar.settingsSync.${space}`;
const readLock = (space: string): Lock => privateOf(space).lock;
const writeLock = (space: string, lock: Lock) => setPrivate(space, { ...privateOf(space), lock: lock.passphrase ? lock : {} });
const installedUrls = async () => (await api.addons()).map((a) => a.manifestUrl);

export const setSecretsPassphrase = (space: string, value: string) => {
  const was = readLock(space);
  writeLock(space, { passphrase: value, previous: was.passphrase ?? was.previous, pending: "set" });
};
export const unlockSecrets = (space: string, value: string) => writeLock(space, { passphrase: value });
export const removeSecretsPassphrase = (space: string) => writeLock(space, { ...readLock(space), pending: "remove" });

const locked = createStore<ReadonlySet<string>>(new Set());
const setLocked = (space: string, yes: boolean) =>
  locked.set((s) => (s.has(space) === yes ? s : new Set(yes ? [...s, space] : [...s].filter((x) => x !== space))));

export const onSecretsLockedChange = locked.subscribe;
export const useSecretsLocked = (space: string | null | undefined): boolean =>
  useSyncExternalStore(locked.subscribe, () => !!space && locked.get().has(space));

export function secretsState(space: string): "plain" | "sealed" | "locked" {
  if (locked.get().has(space)) return "locked";
  const lock = readLock(space);
  return lock.passphrase && lock.pending !== "remove" ? "sealed" : "plain";
}

let refused: string | null = null;
let notSetUp = false;
const problem = createStore<"not_set_up" | "too_large" | null>(null);
export const settingsSyncProblem = problem.get;
export const useSettingsSyncProblem = problem.use;

function setProblem(next: { notSetUp?: boolean; refused?: string | null }) {
  if (next.notSetUp !== undefined) notSetUp = next.notSetUp;
  if (next.refused !== undefined) refused = next.refused;
  problem.set(notSetUp ? "not_set_up" : refused !== null ? "too_large" : null);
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
  return { doc, at: typeof v.at === "number" ? v.at : 0, missing: own.missing };
}

function save(space: string, { doc: { secrets, ...doc }, at, missing }: Saved) {
  setPrivate(space, { ...privateOf(space), secrets, missing });
  storeLocal(storageKey(space), JSON.stringify({ doc, at }));
}

export function forgetSettings(space: string) {
  localStorage.removeItem(storageKey(space));
  localStorage.removeItem(`polar.secretsPassphrase.${space}`);
  forgetPrivate(space);
  forgetNotices(space);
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

const restoring = new Map<string, Promise<void>>();

export function restoreSettings(space: string, before: string | null = null): Promise<void> {
  const run = (async () => {
    await ready(space);
    const saved = load(space);
    if (!saved) return;
    setLocked(space, !!saved.doc.unopened);
    if (before !== space) save(space, { ...saved, missing: await apply(saved.doc) });
  })().finally(() => restoring.get(space) === run && restoring.delete(space));
  restoring.set(space, run);
  return run;
}

const [OWNER_KEY, DEVICE] = ["polar.settingsOwner", "local"];
export const markDeviceSettings = () => localStorage.getItem(OWNER_KEY) === null && storeLocal(OWNER_KEY, DEVICE);

export async function keepDeviceSettings(space: string): Promise<string | null> {
  await Promise.all([ready(DEVICE), ready(space)]);
  const before = localStorage.getItem(OWNER_KEY);
  if (before === DEVICE) {
    const missing = load(DEVICE)?.missing ?? [];
    save(DEVICE, { doc: await current(null, missing), at: 0, missing });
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
  if (share === "account" && before !== null && mine.includes(before)) return false;
  const cleared = await clearSetup();
  if (share !== "account") return cleared;
  await setupSourcesReady(space, mine);
  const from = setupSources(space, mine).find((s) => s.id !== DEVICE);
  if (!from) return cleared;
  await copySetup(from.id);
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
    const secrets = load(id)?.doc.secrets;
    const [keys, addons] = [secrets ? Object.values(secrets.keys).filter(Boolean).length : 0, secrets?.addons.length ?? 0];
    return keys || addons ? [{ id, keys, addons }] : [];
  });

export const setupSourcesReady = async (space: string, others: string[]): Promise<true> =>
  (await Promise.all([DEVICE, ...others.filter((id) => id !== space)].map(ready)), true);

export async function copySetup(from: string): Promise<string[]> {
  await ready(from);
  const secrets = load(from)?.doc.secrets;
  if (!secrets) return [];
  const settings = await api.settings();
  const fill = Object.fromEntries(SECRET_KEYS.flatMap((k) => (!asRec(settings)[k] && secrets.keys[k] ? [[k, secrets.keys[k]]] : [])));
  if (Object.keys(fill).length) await saveCachedSettings({ ...settings, ...fill });
  return applyAddons([...new Set([...(await installedUrls()), ...secrets.addons])]);
}

export async function syncSettings(space: string, backend: AccountBackend, isActive: () => boolean) {
  await restoring.get(space)?.catch(() => {});
  await ready(space);
  for (let tries = 0; tries < 3; tries++) {
    let remote;
    try { remote = await backend.settings.get(space); }
    catch (e) {
      if (e instanceof AccountError && e.code === "not_set_up") {
        if (!notSetUp) console.warn("sync: the server has no profile_settings table; settings and add-ons stay on this device");
        return setProblem({ notSetUp: true });
      }
      throw e;
    }
    setProblem({ notSetUp: false });
    if (!isActive()) return;
    const [saved, local] = [load(space), await current(load(space))];
    if (!isActive()) return;
    let lock = readLock(space);
    const theirs = remote && (await fromWire(remote.data, [lock.passphrase, lock.previous].filter((p): p is string => !!p), readDoc));
    if (!isActive()) return;
    const { seal, forget } = sealing(lock, remote?.data ?? null);
    if (forget) writeLock(space, (lock = {}));

    const next = !remote || !theirs ? local
      : !saved ? firstDoc(local, theirs)
      : saved.doc.unopened && !theirs.unopened ? openedDoc(saved.doc, local, theirs)
      : remote.updatedAt > saved.at ? mergeDocs(saved.doc, local, theirs)
      : !sameDoc(local, saved.doc) || lock.pending ? local
      : null;
    if (!next) return;

    if (!saved && !seal && !next.unopened && secretsExposed(local.secrets)) noteFirstPlainSync(space);
    const missing = theirs && !sameDoc(next, local) ? await apply(next) : (saved?.missing ?? []);
    if (!isActive()) return;
    setLocked(space, !!next.unopened);
    const finish = (at: number) => {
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
    if (sent === refused) return;
    let stored;
    try { stored = await backend.settings.put(space, { data, updatedAt: Math.max(Date.now(), (remote?.updatedAt ?? 0) + 1) }); }
    catch (e) { if (e instanceof AccountError && e.code === "settings_too_large") return setProblem({ refused: sent }); throw e; }
    if (!isActive()) return;
    setProblem({ refused: null });
    if (stored !== null) return finish(stored);
  }
}
