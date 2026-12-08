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
export const MAX_PULL_RESPONSE_BYTES = 6 * 1024 * 1024; // 6 MiB cumulative ciphertext budget per pull
export const MAX_SNAPSHOT_BYTES = MAX_PULL_RESPONSE_BYTES; // 6 MiB per compacted snapshot (aligned with pull budget & 128 MiB Worker RAM)
export const DEFAULT_PULL_LIMIT = 40;
export const MAX_PULL_LIMIT = 100;
export const R2_READ_CONCURRENCY = 6;
export const R2_MAX_DELETE_KEYS = 1000;
export const MAX_PROFILES_PER_ACCOUNT = 10;
export const MAX_UNCOMPACTED_DELTAS_PER_ACCOUNT = 2000;
export const MAX_ACCOUNT_DELTA_BYTES = 64 * 1024 * 1024; // 64 MiB cumulative uncompacted delta bytes per account
export const MAX_R2_DELETE_BATCHES_PER_COMPACT = 10; // Safely below Cloudflare Workers subrequest limits
const MAX_READ_RETRIES = 2;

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
  readonly body?: ReadableStream<Uint8Array> | null;
  readonly size?: number;
  arrayBuffer(): Promise<ArrayBuffer>;
}

export interface SyncStoreOptions {
  maxProfilesPerAccount?: number;
  maxUncompactedDeltasPerAccount?: number;
  maxAccountDeltaBytes?: number;
  maxR2DeleteBatchesPerCompact?: number;
  r2DeleteBatchSize?: number;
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

export interface SnapshotStreamResponse {
  epoch: number;
  baseSeq: number;
  byteLen: number | null;
  body: ReadableStream<Uint8Array> | Uint8Array;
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

async function mapWithConcurrency<T, R>(
  items: readonly T[],
  concurrency: number,
  fn: (item: T, index: number) => Promise<R>,
): Promise<R[]> {
  if (items.length === 0) return [];
  const results = new Array<R>(items.length);
  const workerCount = Math.min(Math.max(1, concurrency), items.length);
  let nextIndex = 0;
  let failed = false;
  let firstError: unknown = null;

  const worker = async (): Promise<void> => {
    while (!failed) {
      const idx = nextIndex++;
      if (idx >= items.length) break;
      try {
        results[idx] = await fn(items[idx], idx);
      } catch (err) {
        if (!failed) {
          failed = true;
          firstError = err;
        }
        break;
      }
    }
  };

  await Promise.all(Array.from({ length: workerCount }, () => worker()));
  if (failed) throw firstError;
  return results;
}

interface AccountQuotaRow {
  profile_count: number;
  has_profile: number;
  delta_count: number;
  total_bytes: number;
}

export class SyncStore {
  private readonly maxProfilesPerAccount: number;
  private readonly maxUncompactedDeltasPerAccount: number;
  private readonly maxAccountDeltaBytes: number;
  private readonly maxR2DeleteBatchesPerCompact: number;
  private readonly r2DeleteBatchSize: number;

  constructor(
    private readonly db: D1DatabaseLike,
    private readonly blobs: R2BucketLike,
    private readonly nowMs: () => number = () => Date.now(),
    options: SyncStoreOptions = {},
  ) {
    this.maxProfilesPerAccount = Math.max(1, options.maxProfilesPerAccount ?? MAX_PROFILES_PER_ACCOUNT);
    this.maxUncompactedDeltasPerAccount = Math.max(
      1,
      options.maxUncompactedDeltasPerAccount ?? MAX_UNCOMPACTED_DELTAS_PER_ACCOUNT,
    );
    this.maxAccountDeltaBytes = Math.max(1, options.maxAccountDeltaBytes ?? MAX_ACCOUNT_DELTA_BYTES);
    this.maxR2DeleteBatchesPerCompact = Math.max(
      1,
      options.maxR2DeleteBatchesPerCompact ?? MAX_R2_DELETE_BATCHES_PER_COMPACT,
    );
    this.r2DeleteBatchSize = Math.min(
      R2_MAX_DELETE_KEYS,
      Math.max(1, options.r2DeleteBatchSize ?? R2_MAX_DELETE_KEYS),
    );
  }

  private async checkAccountQuotas(accountId: string, profileId: string, incomingBytes: number): Promise<void> {
    const row = await this.db
      .prepare(
        "SELECT (SELECT COUNT(*) FROM profile_cursors WHERE account_id = ?1) AS profile_count, EXISTS(SELECT 1 FROM profile_cursors WHERE account_id = ?1 AND profile_id = ?2) AS has_profile, (SELECT COUNT(*) FROM profile_deltas d JOIN profile_cursors c ON c.account_id = d.account_id AND c.profile_id = d.profile_id WHERE d.account_id = ?1 AND d.seq > c.snapshot_seq) AS delta_count, (SELECT COALESCE(SUM(d.byte_len), 0) FROM profile_deltas d JOIN profile_cursors c ON c.account_id = d.account_id AND c.profile_id = d.profile_id WHERE d.account_id = ?1 AND d.seq > c.snapshot_seq) AS total_bytes",
      )
      .bind(accountId, profileId)
      .first<AccountQuotaRow>();
    if (!row) return;
    if (!Number(row.has_profile) && Number(row.profile_count) >= this.maxProfilesPerAccount) {
      throw new SyncStoreError(
        429,
        "profile_quota_exceeded",
        `Account cannot exceed ${this.maxProfilesPerAccount} synced profiles.`,
      );
    }
    if (Number(row.delta_count) >= this.maxUncompactedDeltasPerAccount) {
      throw new SyncStoreError(
        429,
        "delta_quota_exceeded",
        `Account cannot exceed ${this.maxUncompactedDeltasPerAccount} uncompacted deltas; compact before appending.`,
      );
    }
    if (Number(row.total_bytes) + incomingBytes > this.maxAccountDeltaBytes) {
      throw new SyncStoreError(
        429,
        "storage_quota_exceeded",
        `Account cannot exceed ${this.maxAccountDeltaBytes} bytes of uncompacted deltas; compact before appending.`,
      );
    }
  }

  private async cursorAdvanced(accountId: string, profileId: string, prev: CursorRow): Promise<boolean> {
    const latest = await this.db
      .prepare(
        "SELECT snapshot_epoch, snapshot_seq, snapshot_r2_key FROM profile_cursors WHERE account_id = ?1 AND profile_id = ?2",
      )
      .bind(accountId, profileId)
      .first<Pick<CursorRow, "snapshot_epoch" | "snapshot_seq" | "snapshot_r2_key">>();
    if (!latest) return false;
    return (
      latest.snapshot_epoch !== prev.snapshot_epoch ||
      latest.snapshot_seq !== prev.snapshot_seq ||
      latest.snapshot_r2_key !== prev.snapshot_r2_key
    );
  }

  async getState(
    accountId: string,
    profileId: string,
    since: number,
    limit = DEFAULT_PULL_LIMIT,
  ): Promise<PullStateResponse> {
    const safeSince = Number.isInteger(since) && since >= 0 ? since : 0;
    const safeLimit = Math.min(Math.max(1, Math.floor(limit || DEFAULT_PULL_LIMIT)), MAX_PULL_LIMIT);

    for (let attempt = 0; attempt <= MAX_READ_RETRIES; attempt++) {
      // Read cursor and post-snapshot deltas in one atomic D1 batch transaction so concurrent
      // compaction cannot slip between the cursor read and the delta range query.
      const batch = await this.db.batch<Record<string, unknown>>([
        this.db
          .prepare(
            "SELECT account_id, profile_id, head_seq, snapshot_epoch, snapshot_seq, snapshot_r2_key, updated_at_ms FROM profile_cursors WHERE account_id = ?1 AND profile_id = ?2",
          )
          .bind(accountId, profileId),
        this.db
          .prepare(
            "SELECT seq, r2_key, byte_len, created_at_ms FROM profile_deltas WHERE account_id = ?1 AND profile_id = ?2 AND seq > MAX(?3, COALESCE((SELECT snapshot_seq FROM profile_cursors WHERE account_id = ?1 AND profile_id = ?2), 0)) ORDER BY seq ASC LIMIT ?4",
          )
          .bind(accountId, profileId, safeSince, safeLimit + 1),
      ]);

      const cursor = batch[0]?.results?.[0] as unknown as CursorRow | undefined;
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

      const deltaRows = (batch[1]?.results ?? []) as unknown as DeltaRow[];
      const hasMoreByLimit = deltaRows.length > safeLimit;
      const page = hasMoreByLimit ? deltaRows.slice(0, safeLimit) : deltaRows;

      let snapshot: SnapshotWire | null = null;
      if (cursor.snapshot_seq > 0 && safeSince < cursor.snapshot_seq && cursor.snapshot_r2_key) {
        const obj = await this.blobs.get(cursor.snapshot_r2_key);
        if (!obj) {
          if (attempt < MAX_READ_RETRIES && (await this.cursorAdvanced(accountId, profileId, cursor))) {
            continue;
          }
          throw new SyncStoreError(500, "missing_snapshot_blob", "Compacted snapshot blob not found in R2.");
        }
        if (obj.size !== undefined && obj.size > MAX_SNAPSHOT_BYTES) {
          await obj.body?.cancel().catch(() => {});
          throw new SyncStoreError(
            413,
            "snapshot_too_large_for_json",
            `Compacted snapshot exceeds ${MAX_SNAPSHOT_BYTES} bytes; use binary /snapshot endpoint.`,
          );
        }
        const bytes = new Uint8Array(await obj.arrayBuffer());
        if (bytes.byteLength > MAX_SNAPSHOT_BYTES) {
          throw new SyncStoreError(
            413,
            "snapshot_too_large_for_json",
            `Compacted snapshot exceeds ${MAX_SNAPSHOT_BYTES} bytes; use binary /snapshot endpoint.`,
          );
        }
        snapshot = {
          epoch: cursor.snapshot_epoch,
          baseSeq: cursor.snapshot_seq,
          byteLen: bytes.byteLength,
          blobBase64: encodeBase64(bytes),
        };
      }

      let usedBytes = snapshot ? snapshot.byteLen : 0;
      const selected: DeltaRow[] = [];
      let budgetExceeded = false;
      for (const row of page) {
        const rowBytes = Math.max(0, row.byte_len);
        if ((selected.length > 0 || snapshot !== null) && usedBytes + rowBytes > MAX_PULL_RESPONSE_BYTES) {
          budgetExceeded = true;
          break;
        }
        selected.push(row);
        usedBytes += rowBytes;
      }
      const hasMore = hasMoreByLimit || budgetExceeded;

      let missingDeltaSeq: number | null = null;
      const maybeDeltas = await mapWithConcurrency(
        selected,
        R2_READ_CONCURRENCY,
        async (row): Promise<DeltaWire | null> => {
          const obj = await this.blobs.get(row.r2_key);
          if (!obj) {
            if (missingDeltaSeq === null) missingDeltaSeq = row.seq;
            return null;
          }
          const bytes = new Uint8Array(await obj.arrayBuffer());
          return {
            seq: row.seq,
            byteLen: bytes.byteLength,
            createdAtMs: row.created_at_ms,
            blobBase64: encodeBase64(bytes),
          };
        },
      );

      if (missingDeltaSeq !== null) {
        if (attempt < MAX_READ_RETRIES && (await this.cursorAdvanced(accountId, profileId, cursor))) {
          continue;
        }
        throw new SyncStoreError(500, "missing_delta_blob", `Delta blob seq=${missingDeltaSeq} not found in R2.`);
      }

      return {
        headSeq: cursor.head_seq,
        snapshotEpoch: cursor.snapshot_epoch,
        snapshotSeq: cursor.snapshot_seq,
        snapshot,
        deltas: maybeDeltas as DeltaWire[],
        hasMore,
      };
    }

    throw new SyncStoreError(500, "concurrent_compaction_retry_exhausted", "Unable to read consistent sync state.");
  }

  /**
   * Streams the current compacted snapshot ciphertext directly from R2 as raw bytes
   * without base64/JSON buffering overhead.
   */
  async getSnapshotStream(accountId: string, profileId: string): Promise<SnapshotStreamResponse | null> {
    for (let attempt = 0; attempt <= MAX_READ_RETRIES; attempt++) {
      const cursor = await this.db
        .prepare(
          "SELECT account_id, profile_id, head_seq, snapshot_epoch, snapshot_seq, snapshot_r2_key, updated_at_ms FROM profile_cursors WHERE account_id = ?1 AND profile_id = ?2",
        )
        .bind(accountId, profileId)
        .first<CursorRow>();

      if (!cursor || cursor.snapshot_seq <= 0 || !cursor.snapshot_r2_key) {
        return null;
      }

      const obj = await this.blobs.get(cursor.snapshot_r2_key);
      if (!obj) {
        if (attempt < MAX_READ_RETRIES && (await this.cursorAdvanced(accountId, profileId, cursor))) {
          continue;
        }
        throw new SyncStoreError(500, "missing_snapshot_blob", "Compacted snapshot blob not found in R2.");
      }

      if (obj.body) {
        return {
          epoch: cursor.snapshot_epoch,
          baseSeq: cursor.snapshot_seq,
          byteLen: obj.size ?? null,
          body: obj.body,
        };
      }

      const bytes = new Uint8Array(await obj.arrayBuffer());
      return {
        epoch: cursor.snapshot_epoch,
        baseSeq: cursor.snapshot_seq,
        byteLen: bytes.byteLength,
        body: bytes,
      };
    }

    throw new SyncStoreError(500, "concurrent_compaction_retry_exhausted", "Unable to read consistent snapshot.");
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

    // Reject over-quota appends before writing an object to R2.
    await this.checkAccountQuotas(accountId, profileId, ciphertext.byteLength);

    const now = this.nowMs();
    const r2Key = `sync/${accountId}/${profileId}/deltas/${now}-${crypto.randomUUID()}.bin`;

    // 1. Write opaque ciphertext to R2 first so readers never observe a cursor pointing at a missing blob.
    await this.blobs.put(r2Key, ciphertext);

    // 2. Atomically enforce quotas, increment head_seq, and index the delta in a single D1 batch transaction.
    try {
      const results = await this.db.batch<CursorRow>([
        this.db
          .prepare(
            "INSERT OR IGNORE INTO profile_cursors (account_id, profile_id, head_seq, snapshot_epoch, snapshot_seq, snapshot_r2_key, updated_at_ms) SELECT ?1, ?2, 0, 0, 0, NULL, ?3 WHERE (SELECT COUNT(*) FROM profile_cursors WHERE account_id = ?1) < ?4 AND (SELECT COUNT(*) FROM profile_deltas d JOIN profile_cursors c ON c.account_id = d.account_id AND c.profile_id = d.profile_id WHERE d.account_id = ?1 AND d.seq > c.snapshot_seq) < ?5 AND (SELECT COALESCE(SUM(d.byte_len), 0) FROM profile_deltas d JOIN profile_cursors c ON c.account_id = d.account_id AND c.profile_id = d.profile_id WHERE d.account_id = ?1 AND d.seq > c.snapshot_seq) + ?6 <= ?7",
          )
          .bind(
            accountId,
            profileId,
            now,
            this.maxProfilesPerAccount,
            this.maxUncompactedDeltasPerAccount,
            ciphertext.byteLength,
            this.maxAccountDeltaBytes,
          ),
        this.db
          .prepare(
            "UPDATE profile_cursors SET head_seq = head_seq + 1, updated_at_ms = ?3 WHERE account_id = ?1 AND profile_id = ?2 AND (SELECT COUNT(*) FROM profile_deltas d JOIN profile_cursors c ON c.account_id = d.account_id AND c.profile_id = d.profile_id WHERE d.account_id = ?1 AND d.seq > c.snapshot_seq) < ?4 AND (SELECT COALESCE(SUM(d.byte_len), 0) FROM profile_deltas d JOIN profile_cursors c ON c.account_id = d.account_id AND c.profile_id = d.profile_id WHERE d.account_id = ?1 AND d.seq > c.snapshot_seq) + ?5 <= ?6 RETURNING head_seq, snapshot_epoch, snapshot_seq",
          )
          .bind(
            accountId,
            profileId,
            now,
            this.maxUncompactedDeltasPerAccount,
            ciphertext.byteLength,
            this.maxAccountDeltaBytes,
          ),
        this.db
          .prepare(
            "INSERT INTO profile_deltas (account_id, profile_id, seq, r2_key, byte_len, created_at_ms) SELECT account_id, profile_id, head_seq, ?3, ?4, ?5 FROM profile_cursors WHERE account_id = ?1 AND profile_id = ?2 AND head_seq > snapshot_seq AND NOT EXISTS (SELECT 1 FROM profile_deltas d WHERE d.account_id = profile_cursors.account_id AND d.profile_id = profile_cursors.profile_id AND d.seq = profile_cursors.head_seq) AND (SELECT COUNT(*) FROM profile_deltas d JOIN profile_cursors c ON c.account_id = d.account_id AND c.profile_id = d.profile_id WHERE d.account_id = ?1 AND d.seq > c.snapshot_seq) < ?6 AND (SELECT COALESCE(SUM(d.byte_len), 0) FROM profile_deltas d JOIN profile_cursors c ON c.account_id = d.account_id AND c.profile_id = d.profile_id WHERE d.account_id = ?1 AND d.seq > c.snapshot_seq) + ?4 <= ?7",
          )
          .bind(
            accountId,
            profileId,
            r2Key,
            ciphertext.byteLength,
            now,
            this.maxUncompactedDeltasPerAccount,
            this.maxAccountDeltaBytes,
          ),
      ]);

      const updated = results[1]?.results?.[0];
      if (!updated) {
        await this.checkAccountQuotas(accountId, profileId, ciphertext.byteLength);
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

    // 2. Atomically advance snapshot epoch/seq (optimistically guarded on snapshot_epoch).
    let batch: D1ResultLike<Record<string, unknown>>[];
    try {
      batch = await this.db.batch<Record<string, unknown>>([
        this.db
          .prepare(
            "UPDATE profile_cursors SET snapshot_epoch = ?3, snapshot_seq = ?4, snapshot_r2_key = ?5, updated_at_ms = ?6 WHERE account_id = ?1 AND profile_id = ?2 AND snapshot_epoch = ?7 AND head_seq >= ?4 AND snapshot_seq < ?4 RETURNING head_seq, snapshot_epoch, snapshot_seq",
          )
          .bind(accountId, profileId, nextEpoch, baseSeq, newSnapshotKey, now, cursor.snapshot_epoch),
      ]);
    } catch (err) {
      await this.blobs.delete(newSnapshotKey).catch(() => {});
      throw err;
    }

    const updatedCursor = batch[0]?.results?.[0] as unknown as CursorRow | undefined;
    if (!updatedCursor) {
      await this.blobs.delete(newSnapshotKey).catch(() => {});
      throw new SyncStoreError(409, "epoch_conflict", "Concurrent compaction advanced snapshot epoch.");
    }

    // 3. Prune superseded delta blobs and D1 rows in bounded pages below Worker subrequest limits.
    //    Delete from R2 BEFORE removing D1 tracking rows so failed R2 deletes are never silently
    //    orphaned and are retried automatically on a subsequent compaction.
    let prunedDeltas = 0;
    for (let batchIdx = 0; batchIdx < this.maxR2DeleteBatchesPerCompact; batchIdx++) {
      let rows: Array<{ seq: number; r2_key: string }>;
      try {
        const page = await this.db
          .prepare(
            "SELECT seq, r2_key FROM profile_deltas WHERE account_id = ?1 AND profile_id = ?2 AND seq <= ?3 ORDER BY seq ASC LIMIT ?4",
          )
          .bind(accountId, profileId, baseSeq, this.r2DeleteBatchSize)
          .all<{ seq: number; r2_key: string }>();
        rows = page.results ?? [];
      } catch {
        break;
      }
      if (rows.length === 0) break;

      const keys = rows.map((r) => r.r2_key).filter((k): k is string => typeof k === "string" && k.length > 0);
      const minSeq = rows[0].seq;
      const maxSeq = rows[rows.length - 1].seq;

      try {
        if (keys.length > 0) {
          await this.blobs.delete(keys);
        }
      } catch {
        break;
      }

      try {
        await this.db
          .prepare(
            "DELETE FROM profile_deltas WHERE account_id = ?1 AND profile_id = ?2 AND seq >= ?3 AND seq <= ?4",
          )
          .bind(accountId, profileId, minSeq, maxSeq)
          .run();
      } catch {
        break;
      }
      prunedDeltas += rows.length;

      if (rows.length < this.r2DeleteBatchSize) break;
    }

    if (cursor.snapshot_r2_key && cursor.snapshot_r2_key !== newSnapshotKey) {
      await this.blobs.delete([cursor.snapshot_r2_key]).catch(() => {});
    }

    return {
      headSeq: updatedCursor.head_seq,
      snapshotEpoch: updatedCursor.snapshot_epoch,
      snapshotSeq: updatedCursor.snapshot_seq,
      prunedDeltas,
      byteLen: ciphertext.byteLength,
    };
  }
}
