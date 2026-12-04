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
  GUEST_TOKEN_SECRET?: string;
}

const CORS = {
  "access-control-allow-origin": "*",
  "access-control-allow-methods": "GET, POST, OPTIONS",
  "access-control-allow-headers": "authorization, content-type",
};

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
      const body = (await request.json().catch(() => ({}))) as { name?: string };
      const minted = await mintGuestToken(body.name ?? "Guest", env.GUEST_TOKEN_SECRET);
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
            ? await verifySupabaseJwt(bearer, env.SUPABASE_JWKS_URL)
            : null;
      if (!identity) return new Response("Invalid token", { status: 401 });

      const headers = new Headers(request.headers);
      headers.set("X-Polar-Peer-Id", identity.id);
      headers.set("X-Polar-Peer-Name", identity.name);
      headers.set("X-Polar-Peer-Guest", identity.isGuest ? "1" : "0");
      const stub = env.PARTY_ROOMS.get(env.PARTY_ROOMS.idFromName(code));
      return stub.fetch(new Request(request.url, { headers, method: request.method }));
    }

    return new Response("Not Found", { status: 404, headers: CORS });
  },
};
