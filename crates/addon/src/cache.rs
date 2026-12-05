//! Bounded in-memory stale-while-revalidate (SWR) + ETag response cache and drop-safe async
//! singleflight coalescing for addon HTTP responses and pictures.
//!
//! Cache keys are 128-bit salted hashes of the URL so add-on tokens embedded in URLs are never
//! stored in plain text inside cache tables or debug output.

use std::collections::hash_map::DefaultHasher;
use std::collections::{BTreeMap, HashMap};
use std::future::Future;
use std::hash::{Hash, Hasher};
use std::pin::pin;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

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
}

/// Result of looking up a URL in [`ResponseCache`].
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

/// Maximum expired body size retained solely for conditional ETag (`304`) revalidation.
/// Larger expired payloads are dropped immediately to avoid pinning the cache byte budget.
const MAX_EXPIRED_RETAIN_BYTES: usize = 256 << 10;

struct CacheEntry {
    bytes: Arc<[u8]>,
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

/// Bounded byte-weight + entry-count LRU cache with SWR and ETag `304 Not Modified` support.
pub struct ResponseCache {
    max_bytes: usize,
    max_entries: usize,
    state: Mutex<CacheState>,
}

impl ResponseCache {
    pub fn new(max_bytes: usize, max_entries: usize) -> Self {
        Self {
            max_bytes,
            max_entries: max_entries.max(1),
            state: Mutex::new(CacheState { entries: HashMap::new(), lru: BTreeMap::new(), total_bytes: 0, tick: 0 }),
        }
    }

    pub fn lookup(&self, key: CacheKey) -> CacheLookup {
        let now = Instant::now();
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        let expired_drop = match state.entries.get(&key) {
            None => return CacheLookup::Miss,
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
            return CacheLookup::Miss;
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
            CacheLookup::Fresh(Arc::clone(&entry.bytes))
        } else if now < entry.stale_until {
            CacheLookup::Stale { bytes: Arc::clone(&entry.bytes), etag: entry.etag.clone() }
        } else {
            CacheLookup::Expired { etag: entry.etag.clone() }
        }
    }

    /// Inserts or updates an entry. Oversized payloads (> 50% of cache budget) are skipped so one
    /// huge response cannot flush the entire cache.
    pub fn put(&self, key: CacheKey, bytes: Arc<[u8]>, etag: Option<String>, fresh_ttl: Duration, stale_ttl: Duration) {
        if self.max_bytes == 0 || bytes.len() > self.max_bytes / 2 {
            return;
        }
        let now = Instant::now();
        let fresh_until = now + fresh_ttl;
        let stale_until = fresh_until + stale_ttl;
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

    /// Extends TTL on an HTTP `304 Not Modified` answer and returns the cached bytes.
    pub fn revalidate_not_modified(
        &self,
        key: CacheKey,
        new_etag: Option<String>,
        fresh_ttl: Duration,
        stale_ttl: Duration,
    ) -> Option<Arc<[u8]>> {
        let now = Instant::now();
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        if !state.entries.contains_key(&key) {
            return None;
        }
        state.tick = state.tick.wrapping_add(1);
        let tick = state.tick;
        let old_access = {
            let entry = state.entries.get_mut(&key)?;
            let prev = entry.last_access;
            entry.fresh_until = now + fresh_ttl;
            entry.stale_until = entry.fresh_until + stale_ttl;
            entry.last_access = tick;
            if let Some(et) = new_etag {
                entry.etag = Some(et);
            }
            prev
        };
        state.lru.remove(&old_access);
        state.lru.insert(tick, key);
        Some(Arc::clone(&state.entries[&key].bytes))
    }

    pub fn remove(&self, key: CacheKey) {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(old) = state.entries.remove(&key) {
            state.lru.remove(&old.last_access);
            state.total_bytes = state.total_bytes.saturating_sub(old.bytes.len());
        }
    }

    pub fn clear(&self) {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        state.entries.clear();
        state.lru.clear();
        state.total_bytes = 0;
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
    pub max_age: Option<Duration>,
    pub stale_while_revalidate: Option<Duration>,
}

/// Parses `Cache-Control` directives (`no-store`, `max-age`, `stale-while-revalidate`).
pub fn parse_cache_control(header: Option<&str>) -> CacheDirectives {
    let Some(header) = header else { return CacheDirectives::default() };
    let mut out = CacheDirectives::default();
    for raw in header.split(',') {
        let part = raw.trim();
        if part.eq_ignore_ascii_case("no-store") {
            out.no_store = true;
        } else if let Some((k, v)) = part.split_once('=') {
            let k = k.trim();
            let v = v.trim().trim_matches('"');
            if let Ok(secs) = v.parse::<u64>() {
                if k.eq_ignore_ascii_case("max-age") || k.eq_ignore_ascii_case("s-maxage") {
                    out.max_age = Some(Duration::from_secs(secs));
                } else if k.eq_ignore_ascii_case("stale-while-revalidate") {
                    out.stale_while_revalidate = Some(Duration::from_secs(secs));
                }
            }
        }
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

struct Flight<V> {
    notify: Notify,
    outcome: Mutex<Option<Result<V, String>>>,
}

/// Coalesces concurrent identical async requests into one network flight.
///
/// If the leader task is dropped/cancelled mid-flight, its `Drop` guard cleans up the slot
/// (checked via `Arc::ptr_eq`) and wakes waiters so they transparently retry instead of hanging.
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
            let mut map = self.flights.lock().unwrap_or_else(PoisonError::into_inner);
            if map.get(&self.key).is_some_and(|f| Arc::ptr_eq(f, &self.flight)) {
                map.remove(&self.key);
            }
            drop(map);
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
                    let flight = Arc::new(Flight { notify: Notify::new(), outcome: Mutex::new(None) });
                    map.insert(key, Arc::clone(&flight));
                    Role::Lead(flight)
                }
            };

            match role {
                Role::Wait(existing) => {
                    // Pin and `.enable()` the waiter BEFORE checking `outcome` so a wakeup sent
                    // between checking `outcome` and `.await` can never be lost.
                    let mut notified = pin!(existing.notify.notified());
                    notified.as_mut().enable();
                    {
                        let guard = existing.outcome.lock().unwrap_or_else(PoisonError::into_inner);
                        if let Some(res) = guard.as_ref() {
                            return match res {
                                Ok(v) => Ok(v.clone()),
                                Err(msg) => Err(from_err(msg.clone())),
                            };
                        }
                    }
                    notified.await;
                    let guard = existing.outcome.lock().unwrap_or_else(PoisonError::into_inner);
                    if let Some(res) = guard.as_ref() {
                        return match res {
                            Ok(v) => Ok(v.clone()),
                            Err(msg) => Err(from_err(msg.clone())),
                        };
                    }
                    // Leader was cancelled before setting an outcome: loop to elect a new leader.
                    continue;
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
                        let mut out = flight.outcome.lock().unwrap_or_else(PoisonError::into_inner);
                        *out = Some(match &res {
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
}
