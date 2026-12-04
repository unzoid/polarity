import { Database } from "bun:sqlite";
import { beforeEach, describe, expect, test } from "bun:test";
import { b64urlEncode, clearJwksCache, type JwkEntry } from "../src/auth";
import { createSyncWorker, SCHEMA_SQL, type Env } from "../src/index";
import {
  MAX_DELTA_BYTES,
  decodeBase64,
  encodeBase64,
  type D1DatabaseLike,
  type D1PreparedStatementLike,
  type D1ResultLike,
  type PullStateResponse,
  type R2BucketLike,
  type R2ObjectBodyLike,
} from "../src/store";

const textEnc = new TextEncoder();

class MockR2Bucket implements R2BucketLike {
  readonly objects = new Map<string, Uint8Array>();

  async put(key: string, value: ArrayBuffer | Uint8Array): Promise<void> {
    const bytes = value instanceof Uint8Array ? new Uint8Array(value) : new Uint8Array(value);
    this.objects.set(key, bytes);
  }

  async get(key: string): Promise<R2ObjectBodyLike | null> {
    const bytes = this.objects.get(key);
    if (!bytes) return null;
    const copy = new Uint8Array(bytes);
    return {
      async arrayBuffer(): Promise<ArrayBuffer> {
        return copy.buffer.slice(copy.byteOffset, copy.byteOffset + copy.byteLength);
      },
    };
  }

  async delete(keys: string | string[]): Promise<void> {
    for (const key of Array.isArray(keys) ? keys : [keys]) {
      this.objects.delete(key);
    }
  }
}

/**
 * Real SQLite-backed D1 adapter (`bun:sqlite`) executing the exact SQL queries and transactional
 * `batch()` semantics used in production Cloudflare D1.
 */
class SqliteD1Adapter implements D1DatabaseLike {
  readonly sqlite: Database;

  constructor() {
    this.sqlite = new Database(":memory:");
    this.sqlite.exec(SCHEMA_SQL);
  }

  prepare(query: string): D1PreparedStatementLike {
    const sqlite = this.sqlite;
    const makeStmt = (params: unknown[]): D1PreparedStatementLike & { _exec(): D1ResultLike } => ({
      bind(...values: unknown[]) {
        return makeStmt(values);
      },
      _exec(): D1ResultLike {
        const stmt = sqlite.query(query);
        const upper = query.trimStart().toUpperCase();
        if (upper.startsWith("SELECT") || upper.includes(" RETURNING ")) {
          const rows = stmt.all(...(params as [])) as Record<string, unknown>[];
          return { results: rows, success: true };
        }
        stmt.run(...(params as []));
        return { results: [], success: true };
      },
      async first<T = Record<string, unknown>>(): Promise<T | null> {
        const res = this._exec();
        return (res.results[0] as T | undefined) ?? null;
      },
      async all<T = Record<string, unknown>>(): Promise<D1ResultLike<T>> {
        return this._exec() as D1ResultLike<T>;
      },
      async run(): Promise<D1ResultLike> {
        return this._exec();
      },
    });
    return makeStmt([]);
  }

  async batch<T = Record<string, unknown>>(
    statements: D1PreparedStatementLike[],
  ): Promise<D1ResultLike<T>[]> {
    const tx = this.sqlite.transaction((stmts: Array<D1PreparedStatementLike & { _exec(): D1ResultLike }>) =>
      stmts.map((s) => s._exec() as D1ResultLike<T>),
    );
    return tx(statements as Array<D1PreparedStatementLike & { _exec(): D1ResultLike }>);
  }
}

interface TestJwtIssuer {
  jwksUrl: string;
  fetchFn: typeof fetch;
  signEs256(claims: Record<string, unknown>): Promise<string>;
  signRs256(claims: Record<string, unknown>): Promise<string>;
}

async function createTestJwtIssuer(): Promise<TestJwtIssuer> {
  const ecPair = await crypto.subtle.generateKey(
    { name: "ECDSA", namedCurve: "P-256" },
    true,
    ["sign", "verify"],
  );
  const rsaPair = await crypto.subtle.generateKey(
    {
      name: "RSASSA-PKCS1-v1_5",
      modulusLength: 2048,
      publicExponent: new Uint8Array([1, 0, 1]),
      hash: "SHA-256",
    },
    true,
    ["sign", "verify"],
  );

  const ecJwk = { ...(await crypto.subtle.exportKey("jwk", ecPair.publicKey)), kid: "ec-1", alg: "ES256" } as JwkEntry;
  const rsaJwk = { ...(await crypto.subtle.exportKey("jwk", rsaPair.publicKey)), kid: "rsa-1", alg: "RS256" } as JwkEntry;
  const jwksUrl = "https://auth.example.test/.well-known/jwks.json";

  const fetchFn: typeof fetch = (async (input: RequestInfo | URL) => {
    const url = typeof input === "string" ? input : input instanceof URL ? input.toString() : input.url;
    if (url === jwksUrl) {
      return Response.json({ keys: [ecJwk, rsaJwk] });
    }
    return new Response("Not Found", { status: 404 });
  }) as typeof fetch;

  async function signEs256(claims: Record<string, unknown>): Promise<string> {
    const h = b64urlEncode(textEnc.encode(JSON.stringify({ alg: "ES256", typ: "JWT", kid: "ec-1" })));
    const p = b64urlEncode(textEnc.encode(JSON.stringify(claims)));
    const sig = new Uint8Array(
      await crypto.subtle.sign({ name: "ECDSA", hash: "SHA-256" }, ecPair.privateKey, textEnc.encode(`${h}.${p}`)),
    );
    return `${h}.${p}.${b64urlEncode(sig)}`;
  }

  async function signRs256(claims: Record<string, unknown>): Promise<string> {
    const h = b64urlEncode(textEnc.encode(JSON.stringify({ alg: "RS256", typ: "JWT", kid: "rsa-1" })));
    const p = b64urlEncode(textEnc.encode(JSON.stringify(claims)));
    const sig = new Uint8Array(
      await crypto.subtle.sign({ name: "RSASSA-PKCS1-v1_5" }, rsaPair.privateKey, textEnc.encode(`${h}.${p}`)),
    );
    return `${h}.${p}.${b64urlEncode(sig)}`;
  }

  return { jwksUrl, fetchFn, signEs256, signRs256 };
}

function fakeCiphertext(tag: string, extraBytes = 64): Uint8Array {
  // Synthetic opaque AES-GCM envelope bytes (`PSYN` header + pseudo-random bytes, no plaintext).
  const out = new Uint8Array(18 + extraBytes + 16);
  out.set([0x50, 0x53, 0x59, 0x4e, 0x01, 0x01], 0);
  let seed = 0x811c9dc5;
  for (let i = 0; i < tag.length; i++) seed = Math.imul(seed ^ tag.charCodeAt(i), 0x01000193);
  for (let i = 6; i < out.length; i++) {
    seed = Math.imul(seed ^ i, 0x01000193);
    out[i] = (seed >>> 24) & 0xff;
  }
  return out;
}

describe("Polarity Zero-Knowledge R2/D1 E2EE Sync Edge Worker", () => {
  let issuer: TestJwtIssuer;
  let db: SqliteD1Adapter;
  let blobs: MockR2Bucket;
  let env: Env;
  let now: number;
  let worker: ReturnType<typeof createSyncWorker>;

  beforeEach(async () => {
    clearJwksCache();
    issuer = await createTestJwtIssuer();
    db = new SqliteD1Adapter();
    blobs = new MockR2Bucket();
    env = {
      SYNC_DB: db,
      SYNC_BLOBS: blobs,
      SUPABASE_JWKS_URL: issuer.jwksUrl,
    };
    now = 1_765_000_000_000;
    worker = createSyncWorker({ fetchFn: issuer.fetchFn, nowMs: () => now });
  });

  test("health check and auth enforcement (ES256, RS256, expired, tampered, missing)", async () => {
    const health = await worker.fetch(new Request("https://sync.example.test/health"), env);
    expect(health.status).toBe(200);
    expect(await health.json()).toEqual({ ok: true, service: "polarity-sync-edge" });

    // Missing Bearer token -> 401
    const noAuth = await worker.fetch(new Request("https://sync.example.test/sync/prof-1/state?since=0"), env);
    expect(noAuth.status).toBe(401);

    // Expired JWT -> 401
    const expiredJwt = await issuer.signEs256({ sub: "acct-a", exp: Math.floor(now / 1000) - 5 });
    const expiredRes = await worker.fetch(
      new Request("https://sync.example.test/sync/prof-1/state?since=0", {
        headers: { Authorization: `Bearer ${expiredJwt}` },
      }),
      env,
    );
    expect(expiredRes.status).toBe(401);

    // Tampered signature (flip a non-padding signature char) -> 401
    const validEs = await issuer.signEs256({ sub: "acct-a", exp: Math.floor(now / 1000) + 3600 });
    const esParts = validEs.split(".");
    const sigMid = Math.floor(esParts[2].length / 2);
    const flippedChar = esParts[2][sigMid] === "A" ? "B" : "A";
    const tampered = `${esParts[0]}.${esParts[1]}.${esParts[2].slice(0, sigMid)}${flippedChar}${esParts[2].slice(sigMid + 1)}`;
    const tamperedRes = await worker.fetch(
      new Request("https://sync.example.test/sync/prof-1/state?since=0", {
        headers: { Authorization: `Bearer ${tampered}` },
      }),
      env,
    );
    expect(tamperedRes.status).toBe(401);

    // Valid ES256 and RS256 both succeed on empty profile
    const validRsa = await issuer.signRs256({ sub: "acct-b", exp: Math.floor(now / 1000) + 3600 });
    for (const jwt of [validEs, validRsa]) {
      const res = await worker.fetch(
        new Request("https://sync.example.test/sync/prof-main/state?since=0", {
          headers: { Authorization: `Bearer ${jwt}` },
        }),
        env,
      );
      expect(res.status).toBe(200);
      expect((await res.json()) as PullStateResponse).toEqual({
        headSeq: 0,
        snapshotEpoch: 0,
        snapshotSeq: 0,
        snapshot: null,
        deltas: [],
        hasMore: false,
      });
    }

    // Invalid profile ID (path traversal) -> 400
    const badProf = await worker.fetch(
      new Request("https://sync.example.test/sync/..%2Fevil/state?since=0", {
        headers: { Authorization: `Bearer ${validEs}` },
      }),
      env,
    );
    expect(badProf.status).toBe(400);
  });

  test("concurrent delta appends allocate monotonic seqs with zero CAS contention and isolate accounts", async () => {
    const jwtA = await issuer.signEs256({ sub: "acct-alpha", exp: Math.floor(now / 1000) + 3600 });
    const jwtB = await issuer.signEs256({ sub: "acct-beta", exp: Math.floor(now / 1000) + 3600 });

    const blob1 = fakeCiphertext("device-apple-tv-op1", 96);
    const blob2 = fakeCiphertext("device-desktop-op2", 128);
    const blob3 = fakeCiphertext("device-mobile-op3", 80);

    // Three devices push concurrently (mix of raw binary & JSON base64).
    const [r1, r2, r3] = await Promise.all([
      worker.fetch(
        new Request("https://sync.example.test/sync/prof-main/deltas", {
          method: "POST",
          headers: { Authorization: `Bearer ${jwtA}`, "Content-Type": "application/octet-stream" },
          body: blob1,
        }),
        env,
      ),
      worker.fetch(
        new Request("https://sync.example.test/sync/prof-main/deltas", {
          method: "POST",
          headers: { Authorization: `Bearer ${jwtA}`, "Content-Type": "application/json" },
          body: JSON.stringify({ blobBase64: encodeBase64(blob2) }),
        }),
        env,
      ),
      worker.fetch(
        new Request("https://sync.example.test/sync/prof-main/deltas", {
          method: "POST",
          headers: { Authorization: `Bearer ${jwtA}`, "Content-Type": "application/octet-stream" },
          body: blob3,
        }),
        env,
      ),
    ]);

    expect([r1.status, r2.status, r3.status]).toEqual([201, 201, 201]);
    const seqs = [(await r1.json()).seq, (await r2.json()).seq, (await r3.json()).seq].sort((a, b) => a - b);
    expect(seqs).toEqual([1, 2, 3]);

    // R2 contains exactly 3 opaque ciphertext objects; D1 holds only cursor + metadata.
    expect(blobs.objects.size).toBe(3);

    // Incremental pull since=1 returns only seq 2 and 3.
    const pull = await worker.fetch(
      new Request("https://sync.example.test/sync/prof-main/state?since=1", {
        headers: { Authorization: `Bearer ${jwtA}` },
      }),
      env,
    );
    expect(pull.status).toBe(200);
    const state = (await pull.json()) as PullStateResponse;
    expect(state.headSeq).toBe(3);
    expect(state.snapshot).toBeNull();
    expect(state.deltas.map((d) => d.seq)).toEqual([2, 3]);

    // Full pull since=0 verifies exact ciphertext bytes round-trip verbatim.
    const pullAll = await worker.fetch(
      new Request("https://sync.example.test/sync/prof-main/state?since=0", {
        headers: { Authorization: `Bearer ${jwtA}` },
      }),
      env,
    );
    const allState = (await pullAll.json()) as PullStateResponse;
    expect(allState.deltas.length).toBe(3);
    const pulledHex = new Set(allState.deltas.map((d) => Buffer.from(decodeBase64(d.blobBase64)).toString("hex")));
    for (const orig of [blob1, blob2, blob3]) {
      expect(pulledHex.has(Buffer.from(orig).toString("hex"))).toBe(true);
    }

    // Account B querying the same profile ID sees empty state (strict cross-account isolation).
    const otherPull = await worker.fetch(
      new Request("https://sync.example.test/sync/prof-main/state?since=0", {
        headers: { Authorization: `Bearer ${jwtB}` },
      }),
      env,
    );
    const otherState = (await otherPull.json()) as PullStateResponse;
    expect(otherState.headSeq).toBe(0);
    expect(otherState.deltas).toEqual([]);
  });

  test("compaction writes snapshot, advances base epoch, prunes old deltas, and preserves concurrent post-base deltas", async () => {
    const jwt = await issuer.signEs256({ sub: "acct-compact", exp: Math.floor(now / 1000) + 3600 });

    // Append 3 deltas (seq 1, 2, 3).
    const d1 = fakeCiphertext("d1", 50);
    const d2 = fakeCiphertext("d2", 60);
    const d3 = fakeCiphertext("d3-post-compact", 70);
    for (const blob of [d1, d2, d3]) {
      const res = await worker.fetch(
        new Request("https://sync.example.test/sync/main/deltas", {
          method: "POST",
          headers: { Authorization: `Bearer ${jwt}`, "Content-Type": "application/octet-stream" },
          body: blob,
        }),
        env,
      );
      expect(res.status).toBe(201);
    }
    expect(blobs.objects.size).toBe(3);

    // Compact through baseSeq=2 (simulating seq=3 appended concurrently while compacting 1..=2).
    const snap1 = fakeCiphertext("snapshot-epoch-1", 240);
    const compactRes = await worker.fetch(
      new Request("https://sync.example.test/sync/main/compact", {
        method: "POST",
        headers: { Authorization: `Bearer ${jwt}`, "Content-Type": "application/json" },
        body: JSON.stringify({
          baseSeq: 2,
          expectedEpoch: 0,
          blobBase64: encodeBase64(snap1),
        }),
      }),
      env,
    );
    expect(compactRes.status).toBe(200);
    expect(await compactRes.json()).toEqual({
      headSeq: 3,
      snapshotEpoch: 1,
      snapshotSeq: 2,
      prunedDeltas: 2,
      byteLen: snap1.byteLength,
    });

    // R2 now has ONLY snapshot-1 + post-snapshot delta seq=3 (deltas 1 & 2 pruned!).
    expect(blobs.objects.size).toBe(2);

    // Fresh device (`since=0`) receives compacted snapshot (epoch 1, baseSeq 2) + ONLY delta seq=3.
    const freshRes = await worker.fetch(
      new Request("https://sync.example.test/sync/main/state?since=0", {
        headers: { Authorization: `Bearer ${jwt}` },
      }),
      env,
    );
    const freshState = (await freshRes.json()) as PullStateResponse;
    expect(freshState.headSeq).toBe(3);
    expect(freshState.snapshotEpoch).toBe(1);
    expect(freshState.snapshotSeq).toBe(2);
    expect(freshState.snapshot).not.toBeNull();
    expect(decodeBase64(freshState.snapshot!.blobBase64)).toEqual(snap1);
    expect(freshState.deltas.map((d) => d.seq)).toEqual([3]);
    expect(decodeBase64(freshState.deltas[0].blobBase64)).toEqual(d3);

    // Device already at `since=2` receives NO snapshot and ONLY delta seq=3.
    const caughtUpRes = await worker.fetch(
      new Request("https://sync.example.test/sync/main/state?since=2", {
        headers: { Authorization: `Bearer ${jwt}` },
      }),
      env,
    );
    const caughtUpState = (await caughtUpRes.json()) as PullStateResponse;
    expect(caughtUpState.snapshot).toBeNull();
    expect(caughtUpState.deltas.map((d) => d.seq)).toEqual([3]);

    // Stale compaction (wrong expectedEpoch=0 or baseSeq<=2) rejected with 409 Conflict.
    const conflictEpoch = await worker.fetch(
      new Request("https://sync.example.test/sync/main/compact", {
        method: "POST",
        headers: {
          Authorization: `Bearer ${jwt}`,
          "Content-Type": "application/octet-stream",
          "X-Polar-Base-Seq": "3",
          "X-Polar-Expected-Epoch": "0",
        },
        body: fakeCiphertext("stale-epoch", 100),
      }),
      env,
    );
    expect(conflictEpoch.status).toBe(409);

    const conflictSeq = await worker.fetch(
      new Request("https://sync.example.test/sync/main/compact", {
        method: "POST",
        headers: { Authorization: `Bearer ${jwt}`, "Content-Type": "application/json" },
        body: JSON.stringify({ baseSeq: 2, expectedEpoch: 1, blobBase64: encodeBase64(snap1) }),
      }),
      env,
    );
    expect(conflictSeq.status).toBe(409);
  });

  test("rejects empty and oversized opaque blobs cleanly", async () => {
    const jwt = await issuer.signEs256({ sub: "acct-limits", exp: Math.floor(now / 1000) + 3600 });

    const emptyRes = await worker.fetch(
      new Request("https://sync.example.test/sync/main/deltas", {
        method: "POST",
        headers: { Authorization: `Bearer ${jwt}`, "Content-Type": "application/octet-stream" },
        body: new Uint8Array(0),
      }),
      env,
    );
    expect(emptyRes.status).toBe(400);

    const tooBig = new Uint8Array(MAX_DELTA_BYTES + 1);
    const bigRes = await worker.fetch(
      new Request("https://sync.example.test/sync/main/deltas", {
        method: "POST",
        headers: { Authorization: `Bearer ${jwt}`, "Content-Type": "application/octet-stream" },
        body: tooBig,
      }),
      env,
    );
    expect(bigRes.status).toBe(413);
    expect(blobs.objects.size).toBe(0);
  });
});
