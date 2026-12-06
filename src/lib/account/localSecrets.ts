/** Private per-profile sync data (secrets, missing addons, passphrase) kept in keychain with legacy migration. */
import { storeLocal } from "../errors";
import { isRecord, storedJson, strings } from "../parse";
import { keychainStorage, type KeyStorage } from "../platform/keychain";
import { readKeyMap, type Secrets } from "./secrets";
import type { Lock } from "./settingsDoc";

export interface Private { secrets?: Secrets; draftSecrets?: Secrets; missing: string[]; lock: Lock; }

const name = (space: string) => `polar.sync.${space}`;
const syncKey = (space: string) => `polar.settingsSync.${space}`;
const passphraseKey = (space: string) => `polar.secretsPassphrase.${space}`;

let storage: KeyStorage | undefined;
const store = () => (storage ??= keychainStorage());
const readied = new Map<string, Promise<void>>();

export const setPrivateStorage = (s: KeyStorage) => { storage = s; readied.clear(); };
export const forgetPrivate = (space: string) => { void store().removeItem(name(space)); readied.delete(space); };

export function privateOf(space: string): Private {
  const raw = store().peek(name(space));
  return (typeof raw === "string" ? parse(raw) : undefined) ?? legacy(space) ?? { missing: [], lock: {} };
}

export function setPrivate(space: string, p: Private) {
  void store().setItem(
    name(space),
    JSON.stringify({
      missing: p.missing,
      lock: p.lock,
      ...(p.secrets && { secrets: p.secrets }),
      ...(p.draftSecrets && { draftSecrets: p.draftSecrets }),
    }),
  );
  dropLegacy(space);
}

export function ready(space: string): Promise<void> {
  let done = readied.get(space);
  if (!done) {
    done = store().getItem(name(space)).then(() => { const old = legacy(space); if (old) setPrivate(space, old); });
    readied.set(space, done);
  }
  return done;
}

const readSecrets = (v: Record<string, unknown>): Secrets => ({ keys: readKeyMap(v.keys), addons: strings(v.addons) });

function parse(raw: string): Private | undefined {
  try {
    const v: unknown = JSON.parse(raw);
    if (isRecord(v)) {
      return {
        missing: strings(v.missing),
        lock: readLock(v.lock),
        ...(isRecord(v.secrets) && { secrets: readSecrets(v.secrets) }),
        ...(isRecord(v.draftSecrets) && { draftSecrets: readSecrets(v.draftSecrets) }),
      };
    }
  } catch {}
}

function readLock(v: unknown): Lock {
  if (!isRecord(v)) return {};
  const text = (x: unknown) => (typeof x === "string" && x ? x : undefined);
  const [passphrase, previous] = [text(v.passphrase), text(v.previous)];
  return { ...(passphrase && { passphrase }), ...(previous && { previous }), ...(v.pending === "set" || v.pending === "remove" || v.pending === "reset" ? { pending: v.pending } : {}) };
}

function legacy(space: string): Private | undefined {
  const saved = storedJson(localStorage, syncKey(space));
  const doc = isRecord(saved) && isRecord(saved.doc) ? saved.doc : undefined;
  const secrets = doc && isRecord(doc.secrets) ? readSecrets(doc.secrets) : undefined;
  const missing = isRecord(saved) && Array.isArray(saved.missing) ? strings(saved.missing) : undefined;
  const raw = localStorage.getItem(passphraseKey(space));
  if (!secrets && !missing?.length && !raw) return;
  const v = raw ? storedJson(localStorage, passphraseKey(space)) : undefined;
  return { missing: missing ?? [], lock: !raw ? {} : isRecord(v) ? readLock(v) : { passphrase: raw }, ...(secrets && { secrets }) };
}

function dropLegacy(space: string) {
  localStorage.removeItem(passphraseKey(space));
  const saved = storedJson(localStorage, syncKey(space));
  if (!isRecord(saved)) return;
  const doc = isRecord(saved.doc) ? { ...saved.doc } : undefined;
  if (!(doc && "secrets" in doc) && !("missing" in saved)) return;
  if (doc) delete doc.secrets;
  const { missing: _, ...rest } = saved;
  storeLocal(syncKey(space), JSON.stringify(doc ? { ...rest, doc } : rest));
}
