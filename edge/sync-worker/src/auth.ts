/**
 * Supabase Auth JWT verification via cached JWKS (RS256 / ES256).
 *
 * The sync worker uses the verified `sub` claim exclusively as `accountId` to isolate every
 * profile's R2 ciphertext blobs and D1 cursor metadata. It never receives or sees any
 * encryption key or decrypted payload.
 */

export interface SyncIdentity {
  accountId: string;
  exp: number;
}

export interface JwkEntry extends JsonWebKey {
  kid?: string;
  alg?: string;
}

const textEnc = new TextEncoder();
const textDec = new TextDecoder();

export function b64urlDecode(s: string): Uint8Array<ArrayBuffer> {
  const pad = s.length % 4 === 0 ? "" : "=".repeat(4 - (s.length % 4));
  const bin = atob(s.replace(/-/g, "+").replace(/_/g, "/") + pad);
  const out = new Uint8Array(new ArrayBuffer(bin.length));
  for (let i = 0; i < bin.length; i++) out[i] = bin.charCodeAt(i);
  return out;
}

export function b64urlEncode(bytes: Uint8Array): string {
  let s = "";
  for (let i = 0; i < bytes.length; i++) s += String.fromCharCode(bytes[i]);
  return btoa(s).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");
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

export interface VerifyJwtOptions {
  fetchFn?: typeof fetch;
  nowSec?: number;
}

export async function verifySupabaseJwt(
  token: string,
  jwksUrl: string,
  options: VerifyJwtOptions = {},
): Promise<SyncIdentity | null> {
  const parts = token.split(".");
  if (parts.length !== 3 || !jwksUrl) return null;
  const fetchFn = options.fetchFn ?? fetch;
  const nowMs = options.nowSec !== undefined ? options.nowSec * 1000 : Date.now();
  const nowSec = options.nowSec ?? Math.floor(nowMs / 1000);

  try {
    const header = JSON.parse(textDec.decode(b64urlDecode(parts[0]))) as {
      kid?: string;
      alg?: string;
    };
    if (header.alg !== "ES256" && header.alg !== "RS256") {
      return null;
    }

    const claims = JSON.parse(textDec.decode(b64urlDecode(parts[1]))) as Record<string, unknown>;
    if (typeof claims.sub !== "string" || !claims.sub.trim() || claims.sub.length > 128) {
      return null;
    }
    if (typeof claims.exp !== "number" || !Number.isFinite(claims.exp) || claims.exp < nowSec) {
      return null;
    }
    if (typeof claims.nbf === "number" && Number.isFinite(claims.nbf) && claims.nbf > nowSec + 60) {
      return null;
    }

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

    return { accountId: claims.sub.trim(), exp: claims.exp };
  } catch {
    return null;
  }
}
