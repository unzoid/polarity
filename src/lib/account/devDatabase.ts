/** Dev-channel database connection code stored in keychain (`polar.devdb`); tree-shaken in release builds. */
import { buildChannel, type BuildChannel } from "../platform/build";
import { keychainStorage, type KeyStorage } from "../platform/keychain";
import { fromBase64Url, toBase64Url } from "./pin";

export interface DevDatabase { url: string; key: string; }

const NAME = "polar.devdb";
const PREFIX = "polarity-db:";
const SESSION = ["polar.auth", "polar.auth-code-verifier", "polar.auth-user"];

const decodeUtf8Url = (s: string) => {
  const bytes = fromBase64Url(s);
  if (!bytes) throw new Error();
  return new TextDecoder().decode(bytes);
};

export function databaseProblem({ url, key }: DevDatabase): string | null {
  if (!/^https:\/\/[a-z0-9-]{1,63}\.supabase\.co$/.test(url)) return "The database address should look like https://<project>.supabase.co.";
  if (/^sb_secret_/.test(key)) return "That's a secret key. Use the project's publishable key: a secret key must never be in an app.";
  if (/^sb_publishable_[A-Za-z0-9_-]+$/.test(key)) return null;
  const parts = key.split(".");
  if (parts.length === 3) {
    try {
      const role = (JSON.parse(decodeUtf8Url(parts[1])) as { role?: unknown }).role;
      if (role === "anon") return null;
      if (role === "service_role") return "That's the service role key, a secret. Use the project's publishable (anon) key.";
    } catch {}
  }
  return "The key should be the project's publishable key (sb_publishable_…).";
}

export const connectionCode = (db: DevDatabase): string => PREFIX + toBase64Url(new TextEncoder().encode(JSON.stringify({ url: db.url, key: db.key })));

export function parseConnectionCode(text: string): DevDatabase | { problem: string } {
  const code = text.replace(/\s+/g, "");
  if (!code.startsWith(PREFIX)) return { problem: `A connection code starts with ${PREFIX}` };
  try {
    const v = JSON.parse(decodeUtf8Url(code.slice(PREFIX.length))) as Partial<DevDatabase>;
    if (typeof v.url !== "string" || typeof v.key !== "string") throw new Error();
    const db: DevDatabase = { url: v.url.replace(/\/+$/, ""), key: v.key };
    const problem = databaseProblem(db);
    return problem ? { problem } : db;
  } catch {
    return { problem: "That code isn't complete. Copy the whole code and paste it again." };
  }
}

let connected: DevDatabase | null = null;
export const devDatabase = () => connected;

export async function loadDevDatabase(storage: KeyStorage = keychainStorage(), channel = buildChannel): Promise<DevDatabase | null> {
  connected = null;
  if (channel !== "dev") return null;
  const saved = await storage.getItem(NAME).catch(() => null);
  const db = saved ? parseConnectionCode(saved) : null;
  return (connected = db && !("problem" in db) ? db : null);
}

export async function saveDevDatabase(text: string, storage: KeyStorage = keychainStorage()): Promise<string | null> {
  if (buildChannel !== "dev") return "Only dev builds connect to a database this way.";
  const db = parseConnectionCode(text);
  if ("problem" in db) return db.problem;
  await Promise.all(SESSION.map((k) => storage.removeItem(k)));
  await storage.setItem(NAME, connectionCode(db));
  return null;
}

export const removeDevDatabase = async (storage: KeyStorage = keychainStorage()) => {
  if (buildChannel === "dev") await Promise.all([...SESSION, NAME].map((k) => storage.removeItem(k)));
};

export const accountDatabase = (channel: BuildChannel, builtIn: { url?: string; key?: string }, dev: DevDatabase | null): DevDatabase | null =>
  channel === "dev" ? dev : builtIn.url && builtIn.key ? { url: builtIn.url, key: builtIn.key } : null;

export const databaseHost = (db: DevDatabase) => new URL(db.url).host;
