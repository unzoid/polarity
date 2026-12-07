//! Bounded in-memory stale-while-revalidate (SWR) + ETag response cache and drop-safe async
//! singleflight coalescing for addon HTTP responses and pictures.
//!
//! Cache keys are 128-bit salted hashes of the URL so add-on tokens embedded in URLs are never
//! stored in plain text inside cache tables or debug output.

use std::collections::hash_map::DefaultHasher;
use std::collections::{BTreeMap, HashMap};
use std::future::Future;
use std::hash::{Hash, Hasher};
use std::path::PathBuf;
use std::pin::pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError, RwLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use bytes::Bytes;
use tokio::sync::Notify;

/// 128-bit opaque key derived from a URL (never retains raw URL tokens).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct CacheKey(u64, u64);

impl CacheKey {
    pub fn for_url(key: &str) -> Self {
        let mut h1 = DefaultHasher::new();
        0x9e37_79b9_7f4a_7c15u64.hash(&mut h1);
        key.hash(&mut h1);

        let mut h2 = DefaultHasher::new();
        0xbf58_476d_1ce4_e5b9u64.hash(&mut h2);
        key.len().hash(&mut h2);
        key.hash(&mut h2);

        Self(h1.finish(), h2.finish())
    }

    /// Lowercase 32-character hex representation of the salted 128-bit key (zero raw URL/token info).
    pub fn to_hex(self) -> String {
        format!("{:016x}{:016x}", self.0, self.1)
    }

    /// Distinct singleflight namespace key for `bypass_fresh` / forced-refresh requests so they
    /// never coalesce onto non-bypassing SWR flights.
    pub fn for_bypass(self) -> Self {
        Self(self.0 ^ 0x517c_c1b7_2722_0a95u64, self.1 ^ 0x94d0_49bb_1331_11ebu64)
    }
}

/// Result of looking up a URL in [`ResponseCache`] (legacy `Arc<[u8]>` view).
#[derive(Debug, Clone)]
pub enum CacheLookup {
    /// Entry is within its fresh TTL: serve immediately with zero network I/O.
    Fresh(Arc<[u8]>),
    /// Entry passed fresh TTL but is within its stale-while-revalidate window.
    Stale { bytes: Arc<[u8]>, etag: Option<String> },
    /// Entry expired past SWR, but we still retain an ETag for conditional `If-None-Match` (`304`).
    Expired { etag: Option<String> },
    /// Not present.
    Miss,
}

/// Zero-copy [`Bytes`] result of looking up a URL in [`ResponseCache`].
#[derive(Debug, Clone)]
pub enum BytesCacheLookup {
    /// Entry is within its fresh TTL: serve immediately with zero network I/O.
    Fresh(Bytes),
    /// Entry passed fresh TTL but is within its stale-while-revalidate window.
    Stale { bytes: Bytes, etag: Option<String> },
    /// Entry expired past SWR, but we still retain an ETag for conditional `If-None-Match` (`304`).
    Expired { etag: Option<String> },
    /// Not present.
    Miss,
}

/// Maximum expired body size retained solely for conditional ETag (`304`) revalidation.
/// Larger expired payloads are dropped immediately to avoid pinning the cache byte budget.
const MAX_EXPIRED_RETAIN_BYTES: usize = 256 << 10;

const DISK_MAGIC: [u8; 4] = *b"PLRC";
const DISK_VERSION: u8 = 1;
const DISK_HEADER_LEN: usize = 26;
const DISK_MAX_ETAG_LEN: usize = 512;
const DEFAULT_DISK_MAX_BYTES: usize = 32 << 20;
const DEFAULT_DISK_MAX_ENTRIES: usize = 512;
/// Upper bound on restored disk TTLs (24 hours) so corrupted files can never overflow `Instant`.
const MAX_DISK_TTL_SECS: u64 = 24 * 60 * 60;

fn unix_now_secs() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs()
}

#[derive(Default)]
struct KeyWriteSeq {
    latest: u64,
    in_flight: usize,
}

#[derive(Default)]
struct DiskSeqState {
    clear_gen: u64,
    next_seq: u64,
    keys: HashMap<CacheKey, KeyWriteSeq>,
}

struct DiskCache {
    dir: PathBuf,
    max_bytes: usize,
    max_entries: usize,
    writes: AtomicU64,
    seq: Mutex<DiskSeqState>,
    io_lock: Mutex<()>,
}

struct DiskWriteGuard<'a> {
    disk: &'a DiskCache,
    key: CacheKey,
    expected_clear: u64,
}

impl Drop for DiskWriteGuard<'_> {
    fn drop(&mut self) {
        let mut st = self.disk.seq.lock().unwrap_or_else(PoisonError::into_inner);
        if st.clear_gen != self.expected_clear {
            return;
        }
        if let Some(ks) = st.keys.get_mut(&self.key) {
            ks.in_flight = ks.in_flight.saturating_sub(1);
            if ks.in_flight == 0 {
                st.keys.remove(&self.key);
            }
        }
    }
}

struct DiskEntry {
    bytes: Bytes,
    etag: Option<String>,
    fresh_unix_s: u64,
    stale_unix_s: u64,
}

impl DiskCache {
    fn new(dir: PathBuf, max_bytes: usize, max_entries: usize) -> Self {
        let _ = std::fs::create_dir_all(&dir);
        Self {
            dir,
            max_bytes,
            max_entries: max_entries.max(1),
            writes: AtomicU64::new(0),
            seq: Mutex::new(DiskSeqState::default()),
            io_lock: Mutex::new(()),
        }
    }

    fn path_for(&self, key: CacheKey) -> PathBuf {
        self.dir.join(format!("{}.bin", key.to_hex()))
    }

    fn read(&self, key: CacheKey) -> Option<DiskEntry> {
        let path = self.path_for(key);
        let raw = std::fs::read(&path).ok()?;
        if raw.len() < DISK_HEADER_LEN || raw[0..4] != DISK_MAGIC || raw[4] != DISK_VERSION {
            let _ = std::fs::remove_file(&path);
            return None;
        }
        let fresh_unix_s = u64::from_le_bytes(raw[8..16].try_into().ok()?);
        let stale_unix_s = u64::from_le_bytes(raw[16..24].try_into().ok()?);
        let etag_len = u16::from_le_bytes(raw[24..26].try_into().ok()?) as usize;
        if etag_len > DISK_MAX_ETAG_LEN || DISK_HEADER_LEN + etag_len > raw.len() {
            let _ = std::fs::remove_file(&path);
            return None;
        }
        let etag = if etag_len == 0 {
            None
        } else {
            let Ok(s) = std::str::from_utf8(&raw[DISK_HEADER_LEN..DISK_HEADER_LEN + etag_len]) else {
                let _ = std::fs::remove_file(&path);
                return None;
            };
            Some(s.to_owned())
        };
        let body = Bytes::from(raw).slice(DISK_HEADER_LEN + etag_len..);
        Some(DiskEntry { bytes: body, etag, fresh_unix_s, stale_unix_s })
    }

    fn reserve_write(&self, key: CacheKey) -> (u64, u64) {
        let mut st = self.seq.lock().unwrap_or_else(PoisonError::into_inner);
        st.next_seq = st.next_seq.wrapping_add(1).max(1);
        let my_seq = st.next_seq;
        let expected_clear = st.clear_gen;
        let entry = st.keys.entry(key).or_default();
        entry.latest = my_seq;
        entry.in_flight = entry.in_flight.saturating_add(1);
        (expected_clear, my_seq)
    }

    #[allow(clippy::too_many_arguments)]
    fn write_sync(
        &self,
        expected_clear: u64,
        my_seq: u64,
        key: CacheKey,
        bytes: &Bytes,
        etag: Option<&str>,
        fresh_unix_s: u64,
        stale_unix_s: u64,
    ) {
        let _guard = DiskWriteGuard { disk: self, key, expected_clear };
        if bytes.is_empty() || self.max_bytes == 0 || bytes.len() > self.max_bytes / 2 {
            return;
        }
        let _io = self.io_lock.lock().unwrap_or_else(PoisonError::into_inner);
        {
            let st = self.seq.lock().unwrap_or_else(PoisonError::into_inner);
            if st.clear_gen != expected_clear || st.keys.get(&key).is_none_or(|ks| ks.latest != my_seq) {
                return;
            }
        }
        let etag_bytes = etag.map(str::as_bytes).filter(|b| b.len() <= DISK_MAX_ETAG_LEN).unwrap_or(&[]);
        let mut buf = Vec::with_capacity(DISK_HEADER_LEN + etag_bytes.len() + bytes.len());
        buf.extend_from_slice(&DISK_MAGIC);
        buf.push(DISK_VERSION);
        buf.extend_from_slice(&[0u8; 3]);
        buf.extend_from_slice(&fresh_unix_s.to_le_bytes());
        buf.extend_from_slice(&stale_unix_s.to_le_bytes());
        buf.extend_from_slice(&(etag_bytes.len() as u16).to_le_bytes());
        buf.extend_from_slice(etag_bytes);
        buf.extend_from_slice(bytes);

        let _ = std::fs::create_dir_all(&self.dir);
        let seq = self.writes.fetch_add(1, Ordering::Relaxed);
        let pid = std::process::id();
        let hex = key.to_hex();
        let tmp = self.dir.join(format!(".tmp-{hex}-{pid}-{seq}.tmp"));
        let final_path = self.dir.join(format!("{hex}.bin"));
        if std::fs::write(&tmp, &buf).is_ok() {
            if std::fs::rename(&tmp, &final_path).is_err() {
                let _ = std::fs::remove_file(&final_path);
                if std::fs::rename(&tmp, &final_path).is_err() {
                    let _ = std::fs::remove_file(&tmp);
                }
            }
        } else {
            let _ = std::fs::remove_file(&tmp);
        }

        let prune_every = if self.max_entries <= 32 { 1 } else { 32 };
        if seq.is_multiple_of(prune_every) {
            self.prune_sync();
        }
    }

    fn write_async(
        self: &Arc<Self>,
        key: CacheKey,
        bytes: Bytes,
        etag: Option<String>,
        fresh_unix_s: u64,
        stale_unix_s: u64,
    ) {
        if bytes.is_empty() || self.max_bytes == 0 || bytes.len() > self.max_bytes / 2 {
            return;
        }
        let (expected_clear, my_seq) = self.reserve_write(key);
        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            let disk = Arc::clone(self);
            handle.spawn_blocking(move || {
                disk.write_sync(expected_clear, my_seq, key, &bytes, etag.as_deref(), fresh_unix_s, stale_unix_s);
            });
        } else {
            self.write_sync(expected_clear, my_seq, key, &bytes, etag.as_deref(), fresh_unix_s, stale_unix_s);
        }
    }

    fn remove(&self, key: CacheKey) {
        let _io = self.io_lock.lock().unwrap_or_else(PoisonError::into_inner);
        {
            let mut st = self.seq.lock().unwrap_or_else(PoisonError::into_inner);
            st.next_seq = st.next_seq.wrapping_add(1).max(1);
            let rm_seq = st.next_seq;
            if let Some(ks) = st.keys.get_mut(&key) {
                ks.latest = rm_seq;
            }
        }
        let _ = std::fs::remove_file(self.path_for(key));
    }

    fn clear(&self) {
        let _io = self.io_lock.lock().unwrap_or_else(PoisonError::into_inner);
        {
            let mut st = self.seq.lock().unwrap_or_else(PoisonError::into_inner);
            st.clear_gen = st.clear_gen.wrapping_add(1);
            st.keys.clear();
        }
        if let Ok(entries) = std::fs::read_dir(&self.dir) {
            for entry in entries.flatten() {
                let p = entry.path();
                if p.extension().is_some_and(|e| e == "bin" || e == "tmp") {
                    let _ = std::fs::remove_file(p);
                }
            }
        }
    }

    fn prune_sync(&self) {
        let Ok(entries) = std::fs::read_dir(&self.dir) else { return };
        let mut files: Vec<(SystemTime, u64, PathBuf)> = Vec::new();
        let mut total_bytes: u64 = 0;
        let now = SystemTime::now();
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(meta) = entry.metadata() else { continue };
            if !meta.is_file() {
                continue;
            }
            let modified = meta.modified().unwrap_or(UNIX_EPOCH);
            if path.extension().is_some_and(|e| e == "tmp") {
                if now.duration_since(modified).unwrap_or_default() > Duration::from_secs(60) {
                    let _ = std::fs::remove_file(&path);
                }
                continue;
            }
            if !path.extension().is_some_and(|e| e == "bin") {
                continue;
            }
            let len = meta.len();
            total_bytes = total_bytes.saturating_add(len);
            files.push((modified, len, path));
        }
        if total_bytes <= self.max_bytes as u64 && files.len() <= self.max_entries {
            return;
        }
        files.sort_by_key(|(mtime, _, _)| *mtime);
        let mut count = files.len();
        for (_, len, path) in files {
            if total_bytes <= self.max_bytes as u64 && count <= self.max_entries {
                break;
            }
            if std::fs::remove_file(&path).is_ok() {
                total_bytes = total_bytes.saturating_sub(len);
                count = count.saturating_sub(1);
            }
        }
    }
}

struct CacheEntry {
    bytes: Bytes,
    etag: Option<String>,
    fresh_until: Instant,
    stale_until: Instant,
    last_access: u64,
}

struct CacheState {
    entries: HashMap<CacheKey, CacheEntry>,
    /// Monotonic `last_access` -> `CacheKey` index for `O(log N)` LRU eviction.
    lru: BTreeMap<u64, CacheKey>,
    total_bytes: usize,
    tick: u64,
}

/// Bounded byte-weight + entry-count LRU cache with SWR, ETag `304 Not Modified`, and optional
/// salted-hash disk persistence.
pub struct ResponseCache {
    max_bytes: usize,
    max_entries: usize,
    state: Mutex<CacheState>,
    disk: RwLock<Option<Arc<DiskCache>>>,
}

/// Zero-copy [`Bytes`] lookup result including remaining TTLs for L1 parsed-cache promotion.
#[derive(Debug, Clone)]
pub enum BytesCacheLookupTtl {
    Fresh { bytes: Bytes, etag: Option<String>, fresh_rem: Duration, stale_rem: Duration },
    Stale { bytes: Bytes, etag: Option<String>, stale_rem: Duration },
    Expired { etag: Option<String> },
    Miss,
}

impl ResponseCache {
    pub fn new(max_bytes: usize, max_entries: usize) -> Self {
        Self {
            max_bytes,
            max_entries: max_entries.max(1),
            state: Mutex::new(CacheState { entries: HashMap::new(), lru: BTreeMap::new(), total_bytes: 0, tick: 0 }),
            disk: RwLock::new(None),
        }
    }

    /// Enables salted-hash disk persistence under `dir` (bounded to 32 MiB / 512 entries).
    pub fn set_disk_cache(&self, dir: PathBuf) {
        self.set_disk_cache_bounded(dir, DEFAULT_DISK_MAX_BYTES, DEFAULT_DISK_MAX_ENTRIES);
    }

    /// Enables salted-hash disk persistence under `dir` with custom byte and entry bounds.
    pub fn set_disk_cache_bounded(&self, dir: PathBuf, max_bytes: usize, max_entries: usize) {
        let mut guard = self.disk.write().unwrap_or_else(PoisonError::into_inner);
        *guard = Some(Arc::new(DiskCache::new(dir, max_bytes, max_entries)));
    }

    fn disk_store(&self) -> Option<Arc<DiskCache>> {
        self.disk.read().unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// Zero-copy [`Bytes`] lookup (RAM first, falling back to salted-hash disk cache if enabled).
    pub fn lookup_bytes(&self, key: CacheKey) -> BytesCacheLookup {
        match self.lookup_bytes_with_ttls(key) {
            BytesCacheLookupTtl::Fresh { bytes, .. } => BytesCacheLookup::Fresh(bytes),
            BytesCacheLookupTtl::Stale { bytes, etag, .. } => BytesCacheLookup::Stale { bytes, etag },
            BytesCacheLookupTtl::Expired { etag } => BytesCacheLookup::Expired { etag },
            BytesCacheLookupTtl::Miss => BytesCacheLookup::Miss,
        }
    }

    /// Zero-copy [`Bytes`] lookup returning remaining fresh/stale durations for L1 cache promotion.
    pub fn lookup_bytes_with_ttls(&self, key: CacheKey) -> BytesCacheLookupTtl {
        let ram = self.lookup_ram_bytes_with_ttls(key);
        if !matches!(ram, BytesCacheLookupTtl::Miss) {
            return ram;
        }
        let Some(disk) = self.disk_store() else {
            return BytesCacheLookupTtl::Miss;
        };
        let Some(entry) = disk.read(key) else {
            return BytesCacheLookupTtl::Miss;
        };
        let now_s = unix_now_secs();
        if entry.stale_unix_s < entry.fresh_unix_s
            || entry.fresh_unix_s.saturating_sub(now_s) > MAX_DISK_TTL_SECS
            || entry.stale_unix_s.saturating_sub(now_s) > MAX_DISK_TTL_SECS.saturating_mul(2)
        {
            disk.remove(key);
            return BytesCacheLookupTtl::Miss;
        }
        if now_s < entry.fresh_unix_s {
            let fresh_rem = Duration::from_secs(entry.fresh_unix_s - now_s);
            let stale_rem = Duration::from_secs(entry.stale_unix_s.saturating_sub(entry.fresh_unix_s));
            self.put_ram_bytes(key, entry.bytes.clone(), entry.etag.clone(), fresh_rem, stale_rem);
            BytesCacheLookupTtl::Fresh { bytes: entry.bytes, etag: entry.etag, fresh_rem, stale_rem }
        } else if now_s < entry.stale_unix_s {
            let stale_rem = Duration::from_secs(entry.stale_unix_s - now_s);
            self.put_ram_bytes(key, entry.bytes.clone(), entry.etag.clone(), Duration::ZERO, stale_rem);
            BytesCacheLookupTtl::Stale { bytes: entry.bytes, etag: entry.etag, stale_rem }
        } else if entry.etag.is_some() && entry.bytes.len() <= MAX_EXPIRED_RETAIN_BYTES {
            self.put_ram_bytes(key, entry.bytes, entry.etag.clone(), Duration::ZERO, Duration::ZERO);
            BytesCacheLookupTtl::Expired { etag: entry.etag }
        } else {
            disk.remove(key);
            BytesCacheLookupTtl::Miss
        }
    }

    fn lookup_ram_bytes_with_ttls(&self, key: CacheKey) -> BytesCacheLookupTtl {
        let now = Instant::now();
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        let expired_drop = match state.entries.get(&key) {
            None => return BytesCacheLookupTtl::Miss,
            Some(entry) if now >= entry.stale_until => {
                entry.etag.is_none() || entry.bytes.len() > MAX_EXPIRED_RETAIN_BYTES
            }
            Some(_) => false,
        };
        if expired_drop {
            if let Some(old) = state.entries.remove(&key) {
                state.lru.remove(&old.last_access);
                state.total_bytes = state.total_bytes.saturating_sub(old.bytes.len());
            }
            return BytesCacheLookupTtl::Miss;
        }
        state.tick = state.tick.wrapping_add(1);
        let tick = state.tick;
        let old_access = {
            let entry = state.entries.get_mut(&key).unwrap();
            let prev = entry.last_access;
            entry.last_access = tick;
            prev
        };
        state.lru.remove(&old_access);
        state.lru.insert(tick, key);
        let entry = &state.entries[&key];
        if now < entry.fresh_until {
            let fresh_rem = entry.fresh_until.saturating_duration_since(now);
            let stale_rem = entry.stale_until.saturating_duration_since(entry.fresh_until);
            BytesCacheLookupTtl::Fresh { bytes: entry.bytes.clone(), etag: entry.etag.clone(), fresh_rem, stale_rem }
        } else if now < entry.stale_until {
            let stale_rem = entry.stale_until.saturating_duration_since(now);
            BytesCacheLookupTtl::Stale { bytes: entry.bytes.clone(), etag: entry.etag.clone(), stale_rem }
        } else {
            BytesCacheLookupTtl::Expired { etag: entry.etag.clone() }
        }
    }

    pub fn lookup(&self, key: CacheKey) -> CacheLookup {
        match self.lookup_bytes(key) {
            BytesCacheLookup::Fresh(b) => CacheLookup::Fresh(Arc::from(b.as_ref())),
            BytesCacheLookup::Stale { bytes, etag } => CacheLookup::Stale { bytes: Arc::from(bytes.as_ref()), etag },
            BytesCacheLookup::Expired { etag } => CacheLookup::Expired { etag },
            BytesCacheLookup::Miss => CacheLookup::Miss,
        }
    }

    fn put_ram_bytes(
        &self,
        key: CacheKey,
        bytes: Bytes,
        etag: Option<String>,
        fresh_ttl: Duration,
        stale_ttl: Duration,
    ) {
        if self.max_bytes == 0 || bytes.len() > self.max_bytes / 2 {
            return;
        }
        let now = Instant::now();
        let Some(fresh_until) = now.checked_add(fresh_ttl) else { return };
        let Some(stale_until) = fresh_until.checked_add(stale_ttl) else { return };
        let size = bytes.len();

        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        state.tick = state.tick.wrapping_add(1);
        let tick = state.tick;

        if let Some(old) = state.entries.remove(&key) {
            state.lru.remove(&old.last_access);
            state.total_bytes = state.total_bytes.saturating_sub(old.bytes.len());
        }

        // Evict least-recently-used entries in O(log N) until we fit within both byte and count caps.
        while (state.total_bytes + size > self.max_bytes || state.entries.len() >= self.max_entries)
            && !state.entries.is_empty()
        {
            let Some((_, victim_key)) = state.lru.pop_first() else {
                break;
            };
            if let Some(removed) = state.entries.remove(&victim_key) {
                state.total_bytes = state.total_bytes.saturating_sub(removed.bytes.len());
            }
        }

        if state.total_bytes + size <= self.max_bytes {
            state.total_bytes += size;
            state.lru.insert(tick, key);
            state.entries.insert(key, CacheEntry { bytes, etag, fresh_until, stale_until, last_access: tick });
        }
    }

    /// Inserts or updates a zero-copy [`Bytes`] entry (in RAM and asynchronously on disk if enabled).
    pub fn put_bytes(
        &self,
        key: CacheKey,
        bytes: Bytes,
        etag: Option<String>,
        fresh_ttl: Duration,
        stale_ttl: Duration,
    ) {
        self.put_bytes_with_persist(key, bytes, etag, fresh_ttl, stale_ttl, true);
    }

    /// Inserts or updates a zero-copy [`Bytes`] entry, controlling whether to also persist to disk.
    pub fn put_bytes_with_persist(
        &self,
        key: CacheKey,
        bytes: Bytes,
        etag: Option<String>,
        fresh_ttl: Duration,
        stale_ttl: Duration,
        persist_disk: bool,
    ) {
        if self.max_bytes == 0 || bytes.len() > self.max_bytes / 2 {
            return;
        }
        if persist_disk && !bytes.is_empty() && (!fresh_ttl.is_zero() || !stale_ttl.is_zero()) {
            if let Some(disk) = self.disk_store() {
                let now_s = unix_now_secs();
                let fresh_unix_s = now_s.saturating_add(fresh_ttl.as_secs());
                let stale_unix_s = fresh_unix_s.saturating_add(stale_ttl.as_secs());
                disk.write_async(key, bytes.clone(), etag.clone(), fresh_unix_s, stale_unix_s);
            }
        }
        self.put_ram_bytes(key, bytes, etag, fresh_ttl, stale_ttl);
    }

    /// Inserts or updates an entry. Oversized payloads (> 50% of cache budget) are skipped so one
    /// huge response cannot flush the entire cache.
    pub fn put(&self, key: CacheKey, bytes: Arc<[u8]>, etag: Option<String>, fresh_ttl: Duration, stale_ttl: Duration) {
        self.put_bytes(key, Bytes::from_owner(bytes), etag, fresh_ttl, stale_ttl);
    }

    /// Extends TTL on an HTTP `304 Not Modified` answer and returns the cached [`Bytes`].
    pub fn revalidate_not_modified_bytes(
        &self,
        key: CacheKey,
        new_etag: Option<String>,
        fresh_ttl: Duration,
        stale_ttl: Duration,
    ) -> Option<Bytes> {
        self.revalidate_not_modified_bytes_with_persist(key, new_etag, fresh_ttl, stale_ttl, true)
    }

    /// Extends TTL on an HTTP `304 Not Modified` answer, controlling disk persistence.
    pub fn revalidate_not_modified_bytes_with_persist(
        &self,
        key: CacheKey,
        new_etag: Option<String>,
        fresh_ttl: Duration,
        stale_ttl: Duration,
        persist_disk: bool,
    ) -> Option<Bytes> {
        let now = Instant::now();
        let fresh_until = now.checked_add(fresh_ttl)?;
        let stale_until = fresh_until.checked_add(stale_ttl)?;
        let (bytes, etag) = {
            let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
            if !state.entries.contains_key(&key) {
                return None;
            }
            state.tick = state.tick.wrapping_add(1);
            let tick = state.tick;
            let old_access = {
                let entry = state.entries.get_mut(&key)?;
                let prev = entry.last_access;
                entry.fresh_until = fresh_until;
                entry.stale_until = stale_until;
                entry.last_access = tick;
                if let Some(et) = new_etag {
                    entry.etag = Some(et);
                }
                prev
            };
            state.lru.remove(&old_access);
            state.lru.insert(tick, key);
            let entry = &state.entries[&key];
            (entry.bytes.clone(), entry.etag.clone())
        };
        if persist_disk && !bytes.is_empty() && (!fresh_ttl.is_zero() || !stale_ttl.is_zero()) {
            if let Some(disk) = self.disk_store() {
                let now_s = unix_now_secs();
                let fresh_unix_s = now_s.saturating_add(fresh_ttl.as_secs());
                let stale_unix_s = fresh_unix_s.saturating_add(stale_ttl.as_secs());
                disk.write_async(key, bytes.clone(), etag, fresh_unix_s, stale_unix_s);
            }
        }
        Some(bytes)
    }

    /// Returns the cached [`Bytes`] (if present in RAM) and removes the key from RAM + disk.
    pub fn take_and_remove_bytes(&self, key: CacheKey) -> Option<Bytes> {
        let removed = {
            let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
            state.entries.remove(&key).map(|old| {
                state.lru.remove(&old.last_access);
                state.total_bytes = state.total_bytes.saturating_sub(old.bytes.len());
                old.bytes
            })
        };
        if let Some(disk) = self.disk_store() {
            disk.remove(key);
        }
        removed
    }

    /// Extends TTL on an HTTP `304 Not Modified` answer and returns the cached bytes.
    pub fn revalidate_not_modified(
        &self,
        key: CacheKey,
        new_etag: Option<String>,
        fresh_ttl: Duration,
        stale_ttl: Duration,
    ) -> Option<Arc<[u8]>> {
        self.revalidate_not_modified_bytes(key, new_etag, fresh_ttl, stale_ttl).map(|b| Arc::from(b.as_ref()))
    }

    pub fn remove(&self, key: CacheKey) {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(old) = state.entries.remove(&key) {
            state.lru.remove(&old.last_access);
            state.total_bytes = state.total_bytes.saturating_sub(old.bytes.len());
        }
        drop(state);
        if let Some(disk) = self.disk_store() {
            disk.remove(key);
        }
    }

    pub fn clear(&self) {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        state.entries.clear();
        state.lru.clear();
        state.total_bytes = 0;
        drop(state);
        if let Some(disk) = self.disk_store() {
            disk.clear();
        }
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.state.lock().unwrap_or_else(PoisonError::into_inner).entries.len()
    }

    #[cfg(test)]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// Parsed cache control directives from HTTP `Cache-Control` or Stremio JSON hints.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CacheDirectives {
    pub no_store: bool,
    pub private: bool,
    pub max_age: Option<Duration>,
    pub stale_while_revalidate: Option<Duration>,
}

/// Parses `Cache-Control` directives (`no-store`, `no-cache`, `private`, `max-age`, `stale-while-revalidate`).
pub fn parse_cache_control(header: Option<&str>) -> CacheDirectives {
    let Some(header) = header else { return CacheDirectives::default() };
    let mut out = CacheDirectives::default();
    let mut no_cache = false;
    for raw in header.split(',') {
        let part = raw.trim();
        if part.eq_ignore_ascii_case("no-store") {
            out.no_store = true;
        } else if part.eq_ignore_ascii_case("no-cache") {
            no_cache = true;
        } else if part.eq_ignore_ascii_case("private") {
            out.private = true;
        } else if let Some((k, v)) = part.split_once('=') {
            let k = k.trim();
            let v = v.trim().trim_matches('"');
            if k.eq_ignore_ascii_case("no-cache") {
                no_cache = true;
            } else if let Ok(secs) = v.parse::<u64>() {
                if k.eq_ignore_ascii_case("max-age") || k.eq_ignore_ascii_case("s-maxage") {
                    out.max_age = Some(Duration::from_secs(secs));
                } else if k.eq_ignore_ascii_case("stale-while-revalidate") {
                    out.stale_while_revalidate = Some(Duration::from_secs(secs));
                }
            }
        }
    }
    if no_cache {
        out.max_age = Some(Duration::ZERO);
        out.stale_while_revalidate = Some(Duration::ZERO);
    }
    out
}

/// Extracts optional top-level Stremio protocol JSON cache hints (`cacheMaxAge`, `staleRevalidate`)
/// without scanning multi-megabyte payloads or false-matching inside string values/nested objects.
pub fn parse_stremio_cache_hints(bytes: &[u8]) -> CacheDirectives {
    let mut out = CacheDirectives::default();
    if bytes.len() < 16 {
        return out;
    }
    if bytes.len() <= 4096 {
        scan_top_level_hints(bytes, &mut out);
        return out;
    }
    // For large payloads (e.g. multi-MB series metadata), scan only top-level scalar fields
    // before the first nested container and after the last nested container.
    scan_head_top_level_hints(bytes, &mut out);
    scan_tail_top_level_hints(bytes, &mut out);
    out
}

fn skip_ws(bytes: &[u8], mut i: usize) -> usize {
    while i < bytes.len() && bytes[i].is_ascii_whitespace() {
        i += 1;
    }
    i
}

fn skip_json_string(bytes: &[u8], mut i: usize) -> usize {
    // Assumes `bytes[i] == b'"'`.
    i += 1;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => i += 2,
            b'"' => return i + 1,
            _ => i += 1,
        }
    }
    bytes.len()
}

fn parse_u64_at(bytes: &[u8], i: usize) -> Option<(u64, usize)> {
    let mut end = i;
    while end < bytes.len() && bytes[end].is_ascii_digit() {
        end += 1;
    }
    if end == i {
        return None;
    }
    let val = std::str::from_utf8(&bytes[i..end]).ok()?.parse::<u64>().ok()?;
    Some((val, end))
}

fn apply_hint_key(key: &[u8], bytes: &[u8], val_start: usize, out: &mut CacheDirectives) -> Option<usize> {
    if key == b"cacheMaxAge" {
        if let Some((secs, end)) = parse_u64_at(bytes, val_start) {
            out.max_age = Some(Duration::from_secs(secs));
            return Some(end);
        }
    } else if key == b"staleRevalidate" {
        if let Some((secs, end)) = parse_u64_at(bytes, val_start) {
            out.stale_while_revalidate = Some(Duration::from_secs(secs));
            return Some(end);
        }
    }
    None
}

/// Exact single-pass depth-1 JSON scanner for small responses (`<= 4 KB`).
fn scan_top_level_hints(bytes: &[u8], out: &mut CacheDirectives) {
    let mut i = skip_ws(bytes, 0);
    if i >= bytes.len() || bytes[i] != b'{' {
        return;
    }
    i += 1;
    let mut depth: usize = 1;
    let mut expect_key = true;
    while i < bytes.len() && depth > 0 {
        i = skip_ws(bytes, i);
        if i >= bytes.len() {
            break;
        }
        match bytes[i] {
            b'"' => {
                let end = skip_json_string(bytes, i);
                if depth == 1 && expect_key && end > i + 1 {
                    let key = &bytes[i + 1..end - 1];
                    let colon = skip_ws(bytes, end);
                    if colon < bytes.len() && bytes[colon] == b':' {
                        let val_start = skip_ws(bytes, colon + 1);
                        if let Some(after_val) = apply_hint_key(key, bytes, val_start, out) {
                            i = after_val;
                            expect_key = false;
                            continue;
                        }
                        i = val_start;
                        expect_key = false;
                        continue;
                    }
                }
                i = end;
            }
            b'{' | b'[' => {
                depth += 1;
                i += 1;
            }
            b'}' | b']' => {
                depth -= 1;
                i += 1;
            }
            b',' if depth == 1 => {
                expect_key = true;
                i += 1;
            }
            _ => i += 1,
        }
    }
}

/// Scans top-level scalar fields at the start of a large JSON object, stopping at the first nested container.
fn scan_head_top_level_hints(bytes: &[u8], out: &mut CacheDirectives) {
    let limit = bytes.len().min(1024);
    let mut i = skip_ws(bytes, 0);
    if i >= limit || bytes[i] != b'{' {
        return;
    }
    i += 1;
    while i < limit {
        i = skip_ws(bytes, i);
        if i >= limit || bytes[i] != b'"' {
            break;
        }
        let end = skip_json_string(bytes, i);
        if end > limit || end <= i + 1 {
            break;
        }
        let key = &bytes[i + 1..end - 1];
        let colon = skip_ws(bytes, end);
        if colon >= limit || bytes[colon] != b':' {
            break;
        }
        let val_start = skip_ws(bytes, colon + 1);
        if val_start >= limit || matches!(bytes[val_start], b'{' | b'[') {
            break;
        }
        if let Some(after) = apply_hint_key(key, bytes, val_start, out) {
            i = skip_ws(bytes, after);
        } else if bytes[val_start] == b'"' {
            i = skip_ws(bytes, skip_json_string(bytes, val_start));
        } else {
            i = val_start;
            while i < limit && !matches!(bytes[i], b',' | b'}') {
                i += 1;
            }
        }
        if i < limit && bytes[i] == b',' {
            i += 1;
        } else {
            break;
        }
    }
}

/// Scans trailing top-level scalar fields at the end of a large JSON object (after the last `]`/`}`).
fn scan_tail_top_level_hints(bytes: &[u8], out: &mut CacheDirectives) {
    let mut end = bytes.len();
    while end > 0 && bytes[end - 1].is_ascii_whitespace() {
        end -= 1;
    }
    if end == 0 || bytes[end - 1] != b'}' {
        return;
    }
    let body_end = end - 1;
    let start = body_end.saturating_sub(512);
    // Find the last closing container (`]` or `}`) in the tail window; anything after it up to the
    // final `}` is guaranteed to be top-level scalar fields (outside all nested arrays/objects).
    let mut scan_from = start;
    for pos in (start..body_end).rev() {
        if bytes[pos] == b']' || bytes[pos] == b'}' {
            scan_from = pos + 1;
            break;
        }
    }
    let mut i = scan_from;
    while i < body_end {
        i = skip_ws(bytes, i);
        if i < body_end && bytes[i] == b',' {
            i += 1;
            i = skip_ws(bytes, i);
        }
        if i >= body_end || bytes[i] != b'"' {
            break;
        }
        let key_end = skip_json_string(bytes, i);
        if key_end > body_end || key_end <= i + 1 {
            break;
        }
        let key = &bytes[i + 1..key_end - 1];
        let colon = skip_ws(bytes, key_end);
        if colon >= body_end || bytes[colon] != b':' {
            break;
        }
        let val_start = skip_ws(bytes, colon + 1);
        if let Some(after) = apply_hint_key(key, bytes, val_start, out) {
            i = after;
        } else if val_start < body_end && bytes[val_start] == b'"' {
            i = skip_json_string(bytes, val_start);
        } else {
            i = val_start;
            while i < body_end && bytes[i] != b',' {
                i += 1;
            }
        }
    }
}

/// Resolves effective `(fresh_ttl, stale_ttl)` honoring HTTP `Cache-Control` and Stremio JSON
/// directives while clamping to resource bounds. Returns `None` if `no-store` is set.
pub fn resolve_ttls(
    default_fresh: Duration,
    default_stale: Duration,
    max_fresh: Duration,
    max_stale: Duration,
    http_cc: CacheDirectives,
    json_hints: CacheDirectives,
) -> Option<(Duration, Duration)> {
    if http_cc.no_store {
        return None;
    }
    let fresh = http_cc.max_age.or(json_hints.max_age).unwrap_or(default_fresh).min(max_fresh);
    let stale =
        http_cc.stale_while_revalidate.or(json_hints.stale_while_revalidate).unwrap_or(default_stale).min(max_stale);
    if fresh.is_zero() && stale.is_zero() {
        return None;
    }
    Some((fresh, stale))
}

// --- Drop-safe async Singleflight -----------------------------------------

enum FlightState<V> {
    Running,
    Cancelled,
    Done(Result<V, String>),
}

struct Flight<V> {
    notify: Notify,
    state: Mutex<FlightState<V>>,
}

/// Coalesces concurrent identical async requests into one network flight.
///
/// If the leader task is dropped/cancelled mid-flight, its `Drop` guard records
/// `FlightState::Cancelled` under the lock, cleans up the slot (checked via `Arc::ptr_eq`), and
/// wakes waiters so they transparently retry instead of hanging — even if cancellation raced with
/// a waiter registering its `Notified` handle.
pub struct Singleflight<V> {
    flights: Arc<Mutex<HashMap<CacheKey, Arc<Flight<V>>>>>,
}

impl<V> Default for Singleflight<V> {
    fn default() -> Self {
        Self::new()
    }
}

impl<V> Singleflight<V> {
    pub fn new() -> Self {
        Self { flights: Arc::new(Mutex::new(HashMap::new())) }
    }
}

struct FlightGuard<V> {
    key: CacheKey,
    flight: Arc<Flight<V>>,
    flights: Arc<Mutex<HashMap<CacheKey, Arc<Flight<V>>>>>,
    completed: bool,
}

impl<V> Drop for FlightGuard<V> {
    fn drop(&mut self) {
        if !self.completed {
            {
                let mut state = self.flight.state.lock().unwrap_or_else(PoisonError::into_inner);
                if matches!(*state, FlightState::Running) {
                    *state = FlightState::Cancelled;
                }
            }
            {
                let mut map = self.flights.lock().unwrap_or_else(PoisonError::into_inner);
                if map.get(&self.key).is_some_and(|f| Arc::ptr_eq(f, &self.flight)) {
                    map.remove(&self.key);
                }
            }
            self.flight.notify.notify_waiters();
        }
    }
}

enum Role<V> {
    Wait(Arc<Flight<V>>),
    Lead(Arc<Flight<V>>),
}

impl<V: Clone> Singleflight<V> {
    /// Runs `work` once for `key`, sharing the outcome with concurrent callers for the same `key`.
    /// On error, callers receive `Err(E)` (leader gets the original `E`; waiters get mapped via `from_err`).
    pub async fn run<E, F, Fut>(&self, key: CacheKey, mut work: F, from_err: impl Fn(String) -> E) -> Result<V, E>
    where
        F: FnMut() -> Fut,
        Fut: Future<Output = Result<V, E>>,
        E: ToString,
    {
        loop {
            let role = {
                let mut map = self.flights.lock().unwrap_or_else(PoisonError::into_inner);
                if let Some(existing) = map.get(&key) {
                    Role::Wait(Arc::clone(existing))
                } else {
                    let flight = Arc::new(Flight { notify: Notify::new(), state: Mutex::new(FlightState::Running) });
                    map.insert(key, Arc::clone(&flight));
                    Role::Lead(flight)
                }
            };

            match role {
                Role::Wait(existing) => {
                    // Pin and `.enable()` the waiter BEFORE checking `state` so a wakeup sent
                    // between checking `state` and `.await` can never be lost, and if the leader
                    // already cancelled before `.enable()`, `FlightState::Cancelled` is observed.
                    let mut notified = pin!(existing.notify.notified());
                    notified.as_mut().enable();
                    {
                        let guard = existing.state.lock().unwrap_or_else(PoisonError::into_inner);
                        match &*guard {
                            FlightState::Done(Ok(v)) => return Ok(v.clone()),
                            FlightState::Done(Err(msg)) => return Err(from_err(msg.clone())),
                            FlightState::Cancelled => continue,
                            FlightState::Running => {}
                        }
                    }
                    notified.await;
                    let guard = existing.state.lock().unwrap_or_else(PoisonError::into_inner);
                    match &*guard {
                        FlightState::Done(Ok(v)) => return Ok(v.clone()),
                        FlightState::Done(Err(msg)) => return Err(from_err(msg.clone())),
                        FlightState::Cancelled | FlightState::Running => continue,
                    }
                }
                Role::Lead(flight) => {
                    let mut guard = FlightGuard {
                        key,
                        flight: Arc::clone(&flight),
                        flights: Arc::clone(&self.flights),
                        completed: false,
                    };

                    let res = work().await;
                    {
                        let mut st = flight.state.lock().unwrap_or_else(PoisonError::into_inner);
                        *st = FlightState::Done(match &res {
                            Ok(v) => Ok(v.clone()),
                            Err(e) => Err(e.to_string()),
                        });
                    }
                    {
                        let mut map = self.flights.lock().unwrap_or_else(PoisonError::into_inner);
                        if map.get(&key).is_some_and(|f| Arc::ptr_eq(f, &flight)) {
                            map.remove(&key);
                        }
                    }
                    guard.completed = true;
                    flight.notify.notify_waiters();
                    return res;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn cache_fresh_stale_304_and_eviction() {
        let cache = ResponseCache::new(64, 4);
        let k1 = CacheKey::for_url("https://addon.example.com/1");
        let k2 = CacheKey::for_url("https://addon.example.com/2");
        let k3 = CacheKey::for_url("https://addon.example.com/3");

        cache.put(
            k1,
            Arc::from(&b"0123456789abcdef01234567"[..]),
            Some("\"v1\"".into()),
            Duration::from_secs(60),
            Duration::from_secs(60),
        );
        assert!(matches!(cache.lookup(k1), CacheLookup::Fresh(b) if b.len() == 24));

        // Put two more 24-byte items -> exceeds 64 bytes -> oldest evicted.
        cache.put(
            k2,
            Arc::from(&b"0123456789abcdef01234567"[..]),
            None,
            Duration::from_secs(60),
            Duration::from_secs(60),
        );
        // Touch k1 so k2 is now the oldest.
        let _ = cache.lookup(k1);
        cache.put(
            k3,
            Arc::from(&b"0123456789abcdef01234567"[..]),
            None,
            Duration::from_secs(60),
            Duration::from_secs(60),
        );
        assert!(matches!(cache.lookup(k2), CacheLookup::Miss));
        assert!(matches!(cache.lookup(k1), CacheLookup::Fresh(_)));
        assert!(matches!(cache.lookup(k3), CacheLookup::Fresh(_)));

        // Revalidate 304 extends TTL.
        let bytes =
            cache.revalidate_not_modified(k1, Some("\"v2\"".into()), Duration::from_secs(120), Duration::from_secs(60));
        assert_eq!(bytes.unwrap().len(), 24);
    }

    #[test]
    fn parses_cache_control_and_stremio_hints() {
        let cc = parse_cache_control(Some("public, max-age=120, stale-while-revalidate=600"));
        assert!(!cc.no_store);
        assert_eq!(cc.max_age, Some(Duration::from_secs(120)));
        assert_eq!(cc.stale_while_revalidate, Some(Duration::from_secs(600)));

        let ns = parse_cache_control(Some("no-store, max-age=60"));
        assert!(ns.no_store);
        assert!(resolve_ttls(
            Duration::from_secs(60),
            Duration::from_secs(60),
            Duration::from_secs(300),
            Duration::from_secs(300),
            ns,
            CacheDirectives::default()
        )
        .is_none());

        let hints = parse_stremio_cache_hints(br#"{"streams":[],"cacheMaxAge":90,"staleRevalidate":300}"#);
        assert_eq!(hints.max_age, Some(Duration::from_secs(90)));
        assert_eq!(hints.stale_while_revalidate, Some(Duration::from_secs(300)));

        // Must never false-match cacheMaxAge mentioned inside nested episode/stream description strings.
        let nested = br#"{"streams":[{"description":"mentions \"cacheMaxAge\": 99999 inside text"}]}"#;
        assert_eq!(parse_stremio_cache_hints(nested), CacheDirectives::default());

        // Large payload (> 4 KB) finds trailing and leading top-level hints without false positives.
        let filler = "x".repeat(5000);
        let large_tail = format!(r#"{{"meta":{{"overview":"{filler}"}},"cacheMaxAge":180,"staleRevalidate":600}}"#);
        let tail_hints = parse_stremio_cache_hints(large_tail.as_bytes());
        assert_eq!(tail_hints.max_age, Some(Duration::from_secs(180)));
        assert_eq!(tail_hints.stale_while_revalidate, Some(Duration::from_secs(600)));

        let large_head = format!(r#"{{"cacheMaxAge":240,"meta":{{"overview":"{filler}"}}}}"#);
        assert_eq!(parse_stremio_cache_hints(large_head.as_bytes()).max_age, Some(Duration::from_secs(240)));
    }

    #[test]
    fn expired_huge_entries_are_dropped_instead_of_pinning_ram() {
        let cache = ResponseCache::new(4 << 20, 16);
        let k = CacheKey::for_url("https://addon.example.invalid/huge");
        cache.put(k, Arc::from(vec![b'a'; 300 << 10]), Some("\"v1\"".into()), Duration::ZERO, Duration::ZERO);
        assert!(matches!(cache.lookup(k), CacheLookup::Miss));
        assert_eq!(cache.len(), 0);
    }

    #[test]
    fn singleflight_coalesces_concurrent_callers_and_recovers_from_cancel() {
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        rt.block_on(async {
            let sf: Arc<Singleflight<u32>> = Arc::new(Singleflight::new());
            let hits = Arc::new(AtomicUsize::new(0));
            let key = CacheKey::for_url("https://addon.example.com/meta");

            let mut handles = Vec::new();
            for _ in 0..8 {
                let sf = Arc::clone(&sf);
                let hits = Arc::clone(&hits);
                handles.push(tokio::spawn(async move {
                    sf.run(
                        key,
                        || {
                            let hits = Arc::clone(&hits);
                            async move {
                                hits.fetch_add(1, Ordering::SeqCst);
                                tokio::time::sleep(Duration::from_millis(30)).await;
                                Ok::<u32, String>(42)
                            }
                        },
                        |e| e,
                    )
                    .await
                }));
            }
            for h in handles {
                assert_eq!(h.await.unwrap().unwrap(), 42);
            }
            assert_eq!(hits.load(Ordering::SeqCst), 1, "8 concurrent callers must share 1 flight");

            // Cancellation recovery: if leader is dropped mid-flight, waiter wakes and completes.
            let key2 = CacheKey::for_url("https://addon.example.com/cancel");
            let started = Arc::new(Notify::new());
            let sf_l = Arc::clone(&sf);
            let st_l = Arc::clone(&started);
            let leader = tokio::spawn(async move {
                sf_l.run(
                    key2,
                    || {
                        let st_l = Arc::clone(&st_l);
                        async move {
                            st_l.notify_one();
                            tokio::time::sleep(Duration::from_secs(10)).await;
                            Ok::<u32, String>(1)
                        }
                    },
                    |e| e,
                )
                .await
            });
            started.notified().await;
            let sf_w = Arc::clone(&sf);
            let waiter = tokio::spawn(async move { sf_w.run(key2, || async { Ok::<u32, String>(99) }, |e| e).await });
            tokio::time::sleep(Duration::from_millis(10)).await;
            leader.abort();
            let _ = leader.await;
            let got = tokio::time::timeout(Duration::from_secs(2), waiter).await.unwrap().unwrap().unwrap();
            assert_eq!(got, 99);
        });
    }

    #[test]
    fn singleflight_cancel_before_waiter_enables_notified_never_deadlocks() {
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        rt.block_on(async {
            let sf: Arc<Singleflight<u32>> = Arc::new(Singleflight::new());
            for iter in 0..64u32 {
                let key = CacheKey::for_url(&format!("https://addon.example.invalid/race/{iter}"));
                let sf_l = Arc::clone(&sf);
                let leader = tokio::spawn(async move {
                    sf_l.run(
                        key,
                        || async {
                            tokio::time::sleep(Duration::from_secs(10)).await;
                            Ok::<u32, String>(1)
                        },
                        |e| e,
                    )
                    .await
                });
                // Yield once so leader registers in `flights`, then launch waiter and abort leader concurrently.
                tokio::task::yield_now().await;
                let sf_w = Arc::clone(&sf);
                let waiter =
                    tokio::spawn(async move { sf_w.run(key, || async { Ok::<u32, String>(iter) }, |e| e).await });
                leader.abort();
                let _ = leader.await;
                let got = tokio::time::timeout(Duration::from_secs(1), waiter)
                    .await
                    .expect("waiter must never deadlock on cancelled leader")
                    .unwrap()
                    .unwrap();
                assert_eq!(got, iter);
            }
        });
    }

    #[test]
    fn disk_swr_cache_roundtrip_salted_filenames_and_eviction() {
        let dir = std::env::temp_dir().join(format!(
            "polar-addon-disk-cache-test-{}-{}",
            std::process::id(),
            unix_now_secs()
        ));
        let _ = std::fs::remove_dir_all(&dir);

        let secret_url = "https://addon.example.invalid/secret-token-xyz/stream/movie/tt0000001.json";
        let key = CacheKey::for_url(secret_url);
        let payload = Bytes::from_static(br#"{"streams":[{"url":"https://cdn.example.invalid/a.mkv"}]}"#);

        // Writer instance persists fresh + SWR entry to disk.
        {
            let cache = ResponseCache::new(1 << 20, 32);
            cache.set_disk_cache_bounded(dir.clone(), 1 << 20, 8);
            cache.put_bytes(
                key,
                payload.clone(),
                Some("\"etag-1\"".into()),
                Duration::from_secs(60),
                Duration::from_secs(300),
            );
        }

        // Verify disk filenames & contents contain ZERO raw URLs or secret tokens.
        let entries: Vec<_> = std::fs::read_dir(&dir).unwrap().flatten().collect();
        assert_eq!(entries.len(), 1);
        let fname = entries[0].file_name().to_string_lossy().to_string();
        assert_eq!(fname, format!("{}.bin", key.to_hex()));
        assert!(!fname.contains("secret-token-xyz") && !fname.contains("example.invalid"));
        let raw_disk = std::fs::read(entries[0].path()).unwrap();
        assert!(!String::from_utf8_lossy(&raw_disk).contains("secret-token-xyz"));

        // Fresh cold-start ResponseCache (empty RAM) serves Fresh directly from disk!
        let cold = ResponseCache::new(1 << 20, 32);
        cold.set_disk_cache_bounded(dir.clone(), 1 << 20, 8);
        match cold.lookup_bytes(key) {
            BytesCacheLookup::Fresh(b) => assert_eq!(b, payload),
            other => panic!("expected Fresh from disk, got {other:?}"),
        }

        // Stale entry (fresh=0s, stale=120s) restores as Stale with ETag on cold restart.
        let stale_key = CacheKey::for_url("https://addon.example.invalid/stale-entry");
        cold.put_bytes(stale_key, payload.clone(), Some("\"v2\"".into()), Duration::ZERO, Duration::from_secs(120));
        let cold2 = ResponseCache::new(1 << 20, 32);
        cold2.set_disk_cache_bounded(dir.clone(), 1 << 20, 8);
        match cold2.lookup_bytes(stale_key) {
            BytesCacheLookup::Stale { bytes, etag } => {
                assert_eq!(bytes, payload);
                assert_eq!(etag.as_deref(), Some("\"v2\""));
            }
            other => panic!("expected Stale from disk, got {other:?}"),
        }

        // clear() wipes disk files too.
        cold2.clear();
        assert_eq!(std::fs::read_dir(&dir).unwrap().flatten().count(), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn parse_cache_control_honors_no_cache() {
        let cc = parse_cache_control(Some("no-cache"));
        assert_eq!(cc.max_age, Some(Duration::ZERO));
        assert_eq!(cc.stale_while_revalidate, Some(Duration::ZERO));
        assert!(!cc.no_store);
        assert_eq!(
            resolve_ttls(
                Duration::from_secs(60),
                Duration::from_secs(300),
                Duration::from_secs(600),
                Duration::from_secs(600),
                cc,
                CacheDirectives::default(),
            ),
            None
        );

        let cc_combo = parse_cache_control(Some("no-cache, max-age=600, stale-while-revalidate=120"));
        assert_eq!(cc_combo.max_age, Some(Duration::ZERO));
        assert_eq!(cc_combo.stale_while_revalidate, Some(Duration::ZERO));
    }

    #[test]
    fn disk_cache_per_key_seq_prevents_stale_overwrite_and_unrelated_remove_drop() {
        let dir =
            std::env::temp_dir().join(format!("polar-addon-disk-seq-test-{}-{}", std::process::id(), unix_now_secs()));
        let _ = std::fs::remove_dir_all(&dir);
        let disk = Arc::new(DiskCache::new(dir.clone(), 1 << 20, 32));
        let k1 = CacheKey::for_url("https://addon.example.invalid/k1");
        let k2 = CacheKey::for_url("https://addon.example.invalid/k2");
        let now = unix_now_secs();

        // 1. Out-of-order concurrent writes for the same key: newer (v2) lands first, stale (v1) must be skipped.
        let (cg1, s1) = disk.reserve_write(k1);
        let (cg2, s2) = disk.reserve_write(k1);
        disk.write_sync(cg2, s2, k1, &Bytes::from_static(b"newer-v2"), None, now + 60, now + 120);
        disk.write_sync(cg1, s1, k1, &Bytes::from_static(b"stale-v1"), None, now + 60, now + 120);
        assert_eq!(disk.read(k1).unwrap().bytes.as_ref(), b"newer-v2");

        // 2. Single-key remove(k2) must NOT drop an in-flight write for unrelated key k1.
        let (cg_k1, s_k1) = disk.reserve_write(k1);
        disk.remove(k2);
        disk.write_sync(cg_k1, s_k1, k1, &Bytes::from_static(b"after-k2-remove"), None, now + 60, now + 120);
        assert_eq!(disk.read(k1).unwrap().bytes.as_ref(), b"after-k2-remove");

        // 3. Single-key remove(k1) MUST cancel an in-flight write for k1 itself.
        let (cg_rm, s_rm) = disk.reserve_write(k1);
        disk.remove(k1);
        disk.write_sync(cg_rm, s_rm, k1, &Bytes::from_static(b"zombie-after-remove"), None, now + 60, now + 120);
        assert!(disk.read(k1).is_none());

        // 4. All in-flight tracking entries cleaned up.
        assert!(disk.seq.lock().unwrap().keys.is_empty());

        let _ = std::fs::remove_dir_all(&dir);
    }
}
