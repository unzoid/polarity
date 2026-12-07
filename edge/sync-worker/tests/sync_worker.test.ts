import { Database } from "bun:sqlite";
import { beforeEach, describe, expect, test } from "bun:test";
import { b64urlEncode, clearJwksCache, type JwkEntry } from "../src/auth";
import { createSyncWorker, SCHEMA_SQL, type Env } from "../src/index";
import {
  DEFAULT_PULL_LIMIT,
  MAX_ACCOUNT_DELTA_BYTES,
  MAX_DELTA_BYTES,
  MAX_PROFILES_PER_ACCOUNT,
  MAX_PULL_LIMIT,
  MAX_PULL_RESPONSE_BYTES,
  MAX_R2_DELETE_BATCHES_PER_COMPACT,
  MAX_SNAPSHOT_BYTES,
  MAX_UNCOMPACTED_DELTAS_PER_ACCOUNT,
  R2_MAX_DELETE_KEYS,
  R2_READ_CONCURRENCY,
  SyncStore,
  SyncStoreError,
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

    // Oversized Content-Length rejected before buffering
    const bigHeaderRes = await worker.fetch(
      new Request("https://sync.example.test/sync/main/deltas", {
        method: "POST",
        headers: {
          Authorization: `Bearer ${jwt}`,
          "Content-Type": "application/octet-stream",
          "Content-Length": String(MAX_DELTA_BYTES + 1024),
        },
        body: new Uint8Array(16),
      }),
      env,
    );
    expect(bigHeaderRes.status).toBe(413);

    // Oversized streamed JSON body without Content-Length rejected with 413
    const oversizedJsonStream = new ReadableStream<Uint8Array>({
      start(controller) {
        const chunk = new Uint8Array(256 * 1024).fill(0x41);
        for (let i = 0; i < 12; i++) controller.enqueue(chunk);
        controller.close();
      },
    });
    const bigJsonRes = await worker.fetch(
      new Request("https://sync.example.test/sync/main/deltas", {
        method: "POST",
        headers: { Authorization: `Bearer ${jwt}`, "Content-Type": "application/json" },
        body: oversizedJsonStream,
      }),
      env,
    );
    expect(bigJsonRes.status).toBe(413);
  });

  test("concurrent compactions at baseSeq=5 and baseSeq=10 preserve deltas 6..10 (S16 #1)", async () => {
    const store = new SyncStore(db, blobs, () => now);
    const originalDeltas: Uint8Array[] = [];
    for (let i = 1; i <= 10; i++) {
      const b = fakeCiphertext(`delta-${i}`, 48);
      originalDeltas.push(b);
      const res = await store.appendDelta("acct-race", "main", b);
      expect(res.seq).toBe(i);
    }

    // Intercept blobs.put so both compactions read cursor at epoch=0 before either commits D1 batch.
    let putCount = 0;
    let releaseSecondPut!: () => void;
    const bothUploaded = new Promise<void>((resolve) => {
      releaseSecondPut = resolve;
    });
    let releaseCompactionB!: () => void;
    const compactionACommitted = new Promise<void>((resolve) => {
      releaseCompactionB = resolve;
    });

    const origPut = blobs.put.bind(blobs);
    blobs.put = async (key: string, value: ArrayBuffer | Uint8Array) => {
      await origPut(key, value);
      putCount++;
      if (putCount === 1) {
        // Compaction A (baseSeq=5) waits until B has also read cursor & uploaded its snapshot.
        await bothUploaded;
      } else if (putCount === 2) {
        // Compaction B (baseSeq=10) unblocks A, then waits until A commits its D1 batch first.
        releaseSecondPut();
        await compactionACommitted;
      }
    };

    const snap5 = fakeCiphertext("snap-5", 120);
    const snap10 = fakeCiphertext("snap-10", 120);

    const pA = store.compact("acct-race", "main", 5, snap5, 0).finally(() => {
      releaseCompactionB();
    });
    const pB = store.compact("acct-race", "main", 10, snap10, 0);

    const [resA, resB] = await Promise.allSettled([pA, pB]);
    expect(resA.status).toBe("fulfilled");
    if (resA.status === "fulfilled") {
      expect(resA.value.snapshotEpoch).toBe(1);
      expect(resA.value.snapshotSeq).toBe(5);
      expect(resA.value.prunedDeltas).toBe(5);
    }
    expect(resB.status).toBe("rejected");
    if (resB.status === "rejected") {
      expect(resB.reason).toBeInstanceOf(SyncStoreError);
      expect((resB.reason as SyncStoreError).status).toBe(409);
    }

    // Deltas 6..10 MUST survive in both D1 and R2; R2 holds snap5 + deltas 6..10 (6 objects total).
    expect(blobs.objects.size).toBe(6);
    const state = await store.getState("acct-race", "main", 0);
    expect(state.snapshotEpoch).toBe(1);
    expect(state.snapshotSeq).toBe(5);
    expect(decodeBase64(state.snapshot!.blobBase64)).toEqual(snap5);
    expect(state.deltas.map((d) => d.seq)).toEqual([6, 7, 8, 9, 10]);
    for (let i = 0; i < 5; i++) {
      expect(decodeBase64(state.deltas[i].blobBase64)).toEqual(originalDeltas[5 + i]);
    }
  });

  test("getState reads cursor and deltas atomically and retries cleanly when concurrent compaction deletes R2 blobs (S16 #2)", async () => {
    const store = new SyncStore(db, blobs, () => now);
    const d1 = fakeCiphertext("atomic-d1", 40);
    const d2 = fakeCiphertext("atomic-d2", 40);
    const d3 = fakeCiphertext("atomic-d3", 40);
    await store.appendDelta("acct-atomic", "main", d1);
    await store.appendDelta("acct-atomic", "main", d2);
    await store.appendDelta("acct-atomic", "main", d3);

    // Simulate concurrent compaction running right after getState's D1 batch finishes and BEFORE
    // its first blobs.get() executes, deleting deltas 1..2 from R2.
    const snap2 = fakeCiphertext("atomic-snap2", 100);
    let triggeredCompaction = false;
    const origGet = blobs.get.bind(blobs);
    blobs.get = async (key: string) => {
      if (!triggeredCompaction) {
        triggeredCompaction = true;
        await store.compact("acct-atomic", "main", 2, snap2, 0);
      }
      return origGet(key);
    };

    const state = await store.getState("acct-atomic", "main", 0);
    expect(state.snapshotEpoch).toBe(1);
    expect(state.snapshotSeq).toBe(2);
    expect(state.snapshot).not.toBeNull();
    expect(decodeBase64(state.snapshot!.blobBase64)).toEqual(snap2);
    expect(state.deltas.map((d) => d.seq)).toEqual([3]);
    expect(decodeBase64(state.deltas[0].blobBase64)).toEqual(d3);

    // Genuine missing R2 blob without concurrent compaction still fails with 500.
    blobs.get = origGet;
    const delta3Key = [...blobs.objects.keys()].find((k) => k.includes("/deltas/"))!;
    blobs.objects.delete(delta3Key);
    await expect(store.getState("acct-atomic", "main", 2)).rejects.toMatchObject({
      status: 500,
      code: "missing_delta_blob",
    });
  });

  test("getState bounds R2 read concurrency and enforces cumulative 6 MiB byte budget with hasMore (S16 #5)", async () => {
    expect(DEFAULT_PULL_LIMIT).toBe(40);
    expect(MAX_PULL_LIMIT).toBe(100);
    expect(MAX_PULL_RESPONSE_BYTES).toBe(6 * 1024 * 1024);

    const store = new SyncStore(db, blobs, () => now);
    // 1. Concurrency cap test with 15 small deltas
    for (let i = 1; i <= 15; i++) {
      await store.appendDelta("acct-conc", "main", fakeCiphertext(`c-${i}`, 32));
    }

    let inFlight = 0;
    let maxInFlight = 0;
    const origGet = blobs.get.bind(blobs);
    blobs.get = async (key: string) => {
      inFlight++;
      maxInFlight = Math.max(maxInFlight, inFlight);
      await new Promise((r) => setTimeout(r, 2));
      try {
        return await origGet(key);
      } finally {
        inFlight--;
      }
    };

    const concState = await store.getState("acct-conc", "main", 0, 50);
    expect(concState.deltas.length).toBe(15);
    expect(maxInFlight).toBeLessThanOrEqual(R2_READ_CONCURRENCY);
    expect(maxInFlight).toBe(R2_READ_CONCURRENCY);
    blobs.get = origGet;

    // 2. Cumulative 6 MiB byte budget test: four 2 MiB deltas -> first pull returns 3 (6 MiB) + hasMore=true
    const twoMiB = new Uint8Array(MAX_DELTA_BYTES);
    twoMiB.fill(0xab);
    for (let i = 1; i <= 4; i++) {
      await store.appendDelta("acct-budget", "main", twoMiB);
    }

    const page1 = await store.getState("acct-budget", "main", 0, 100);
    expect(page1.deltas.map((d) => d.seq)).toEqual([1, 2, 3]);
    expect(page1.hasMore).toBe(true);

    const page2 = await store.getState("acct-budget", "main", 3, 100);
    expect(page2.deltas.map((d) => d.seq)).toEqual([4]);
    expect(page2.hasMore).toBe(false);
  });

  test("compact deletes R2 snapshot on D1 batch failure and chunks >1,000 pruned R2 deletions (S16 #15)", async () => {
    const store = new SyncStore(db, blobs, () => now);
    await store.appendDelta("acct-fail", "main", fakeCiphertext("f1", 32));
    expect(blobs.objects.size).toBe(1);

    // 1. D1 batch failure must clean up newly uploaded snapshot blob
    const origBatch = db.batch.bind(db);
    db.batch = async () => {
      throw new Error("simulated D1 transient failure");
    };
    await expect(store.compact("acct-fail", "main", 1, fakeCiphertext("fail-snap", 64), 0)).rejects.toThrow(
      "simulated D1 transient failure",
    );
    expect(blobs.objects.size).toBe(1); // Only original delta remains; snapshot was cleaned up!
    db.batch = origBatch;

    // 2. Pruning >1,000 deltas chunks blobs.delete() into slices of <= 1,000 keys
    const totalDeltas = 1005;
    db.sqlite
      .query(
        "INSERT INTO profile_cursors (account_id, profile_id, head_seq, snapshot_epoch, snapshot_seq, snapshot_r2_key, updated_at_ms) VALUES (?, ?, ?, 0, 0, NULL, ?)",
      )
      .run("acct-bulk", "main", totalDeltas, now);
    const insertDelta = db.sqlite.query(
      "INSERT INTO profile_deltas (account_id, profile_id, seq, r2_key, byte_len, created_at_ms) VALUES (?, ?, ?, ?, ?, ?)",
    );
    const bulkTx = db.sqlite.transaction(() => {
      for (let seq = 1; seq <= totalDeltas; seq++) {
        const key = `sync/acct-bulk/main/deltas/${seq}.bin`;
        blobs.objects.set(key, new Uint8Array([seq & 0xff]));
        insertDelta.run("acct-bulk", "main", seq, key, 1, now);
      }
    });
    bulkTx();

    const deleteBatchSizes: number[] = [];
    const origDelete = blobs.delete.bind(blobs);
    blobs.delete = async (keys: string | string[]) => {
      const list = Array.isArray(keys) ? keys : [keys];
      deleteBatchSizes.push(list.length);
      expect(list.length).toBeLessThanOrEqual(R2_MAX_DELETE_KEYS);
      await origDelete(list);
    };

    const compactRes = await store.compact("acct-bulk", "main", totalDeltas, fakeCiphertext("bulk-snap", 64), 0);
    expect(compactRes.prunedDeltas).toBe(totalDeltas);
    expect(deleteBatchSizes).toEqual([1000, 5]);
    // Only the new snapshot blob + acct-fail's 1 delta remain in R2
    expect([...blobs.objects.keys()].filter((k) => k.startsWith("sync/acct-bulk/"))).toHaveLength(1);
  });

  test("cached JWKS refreshes once on kid miss during key rotation with 30s cooldown (S16 #14)", async () => {
    const mkKey = async (kid: string) => {
      const pair = await crypto.subtle.generateKey({ name: "ECDSA", namedCurve: "P-256" }, true, ["sign", "verify"]);
      const jwk = { ...(await crypto.subtle.exportKey("jwk", pair.publicKey)), kid, alg: "ES256" } as JwkEntry;
      const sign = async (claims: Record<string, unknown>) => {
        const h = b64urlEncode(textEnc.encode(JSON.stringify({ alg: "ES256", typ: "JWT", kid })));
        const p = b64urlEncode(textEnc.encode(JSON.stringify(claims)));
        const sig = new Uint8Array(
          await crypto.subtle.sign({ name: "ECDSA", hash: "SHA-256" }, pair.privateKey, textEnc.encode(`${h}.${p}`)),
        );
        return `${h}.${p}.${b64urlEncode(sig)}`;
      };
      return { jwk, sign };
    };

    const k1 = await mkKey("rot-1");
    const k2 = await mkKey("rot-2");
    const k3 = await mkKey("rot-3");
    let activeKeys: JwkEntry[] = [k1.jwk];
    let fetchCount = 0;
    const rotUrl = "https://auth.example.test/rotated-jwks.json";
    const rotWorker = createSyncWorker({
      fetchFn: (async () => {
        fetchCount++;
        return Response.json({ keys: activeKeys });
      }) as typeof fetch,
      nowMs: () => now,
    });
    const rotEnv: Env = { ...env, SUPABASE_JWKS_URL: rotUrl };

    // 1. Cold cache load with rot-1
    const jwt1 = await k1.sign({ sub: "acct-rot", exp: Math.floor(now / 1000) + 3600 });
    expect(
      (await rotWorker.fetch(new Request("https://sync.example.test/sync/main/state?since=0", { headers: { Authorization: `Bearer ${jwt1}` } }), rotEnv)).status,
    ).toBe(200);
    expect(fetchCount).toBe(1);

    // 2. Rotate key to rot-2; first kid miss bypasses cache and succeeds immediately
    activeKeys = [k1.jwk, k2.jwk];
    const jwt2 = await k2.sign({ sub: "acct-rot", exp: Math.floor(now / 1000) + 3600 });
    expect(
      (await rotWorker.fetch(new Request("https://sync.example.test/sync/main/state?since=0", { headers: { Authorization: `Bearer ${jwt2}` } }), rotEnv)).status,
    ).toBe(200);
    expect(fetchCount).toBe(2);

    // 3. Unknown kid within 30s cooldown does NOT hammer JWKS endpoint
    now += 5_000;
    const jwt3 = await k3.sign({ sub: "acct-rot", exp: Math.floor(now / 1000) + 3600 });
    activeKeys = [k2.jwk, k3.jwk];
    expect(
      (await rotWorker.fetch(new Request("https://sync.example.test/sync/main/state?since=0", { headers: { Authorization: `Bearer ${jwt3}` } }), rotEnv)).status,
    ).toBe(401);
    expect(fetchCount).toBe(2);

    // 4. After 30s cooldown expires, kid miss refreshes JWKS and verifies rot-3
    now += 26_000;
    expect(
      (await rotWorker.fetch(new Request("https://sync.example.test/sync/main/state?since=0", { headers: { Authorization: `Bearer ${jwt3}` } }), rotEnv)).status,
    ).toBe(200);
    expect(fetchCount).toBe(3);
  });

  test("rejects empty or non-digit X-Polar-Expected-Epoch, X-Polar-Base-Seq, since, and limit with 400 (S16 #21)", async () => {
    const jwt = await issuer.signEs256({ sub: "acct-params", exp: Math.floor(now / 1000) + 3600 });

    const emptySince = await worker.fetch(
      new Request("https://sync.example.test/sync/main/state?since=", {
        headers: { Authorization: `Bearer ${jwt}` },
      }),
      env,
    );
    expect(emptySince.status).toBe(400);

    const spaceSince = await worker.fetch(
      new Request("https://sync.example.test/sync/main/state?since=%20", {
        headers: { Authorization: `Bearer ${jwt}` },
      }),
      env,
    );
    expect(spaceSince.status).toBe(400);

    const emptyLimit = await worker.fetch(
      new Request("https://sync.example.test/sync/main/state?since=0&limit=", {
        headers: { Authorization: `Bearer ${jwt}` },
      }),
      env,
    );
    expect(emptyLimit.status).toBe(400);

    const emptyEpoch = await worker.fetch(
      new Request("https://sync.example.test/sync/main/compact", {
        method: "POST",
        headers: {
          Authorization: `Bearer ${jwt}`,
          "Content-Type": "application/octet-stream",
          "X-Polar-Base-Seq": "1",
          "X-Polar-Expected-Epoch": "",
        },
        body: fakeCiphertext("empty-epoch", 32),
      }),
      env,
    );
    expect(emptyEpoch.status).toBe(400);
    expect((await emptyEpoch.json()).error).toBe("invalid_epoch");

    const emptyBaseSeq = await worker.fetch(
      new Request("https://sync.example.test/sync/main/compact", {
        method: "POST",
        headers: {
          Authorization: `Bearer ${jwt}`,
          "Content-Type": "application/octet-stream",
          "X-Polar-Base-Seq": "",
        },
        body: fakeCiphertext("empty-base", 32),
      }),
      env,
    );
    expect(emptyBaseSeq.status).toBe(400);
    expect((await emptyBaseSeq.json()).error).toBe("invalid_base_seq");
  });

  test("enforces per-account profile, delta count, and byte quotas and recovers after compaction (WEB-4)", async () => {
    expect(MAX_PROFILES_PER_ACCOUNT).toBe(10);
    expect(MAX_UNCOMPACTED_DELTAS_PER_ACCOUNT).toBe(2000);
    expect(MAX_ACCOUNT_DELTA_BYTES).toBe(64 * 1024 * 1024);
    expect(MAX_R2_DELETE_BATCHES_PER_COMPACT).toBe(10);

    const quotaWorker = createSyncWorker({
      fetchFn: issuer.fetchFn,
      nowMs: () => now,
      storeOptions: {
        maxProfilesPerAccount: 2,
        maxUncompactedDeltasPerAccount: 3,
        maxAccountDeltaBytes: 300,
      },
    });
    const jwt = await issuer.signEs256({ sub: "acct-quota", exp: Math.floor(now / 1000) + 3600 });
    const jwtOther = await issuer.signEs256({ sub: "acct-other", exp: Math.floor(now / 1000) + 3600 });

    const push = (token: string, profile: string, bytes: Uint8Array) =>
      quotaWorker.fetch(
        new Request(`https://sync.example.test/sync/${profile}/deltas`, {
          method: "POST",
          headers: { Authorization: `Bearer ${token}`, "Content-Type": "application/octet-stream" },
          body: bytes,
        }),
        env,
      );

    // 1. Two profiles succeed; 3rd distinct profile is rejected with 429 before writing to R2.
    expect((await push(jwt, "p1", new Uint8Array(80).fill(1))).status).toBe(201);
    expect((await push(jwt, "p2", new Uint8Array(80).fill(2))).status).toBe(201);
    const objectsBeforeP3 = blobs.objects.size;
    const p3Res = await push(jwt, "p3", new Uint8Array(80).fill(3));
    expect(p3Res.status).toBe(429);
    expect((await p3Res.json()).error).toBe("profile_quota_exceeded");
    expect(blobs.objects.size).toBe(objectsBeforeP3);

    // Separate account still has its own independent quota.
    expect((await push(jwtOther, "p3", new Uint8Array(80).fill(4))).status).toBe(201);

    // 2. Cumulative byte quota (80 + 80 + 200 = 360 > 300) rejected with 429 storage_quota_exceeded.
    const overBytesRes = await push(jwt, "p1", new Uint8Array(200).fill(5));
    expect(overBytesRes.status).toBe(429);
    expect((await overBytesRes.json()).error).toBe("storage_quota_exceeded");

    // 3. Delta count quota: 3rd delta (80 bytes -> total 240 <= 300) succeeds, 4th fails with delta_quota_exceeded.
    expect((await push(jwt, "p1", new Uint8Array(80).fill(6))).status).toBe(201);
    const overCountRes = await push(jwt, "p2", new Uint8Array(10).fill(7));
    expect(overCountRes.status).toBe(429);
    expect((await overCountRes.json()).error).toBe("delta_quota_exceeded");

    // 4. Compacting p1 frees its uncompacted delta count & byte budget so appends succeed again.
    const compactRes = await quotaWorker.fetch(
      new Request("https://sync.example.test/sync/p1/compact", {
        method: "POST",
        headers: {
          Authorization: `Bearer ${jwt}`,
          "Content-Type": "application/octet-stream",
          "X-Polar-Base-Seq": "2",
          "X-Polar-Expected-Epoch": "0",
        },
        body: fakeCiphertext("p1-snap", 64),
      }),
      env,
    );
    expect(compactRes.status).toBe(200);
    expect((await push(jwt, "p2", new Uint8Array(80).fill(8))).status).toBe(201);

    // 5. Concurrent appends past profile quota cannot leak R2 blobs or exceed cap.
    const raceStore = new SyncStore(db, blobs, () => now, { maxProfilesPerAccount: 1 });
    const [a, b] = await Promise.allSettled([
      raceStore.appendDelta("acct-race-quota", "prof-a", new Uint8Array(32).fill(9)),
      raceStore.appendDelta("acct-race-quota", "prof-b", new Uint8Array(32).fill(10)),
    ]);
    const okCount = [a, b].filter((r) => r.status === "fulfilled").length;
    const errCount = [a, b].filter((r) => r.status === "rejected").length;
    expect(okCount).toBe(1);
    expect(errCount).toBe(1);
    expect([...blobs.objects.keys()].filter((k) => k.startsWith("sync/acct-race-quota/"))).toHaveLength(1);
  });

  test("compaction paginates R2 deletion within subrequest budget and never orphans blobs on transient delete failure (WEB-4)", async () => {
    const store = new SyncStore(db, blobs, () => now, {
      maxUncompactedDeltasPerAccount: 50,
      maxR2DeleteBatchesPerCompact: 2,
      r2DeleteBatchSize: 3,
    });
    for (let i = 1; i <= 8; i++) {
      await store.appendDelta("acct-page", "main", fakeCiphertext(`pg-${i}`, 24));
    }

    // 1. Compact through seq=7 with max 2 batches of 3 -> deletes 6 keys in 2 R2 delete calls; 1 superseded delta (seq=7) stays tracked in D1.
    const batchSizes: number[] = [];
    const origDelete = blobs.delete.bind(blobs);
    blobs.delete = async (keys: string | string[]) => {
      const list = Array.isArray(keys) ? keys : [keys];
      batchSizes.push(list.length);
      await origDelete(list);
    };

    const res1 = await store.compact("acct-page", "main", 7, fakeCiphertext("snap-7", 48), 0);
    expect(res1.prunedDeltas).toBe(6);
    expect(batchSizes).toEqual([3, 3]);

    // Readers still only see seq=8 (> snapshot_seq=7), never unpruned seq=7!
    const state1 = await store.getState("acct-page", "main", 0);
    expect(state1.snapshotSeq).toBe(7);
    expect(state1.deltas.map((d) => d.seq)).toEqual([8]);

    // 2. Simulate transient R2 delete failure on next compact (seq=8): D1 rows must NOT be dropped when R2 delete throws.
    blobs.delete = async () => {
      throw new Error("transient R2 delete failure");
    };
    const res2 = await store.compact("acct-page", "main", 8, fakeCiphertext("snap-8", 48), 1);
    expect(res2.prunedDeltas).toBe(0);
    // Remaining superseded delta rows (seq=7 & seq=8) stay tracked in D1 and present in R2.
    const remainingRows = db.sqlite
      .query("SELECT seq FROM profile_deltas WHERE account_id = ? AND profile_id = ? ORDER BY seq ASC")
      .all("acct-page", "main") as Array<{ seq: number }>;
    expect(remainingRows.map((r) => r.seq)).toEqual([7, 8]);

    // 3. Once R2 recovers, a subsequent compaction drains the leftover superseded rows cleanly.
    blobs.delete = origDelete;
    await store.appendDelta("acct-page", "main", fakeCiphertext("pg-9", 24));
    const res3 = await store.compact("acct-page", "main", 9, fakeCiphertext("snap-9", 48), 2);
    expect(res3.prunedDeltas).toBe(3); // seq 7, 8, and 9 all pruned!
    const leftRows = db.sqlite
      .query("SELECT seq FROM profile_deltas WHERE account_id = ? AND profile_id = ?")
      .all("acct-page", "main");
    expect(leftRows).toHaveLength(0);

    // 4. Transient R2 delete failure while at full delta & byte quota must NOT permanently lock out appendDelta.
    const tightStore = new SyncStore(db, blobs, () => now, {
      maxUncompactedDeltasPerAccount: 2,
      maxAccountDeltaBytes: 120,
    });
    await tightStore.appendDelta("acct-tight", "main", new Uint8Array(60).fill(1));
    await tightStore.appendDelta("acct-tight", "main", new Uint8Array(60).fill(2));
    await expect(tightStore.appendDelta("acct-tight", "main", new Uint8Array(10).fill(3))).rejects.toMatchObject({
      status: 429,
      code: "delta_quota_exceeded",
    });

    blobs.delete = async () => {
      throw new Error("transient R2 outage during compact");
    };
    const compacted = await tightStore.compact("acct-tight", "main", 2, fakeCiphertext("tight-snap-2", 48), 0);
    expect(compacted.snapshotSeq).toBe(2);
    expect(compacted.prunedDeltas).toBe(0);

    // Superseded rows (seq <= snapshot_seq) are excluded from uncompacted quotas, so new appends succeed immediately.
    const nextDelta = await tightStore.appendDelta("acct-tight", "main", new Uint8Array(60).fill(4));
    expect(nextDelta.seq).toBe(3);

    // Once R2 recovers, the next compaction drains both old superseded rows and the new delta.
    blobs.delete = origDelete;
    const recovered = await tightStore.compact("acct-tight", "main", 3, fakeCiphertext("tight-snap-3", 48), 1);
    expect(recovered.prunedDeltas).toBe(3);
    expect(
      db.sqlite.query("SELECT seq FROM profile_deltas WHERE account_id = ?").all("acct-tight"),
    ).toHaveLength(0);
  });

  test("aligns MAX_SNAPSHOT_BYTES with MAX_PULL_RESPONSE_BYTES and streams raw binary snapshots via GET /snapshot (WEB-5)", async () => {
    expect(MAX_SNAPSHOT_BYTES).toBe(MAX_PULL_RESPONSE_BYTES);
    const jwt = await issuer.signEs256({ sub: "acct-snap", exp: Math.floor(now / 1000) + 3600 });

    // 1. GET /snapshot returns 404 before any compaction exists.
    const missingRes = await worker.fetch(
      new Request("https://sync.example.test/sync/main/snapshot", {
        headers: { Authorization: `Bearer ${jwt}` },
      }),
      env,
    );
    expect(missingRes.status).toBe(404);
    expect((await missingRes.json()).error).toBe("snapshot_not_found");

    // 2. Append delta and reject > MAX_SNAPSHOT_BYTES (6 MiB + 1) on /compact before writing R2.
    expect(
      (
        await worker.fetch(
          new Request("https://sync.example.test/sync/main/deltas", {
            method: "POST",
            headers: { Authorization: `Bearer ${jwt}`, "Content-Type": "application/octet-stream" },
            body: fakeCiphertext("d1", 64),
          }),
          env,
        )
      ).status,
    ).toBe(201);

    const tooLargeSnap = await worker.fetch(
      new Request("https://sync.example.test/sync/main/compact", {
        method: "POST",
        headers: {
          Authorization: `Bearer ${jwt}`,
          "Content-Type": "application/octet-stream",
          "X-Polar-Base-Seq": "1",
          "X-Polar-Expected-Epoch": "0",
        },
        body: new Uint8Array(MAX_SNAPSHOT_BYTES + 1),
      }),
      env,
    );
    expect(tooLargeSnap.status).toBe(413);

    // 3. Compact with raw binary octet-stream, then stream back via GET /snapshot using R2 ReadableStream without arrayBuffer() buffering.
    const snapBytes = fakeCiphertext("binary-stream-snap", 512);
    const compactOk = await worker.fetch(
      new Request("https://sync.example.test/sync/main/compact", {
        method: "POST",
        headers: {
          Authorization: `Bearer ${jwt}`,
          "Content-Type": "application/octet-stream",
          "X-Polar-Base-Seq": "1",
          "X-Polar-Expected-Epoch": "0",
        },
        body: snapBytes,
      }),
      env,
    );
    expect(compactOk.status).toBe(200);

    let arrayBufferCalled = false;
    const origGet = blobs.get.bind(blobs);
    blobs.get = async (key: string) => {
      const raw = blobs.objects.get(key);
      if (!raw) return null;
      const copy = new Uint8Array(raw);
      return {
        size: copy.byteLength,
        body: new ReadableStream<Uint8Array>({
          start(controller) {
            controller.enqueue(copy);
            controller.close();
          },
        }),
        async arrayBuffer() {
          arrayBufferCalled = true;
          return copy.buffer.slice(copy.byteOffset, copy.byteOffset + copy.byteLength);
        },
      };
    };

    const streamRes = await worker.fetch(
      new Request("https://sync.example.test/sync/main/snapshot", {
        headers: { Authorization: `Bearer ${jwt}` },
      }),
      env,
    );
    expect(streamRes.status).toBe(200);
    expect(streamRes.headers.get("content-type")).toBe("application/octet-stream");
    expect(streamRes.headers.get("x-polar-snapshot-epoch")).toBe("1");
    expect(streamRes.headers.get("x-polar-snapshot-seq")).toBe("1");
    expect(streamRes.headers.get("content-length")).toBe(String(snapBytes.byteLength));
    expect(new Uint8Array(await streamRes.arrayBuffer())).toEqual(snapBytes);
    expect(arrayBufferCalled).toBe(false);

    // 4. Oversized legacy snapshot blob in R2 is refused on JSON /state with 413 instead of buffering into isolate RAM.
    const snapKey = [...blobs.objects.keys()].find((k) => k.includes("/snapshots/"))!;
    let bodyCancelled = false;
    blobs.get = async (key: string) => {
      if (key === snapKey) {
        return {
          size: MAX_SNAPSHOT_BYTES + 1024,
          body: new ReadableStream<Uint8Array>({
            cancel() {
              bodyCancelled = true;
            },
          }),
          async arrayBuffer() {
            throw new Error("should not buffer oversized snapshot");
          },
        };
      }
      return origGet(key);
    };
    const jsonStateRes = await worker.fetch(
      new Request("https://sync.example.test/sync/main/state?since=0", {
        headers: { Authorization: `Bearer ${jwt}` },
      }),
      env,
    );
    expect(jsonStateRes.status).toBe(413);
    expect((await jsonStateRes.json()).error).toBe("snapshot_too_large_for_json");
    expect(bodyCancelled).toBe(true);
    blobs.get = origGet;
  });
});
