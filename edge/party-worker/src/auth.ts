/**
 * Hybrid Watch-Party authentication:
 * 1. Supabase Auth JWT verification via cached JWKS (RS256/ES256).
 * 2. Stateless HMAC-SHA256 Guest tokens so friends without a Supabase account can join by code.
 */

export interface PartyIdentity {
  id: string;
  name: string;
  isGuest: boolean;
}

const textEnc = new TextEncoder();

function b64urlEncode(bytes: Uint8Array): string {
  let s = "";
  for (const b of bytes) s += String.fromCharCode(b);
  return btoa(s).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");
}

function b64urlDecode(s: string): Uint8Array {
  const pad = s.length % 4 === 0 ? "" : "=".repeat(4 - (s.length % 4));
  const bin = atob(s.replace(/-/g, "+").replace(/_/g, "/") + pad);
  const out = new Uint8Array(bin.length);
  for (let i = 0; i < bin.length; i++) out[i] = bin.charCodeAt(i);
  return out;
}

async function importHmacKey(secret: string): Promise<CryptoKey> {
  return crypto.subtle.importKey("raw", textEnc.encode(secret), { name: "HMAC", hash: "SHA-256" }, false, ["sign", "verify"]);
}

export async function mintGuestToken(name: string, secret: string, ttlSeconds = 12 * 3600): Promise<{ token: string; identity: PartyIdentity }> {
  const cleanName = name.replace(/[\u0000-\u001f\u007f]+/g, " ").trim().slice(0, 32) || "Guest";
  const id = `guest_${crypto.randomUUID()}`;
  const exp = Math.floor(Date.now() / 1000) + ttlSeconds;
  const payload = b64urlEncode(textEnc.encode(JSON.stringify({ sub: id, name: cleanName, guest: true, exp })));
  const key = await importHmacKey(secret);
  const sig = new Uint8Array(await crypto.subtle.sign("HMAC", key, textEnc.encode(payload)));
  return { token: `g1.${payload}.${b64urlEncode(sig)}`, identity: { id, name: cleanName, isGuest: true } };
}

export async function verifyGuestToken(token: string, secret: string): Promise<PartyIdentity | null> {
  const parts = token.split(".");
  if (parts.length !== 3 || parts[0] !== "g1") return null;
  const [, payload, sigB64] = parts;
  try {
    const key = await importHmacKey(secret);
    const ok = await crypto.subtle.verify("HMAC", key, b64urlDecode(sigB64), textEnc.encode(payload));
    if (!ok) return null;
    const claims = JSON.parse(new TextDecoder().decode(b64urlDecode(payload))) as Record<string, unknown>;
    if (claims.guest !== true || typeof claims.sub !== "string" || typeof claims.exp !== "number") return null;
    if (claims.exp < Math.floor(Date.now() / 1000)) return null;
    const name = typeof claims.name === "string" && claims.name.trim() ? claims.name.trim().slice(0, 32) : "Guest";
    return { id: claims.sub, name, isGuest: true };
  } catch {
    return null;
  }
}

interface JwkEntry extends JsonWebKey {
  kid?: string;
  alg?: string;
}

let jwksCache: { url: string; expiresAt: number; keys: JwkEntry[] } | null = null;

async function fetchJwks(url: string): Promise<JwkEntry[]> {
  if (jwksCache && jwksCache.url === url && Date.now() < jwksCache.expiresAt) return jwksCache.keys;
  const res = await fetch(url);
  if (!res.ok) throw new Error(`JWKS HTTP ${res.status}`);
  const body = (await res.json()) as { keys?: JwkEntry[] };
  const keys = Array.isArray(body.keys) ? body.keys : [];
  jwksCache = { url, expiresAt: Date.now() + 10 * 60_000, keys };
  return keys;
}

export async function verifySupabaseJwt(token: string, jwksUrl: string): Promise<PartyIdentity | null> {
  const parts = token.split(".");
  if (parts.length !== 3 || !jwksUrl) return null;
  try {
    const header = JSON.parse(new TextDecoder().decode(b64urlDecode(parts[0]))) as { kid?: string; alg?: string };
    const claims = JSON.parse(new TextDecoder().decode(b64urlDecode(parts[1]))) as Record<string, unknown>;
    if (typeof claims.sub !== "string" || typeof claims.exp !== "number" || claims.exp < Math.floor(Date.now() / 1000)) {
      return null;
    }
    const keys = await fetchJwks(jwksUrl);
    const jwk = keys.find((k) => (!header.kid || k.kid === header.kid) && (!header.alg || !k.alg || k.alg === header.alg));
    if (!jwk) return null;
    const alg =
      header.alg === "ES256"
        ? ({ name: "ECDSA", namedCurve: "P-256", hash: "SHA-256" } as const)
        : ({ name: "RSASSA-PKCS1-v1_5", hash: "SHA-256" } as const);
    const key = await crypto.subtle.importKey("jwk", jwk, alg, false, ["verify"]);
    const signingInput = textEnc.encode(`${parts[0]}.${parts[1]}`);
    const sig = b64urlDecode(parts[2]);
    const valid = await crypto.subtle.verify(alg, key, sig, signingInput);
    if (!valid) return null;
    const name = typeof claims.user_name === "string" && claims.user_name.trim() ? claims.user_name.trim().slice(0, 32) : "Member";
    return { id: claims.sub, name, isGuest: false };
  } catch {
    return null;
  }
}
