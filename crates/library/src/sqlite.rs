//! Embedded SQLite (WAL) storage engine for a profile's library, watch progress,
//! persistent metadata TTL cache, key-value state, and sync op-log, plus an atomic,
//! non-destructive one-time importer from legacy `polarity.json` / [`Space`] files.

use std::collections::{BTreeMap, HashMap};
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use rusqlite::{params, Connection, OptionalExtension};
use serde::Deserialize;

use crate::identity::AnimeLink;
use crate::space::{Dirty, LibraryItem, Progress, Space};

/// Current SQLite schema version managed by [`SqliteStore`].
pub const SCHEMA_VERSION: u32 = 1;

const LOCAL_SPACE: &str = "local";
const BUSY_TIMEOUT: Duration = Duration::from_secs(5);

static IMPORT_TMP_SEQ: AtomicU64 = AtomicU64::new(0);

/// Errors returned by [`SqliteStore`] and [`import_from_json_if_needed`].
#[derive(Debug)]
pub enum SqliteError {
    Sql(rusqlite::Error),
    Io(std::io::Error),
    Json(serde_json::Error),
    UnsupportedSchemaVersion(u32),
}

impl fmt::Display for SqliteError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Sql(e) => write!(f, "sqlite error: {e}"),
            Self::Io(e) => write!(f, "i/o error: {e}"),
            Self::Json(e) => write!(f, "json error: {e}"),
            Self::UnsupportedSchemaVersion(v) => {
                write!(f, "unsupported sqlite schema version {v} (max supported: {SCHEMA_VERSION})")
            }
        }
    }
}

impl std::error::Error for SqliteError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Sql(e) => Some(e),
            Self::Io(e) => Some(e),
            Self::Json(e) => Some(e),
            Self::UnsupportedSchemaVersion(_) => None,
        }
    }
}

impl From<rusqlite::Error> for SqliteError {
    fn from(value: rusqlite::Error) -> Self {
        Self::Sql(value)
    }
}

impl From<std::io::Error> for SqliteError {
    fn from(value: std::io::Error) -> Self {
        Self::Io(value)
    }
}

impl From<serde_json::Error> for SqliteError {
    fn from(value: serde_json::Error) -> Self {
        Self::Json(value)
    }
}

pub type Result<T> = std::result::Result<T, SqliteError>;

/// One record in `sync_oplog`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyncOpRow {
    pub seq: i64,
    pub entity: String,
    pub item_key: String,
    pub hlc_ms: u64,
    pub device_id: String,
    pub payload: Vec<u8>,
    pub synced: bool,
}

/// Summary returned by [`import_from_json_if_needed`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ImportReport {
    /// `true` when data was imported from `json_path`; `false` when skipped because
    /// `db_path` already existed or `json_path` did not exist.
    pub imported: bool,
    pub library_items: usize,
    pub removed_items: usize,
    pub progress_entries: usize,
    pub kv_entries: usize,
}

/// Thread-safe embedded SQLite WAL store.
pub struct SqliteStore {
    conn: Mutex<Connection>,
}

impl fmt::Debug for SqliteStore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SqliteStore").finish_non_exhaustive()
    }
}

impl SqliteStore {
    /// Opens (or creates) the SQLite database at `path` in WAL mode and ensures
    /// the versioned schema is initialized.
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            fs::create_dir_all(parent)?;
        }
        let mut conn = Connection::open(path)?;
        configure_connection(&conn)?;
        init_schema(&mut conn)?;
        Ok(Self { conn: Mutex::new(conn) })
    }

    /// Opens an in-memory SQLite database with the same pragmas and schema.
    /// Useful for isolated tests.
    pub fn open_in_memory() -> Result<Self> {
        let mut conn = Connection::open_in_memory()?;
        configure_connection(&conn)?;
        init_schema(&mut conn)?;
        Ok(Self { conn: Mutex::new(conn) })
    }

    fn lock(&self) -> MutexGuard<'_, Connection> {
        self.conn.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Returns the active SQLite `journal_mode` (e.g. `"wal"` for file-backed DBs).
    pub fn journal_mode(&self) -> Result<String> {
        let conn = self.lock();
        let mode: String = conn.pragma_query_value(None, "journal_mode", |row| row.get(0))?;
        Ok(mode)
    }

    /// Returns the highest applied schema version from `schema_version`.
    pub fn schema_version(&self) -> Result<u32> {
        let conn = self.lock();
        let version: i64 = conn.query_row("SELECT COALESCE(MAX(version), 0) FROM schema_version", [], |r| r.get(0))?;
        Ok(version.max(0) as u32)
    }

    // -------------------------------------------------------------------------
    // Library items
    // -------------------------------------------------------------------------

    /// Inserts or updates a library item in O(1) by primary key `id` (`deleted = 0`).
    pub fn upsert_library(&self, item: &LibraryItem) -> Result<()> {
        let conn = self.lock();
        upsert_library_on(&conn, item)
    }

    /// Tombstones a library item (`deleted = 1`) at `deleted_at` (epoch ms).
    pub fn remove_library(&self, id: &str, deleted_at: u64) -> Result<()> {
        let conn = self.lock();
        remove_library_on(&conn, id, deleted_at)
    }

    /// Fetches a single active (`deleted = 0`) library item by `id`.
    pub fn get_library(&self, id: &str) -> Result<Option<LibraryItem>> {
        let conn = self.lock();
        let mut stmt = conn.prepare_cached(
            "SELECT id, ty, name, poster, added_at, updated_at
             FROM library_items
             WHERE id = ?1 AND deleted = 0",
        )?;
        let item = stmt
            .query_row(params![id], |row| {
                Ok(LibraryItem {
                    id: row.get(0)?,
                    ty: row.get(1)?,
                    name: row.get(2)?,
                    poster: row.get(3)?,
                    added_at: i64_to_u64(row.get(4)?),
                    updated_at: i64_to_u64(row.get(5)?),
                })
            })
            .optional()?;
        Ok(item)
    }

    /// Lists all active (`deleted = 0`) library items, newest `added_at` first.
    pub fn list_library(&self) -> Result<Vec<LibraryItem>> {
        let conn = self.lock();
        let mut stmt = conn.prepare_cached(
            "SELECT id, ty, name, poster, added_at, updated_at
             FROM library_items
             WHERE deleted = 0
             ORDER BY added_at DESC, id ASC",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok(LibraryItem {
                id: row.get(0)?,
                ty: row.get(1)?,
                name: row.get(2)?,
                poster: row.get(3)?,
                added_at: i64_to_u64(row.get(4)?),
                updated_at: i64_to_u64(row.get(5)?),
            })
        })?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    /// Lists tombstoned (`deleted = 1`) library item ids and their `updated_at` timestamps.
    pub fn list_removed_library(&self) -> Result<Vec<(String, u64)>> {
        let conn = self.lock();
        let mut stmt = conn.prepare_cached(
            "SELECT id, updated_at
             FROM library_items
             WHERE deleted = 1
             ORDER BY updated_at DESC, id ASC",
        )?;
        let rows = stmt.query_map([], |row| Ok((row.get(0)?, i64_to_u64(row.get(1)?))))?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    // -------------------------------------------------------------------------
    // Watch progress
    // -------------------------------------------------------------------------

    /// Inserts or updates a single watch-progress entry in O(1) by `(meta_id, video_id)`.
    pub fn upsert_progress(&self, progress: &Progress) -> Result<()> {
        let conn = self.lock();
        upsert_progress_on(&conn, progress)
    }

    /// Fetches a single progress entry by `(meta_id, video_id)`.
    pub fn get_progress(&self, meta_id: &str, video_id: &str) -> Result<Option<Progress>> {
        let conn = self.lock();
        let mut stmt = conn.prepare_cached(
            "SELECT payload_json
             FROM progress_entries
             WHERE meta_id = ?1 AND video_id = ?2",
        )?;
        let raw: Option<String> = stmt.query_row(params![meta_id, video_id], |row| row.get(0)).optional()?;
        match raw {
            Some(json) => Ok(Some(serde_json::from_str(&json)?)),
            None => Ok(None),
        }
    }

    /// Lists all progress entries, most recently updated first.
    pub fn list_progress(&self) -> Result<Vec<Progress>> {
        let conn = self.lock();
        let mut stmt = conn.prepare_cached(
            "SELECT payload_json
             FROM progress_entries
             ORDER BY updated_at DESC, meta_id ASC, video_id ASC",
        )?;
        let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
        let mut out = Vec::new();
        for row in rows {
            let json = row?;
            out.push(serde_json::from_str(&json)?);
        }
        Ok(out)
    }

    /// Lists all progress entries for one title (`meta_id`), most recently updated first.
    pub fn list_progress_for_meta(&self, meta_id: &str) -> Result<Vec<Progress>> {
        let conn = self.lock();
        let mut stmt = conn.prepare_cached(
            "SELECT payload_json
             FROM progress_entries
             WHERE meta_id = ?1
             ORDER BY updated_at DESC, video_id ASC",
        )?;
        let rows = stmt.query_map(params![meta_id], |row| row.get::<_, String>(0))?;
        let mut out = Vec::new();
        for row in rows {
            let json = row?;
            out.push(serde_json::from_str(&json)?);
        }
        Ok(out)
    }

    /// Deletes a single progress entry by `(meta_id, video_id)`. Returns `true` if a row existed.
    pub fn delete_progress(&self, meta_id: &str, video_id: &str) -> Result<bool> {
        let conn = self.lock();
        let mut stmt = conn.prepare_cached("DELETE FROM progress_entries WHERE meta_id = ?1 AND video_id = ?2")?;
        let affected = stmt.execute(params![meta_id, video_id])?;
        Ok(affected > 0)
    }

    // -------------------------------------------------------------------------
    // Persistent metadata TTL cache
    // -------------------------------------------------------------------------

    /// Stores `payload` under `cache_key` with a relative TTL (`ttl_ms` from now).
    pub fn cache_put(&self, cache_key: &str, payload: &[u8], ttl_ms: u64) -> Result<()> {
        let now = now_ms();
        let expires_at = now.saturating_add(ttl_ms);
        self.cache_put_at(cache_key, payload, expires_at, now)
    }

    /// Stores `payload` under `cache_key` with explicit `expires_at` and `updated_at` (epoch ms).
    pub fn cache_put_at(&self, cache_key: &str, payload: &[u8], expires_at: u64, updated_at: u64) -> Result<()> {
        let conn = self.lock();
        let mut stmt = conn.prepare_cached(
            "INSERT INTO meta_cache (cache_key, payload, expires_at, updated_at)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(cache_key) DO UPDATE SET
                 payload = excluded.payload,
                 expires_at = excluded.expires_at,
                 updated_at = excluded.updated_at",
        )?;
        stmt.execute(params![cache_key, payload, u64_to_i64(expires_at), u64_to_i64(updated_at)])?;
        Ok(())
    }

    /// Retrieves a cached payload if present and not expired (`expires_at > now`).
    pub fn cache_get(&self, cache_key: &str) -> Result<Option<Vec<u8>>> {
        self.cache_get_at(cache_key, now_ms())
    }

    /// Retrieves a cached payload if present and not expired at `now_ms` (`expires_at > now_ms`).
    pub fn cache_get_at(&self, cache_key: &str, now_ms: u64) -> Result<Option<Vec<u8>>> {
        let conn = self.lock();
        let mut stmt = conn.prepare_cached(
            "SELECT payload
             FROM meta_cache
             WHERE cache_key = ?1 AND expires_at > ?2",
        )?;
        let blob = stmt.query_row(params![cache_key, u64_to_i64(now_ms)], |row| row.get(0)).optional()?;
        Ok(blob)
    }

    /// Deletes all expired cache rows (`expires_at <= now`) and returns how many were removed.
    pub fn cache_prune_expired(&self) -> Result<usize> {
        self.cache_prune_expired_at(now_ms())
    }

    /// Deletes all cache rows expired at or before `now_ms` and returns how many were removed.
    pub fn cache_prune_expired_at(&self, now_ms: u64) -> Result<usize> {
        let conn = self.lock();
        let mut stmt = conn.prepare_cached("DELETE FROM meta_cache WHERE expires_at <= ?1")?;
        let removed = stmt.execute(params![u64_to_i64(now_ms)])?;
        Ok(removed)
    }

    // -------------------------------------------------------------------------
    // Key-value state
    // -------------------------------------------------------------------------

    /// Reads a string value from `kv_state`.
    pub fn kv_get(&self, key: &str) -> Result<Option<String>> {
        let conn = self.lock();
        let mut stmt = conn.prepare_cached("SELECT value FROM kv_state WHERE key = ?1")?;
        let val = stmt.query_row(params![key], |row| row.get(0)).optional()?;
        Ok(val)
    }

    /// Inserts or updates a string value in `kv_state`.
    pub fn kv_set(&self, key: &str, value: &str) -> Result<()> {
        let conn = self.lock();
        kv_set_on(&conn, key, value, now_ms())
    }

    /// Deletes a key from `kv_state`. Returns `true` if a row existed.
    pub fn kv_delete(&self, key: &str) -> Result<bool> {
        let conn = self.lock();
        let mut stmt = conn.prepare_cached("DELETE FROM kv_state WHERE key = ?1")?;
        let affected = stmt.execute(params![key])?;
        Ok(affected > 0)
    }

    // -------------------------------------------------------------------------
    // Sync op-log
    // -------------------------------------------------------------------------

    /// Appends a new unsynced operation to `sync_oplog` and returns its monotonic `seq`.
    pub fn append_op(&self, entity: &str, item_key: &str, hlc_ms: u64, device_id: &str, payload: &[u8]) -> Result<i64> {
        let conn = self.lock();
        let mut stmt = conn.prepare_cached(
            "INSERT INTO sync_oplog (entity, item_key, hlc_ms, device_id, payload, synced)
             VALUES (?1, ?2, ?3, ?4, ?5, 0)",
        )?;
        stmt.execute(params![entity, item_key, u64_to_i64(hlc_ms), device_id, payload])?;
        Ok(conn.last_insert_rowid())
    }

    /// Returns up to `limit` unsynced operations ordered by ascending `seq`.
    pub fn unsynced_ops(&self, limit: usize) -> Result<Vec<SyncOpRow>> {
        let conn = self.lock();
        let mut stmt = conn.prepare_cached(
            "SELECT seq, entity, item_key, hlc_ms, device_id, payload, synced
             FROM sync_oplog
             WHERE synced = 0
             ORDER BY seq ASC
             LIMIT ?1",
        )?;
        let cap = i64::try_from(limit).unwrap_or(i64::MAX);
        let rows = stmt.query_map(params![cap], |row| {
            let synced_int: i64 = row.get(6)?;
            Ok(SyncOpRow {
                seq: row.get(0)?,
                entity: row.get(1)?,
                item_key: row.get(2)?,
                hlc_ms: i64_to_u64(row.get(3)?),
                device_id: row.get(4)?,
                payload: row.get(5)?,
                synced: synced_int != 0,
            })
        })?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    /// Marks the given `seq` numbers as synced (`synced = 1`) atomically and returns
    /// how many rows transitioned to synced.
    pub fn mark_synced(&self, seqs: &[i64]) -> Result<usize> {
        if seqs.is_empty() {
            return Ok(0);
        }
        let mut conn = self.lock();
        let tx = conn.transaction()?;
        let mut updated = 0usize;
        {
            let mut stmt = tx.prepare_cached("UPDATE sync_oplog SET synced = 1 WHERE seq = ?1 AND synced = 0")?;
            for &seq in seqs {
                updated += stmt.execute(params![seq])?;
            }
        }
        tx.commit()?;
        Ok(updated)
    }
}

/// One-time, atomic, non-destructive importer from a legacy Polarity JSON file
/// (`polarity.json` or a standalone [`Space`] JSON) into a new SQLite database at `db_path`.
///
/// - If `db_path` already exists or `json_path` does not exist, returns
///   `Ok(ImportReport { imported: false, .. })` without modifying either path.
/// - Parses `json_path` completely before creating any database file.
/// - Imports all records in a single SQLite transaction into a sibling temp file,
///   folds any WAL journal into the single file, atomically renames it to `db_path`,
///   and opens `db_path` in WAL mode.
/// - Never deletes or modifies `json_path`.
pub fn import_from_json_if_needed(json_path: &Path, db_path: &Path) -> Result<ImportReport> {
    if db_path.exists() || !json_path.exists() {
        return Ok(ImportReport::default());
    }

    let raw = fs::read(json_path)?;
    let parsed: LegacyPolarityJson = serde_json::from_slice(&raw)?;

    if let Some(parent) = db_path.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::create_dir_all(parent)?;
    }

    let tmp_path = temp_import_path(db_path);
    let import_result = (|| -> Result<ImportReport> {
        let mut conn = Connection::open(&tmp_path)?;
        configure_connection(&conn)?;
        init_schema(&mut conn)?;

        let report = import_parsed_in_tx(&mut conn, parsed, now_ms())?;

        // Fold WAL frames into the main file before closing and renaming so no
        // temporary `-wal` / `-shm` sidecar files remain orphaned.
        conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE); PRAGMA journal_mode = DELETE;")?;
        drop(conn);
        cleanup_sidecars(&tmp_path);

        fs::rename(&tmp_path, db_path)?;

        // Re-open once at the final path so WAL mode is enabled immediately.
        let _store = SqliteStore::open(db_path)?;
        Ok(report)
    })();

    if import_result.is_err() {
        let _ = fs::remove_file(&tmp_path);
        cleanup_sidecars(&tmp_path);
    }

    import_result
}

/// Accepts either a full `polarity.json` document (with `spaces` + `activeSpace` +
/// `settings`/`addons`) or a standalone [`Space`] JSON document.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct LegacyPolarityJson {
    version: Option<u32>,
    active_space: Option<String>,
    spaces: HashMap<String, Space>,
    library: HashMap<String, LibraryItem>,
    removed: HashMap<String, u64>,
    progress: HashMap<String, Progress>,
    links: BTreeMap<u32, AnimeLink>,
    pushed_at: u64,
    dirty: Option<Dirty>,
    pulled_at: Option<String>,
    settings: Option<serde_json::Value>,
    addons: Option<serde_json::Value>,
    bundled_addons: Option<serde_json::Value>,
    secrets_in_keychain: Option<bool>,
}

fn import_parsed_in_tx(conn: &mut Connection, mut doc: LegacyPolarityJson, imported_at: u64) -> Result<ImportReport> {
    let active_space = doc.active_space.as_deref().filter(|s| !s.is_empty()).unwrap_or(LOCAL_SPACE).to_owned();

    let mut extra_spaces: BTreeMap<String, Space> = BTreeMap::new();
    let primary_space = if doc.spaces.is_empty() {
        Space {
            library: doc.library,
            removed: doc.removed,
            progress: doc.progress,
            links: doc.links,
            pushed_at: doc.pushed_at,
            dirty: doc.dirty,
            pulled_at: doc.pulled_at,
            ..Space::default()
        }
    } else {
        // Mirror `Data::migrate`: merge any legacy top-level library/progress into `"local"`.
        if !doc.library.is_empty() || !doc.removed.is_empty() || !doc.progress.is_empty() || !doc.links.is_empty() {
            let local = doc.spaces.entry(LOCAL_SPACE.to_owned()).or_default();
            local.library.extend(doc.library);
            local.removed.extend(doc.removed);
            local.progress.extend(doc.progress);
            local.links.extend(doc.links);
        }

        let primary = doc.spaces.remove(&active_space).or_else(|| doc.spaces.remove(LOCAL_SPACE)).unwrap_or_default();
        for (name, space) in doc.spaces {
            extra_spaces.insert(name, space);
        }
        primary
    };

    let tx = conn.transaction()?;
    let mut report = ImportReport { imported: true, ..ImportReport::default() };

    // Import active library items first.
    for item in primary_space.library.values() {
        upsert_library_on(&tx, item)?;
        report.library_items += 1;
    }

    // Import tombstones (`removed`), respecting timestamp order if an id appears in both maps.
    for (id, &removed_at) in &primary_space.removed {
        if let Some(active) = primary_space.library.get(id) {
            if active.changed_at() >= removed_at {
                continue;
            }
        }
        remove_library_on(&tx, id, removed_at)?;
        report.removed_items += 1;
    }

    // Import all watch progress entries losslessly.
    for progress in primary_space.progress.values() {
        upsert_progress_on(&tx, progress)?;
        report.progress_entries += 1;
    }

    // Persist remaining metadata in `kv_state` so the import is lossless.
    let mut put_kv = |k: &str, v: &str| -> Result<()> {
        kv_set_on(&tx, k, v, imported_at)?;
        report.kv_entries += 1;
        Ok(())
    };

    put_kv("import.source", "polarity.json")?;
    put_kv("import.imported_at", &imported_at.to_string())?;
    put_kv("space.active", &active_space)?;

    if let Some(version) = doc.version {
        put_kv("polarity.version", &version.to_string())?;
    }
    if !primary_space.links.is_empty() {
        put_kv("space.links", &serde_json::to_string(&primary_space.links)?)?;
    }
    if primary_space.pushed_at > 0 {
        put_kv("space.pushed_at", &primary_space.pushed_at.to_string())?;
    }
    if let Some(dirty) = &primary_space.dirty {
        put_kv("space.dirty", &serde_json::to_string(dirty)?)?;
    }
    if let Some(pulled_at) = &primary_space.pulled_at {
        put_kv("space.pulled_at", pulled_at)?;
    }
    if let Some(settings) = &doc.settings {
        put_kv("polarity.settings", &serde_json::to_string(settings)?)?;
    }
    if let Some(addons) = &doc.addons {
        put_kv("polarity.addons", &serde_json::to_string(addons)?)?;
    }
    if let Some(bundled) = &doc.bundled_addons {
        put_kv("polarity.bundled_addons", &serde_json::to_string(bundled)?)?;
    }
    if let Some(in_keychain) = doc.secrets_in_keychain {
        put_kv("polarity.secrets_in_keychain", if in_keychain { "true" } else { "false" })?;
    }
    for (name, space) in &extra_spaces {
        put_kv(&format!("space.extra.{name}"), &serde_json::to_string(space)?)?;
    }

    tx.commit()?;
    Ok(report)
}

fn configure_connection(conn: &Connection) -> Result<()> {
    conn.busy_timeout(BUSY_TIMEOUT)?;
    conn.execute_batch(
        "PRAGMA journal_mode = WAL;
         PRAGMA synchronous = NORMAL;
         PRAGMA foreign_keys = ON;
         PRAGMA temp_store = MEMORY;
         PRAGMA mmap_size = 67108864;",
    )?;
    Ok(())
}

fn init_schema(conn: &mut Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS schema_version (
             version INTEGER PRIMARY KEY,
             applied_at INTEGER NOT NULL
         );",
    )?;

    let current: i64 = conn.query_row("SELECT COALESCE(MAX(version), 0) FROM schema_version", [], |r| r.get(0))?;
    let current_u32 = current.max(0) as u32;
    if current_u32 > SCHEMA_VERSION {
        return Err(SqliteError::UnsupportedSchemaVersion(current_u32));
    }

    if current_u32 < 1 {
        let tx = conn.transaction()?;
        tx.execute_batch(
            "CREATE TABLE IF NOT EXISTS library_items (
                 id TEXT PRIMARY KEY,
                 ty TEXT NOT NULL,
                 name TEXT NOT NULL,
                 poster TEXT,
                 added_at INTEGER NOT NULL,
                 updated_at INTEGER NOT NULL,
                 deleted INTEGER NOT NULL DEFAULT 0
             );
             CREATE INDEX IF NOT EXISTS idx_library_items_active_added
                 ON library_items (deleted, added_at DESC, id ASC);

             CREATE TABLE IF NOT EXISTS progress_entries (
                 meta_id TEXT NOT NULL,
                 video_id TEXT NOT NULL,
                 ty TEXT NOT NULL,
                 season INTEGER,
                 episode INTEGER,
                 position REAL NOT NULL,
                 duration REAL NOT NULL,
                 updated_at INTEGER NOT NULL,
                 payload_json TEXT NOT NULL,
                 PRIMARY KEY (meta_id, video_id)
             );
             CREATE INDEX IF NOT EXISTS idx_progress_entries_updated
                 ON progress_entries (updated_at DESC);
             CREATE INDEX IF NOT EXISTS idx_progress_entries_video_id
                 ON progress_entries (video_id);

             CREATE TABLE IF NOT EXISTS meta_cache (
                 cache_key TEXT PRIMARY KEY,
                 payload BLOB NOT NULL,
                 expires_at INTEGER NOT NULL,
                 updated_at INTEGER NOT NULL
             );
             CREATE INDEX IF NOT EXISTS idx_meta_cache_expires
                 ON meta_cache (expires_at);

             CREATE TABLE IF NOT EXISTS kv_state (
                 key TEXT PRIMARY KEY,
                 value TEXT NOT NULL,
                 updated_at INTEGER NOT NULL
             );

             CREATE TABLE IF NOT EXISTS sync_oplog (
                 seq INTEGER PRIMARY KEY AUTOINCREMENT,
                 entity TEXT NOT NULL,
                 item_key TEXT NOT NULL,
                 hlc_ms INTEGER NOT NULL,
                 device_id TEXT NOT NULL,
                 payload BLOB NOT NULL,
                 synced INTEGER NOT NULL DEFAULT 0
             );
             CREATE INDEX IF NOT EXISTS idx_sync_oplog_unsynced
                 ON sync_oplog (synced, seq ASC);",
        )?;
        tx.execute(
            "INSERT INTO schema_version (version, applied_at) VALUES (?1, ?2)",
            params![i64::from(SCHEMA_VERSION), u64_to_i64(now_ms())],
        )?;
        tx.commit()?;
    }

    Ok(())
}

fn upsert_library_on(conn: &Connection, item: &LibraryItem) -> Result<()> {
    let mut stmt = conn.prepare_cached(
        "INSERT INTO library_items (id, ty, name, poster, added_at, updated_at, deleted)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, 0)
         ON CONFLICT(id) DO UPDATE SET
             ty = excluded.ty,
             name = excluded.name,
             poster = excluded.poster,
             added_at = excluded.added_at,
             updated_at = excluded.updated_at,
             deleted = 0",
    )?;
    stmt.execute(params![
        item.id,
        item.ty,
        item.name,
        item.poster,
        u64_to_i64(item.added_at),
        u64_to_i64(item.updated_at),
    ])?;
    Ok(())
}

fn remove_library_on(conn: &Connection, id: &str, deleted_at: u64) -> Result<()> {
    let mut stmt = conn.prepare_cached(
        "INSERT INTO library_items (id, ty, name, poster, added_at, updated_at, deleted)
         VALUES (?1, '', '', NULL, ?2, ?2, 1)
         ON CONFLICT(id) DO UPDATE SET
             updated_at = excluded.updated_at,
             deleted = 1",
    )?;
    stmt.execute(params![id, u64_to_i64(deleted_at)])?;
    Ok(())
}

fn upsert_progress_on(conn: &Connection, progress: &Progress) -> Result<()> {
    let payload_json = serde_json::to_string(progress)?;
    let mut stmt = conn.prepare_cached(
        "INSERT INTO progress_entries (
             meta_id, video_id, ty, season, episode, position, duration, updated_at, payload_json
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
         ON CONFLICT(meta_id, video_id) DO UPDATE SET
             ty = excluded.ty,
             season = excluded.season,
             episode = excluded.episode,
             position = excluded.position,
             duration = excluded.duration,
             updated_at = excluded.updated_at,
             payload_json = excluded.payload_json",
    )?;
    stmt.execute(params![
        progress.meta_id,
        progress.video_id,
        progress.ty,
        progress.season.map(i64::from),
        progress.episode.map(i64::from),
        progress.position,
        progress.duration,
        u64_to_i64(progress.updated_at),
        payload_json,
    ])?;
    Ok(())
}

fn kv_set_on(conn: &Connection, key: &str, value: &str, updated_at: u64) -> Result<()> {
    let mut stmt = conn.prepare_cached(
        "INSERT INTO kv_state (key, value, updated_at)
         VALUES (?1, ?2, ?3)
         ON CONFLICT(key) DO UPDATE SET
             value = excluded.value,
             updated_at = excluded.updated_at",
    )?;
    stmt.execute(params![key, value, u64_to_i64(updated_at)])?;
    Ok(())
}

fn temp_import_path(db_path: &Path) -> PathBuf {
    let seq = IMPORT_TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let mut name = db_path.file_name().unwrap_or_default().to_owned();
    name.push(format!(".{}.{seq}.import.tmp", std::process::id()));
    db_path.with_file_name(name)
}

fn cleanup_sidecars(path: &Path) {
    for suffix in ["-wal", "-shm", "-journal"] {
        let mut os = path.as_os_str().to_owned();
        os.push(suffix);
        let _ = fs::remove_file(PathBuf::from(os));
    }
}

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or_default()
}

fn u64_to_i64(v: u64) -> i64 {
    v.min(i64::MAX as u64) as i64
}

fn i64_to_u64(v: i64) -> u64 {
    v.max(0) as u64
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicU64;

    static TEST_DIR_SEQ: AtomicU64 = AtomicU64::new(0);

    struct TempDir {
        path: PathBuf,
    }

    impl TempDir {
        fn new(label: &str) -> Self {
            let seq = TEST_DIR_SEQ.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!("polar-sqlite-{label}-{}-{seq}", std::process::id()));
            fs::create_dir_all(&path).unwrap();
            Self { path }
        }

        fn join(&self, name: &str) -> PathBuf {
            self.path.join(name)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.path);
        }
    }

    fn sample_item(id: &str, name: &str, added_at: u64) -> LibraryItem {
        LibraryItem {
            id: id.into(),
            ty: "series".into(),
            name: name.into(),
            poster: Some(format!("https://img.example/{id}.jpg")),
            added_at,
            updated_at: 0,
        }
    }

    fn sample_progress(
        meta_id: &str,
        video_id: &str,
        season: Option<u32>,
        episode: Option<u32>,
        pos: f64,
        at: u64,
    ) -> Progress {
        Progress {
            meta_id: meta_id.into(),
            video_id: video_id.into(),
            ty: if season.is_some() { "series".into() } else { "movie".into() },
            name: format!("Title {meta_id}"),
            background: Some(format!("https://img.example/{meta_id}-bg.jpg")),
            poster: Some(format!("https://img.example/{meta_id}.jpg")),
            season,
            episode,
            episode_title: episode.map(|e| format!("Episode {e}")),
            stream: Some(polar_addon::Stream {
                name: Some("1080p".into()),
                url: Some("https://cdn.example/video.mkv".into()),
                ..polar_addon::Stream::default()
            }),
            position: pos,
            duration: 3600.0,
            updated_at: at,
        }
    }

    #[test]
    fn opens_in_wal_mode_and_records_schema_version() {
        let dir = TempDir::new("wal");
        let db_path = dir.join("nested").join("polarity.db");

        let store = SqliteStore::open(&db_path).unwrap();
        assert_eq!(store.journal_mode().unwrap().to_ascii_lowercase(), "wal");
        assert_eq!(store.schema_version().unwrap(), SCHEMA_VERSION);

        // Verify pragmas are set on the connection.
        {
            let conn = store.lock();
            let fk: i64 = conn.pragma_query_value(None, "foreign_keys", |r| r.get(0)).unwrap();
            let sync: i64 = conn.pragma_query_value(None, "synchronous", |r| r.get(0)).unwrap();
            let temp: i64 = conn.pragma_query_value(None, "temp_store", |r| r.get(0)).unwrap();
            assert_eq!(fk, 1);
            assert_eq!(sync, 1); // NORMAL = 1
            assert_eq!(temp, 2); // MEMORY = 2
        }
    }

    #[test]
    fn library_upsert_remove_readd_and_ordering() {
        let store = SqliteStore::open_in_memory().unwrap();

        let a = sample_item("tt0000001", "Alpha", 1000);
        let b = sample_item("tt0000002", "Beta", 2000);
        let c = sample_item("tt0000003", "Gamma", 2000);
        store.upsert_library(&a).unwrap();
        store.upsert_library(&b).unwrap();
        store.upsert_library(&c).unwrap();

        let list = store.list_library().unwrap();
        assert_eq!(list.iter().map(|i| i.id.as_str()).collect::<Vec<_>>(), vec!["tt0000002", "tt0000003", "tt0000001"]);

        // Upsert updates existing item in-place.
        let mut a_updated = a.clone();
        a_updated.name = "Alpha Updated".into();
        a_updated.updated_at = 3000;
        store.upsert_library(&a_updated).unwrap();
        assert_eq!(store.get_library("tt0000001").unwrap(), Some(a_updated));

        // Remove tombstones item and hides it from `list_library`.
        store.remove_library("tt0000002", 4000).unwrap();
        assert_eq!(store.get_library("tt0000002").unwrap(), None);
        assert_eq!(store.list_library().unwrap().len(), 2);
        assert_eq!(store.list_removed_library().unwrap(), vec![("tt0000002".into(), 4000)]);

        // Removing an unseen id records a tombstone directly.
        store.remove_library("tt9999999", 5000).unwrap();
        assert_eq!(store.list_removed_library().unwrap(), vec![("tt9999999".into(), 5000), ("tt0000002".into(), 4000)]);

        // Re-adding a removed item clears `deleted`.
        store.upsert_library(&b).unwrap();
        assert_eq!(store.get_library("tt0000002").unwrap(), Some(b));
        assert_eq!(store.list_removed_library().unwrap(), vec![("tt9999999".into(), 5000)]);
    }

    #[test]
    fn incremental_progress_updates_are_o1_and_lossless() {
        let store = SqliteStore::open_in_memory().unwrap();

        // Populate many episodes to verify point update touches only the target row.
        for ep in 1..=200 {
            let p = sample_progress("tt100", &format!("tt100:1:{ep}"), Some(1), Some(ep), 10.0, ep as u64 * 100);
            store.upsert_progress(&p).unwrap();
        }
        let movie = sample_progress("tt200", "tt200", None, None, 120.0, 50_000);
        store.upsert_progress(&movie).unwrap();

        // Incremental seek update on one episode.
        let mut ep42 = sample_progress("tt100", "tt100:1:42", Some(1), Some(42), 1842.5, 99_999);
        ep42.episode_title = Some("The Answer".into());
        store.upsert_progress(&ep42).unwrap();

        let fetched = store.get_progress("tt100", "tt100:1:42").unwrap().unwrap();
        assert_eq!(fetched.position, 1842.5);
        assert_eq!(fetched.updated_at, 99_999);
        assert_eq!(fetched.episode_title.as_deref(), Some("The Answer"));
        assert_eq!(fetched.stream.as_ref().and_then(|s| s.name.as_deref()), Some("1080p"));

        // Total count unchanged (200 episodes + 1 movie) and ep42 is newest.
        let all = store.list_progress().unwrap();
        assert_eq!(all.len(), 201);
        assert_eq!(all[0].video_id, "tt100:1:42");
        assert_eq!(all[1].video_id, "tt200");

        // Per-meta lookup returns only that title's episodes.
        assert_eq!(store.list_progress_for_meta("tt100").unwrap().len(), 200);
        assert_eq!(store.list_progress_for_meta("tt200").unwrap().len(), 1);

        // Delete removes only the target entry.
        assert!(store.delete_progress("tt200", "tt200").unwrap());
        assert!(!store.delete_progress("tt200", "tt200").unwrap());
        assert!(store.get_progress("tt200", "tt200").unwrap().is_none());
    }

    #[test]
    fn crash_safe_reopen_preserves_wal_writes() {
        let dir = TempDir::new("reopen");
        let db_path = dir.join("polarity.db");

        {
            let store = SqliteStore::open(&db_path).unwrap();
            store.upsert_library(&sample_item("tt777", "Durable Show", 12_345)).unwrap();
            store.upsert_progress(&sample_progress("tt777", "tt777:1:3", Some(1), Some(3), 915.25, 67_890)).unwrap();
            store.cache_put_at("meta:tt777", br#"{"title":"Durable Show"}"#, 9_999_999_999_999, 12_345).unwrap();
            store.kv_set("device.id", "dev-abc").unwrap();
            store.append_op("library", "tt777", 12_345, "dev-abc", b"payload-bytes").unwrap();
        }

        // Reopen from disk and verify every table survived intact.
        let reopened = SqliteStore::open(&db_path).unwrap();
        assert_eq!(reopened.journal_mode().unwrap().to_ascii_lowercase(), "wal");
        assert_eq!(reopened.get_library("tt777").unwrap().unwrap().name, "Durable Show");
        assert_eq!(reopened.get_progress("tt777", "tt777:1:3").unwrap().unwrap().position, 915.25);
        assert_eq!(
            reopened.cache_get_at("meta:tt777", 50_000).unwrap().as_deref(),
            Some(br#"{"title":"Durable Show"}"#.as_slice())
        );
        assert_eq!(reopened.kv_get("device.id").unwrap().as_deref(), Some("dev-abc"));
        let ops = reopened.unsynced_ops(10).unwrap();
        assert_eq!(ops.len(), 1);
        assert_eq!(ops[0].payload, b"payload-bytes");
    }

    #[test]
    fn meta_cache_respects_ttl_survives_reopen_and_prunes_expired() {
        let dir = TempDir::new("cache");
        let db_path = dir.join("cache.db");

        {
            let store = SqliteStore::open(&db_path).unwrap();
            store.cache_put_at("short", b"ephemeral", 1_500, 1_000).unwrap();
            store.cache_put_at("long", b"persistent", 5_000, 1_000).unwrap();
            // Also exercise wall-clock `cache_put` / `cache_get`.
            store.cache_put("wall-live", b"alive", 60_000).unwrap();
            store.cache_put("wall-dead", b"expired", 0).unwrap();
            assert_eq!(store.cache_get("wall-live").unwrap().as_deref(), Some(b"alive".as_slice()));
            assert_eq!(store.cache_get("wall-dead").unwrap(), None);
        }

        // Reopen to confirm persistence across restarts.
        let store = SqliteStore::open(&db_path).unwrap();
        assert_eq!(store.cache_get_at("short", 1_499).unwrap().as_deref(), Some(b"ephemeral".as_slice()));
        assert_eq!(store.cache_get_at("short", 1_500).unwrap(), None);
        assert_eq!(store.cache_get_at("long", 4_999).unwrap().as_deref(), Some(b"persistent".as_slice()));
        assert_eq!(store.cache_get_at("long", 5_000).unwrap(), None);

        // Prune everything expired at t = 2_000 (removes "short", keeps "long").
        let pruned = store.cache_prune_expired_at(2_000).unwrap();
        assert_eq!(pruned, 1);
        assert_eq!(store.cache_get_at("short", 0).unwrap(), None);
        assert_eq!(store.cache_get_at("long", 2_000).unwrap().as_deref(), Some(b"persistent".as_slice()));

        // Wall-clock prune removes "wall-dead" while keeping "wall-live".
        let wall_pruned = store.cache_prune_expired().unwrap();
        assert!(wall_pruned >= 1);
        assert_eq!(store.cache_get("wall-live").unwrap().as_deref(), Some(b"alive".as_slice()));
    }

    #[test]
    fn sync_oplog_appends_orders_and_marks_synced() {
        let store = SqliteStore::open_in_memory().unwrap();

        let s1 = store.append_op("library", "tt1", 1001, "dev-1", b"op1").unwrap();
        let s2 = store.append_op("progress", "tt1:1:1", 1002, "dev-1", b"op2").unwrap();
        let s3 = store.append_op("setting", "theme", 1003, "dev-1", b"op3").unwrap();
        assert!(s1 < s2 && s2 < s3);

        // Respects limit and ascending seq order.
        let batch = store.unsynced_ops(2).unwrap();
        assert_eq!(batch.len(), 2);
        assert_eq!(batch[0].seq, s1);
        assert_eq!(batch[0].entity, "library");
        assert_eq!(batch[0].item_key, "tt1");
        assert_eq!(batch[0].hlc_ms, 1001);
        assert_eq!(batch[0].device_id, "dev-1");
        assert_eq!(batch[0].payload, b"op1");
        assert!(!batch[0].synced);
        assert_eq!(batch[1].seq, s2);

        // Empty slice is a no-op.
        assert_eq!(store.mark_synced(&[]).unwrap(), 0);

        // Mark first two synced; re-marking is idempotent (0 newly updated).
        assert_eq!(store.mark_synced(&[s1, s2]).unwrap(), 2);
        assert_eq!(store.mark_synced(&[s1, s2]).unwrap(), 0);

        let remaining = store.unsynced_ops(10).unwrap();
        assert_eq!(remaining.len(), 1);
        assert_eq!(remaining[0].seq, s3);
    }

    #[test]
    fn kv_state_get_set_overwrite_and_delete() {
        let store = SqliteStore::open_in_memory().unwrap();
        assert_eq!(store.kv_get("missing").unwrap(), None);

        store.kv_set("cursor", "v1").unwrap();
        assert_eq!(store.kv_get("cursor").unwrap().as_deref(), Some("v1"));

        store.kv_set("cursor", "v2").unwrap();
        assert_eq!(store.kv_get("cursor").unwrap().as_deref(), Some("v2"));

        assert!(store.kv_delete("cursor").unwrap());
        assert!(!store.kv_delete("cursor").unwrap());
        assert_eq!(store.kv_get("cursor").unwrap(), None);
    }

    #[test]
    fn imports_full_polarity_json_losslessly_and_non_destructively() {
        let dir = TempDir::new("import-full");
        let json_path = dir.join("polarity.json");
        let db_path = dir.join("polarity.db");

        // Missing JSON -> no-op, no DB created.
        let skipped = import_from_json_if_needed(&json_path, &db_path).unwrap();
        assert!(!skipped.imported);
        assert!(!db_path.exists());

        // Construct a realistic multi-space `polarity.json`.
        let mut active = Space::default();
        active.library.insert("tt01".into(), sample_item("tt01", "First Show", 10_000));
        active.library.insert("tt02".into(), sample_item("tt02", "Second Show", 20_000));
        active.removed.insert("tt99".into(), 15_000);
        active.progress.insert("tt01:1:1".into(), sample_progress("tt01", "tt01:1:1", Some(1), Some(1), 612.5, 25_000));
        active.progress.insert("tt03".into(), sample_progress("tt03", "tt03", None, None, 1200.0, 30_000));
        active.links.insert(
            42,
            AnimeLink {
                canonical: "tt01".into(),
                anilist: 42,
                mal: Some(100),
                kitsu: Some(200),
                updated_at: 11_000,
                removed: false,
            },
        );
        active.pushed_at = 29_000;
        active.pulled_at = Some("cursor-xyz".into());

        let mut secondary = Space::default();
        secondary.library.insert("tt50".into(), sample_item("tt50", "Guest Show", 5_000));

        let payload = serde_json::json!({
            "version": 1,
            "activeSpace": "profile-a",
            "settings": { "theme": "polar", "watchedThreshold": 92 },
            "addons": [{ "manifestUrl": "https://addon.example/manifest.json", "disabled": false }],
            "bundledAddons": ["https://opensubtitles-v3.strem.io/manifest.json"],
            "secretsInKeychain": true,
            "spaces": {
                "profile-a": active,
                "local": secondary
            }
        });
        let raw_json = serde_json::to_vec_pretty(&payload).unwrap();
        fs::write(&json_path, &raw_json).unwrap();

        let report = import_from_json_if_needed(&json_path, &db_path).unwrap();
        assert!(report.imported);
        assert_eq!(report.library_items, 2);
        assert_eq!(report.removed_items, 1);
        assert_eq!(report.progress_entries, 2);
        assert!(report.kv_entries >= 8);

        // Source JSON must remain completely untouched.
        assert_eq!(fs::read(&json_path).unwrap(), raw_json);

        // Running again is a strict no-op because `db_path` now exists.
        let second = import_from_json_if_needed(&json_path, &db_path).unwrap();
        assert!(!second.imported);

        // Verify imported SQLite contents and WAL mode.
        let store = SqliteStore::open(&db_path).unwrap();
        assert_eq!(store.journal_mode().unwrap().to_ascii_lowercase(), "wal");
        let lib = store.list_library().unwrap();
        assert_eq!(lib.iter().map(|i| i.id.as_str()).collect::<Vec<_>>(), vec!["tt02", "tt01"]);
        assert_eq!(store.list_removed_library().unwrap(), vec![("tt99".into(), 15_000)]);

        let ep = store.get_progress("tt01", "tt01:1:1").unwrap().unwrap();
        assert_eq!(ep.position, 612.5);
        assert_eq!(ep.episode_title.as_deref(), Some("Episode 1"));
        assert_eq!(store.get_progress("tt03", "tt03").unwrap().unwrap().position, 1200.0);

        // Lossless kv_state preservation.
        assert_eq!(store.kv_get("space.active").unwrap().as_deref(), Some("profile-a"));
        assert_eq!(store.kv_get("space.pulled_at").unwrap().as_deref(), Some("cursor-xyz"));
        assert_eq!(store.kv_get("space.pushed_at").unwrap().as_deref(), Some("29000"));
        assert_eq!(store.kv_get("polarity.secrets_in_keychain").unwrap().as_deref(), Some("true"));
        let links: BTreeMap<u32, AnimeLink> =
            serde_json::from_str(&store.kv_get("space.links").unwrap().unwrap()).unwrap();
        assert_eq!(links[&42].canonical, "tt01");
        let extra_local: Space = serde_json::from_str(&store.kv_get("space.extra.local").unwrap().unwrap()).unwrap();
        assert!(extra_local.library.contains_key("tt50"));
    }

    #[test]
    fn imports_standalone_space_json_and_rejects_corrupt_json_atomically() {
        let dir = TempDir::new("import-space");

        // 1. Corrupt JSON fails without creating `db_path`.
        let bad_json = dir.join("bad.json");
        let bad_db = dir.join("bad.db");
        fs::write(&bad_json, b"{ not valid json").unwrap();
        assert!(matches!(import_from_json_if_needed(&bad_json, &bad_db), Err(SqliteError::Json(_))));
        assert!(!bad_db.exists());

        // 2. Standalone `Space` JSON imports cleanly.
        let space_json = dir.join("space.json");
        let space_db = dir.join("space.db");
        let mut space = Space::default();
        space.library.insert("tt10".into(), sample_item("tt10", "Solo Movie", 4_200));
        space.progress.insert("tt10".into(), sample_progress("tt10", "tt10", None, None, 420.0, 4_500));
        fs::write(&space_json, serde_json::to_vec(&space).unwrap()).unwrap();

        let report = import_from_json_if_needed(&space_json, &space_db).unwrap();
        assert!(report.imported);
        assert_eq!(report.library_items, 1);
        assert_eq!(report.progress_entries, 1);
        assert!(space_json.exists());

        let store = SqliteStore::open(&space_db).unwrap();
        assert_eq!(store.get_library("tt10").unwrap().unwrap().name, "Solo Movie");
        assert_eq!(store.get_progress("tt10", "tt10").unwrap().unwrap().position, 420.0);
    }

    #[test]
    fn rejects_newer_unsupported_schema_version() {
        let dir = TempDir::new("future-schema");
        let db_path = dir.join("future.db");

        {
            let store = SqliteStore::open(&db_path).unwrap();
            let conn = store.lock();
            conn.execute("INSERT INTO schema_version (version, applied_at) VALUES (99, 1)", []).unwrap();
        }

        let err = SqliteStore::open(&db_path).unwrap_err();
        assert!(matches!(err, SqliteError::UnsupportedSchemaVersion(99)));
    }

    #[test]
    fn store_is_send_sync_and_supports_concurrent_wal_readers() {
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<SqliteStore>();

        let dir = TempDir::new("wal-concurrent");
        let db_path = dir.join("concurrent.db");

        let writer = SqliteStore::open(&db_path).unwrap();
        let reader = SqliteStore::open(&db_path).unwrap();

        writer.upsert_library(&sample_item("tt555", "Live WAL Write", 77_000)).unwrap();
        assert_eq!(reader.get_library("tt555").unwrap().unwrap().name, "Live WAL Write");

        writer.upsert_progress(&sample_progress("tt555", "tt555:1:1", Some(1), Some(1), 321.0, 78_000)).unwrap();
        assert_eq!(reader.get_progress("tt555", "tt555:1:1").unwrap().unwrap().position, 321.0);
    }

    #[test]
    fn imports_legacy_top_level_fields_and_resolves_removal_precedence() {
        let dir = TempDir::new("import-legacy-mixed");
        let json_path = dir.join("polarity.json");
        let db_path = dir.join("polarity.db");

        // Pre-spaces legacy `library`/`progress` alongside an existing `spaces.local`
        // plus an item present in both `library` and `removed` (newer timestamp wins).
        let payload = serde_json::json!({
            "version": 1,
            "activeSpace": "local",
            "library": {
                "tt_legacy": sample_item("tt_legacy", "Legacy Item", 1_000)
            },
            "progress": {
                "tt_legacy": sample_progress("tt_legacy", "tt_legacy", None, None, 95.0, 1_500)
            },
            "spaces": {
                "local": {
                    "library": {
                        "tt_kept": sample_item("tt_kept", "Kept Newer", 5_000),
                        "tt_deleted": sample_item("tt_deleted", "Deleted Older", 2_000)
                    },
                    "removed": {
                        "tt_kept": 3_000,
                        "tt_deleted": 6_000
                    }
                }
            }
        });
        fs::write(&json_path, serde_json::to_vec(&payload).unwrap()).unwrap();

        let report = import_from_json_if_needed(&json_path, &db_path).unwrap();
        assert!(report.imported);
        assert_eq!(report.removed_items, 1);

        let store = SqliteStore::open(&db_path).unwrap();
        assert!(store.get_library("tt_legacy").unwrap().is_some());
        assert!(store.get_library("tt_kept").unwrap().is_some());
        assert!(store.get_library("tt_deleted").unwrap().is_none());
        assert_eq!(store.list_removed_library().unwrap(), vec![("tt_deleted".into(), 6_000)]);
        assert_eq!(store.get_progress("tt_legacy", "tt_legacy").unwrap().unwrap().position, 95.0);
    }
}
