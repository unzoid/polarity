/**
 * Zero-knowledge R2 + D1 sync storage layer.
 *
 * - R2 (`SYNC_BLOBS`) stores ONLY opaque client-encrypted AES-256-GCM ciphertext blobs.
 * - D1 (`SYNC_DB`) stores ONLY tiny monotonic cursor & snapshot-epoch metadata (`profile_cursors`
 *   and `profile_deltas`).
 * - Concurrent `appendDelta` calls from multiple devices write to unique R2 keys first and then
 *   atomically allocate a strictly monotonic `seq` in D1 (`head_seq = head_seq + 1`), eliminating
 *   read-modify-write / CAS contention completely.
 */

export const MAX_DELTA_BYTES = 2 * 1024 * 1024; // 2 MiB per delta batch
export const MAX_SNAPSHOT_BYTES = 16 * 1024 * 1024; // 16 MiB per compacted snapshot
export const DEFAULT_PULL_LIMIT = 100;
export const MAX_PULL_LIMIT = 500;

export const SCHEMA_SQL = `
CREATE TABLE IF NOT EXISTS profile_cursors (
  account_id TEXT NOT NULL,
  profile_id TEXT NOT NULL,
  head_seq INTEGER NOT NULL DEFAULT 0,
  snapshot_epoch INTEGER NOT NULL DEFAULT 0,
  snapshot_seq INTEGER NOT NULL DEFAULT 0,
  snapshot_r2_key TEXT,
  updated_at_ms INTEGER NOT NULL,
  PRIMARY KEY (account_id, profile_id)
);

CREATE TABLE IF NOT EXISTS profile_deltas (
  account_id TEXT NOT NULL,
  profile_id TEXT NOT NULL,
  seq INTEGER NOT NULL,
  r2_key TEXT NOT NULL,
  byte_len INTEGER NOT NULL,
  created_at_ms INTEGER NOT NULL,
  PRIMARY KEY (account_id, profile_id, seq)
);
`.trim();

// Minimal structural interfaces matching Cloudflare Workers R2Bucket and D1Database bindings.
export interface R2ObjectBodyLike {
  arrayBuffer(): Promise<ArrayBuffer>;
}

export interface R2BucketLike {
  put(key: string, value: ArrayBuffer | Uint8Array): Promise<unknown>;
  get(key: string): Promise<R2ObjectBodyLike | null>;
  delete(keys: string | string[]): Promise<void>;
}

export interface D1ResultLike<T = Record<string, unknown>> {
  results: T[];
  success: boolean;
}

export interface D1PreparedStatementLike {
  bind(...values: unknown[]): D1PreparedStatementLike;
  first<T = Record<string, unknown>>(): Promise<T | null>;
  all<T = Record<string, unknown>>(): Promise<D1ResultLike<T>>;
  run(): Promise<D1ResultLike>;
}

export interface D1DatabaseLike {
  prepare(query: string): D1PreparedStatementLike;
  batch<T = Record<string, unknown>>(statements: D1PreparedStatementLike[]): Promise<D1ResultLike<T>[]>;
}

export class SyncStoreError extends Error {
  constructor(
    public readonly status: number,
    public readonly code: string,
    message: string,
  ) {
    super(message);
    this.name = "SyncStoreError";
  }
}

interface CursorRow {
  account_id: string;
  profile_id: string;
  head_seq: number;
  snapshot_epoch: number;
  snapshot_seq: number;
  snapshot_r2_key: string | null;
  updated_at_ms: number;
}

interface DeltaRow {
  seq: number;
  r2_key: string;
  byte_len: number;
  created_at_ms: number;
}

export interface SnapshotWire {
  epoch: number;
  baseSeq: number;
  byteLen: number;
  blobBase64: string;
}

export interface DeltaWire {
  seq: number;
  byteLen: number;
  createdAtMs: number;
  blobBase64: string;
}

export interface PullStateResponse {
  headSeq: number;
  snapshotEpoch: number;
  snapshotSeq: number;
  snapshot: SnapshotWire | null;
  deltas: DeltaWire[];
  hasMore: boolean;
}

export interface AppendDeltaResponse {
  seq: number;
  headSeq: number;
  snapshotEpoch: number;
  snapshotSeq: number;
  byteLen: number;
}

export interface CompactResponse {
  headSeq: number;
  snapshotEpoch: number;
  snapshotSeq: number;
  prunedDeltas: number;
  byteLen: number;
}

export function encodeBase64(bytes: Uint8Array): string {
  let bin = "";
  const chunk = 0x8000;
  for (let i = 0; i < bytes.length; i += chunk) {
    const sub = bytes.subarray(i, Math.min(i + chunk, bytes.length));
    bin += String.fromCharCode(...sub);
  }
  return btoa(bin);
}

export function decodeBase64(b64: string): Uint8Array {
  const bin = atob(b64);
  const out = new Uint8Array(bin.length);
  for (let i = 0; i < bin.length; i++) out[i] = bin.charCodeAt(i);
  return out;
}

export class SyncStore {
  constructor(
    private readonly db: D1DatabaseLike,
    private readonly blobs: R2BucketLike,
    private readonly nowMs: () => number = () => Date.now(),
  ) {}

  async getState(
    accountId: string,
    profileId: string,
    since: number,
    limit = DEFAULT_PULL_LIMIT,
  ): Promise<PullStateResponse> {
    const safeSince = Number.isInteger(since) && since >= 0 ? since : 0;
    const safeLimit = Math.min(Math.max(1, Math.floor(limit || DEFAULT_PULL_LIMIT)), MAX_PULL_LIMIT);

    const cursor = await this.db
      .prepare(
        "SELECT account_id, profile_id, head_seq, snapshot_epoch, snapshot_seq, snapshot_r2_key, updated_at_ms FROM profile_cursors WHERE account_id = ?1 AND profile_id = ?2",
      )
      .bind(accountId, profileId)
      .first<CursorRow>();

    if (!cursor) {
      return {
        headSeq: 0,
        snapshotEpoch: 0,
        snapshotSeq: 0,
        snapshot: null,
        deltas: [],
        hasMore: false,
      };
    }

    let snapshot: SnapshotWire | null = null;
    let deltaAfter = safeSince;

    if (cursor.snapshot_seq > 0 && safeSince < cursor.snapshot_seq && cursor.snapshot_r2_key) {
      const obj = await this.blobs.get(cursor.snapshot_r2_key);
      if (!obj) {
        throw new SyncStoreError(500, "missing_snapshot_blob", "Compacted snapshot blob not found in R2.");
      }
      const bytes = new Uint8Array(await obj.arrayBuffer());
      snapshot = {
        epoch: cursor.snapshot_epoch,
        baseSeq: cursor.snapshot_seq,
        byteLen: bytes.byteLength,
        blobBase64: encodeBase64(bytes),
      };
      deltaAfter = cursor.snapshot_seq;
    }

    const res = await this.db
      .prepare(
        "SELECT seq, r2_key, byte_len, created_at_ms FROM profile_deltas WHERE account_id = ?1 AND profile_id = ?2 AND seq > ?3 ORDER BY seq ASC LIMIT ?4",
      )
      .bind(accountId, profileId, deltaAfter, safeLimit + 1)
      .all<DeltaRow>();

    const hasMore = res.results.length > safeLimit;
    const page = hasMore ? res.results.slice(0, safeLimit) : res.results;

    const deltas = await Promise.all(
      page.map(async (row): Promise<DeltaWire> => {
        const obj = await this.blobs.get(row.r2_key);
        if (!obj) {
          throw new SyncStoreError(500, "missing_delta_blob", `Delta blob seq=${row.seq} not found in R2.`);
        }
        const bytes = new Uint8Array(await obj.arrayBuffer());
        return {
          seq: row.seq,
          byteLen: bytes.byteLength,
          createdAtMs: row.created_at_ms,
          blobBase64: encodeBase64(bytes),
        };
      }),
    );

    return {
      headSeq: cursor.head_seq,
      snapshotEpoch: cursor.snapshot_epoch,
      snapshotSeq: cursor.snapshot_seq,
      snapshot,
      deltas,
      hasMore,
    };
  }

  async appendDelta(
    accountId: string,
    profileId: string,
    ciphertext: Uint8Array,
  ): Promise<AppendDeltaResponse> {
    if (ciphertext.byteLength === 0) {
      throw new SyncStoreError(400, "empty_payload", "Encrypted delta blob cannot be empty.");
    }
    if (ciphertext.byteLength > MAX_DELTA_BYTES) {
      throw new SyncStoreError(413, "payload_too_large", `Delta blob exceeds ${MAX_DELTA_BYTES} bytes.`);
    }

    const now = this.nowMs();
    const r2Key = `sync/${accountId}/${profileId}/deltas/${now}-${crypto.randomUUID()}.bin`;

    // 1. Write opaque ciphertext to R2 first so readers never observe a cursor pointing at a missing blob.
    await this.blobs.put(r2Key, ciphertext);

    // 2. Atomically increment head_seq and index the delta in a single D1 batch transaction.
    try {
      const results = await this.db.batch<CursorRow>([
        this.db
          .prepare(
            "INSERT OR IGNORE INTO profile_cursors (account_id, profile_id, head_seq, snapshot_epoch, snapshot_seq, snapshot_r2_key, updated_at_ms) VALUES (?1, ?2, 0, 0, 0, NULL, ?3)",
          )
          .bind(accountId, profileId, now),
        this.db
          .prepare(
            "UPDATE profile_cursors SET head_seq = head_seq + 1, updated_at_ms = ?3 WHERE account_id = ?1 AND profile_id = ?2 RETURNING head_seq, snapshot_epoch, snapshot_seq",
          )
          .bind(accountId, profileId, now),
        this.db
          .prepare(
            "INSERT INTO profile_deltas (account_id, profile_id, seq, r2_key, byte_len, created_at_ms) SELECT account_id, profile_id, head_seq, ?3, ?4, ?5 FROM profile_cursors WHERE account_id = ?1 AND profile_id = ?2",
          )
          .bind(accountId, profileId, r2Key, ciphertext.byteLength, now),
      ]);

      const updated = results[1]?.results?.[0];
      if (!updated) {
        throw new SyncStoreError(500, "cursor_update_failed", "Failed to advance monotonic profile cursor.");
      }

      return {
        seq: updated.head_seq,
        headSeq: updated.head_seq,
        snapshotEpoch: updated.snapshot_epoch,
        snapshotSeq: updated.snapshot_seq,
        byteLen: ciphertext.byteLength,
      };
    } catch (err) {
      await this.blobs.delete(r2Key).catch(() => {});
      throw err;
    }
  }

  async compact(
    accountId: string,
    profileId: string,
    baseSeq: number,
    ciphertext: Uint8Array,
    expectedEpoch?: number,
  ): Promise<CompactResponse> {
    if (!Number.isInteger(baseSeq) || baseSeq < 1) {
      throw new SyncStoreError(400, "invalid_base_seq", "baseSeq must be a positive integer.");
    }
    if (ciphertext.byteLength === 0) {
      throw new SyncStoreError(400, "empty_payload", "Encrypted snapshot blob cannot be empty.");
    }
    if (ciphertext.byteLength > MAX_SNAPSHOT_BYTES) {
      throw new SyncStoreError(413, "payload_too_large", `Snapshot blob exceeds ${MAX_SNAPSHOT_BYTES} bytes.`);
    }

    const cursor = await this.db
      .prepare(
        "SELECT account_id, profile_id, head_seq, snapshot_epoch, snapshot_seq, snapshot_r2_key, updated_at_ms FROM profile_cursors WHERE account_id = ?1 AND profile_id = ?2",
      )
      .bind(accountId, profileId)
      .first<CursorRow>();

    if (!cursor || baseSeq > cursor.head_seq) {
      throw new SyncStoreError(400, "invalid_base_seq", "baseSeq exceeds current profile head_seq.");
    }
    if (baseSeq <= cursor.snapshot_seq) {
      throw new SyncStoreError(409, "stale_compaction", "Profile is already compacted at or past baseSeq.");
    }
    if (expectedEpoch !== undefined && expectedEpoch !== cursor.snapshot_epoch) {
      throw new SyncStoreError(409, "epoch_conflict", "Snapshot epoch has already advanced.");
    }

    const now = this.nowMs();
    const nextEpoch = cursor.snapshot_epoch + 1;
    const newSnapshotKey = `sync/${accountId}/${profileId}/snapshots/epoch-${String(nextEpoch).padStart(8, "0")}-${crypto.randomUUID()}.bin`;

    // 1. Write new opaque snapshot ciphertext to R2 first.
    await this.blobs.put(newSnapshotKey, ciphertext);

    // 2. Atomically advance snapshot epoch/seq (optimistically guarded on snapshot_epoch) and
    //    prune superseded delta rows (leaving any concurrent seq > baseSeq untouched).
    const batch = await this.db.batch<Record<string, unknown>>([
      this.db
        .prepare(
          "UPDATE profile_cursors SET snapshot_epoch = ?3, snapshot_seq = ?4, snapshot_r2_key = ?5, updated_at_ms = ?6 WHERE account_id = ?1 AND profile_id = ?2 AND snapshot_epoch = ?7 AND head_seq >= ?4 AND snapshot_seq < ?4 RETURNING head_seq, snapshot_epoch, snapshot_seq",
        )
        .bind(accountId, profileId, nextEpoch, baseSeq, newSnapshotKey, now, cursor.snapshot_epoch),
      this.db
        .prepare(
          "DELETE FROM profile_deltas WHERE account_id = ?1 AND profile_id = ?2 AND seq <= ?3 AND EXISTS (SELECT 1 FROM profile_cursors WHERE account_id = ?1 AND profile_id = ?2 AND snapshot_epoch = ?4) RETURNING r2_key",
        )
        .bind(accountId, profileId, baseSeq, nextEpoch),
    ]);

    const updatedCursor = batch[0]?.results?.[0] as CursorRow | undefined;
    if (!updatedCursor) {
      await this.blobs.delete(newSnapshotKey).catch(() => {});
      throw new SyncStoreError(409, "epoch_conflict", "Concurrent compaction advanced snapshot epoch.");
    }

    const prunedKeys = (batch[1]?.results ?? [])
      .map((r) => (typeof r.r2_key === "string" ? r.r2_key : null))
      .filter((k): k is string => k !== null);

    // 3. Best-effort cleanup of superseded delta blobs and previous snapshot blob from R2.
    const toDelete = [...prunedKeys];
    if (cursor.snapshot_r2_key) toDelete.push(cursor.snapshot_r2_key);
    if (toDelete.length > 0) {
      await this.blobs.delete(toDelete).catch(() => {});
    }

    return {
      headSeq: updatedCursor.head_seq,
      snapshotEpoch: updatedCursor.snapshot_epoch,
      snapshotSeq: updatedCursor.snapshot_seq,
      prunedDeltas: prunedKeys.length,
      byteLen: ciphertext.byteLength,
    };
  }
}
