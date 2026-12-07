/** AES-256-GCM + PBKDF2-SHA-256 sealing for synced API keys and add-on links (`s1.<salt>.<nonce>.<ct>`). */
import { isRecord, strings } from "../parse";

export interface Secrets { keys: Record<string, string>; addons: string[]; }

export const readKeyMap = (v: unknown): Record<string, string> =>
  isRecord(v) ? Object.fromEntries(Object.entries(v).filter((e): e is [string, string] => typeof e[1] === "string")) : {};

const PREFIX = "s1";
const ROUNDS = 600_000;
let defaultRounds = ROUNDS;

/** Overrides default PBKDF2 rounds in tests; returns a restore callback. */
export function setDefaultRoundsForTests(rounds: number): () => void {
  const prev = defaultRounds;
  defaultRounds = rounds;
  return () => { defaultRounds = prev; };
}

const b64 = (bytes: Uint8Array) => btoa(String.fromCharCode(...bytes));
const unb64 = (text: string): Uint8Array<ArrayBuffer> => Uint8Array.from(atob(text), (c) => c.charCodeAt(0));

async function keyFor(passphrase: string, salt: Uint8Array<ArrayBuffer>, rounds = defaultRounds): Promise<CryptoKey> {
  const base = await crypto.subtle.importKey("raw", new TextEncoder().encode(passphrase.normalize("NFC")), "PBKDF2", false, ["deriveKey"]);
  return crypto.subtle.deriveKey({ name: "PBKDF2", hash: "SHA-256", salt, iterations: rounds }, base, { name: "AES-GCM", length: 256 }, false, ["encrypt", "decrypt"]);
}

export async function seal(passphrase: string, secrets: Secrets, rounds = defaultRounds): Promise<string> {
  const [salt, nonce] = [crypto.getRandomValues(new Uint8Array(16)), crypto.getRandomValues(new Uint8Array(12))];
  const sealed = new Uint8Array(
    await crypto.subtle.encrypt({ name: "AES-GCM", iv: nonce }, await keyFor(passphrase, salt, rounds), new TextEncoder().encode(JSON.stringify(secrets))),
  );
  return [PREFIX, b64(salt), b64(nonce), b64(sealed)].join(".");
}

export async function open(passphrase: string, text: string, rounds = defaultRounds): Promise<Secrets | null> {
  const parts = text.split(".");
  if (parts.length !== 4 || parts[0] !== PREFIX) return null;
  try {
    const [salt, nonce, sealed] = parts.slice(1).map(unb64);
    if (salt.length !== 16 || nonce.length !== 12) return null;
    const v: unknown = JSON.parse(new TextDecoder().decode(await crypto.subtle.decrypt({ name: "AES-GCM", iv: nonce }, await keyFor(passphrase, salt, rounds), sealed)));
    if (!isRecord(v) || !isRecord(v.keys) || !Array.isArray(v.addons)) return null;
    return { keys: readKeyMap(v.keys), addons: strings(v.addons) };
  } catch {
    return null;
  }
}
