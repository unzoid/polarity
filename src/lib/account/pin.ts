/** Salted PBKDF2-HMAC-SHA256 4-digit PIN hashing and verification (`pbkdf2-sha256$<iter>$<salt>$<hash>`). */
export const PIN_LENGTH = 4;
export const PIN_ITERATIONS = 600_000;
const [ALGORITHM, SALT_BYTES, HASH_BYTES, MAX_ITERATIONS] = ["pbkdf2-sha256", 16, 32, 10_000_000];

export const isPin = (s: string) => new RegExp(`^[0-9]{${PIN_LENGTH}}$`).test(s);

export async function pbkdf2(secret: string, salt: Uint8Array, iterations: number, bytes = HASH_BYTES): Promise<Uint8Array> {
  const key = await crypto.subtle.importKey("raw", new TextEncoder().encode(secret), "PBKDF2", false, ["deriveBits"]);
  return new Uint8Array(await crypto.subtle.deriveBits({ name: "PBKDF2", hash: "SHA-256", salt: salt as BufferSource, iterations }, key, bytes * 8));
}

export function toBase64Url(bytes: Uint8Array): string {
  let s = "";
  for (const b of bytes) s += String.fromCharCode(b);
  return btoa(s).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");
}

export function fromBase64Url(s: string): Uint8Array | null {
  if (!/^[A-Za-z0-9_-]*$/.test(s)) return null;
  try { return Uint8Array.from(atob(s.replace(/-/g, "+").replace(/_/g, "/") + "=".repeat((4 - (s.length % 4)) % 4)), (c) => c.charCodeAt(0)); }
  catch { return null; }
}

export function parsePinHash(stored: string): { iterations: number; salt: Uint8Array; hash: Uint8Array } | null {
  const [algorithm, count, salt64, hash64, ...rest] = stored.split("$");
  if (rest.length || algorithm !== ALGORITHM || !/^[1-9][0-9]{0,8}$/.test(count ?? "")) return null;
  const [iterations, salt, hash] = [Number(count), fromBase64Url(salt64 ?? ""), fromBase64Url(hash64 ?? "")];
  return iterations <= MAX_ITERATIONS && salt && salt.length >= 8 && hash && hash.length >= 16 ? { iterations, salt, hash } : null;
}

export async function hashPin(pin: string, { iterations = PIN_ITERATIONS, salt }: { iterations?: number; salt?: Uint8Array } = {}): Promise<string> {
  if (!isPin(pin)) throw new Error(`A PIN is ${PIN_LENGTH} digits.`);
  const s = salt ?? crypto.getRandomValues(new Uint8Array(SALT_BYTES));
  return [ALGORITHM, String(iterations), toBase64Url(s), toBase64Url(await pbkdf2(pin, s, iterations))].join("$");
}

export async function verifyPin(pin: string, stored: string): Promise<boolean> {
  const parsed = parsePinHash(stored);
  if (!parsed || !isPin(pin)) return false;
  const hash = await pbkdf2(pin, parsed.salt, parsed.iterations, parsed.hash.length);
  let diff = 0;
  for (let i = 0; i < hash.length; i++) diff |= hash[i] ^ parsed.hash[i];
  return diff === 0;
}

export const needsRehash = (stored: string) => (parsePinHash(stored)?.iterations ?? 0) < PIN_ITERATIONS;
