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

export function b64urlEncode(bytes: Uint8Array): string {
  let s = "";
  for (const b of bytes) s += String.fromCharCode(b);
  return btoa(s).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");
}

function b64urlDecode(s: string): Uint8Array<ArrayBuffer> {
  const pad = s.length % 4 === 0 ? "" : "=".repeat(4 - (s.length % 4));
  const bin = atob(s.replace(/-/g, "+").replace(/_/g, "/") + pad);
  const out = new Uint8Array(new ArrayBuffer(bin.length));
  for (let i = 0; i < bin.length; i++) out[i] = bin.charCodeAt(i);
  return out;
}

export function sanitizeDisplayName(raw: string): string {
  const cleaned = raw.replace(/[\u0000-\u001f\u007f-\u009f]+/g, " ").trim();
  return Array.from(cleaned)
    .filter((c) => {
      if (c.length !== 1) return true;
      const code = c.charCodeAt(0);
      return code < 0xd800 || code > 0xdfff;
    })
    .slice(0, 32)
    .join("")
    .trim();
}

function extractSupabaseDisplayName(claims: Record<string, unknown>): string {
  const meta =
    claims.user_metadata && typeof claims.user_metadata === "object" && !Array.isArray(claims.user_metadata)
      ? (claims.user_metadata as Record<string, unknown>)
      : null;
  const candidates = [
    meta?.display_name,
    meta?.full_name,
    meta?.name,
    meta?.user_name,
    meta?.preferred_username,
    claims.user_name,
    claims.name,
  ];
  for (const candidate of candidates) {
    if (typeof candidate !== "string") continue;
    const clean = sanitizeDisplayName(candidate);
    if (clean) return clean;
  }
  return "Member";
}

async function importHmacKey(secret: string): Promise<CryptoKey> {
  return crypto.subtle.importKey("raw", textEnc.encode(secret), { name: "HMAC", hash: "SHA-256" }, false, ["sign", "verify"]);
}

export async function mintGuestToken(name: string, secret: string, ttlSeconds = 12 * 3600): Promise<{ token: string; identity: PartyIdentity }> {
  const cleanName = sanitizeDisplayName(name) || "Guest";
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
    const name = (typeof claims.name === "string" ? sanitizeDisplayName(claims.name) : "") || "Guest";
    return { id: claims.sub, name, isGuest: true };
  } catch {
    return null;
  }
}

export interface JwkEntry extends JsonWebKey {
  kid?: string;
  alg?: string;
}

export interface VerifyJwtOptions {
  fetchFn?: typeof fetch;
  nowSec?: number;
  issuer?: string;
  audience?: string;
}

const JWKS_CACHE_TTL_MS = 10 * 60_000;
const JWKS_REFRESH_COOLDOWN_MS = 30_000;

let jwksCache: { url: string; expiresAt: number; keys: JwkEntry[] } | null = null;
let lastJwksForceRefresh: { url: string; at: number } | null = null;

export function clearJwksCache(): void {
  jwksCache = null;
  lastJwksForceRefresh = null;
}

async function fetchJwks(
  url: string,
  fetchFn: typeof fetch,
  nowMs: number,
  forceRefresh = false,
): Promise<{ keys: JwkEntry[]; fromCache: boolean }> {
  const cacheHit = jwksCache !== null && jwksCache.url === url && nowMs < jwksCache.expiresAt;
  if (cacheHit && !forceRefresh) {
    return { keys: jwksCache!.keys, fromCache: true };
  }
  if (forceRefresh) {
    if (
      lastJwksForceRefresh !== null &&
      lastJwksForceRefresh.url === url &&
      nowMs - lastJwksForceRefresh.at < JWKS_REFRESH_COOLDOWN_MS
    ) {
      return { keys: jwksCache?.url === url ? jwksCache.keys : [], fromCache: true };
    }
    lastJwksForceRefresh = { url, at: nowMs };
  }
  const res = await fetchFn(url);
  if (!res.ok) throw new Error(`JWKS HTTP ${res.status}`);
  const body = (await res.json()) as { keys?: JwkEntry[] };
  const keys = Array.isArray(body.keys) ? body.keys : [];
  jwksCache = { url, expiresAt: nowMs + JWKS_CACHE_TTL_MS, keys };
  return { keys, fromCache: false };
}

export async function verifySupabaseJwt(
  token: string,
  jwksUrl: string,
  options: VerifyJwtOptions = {},
): Promise<PartyIdentity | null> {
  const parts = token.split(".");
  if (parts.length !== 3 || !jwksUrl) return null;
  const fetchFn = options.fetchFn ?? fetch;
  const nowMs = options.nowSec !== undefined ? options.nowSec * 1000 : Date.now();
  const nowSec = options.nowSec ?? Math.floor(nowMs / 1000);
  try {
    const header = JSON.parse(new TextDecoder().decode(b64urlDecode(parts[0]))) as { kid?: string; alg?: string };
    if (header.alg !== "ES256" && header.alg !== "RS256") return null;
    const claims = JSON.parse(new TextDecoder().decode(b64urlDecode(parts[1]))) as Record<string, unknown>;
    if (typeof claims.sub !== "string" || !claims.sub.trim() || typeof claims.exp !== "number" || !Number.isFinite(claims.exp) || claims.exp <= nowSec) {
      return null;
    }
    if (claims.nbf !== undefined && (typeof claims.nbf !== "number" || !Number.isFinite(claims.nbf) || claims.nbf > nowSec)) return null;
    if (options.issuer && claims.iss !== options.issuer) return null;
    if (options.audience && claims.aud !== options.audience && !(Array.isArray(claims.aud) && claims.aud.includes(options.audience))) return null;
    const findMatchingKey = (keys: JwkEntry[]) =>
      keys.find((k) => (!header.kid || k.kid === header.kid) && (!k.alg || k.alg === header.alg));

    const initial = await fetchJwks(jwksUrl, fetchFn, nowMs, false);
    let jwk = findMatchingKey(initial.keys);
    if (!jwk && initial.fromCache && header.kid) {
      const refreshed = await fetchJwks(jwksUrl, fetchFn, nowMs, true);
      jwk = findMatchingKey(refreshed.keys);
    }
    if (!jwk) return null;

    const importAlg =
      header.alg === "ES256"
        ? ({ name: "ECDSA", namedCurve: "P-256" } as const)
        : ({ name: "RSASSA-PKCS1-v1_5", hash: "SHA-256" } as const);
    const verifyAlg =
      header.alg === "ES256"
        ? ({ name: "ECDSA", hash: "SHA-256" } as const)
        : ({ name: "RSASSA-PKCS1-v1_5" } as const);
    const key = await crypto.subtle.importKey("jwk", jwk, importAlg, false, ["verify"]);
    const signingInput = textEnc.encode(`${parts[0]}.${parts[1]}`);
    const sig = b64urlDecode(parts[2]);
    const valid = await crypto.subtle.verify(verifyAlg, key, sig, signingInput);
    if (!valid) return null;
    const name = extractSupabaseDisplayName(claims);
    return { id: claims.sub.trim(), name, isGuest: false };
  } catch {
    return null;
  }
}
