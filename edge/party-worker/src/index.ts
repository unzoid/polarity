/**
 * Polarity Edge Watch-Party Worker (Cloudflare Workers + Durable Objects WebSocket Hibernation).
 * Supports both Supabase Auth JWTs (validated via JWKS) and account-optional Guest tokens.
 */

import { mintGuestToken, verifyGuestToken, verifySupabaseJwt } from "./auth";
import { ROOM_CODE_RE } from "./protocol";

export { PartyRoomDO } from "./room";

export interface Env {
  PARTY_ROOMS: {
    idFromName(name: string): unknown;
    get(id: unknown): { fetch(request: Request): Promise<Response> };
  };
  SUPABASE_JWKS_URL?: string;
  SUPABASE_JWT_ISSUER?: string;
  SUPABASE_JWT_AUDIENCE?: string;
  GUEST_TOKEN_SECRET?: string;
}

const CORS = {
  "access-control-allow-origin": "*",
  "access-control-allow-methods": "GET, POST, OPTIONS",
  "access-control-allow-headers": "authorization, content-type",
};

const MAX_GUEST_TOKEN_BODY_BYTES = 4096;
// Best-effort per-isolate sliding window. Prefer the edge-supplied client address.
const guestRequests = new Map<string, number[]>();
function allowGuest(request: Request) {
  const ip = request.headers.get("CF-Connecting-IP")?.trim() || request.headers.get("X-Forwarded-For")?.split(",", 1)[0].trim();
  if (!ip) return true;
  const now = Date.now();
  const recent = (guestRequests.get(ip) ?? []).filter((t) => now - t < 60_000);
  if (recent.length >= 20) return false;
  guestRequests.delete(ip);
  if (guestRequests.size >= 4096) guestRequests.delete(guestRequests.keys().next().value!);
  guestRequests.set(ip, [...recent, now]);
  return true;
}

const textDec = new TextDecoder();

async function readBoundedText(request: Request, maxBytes: number): Promise<string | null> {
  const clRaw = request.headers.get("content-length");
  if (clRaw !== null && /^\d+$/.test(clRaw.trim()) && Number(clRaw.trim()) > maxBytes) {
    return null;
  }
  if (!request.body) return "";
  const reader = request.body.getReader();
  const chunks: Uint8Array[] = [];
  let total = 0;
  try {
    while (true) {
      const { done, value } = await reader.read();
      if (done) break;
      if (!value || value.byteLength === 0) continue;
      total += value.byteLength;
      if (total > maxBytes) {
        await reader.cancel().catch(() => {});
        return null;
      }
      chunks.push(value);
    }
  } finally {
    reader.releaseLock();
  }
  if (chunks.length === 0) return "";
  if (chunks.length === 1) return textDec.decode(chunks[0]);
  const out = new Uint8Array(total);
  let offset = 0;
  for (const chunk of chunks) {
    out.set(chunk, offset);
    offset += chunk.byteLength;
  }
  return textDec.decode(out);
}

export default {
  async fetch(request: Request, env: Env): Promise<Response> {
    if (request.method === "OPTIONS") return new Response(null, { status: 204, headers: CORS });
    const url = new URL(request.url);

    if (url.pathname === "/health") {
      return Response.json({ ok: true, service: "polarity-party-edge" }, { headers: CORS });
    }

    // Account-optional Guest token issuance (zero Supabase account required to join a Watch Party).
    if (url.pathname === "/guest-token" && request.method === "POST") {
      if (!env.GUEST_TOKEN_SECRET) return Response.json({ error: "guest_disabled" }, { status: 503, headers: CORS });
      if (!allowGuest(request)) return Response.json({ error: "rate_limited" }, { status: 429, headers: { ...CORS, "retry-after": "60" } });
      const rawBody = await readBoundedText(request, MAX_GUEST_TOKEN_BODY_BYTES);
      if (rawBody === null) {
        return Response.json({ error: "payload_too_large" }, { status: 413, headers: CORS });
      }
      let guestName = "Guest";
      if (rawBody.trim().length > 0) {
        let parsed: unknown;
        try {
          parsed = JSON.parse(rawBody);
        } catch {
          return Response.json({ error: "invalid_json" }, { status: 400, headers: CORS });
        }
        if (!parsed || typeof parsed !== "object" || Array.isArray(parsed)) {
          return Response.json({ error: "invalid_body" }, { status: 400, headers: CORS });
        }
        const rec = parsed as Record<string, unknown>;
        if (rec.name !== undefined) {
          if (typeof rec.name !== "string") {
            return Response.json({ error: "invalid_name" }, { status: 400, headers: CORS });
          }
          guestName = rec.name;
        }
      }
      const minted = await mintGuestToken(guestName, env.GUEST_TOKEN_SECRET);
      return Response.json(minted, { headers: CORS });
    }

    const m = /^\/room\/([A-Z0-9]{6})\/ws$/.exec(url.pathname);
    if (m && ROOM_CODE_RE.test(m[1])) {
      const code = m[1];
      const bearer = request.headers.get("Authorization")?.replace(/^Bearer\s+/i, "") ?? url.searchParams.get("token") ?? "";
      if (!bearer) return new Response("Unauthorized", { status: 401 });

      const identity =
        bearer.startsWith("g1.") && env.GUEST_TOKEN_SECRET
          ? await verifyGuestToken(bearer, env.GUEST_TOKEN_SECRET)
          : env.SUPABASE_JWKS_URL
            ? await verifySupabaseJwt(bearer, env.SUPABASE_JWKS_URL, {
                issuer: env.SUPABASE_JWT_ISSUER, audience: env.SUPABASE_JWT_AUDIENCE,
              })
            : null;
      if (!identity) return new Response("Invalid token", { status: 401 });

      const headers = new Headers(request.headers);
      headers.set("X-Polar-Peer-Id", identity.id);
      headers.set("X-Polar-Peer-Name", encodeURIComponent(identity.name));
      headers.set("X-Polar-Peer-Guest", identity.isGuest ? "1" : "0");
      const stub = env.PARTY_ROOMS.get(env.PARTY_ROOMS.idFromName(code));
      return stub.fetch(new Request(request.url, { headers, method: request.method }));
    }

    return new Response("Not Found", { status: 404, headers: CORS });
  },
};
