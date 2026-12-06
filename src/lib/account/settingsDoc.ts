/** Pure synced settings document (`profile_settings.data`): wire format, sealing, and 3-way merge. */
import { isRecord, strings } from "../parse";
import { open, readKeyMap, seal, type Secrets } from "./secrets";

export const DEVICE_ONLY = new Set<string>(["metadataSource"]);
export const SECRET_KEYS = ["tmdbKey", "omdbKey", "mdblistKey", "seekrKey"] as const;
const SECRET = new Set<string>(SECRET_KEYS);
const SECTIONS = ["settings", "keybinds", "prefs"] as const;
type Section = (typeof SECTIONS)[number];
type Rec = Record<string, unknown>;

const uniqueSorted = (xs: string[]) => [...new Set(xs)].sort();
export const synced = (key: string) => !DEVICE_ONLY.has(key) && !SECRET.has(key);

export interface Doc { settings: Rec; keybinds: Record<string, string[]>; prefs: Rec; secrets?: Secrets; unopened?: string; }
export interface Lock { passphrase?: string; previous?: string; pending?: "set" | "remove" | "reset"; }

export const changedFrom = (values: Rec, defaults: Rec, keep: (key: string) => boolean = () => true) =>
  Object.fromEntries(Object.entries(values).filter(([k, v]) => keep(k) && stable(v) !== stable(defaults[k])));

export const withDefaults = (changed: Rec, defaults: Rec, keep: (key: string) => boolean = () => true) =>
  Object.fromEntries(Object.entries(defaults).filter(([k]) => keep(k)).map(([k, v]) => [k, k in changed ? changed[k] : v]));

export async function toWire(doc: Doc, passphrase: string | null): Promise<Rec> {
  const wire: Rec = { settings: doc.settings, keybinds: doc.keybinds, prefs: doc.prefs };
  if (doc.unopened) wire.sealed = doc.unopened;
  else if (doc.secrets && passphrase) wire.sealed = await seal(passphrase, doc.secrets);
  else if (doc.secrets) wire.secrets = doc.secrets;
  return wire;
}

export const sealing = (lock: Lock, remote: Rec | null): { seal: string | null; forget: boolean } =>
  !lock.passphrase || lock.pending === "remove" || lock.pending === "reset" ? { seal: null, forget: false }
  : lock.pending === "set" || typeof remote?.sealed === "string" ? { seal: lock.passphrase, forget: false }
  : { seal: null, forget: true };

export async function fromWire(v: Rec, passphrases: string | null | string[], read: (v: Rec) => Omit<Doc, "secrets" | "unopened">): Promise<Doc> {
  const doc: Doc = read(v);
  doc.settings = Object.fromEntries(Object.entries(doc.settings).filter(([k]) => synced(k)));
  if (typeof v.sealed === "string") {
    for (const p of [passphrases ?? []].flat()) if ((doc.secrets = (await open(p, v.sealed)) ?? undefined)) break;
    if (!doc.secrets) doc.unopened = v.sealed;
  } else if (isRecord(v.secrets)) {
    doc.secrets = readSecrets(v.secrets);
  }
  return doc;
}

export const readSecrets = (v: Rec): Secrets => ({ keys: readKeyMap(v.keys), addons: uniqueSorted(strings(v.addons)) });
export const sameDoc = (a: Doc, b: Doc) => stable({ ...a, unopened: undefined }) === stable({ ...b, unopened: undefined });
export const stable = (v: unknown): string =>
  JSON.stringify(v, (_k, val) => (isRecord(val) ? Object.fromEntries(Object.entries(val).sort(([a], [b]) => (a < b ? -1 : a > b ? 1 : 0))) : val)) ?? "undefined";

export function mergeDocs(base: Doc, local: Doc, remote: Doc): Doc {
  const doc = {} as Doc;
  for (const s of SECTIONS) doc[s] = mergeRecords(base[s], local[s], remote[s]) as never;
  if (remote.unopened) {
    doc.unopened = remote.unopened;
    if (local.secrets) doc.secrets = local.secrets;
  } else if (local.secrets && remote.secrets) {
    const was = base.secrets ?? { keys: {}, addons: [] };
    const keys = mergeRecords(was.keys, local.secrets.keys, remote.secrets.keys) as Record<string, string>;
    const added = local.secrets.addons.filter((a) => !was.addons.includes(a));
    const removed = new Set(was.addons.filter((a) => !local.secrets!.addons.includes(a)));
    doc.secrets = { keys, addons: uniqueSorted([...remote.secrets.addons, ...added]).filter((a) => !removed.has(a)) };
  } else if (local.secrets ?? remote.secrets) {
    doc.secrets = local.secrets ?? remote.secrets;
  }
  return doc;
}

export const firstDoc = (local: Doc, remote: Doc): Doc => openedDoc(local, local, remote);

export function openedDoc(base: Doc, local: Doc, remote: Doc): Doc {
  const doc = mergeDocs({ ...base, secrets: local.secrets }, local, remote);
  if (doc.secrets && local.secrets) {
    doc.secrets = { keys: { ...local.secrets.keys, ...doc.secrets.keys }, addons: uniqueSorted([...doc.secrets.addons, ...local.secrets.addons]) };
  }
  return doc;
}

export function withUnknown(doc: Doc, saved: Doc | undefined, knows: Record<Section, (key: string) => boolean>): Doc {
  if (!saved) return doc;
  const out = { ...doc };
  for (const s of SECTIONS) {
    const unknown = Object.entries(saved[s]).filter(([k]) => !knows[s](k));
    if (unknown.length) out[s] = { ...Object.fromEntries(unknown), ...doc[s] } as never;
  }
  return out;
}

function mergeRecords(base: Rec, local: Rec, remote: Rec) {
  const out: Rec = {};
  for (const k of new Set([...Object.keys(local), ...Object.keys(remote), ...Object.keys(base)])) {
    const v = stable(local[k]) !== stable(base[k]) ? local[k] : remote[k];
    if (v !== undefined) out[k] = v;
  }
  return out;
}
