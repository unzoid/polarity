/**
 * Polarity Zero-Knowledge E2EE Sync Edge Worker (Cloudflare Workers + R2 + D1).
 *
 * Endpoints:
 * - `GET  /health`
 * - `GET  /sync/:profile/state?since=<seq>&limit=<n>`
 * - `GET  /sync/:profile/snapshot` (streams raw binary snapshot ciphertext directly from R2)
 * - `POST /sync/:profile/deltas`   (monotonic append — zero CAS contention across devices)
 * - `POST /sync/:profile/compact`  (writes compacted snapshot + advances base epoch)
 */

import { verifySupabaseJwt } from "./auth";
import {
  DEFAULT_PULL_LIMIT,
  MAX_DELTA_BYTES,
  MAX_SNAPSHOT_BYTES,
  SyncStore,
  SyncStoreError,
  decodeBase64,
  type D1DatabaseLike,
  type R2BucketLike,
  type SyncStoreOptions,
} from "./store";

export { SCHEMA_SQL, SyncStore, SyncStoreError } from "./store";
export { clearJwksCache, verifySupabaseJwt } from "./auth";

export interface Env {
  SYNC_BLOBS: R2BucketLike;
  SYNC_DB: D1DatabaseLike;
  SUPABASE_JWKS_URL?: string;
}

export interface SyncWorkerDeps {
  fetchFn?: typeof fetch;
  nowMs?: () => number;
  storeOptions?: SyncStoreOptions;
}

const PROFILE_ID_RE = /^[a-zA-Z0-9_-]{1,64}$/;
const UNSIGNED_INT_RE = /^\d+$/;
const MAX_DELTA_JSON_BYTES = Math.ceil(MAX_DELTA_BYTES / 3) * 4 + 4096;
const MAX_SNAPSHOT_JSON_BYTES = Math.ceil(MAX_SNAPSHOT_BYTES / 3) * 4 + 4096;
const textDec = new TextDecoder();

function parseUnsignedInt(raw: string): number | null {
  if (!UNSIGNED_INT_RE.test(raw)) return null;
  const n = Number(raw);
  return Number.isSafeInteger(n) ? n : null;
}

async function readBoundedBytes(request: Request, maxBytes: number, errorMessage: string): Promise<Uint8Array> {
  const clRaw = request.headers.get("content-length");
  if (clRaw !== null) {
    const trimmed = clRaw.trim();
    if (UNSIGNED_INT_RE.test(trimmed) && Number(trimmed) > maxBytes) {
      await request.body?.cancel().catch(() => {});
      throw new SyncStoreError(413, "payload_too_large", errorMessage);
    }
  }
  if (!request.body) {
    return new Uint8Array(0);
  }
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
        throw new SyncStoreError(413, "payload_too_large", errorMessage);
      }
      chunks.push(value);
    }
  } finally {
    reader.releaseLock();
  }
  if (chunks.length === 0) return new Uint8Array(0);
  if (chunks.length === 1) return chunks[0];
  const out = new Uint8Array(total);
  let offset = 0;
  for (const chunk of chunks) {
    out.set(chunk, offset);
    offset += chunk.byteLength;
  }
  chunks.length = 0;
  return out;
}

async function readBoundedJsonObject(
  request: Request,
  maxBytes: number,
  sizeErrorMessage: string,
): Promise<Record<string, unknown>> {
  const raw = await readBoundedBytes(request, maxBytes, sizeErrorMessage);
  let parsed: unknown;
  try {
    parsed = JSON.parse(textDec.decode(raw));
  } catch {
    throw new SyncStoreError(400, "invalid_json", "Request body must be valid JSON.");
  }
  if (!parsed || typeof parsed !== "object" || Array.isArray(parsed)) {
    throw new SyncStoreError(400, "invalid_json", "Request body must be a JSON object.");
  }
  return parsed as Record<string, unknown>;
}

const CORS_HEADERS: Record<string, string> = {
  "access-control-allow-origin": "*",
  "access-control-allow-methods": "GET, POST, OPTIONS",
  "access-control-allow-headers": "authorization, content-type, x-polar-base-seq, x-polar-expected-epoch",
  "access-control-expose-headers": "x-polar-snapshot-epoch, x-polar-snapshot-seq",
  "cache-control": "no-store",
};

function jsonResponse(body: unknown, status = 200): Response {
  return Response.json(body, { status, headers: CORS_HEADERS });
}

function errorResponse(status: number, code: string, message: string): Response {
  return jsonResponse({ error: code, message }, status);
}

async function parseCiphertextBody(request: Request): Promise<Uint8Array> {
  const ct = (request.headers.get("content-type") ?? "").toLowerCase();
  if (ct.includes("application/json")) {
    const parsed = await readBoundedJsonObject(
      request,
      MAX_DELTA_JSON_BYTES,
      `Delta JSON payload exceeds maximum allowed size for ${MAX_DELTA_BYTES} byte blobs.`,
    );
    if (typeof parsed.blobBase64 !== "string" || !parsed.blobBase64) {
      throw new SyncStoreError(400, "missing_blob", "JSON body requires non-empty blobBase64.");
    }
    try {
      return decodeBase64(parsed.blobBase64);
    } catch {
      throw new SyncStoreError(400, "invalid_base64", "blobBase64 is not valid base64.");
    }
  }
  return readBoundedBytes(request, MAX_DELTA_BYTES, `Delta blob exceeds ${MAX_DELTA_BYTES} bytes.`);
}

async function parseCompactPayload(
  request: Request,
): Promise<{ baseSeq: number; expectedEpoch?: number; ciphertext: Uint8Array }> {
  const ct = (request.headers.get("content-type") ?? "").toLowerCase();
  if (ct.includes("application/json")) {
    const parsed = await readBoundedJsonObject(
      request,
      MAX_SNAPSHOT_JSON_BYTES,
      `Snapshot JSON payload exceeds maximum allowed size for ${MAX_SNAPSHOT_BYTES} byte blobs.`,
    );
    if (typeof parsed.baseSeq !== "number" || !Number.isSafeInteger(parsed.baseSeq) || parsed.baseSeq < 1) {
      throw new SyncStoreError(400, "invalid_base_seq", "baseSeq must be a positive integer.");
    }
    if (
      parsed.expectedEpoch !== undefined &&
      (typeof parsed.expectedEpoch !== "number" || !Number.isSafeInteger(parsed.expectedEpoch) || parsed.expectedEpoch < 0)
    ) {
      throw new SyncStoreError(400, "invalid_epoch", "expectedEpoch must be a non-negative integer.");
    }
    if (typeof parsed.blobBase64 !== "string" || !parsed.blobBase64) {
      throw new SyncStoreError(400, "missing_blob", "JSON body requires non-empty blobBase64.");
    }
    let ciphertext: Uint8Array;
    try {
      ciphertext = decodeBase64(parsed.blobBase64);
    } catch {
      throw new SyncStoreError(400, "invalid_base64", "blobBase64 is not valid base64.");
    }
    return {
      baseSeq: parsed.baseSeq,
      expectedEpoch: parsed.expectedEpoch as number | undefined,
      ciphertext,
    };
  }

  const baseSeqRaw = request.headers.get("x-polar-base-seq");
  const baseSeq = baseSeqRaw !== null ? parseUnsignedInt(baseSeqRaw) : null;
  if (baseSeq === null || baseSeq < 1) {
    throw new SyncStoreError(400, "invalid_base_seq", "Missing or invalid X-Polar-Base-Seq header.");
  }
  const epochRaw = request.headers.get("x-polar-expected-epoch");
  let expectedEpoch: number | undefined;
  if (epochRaw !== null) {
    const parsedEpoch = parseUnsignedInt(epochRaw);
    if (parsedEpoch === null) {
      throw new SyncStoreError(400, "invalid_epoch", "Invalid X-Polar-Expected-Epoch header.");
    }
    expectedEpoch = parsedEpoch;
  }
  const ciphertext = await readBoundedBytes(
    request,
    MAX_SNAPSHOT_BYTES,
    `Snapshot blob exceeds ${MAX_SNAPSHOT_BYTES} bytes.`,
  );
  return { baseSeq, expectedEpoch, ciphertext };
}

export function createSyncWorker(deps: SyncWorkerDeps = {}) {
  return {
    async fetch(request: Request, env: Env): Promise<Response> {
      if (request.method === "OPTIONS") {
        return new Response(null, { status: 204, headers: CORS_HEADERS });
      }

      const url = new URL(request.url);
      if (url.pathname === "/health" && request.method === "GET") {
        return jsonResponse({ ok: true, service: "polarity-sync-edge" });
      }

      const match = /^\/sync\/([^/]+)\/(state|snapshot|deltas|compact)$/.exec(url.pathname);
      if (!match) {
        return errorResponse(404, "not_found", "Unknown sync route.");
      }

      let profileId: string;
      try {
        profileId = decodeURIComponent(match[1]);
      } catch {
        return errorResponse(400, "invalid_profile", "Malformed profile identifier.");
      }
      const action = match[2];
      if (!PROFILE_ID_RE.test(profileId)) {
        return errorResponse(400, "invalid_profile", "Profile identifier contains invalid characters.");
      }

      if (!env.SUPABASE_JWKS_URL) {
        return errorResponse(503, "auth_not_configured", "SUPABASE_JWKS_URL is not configured.");
      }

      const authHeader = request.headers.get("authorization") ?? "";
      const bearer = authHeader.match(/^Bearer\s+(.+)$/i)?.[1]?.trim() ?? "";
      if (!bearer) {
        return errorResponse(401, "unauthorized", "Missing Bearer token.");
      }

      const nowMs = deps.nowMs ?? (() => Date.now());
      const identity = await verifySupabaseJwt(bearer, env.SUPABASE_JWKS_URL, {
        fetchFn: deps.fetchFn,
        nowSec: Math.floor(nowMs() / 1000),
      });
      if (!identity) {
        return errorResponse(401, "invalid_token", "Invalid or expired Supabase JWT.");
      }

      const store = new SyncStore(env.SYNC_DB, env.SYNC_BLOBS, nowMs, deps.storeOptions);

      try {
        if (action === "state" && request.method === "GET") {
          const sinceParam = url.searchParams.get("since");
          const since = sinceParam === null ? 0 : parseUnsignedInt(sinceParam);
          if (since === null) {
            return errorResponse(400, "invalid_since", "since query parameter must be a non-negative integer.");
          }
          const limitParam = url.searchParams.get("limit");
          const limit = limitParam === null ? DEFAULT_PULL_LIMIT : parseUnsignedInt(limitParam);
          if (limit === null || limit < 1) {
            return errorResponse(400, "invalid_limit", "limit query parameter must be a positive integer.");
          }
          const state = await store.getState(identity.accountId, profileId, since, limit);
          return jsonResponse(state);
        }

        if (action === "snapshot" && request.method === "GET") {
          const snap = await store.getSnapshotStream(identity.accountId, profileId);
          if (!snap) {
            return errorResponse(404, "snapshot_not_found", "No compacted snapshot exists for this profile.");
          }
          const headers: Record<string, string> = {
            ...CORS_HEADERS,
            "content-type": "application/octet-stream",
            "x-polar-snapshot-epoch": String(snap.epoch),
            "x-polar-snapshot-seq": String(snap.baseSeq),
          };
          if (snap.byteLen !== null) {
            headers["content-length"] = String(snap.byteLen);
          }
          return new Response(snap.body as BodyInit, { status: 200, headers });
        }

        if (action === "deltas" && request.method === "POST") {
          const ciphertext = await parseCiphertextBody(request);
          const result = await store.appendDelta(identity.accountId, profileId, ciphertext);
          return jsonResponse(result, 201);
        }

        if (action === "compact" && request.method === "POST") {
          const { baseSeq, expectedEpoch, ciphertext } = await parseCompactPayload(request);
          const result = await store.compact(
            identity.accountId,
            profileId,
            baseSeq,
            ciphertext,
            expectedEpoch,
          );
          return jsonResponse(result);
        }

        return errorResponse(405, "method_not_allowed", `Method ${request.method} not allowed for /${action}.`);
      } catch (err) {
        if (err instanceof SyncStoreError) {
          return errorResponse(err.status, err.code, err.message);
        }
        return errorResponse(500, "internal_error", "Unexpected sync worker error.");
      }
    },
  };
}

export default createSyncWorker();
