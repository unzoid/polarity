//! Bounded in-memory stale-while-revalidate (SWR) + ETag response cache and drop-safe async
//! singleflight coalescing for addon HTTP responses and pictures.
//!
//! Cache keys are 128-bit salted hashes of the URL so add-on tokens embedded in URLs are never
//! stored in plain text inside cache tables or debug output.

use std::collections::hash_map::DefaultHasher;
use std::collections::HashMap;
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

struct CacheEntry {
    bytes: Arc<[u8]>,
    etag: Option<String>,
    fresh_until: Instant,
    stale_until: Instant,
    last_access: u64,
}

struct CacheState {
    entries: HashMap<CacheKey, CacheEntry>,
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
            state: Mutex::new(CacheState { entries: HashMap::new(), total_bytes: 0, tick: 0 }),
        }
    }

    pub fn lookup(&self, key: CacheKey) -> CacheLookup {
        let now = Instant::now();
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        state.tick = state.tick.wrapping_add(1);
        let tick = state.tick;
        let Some(entry) = state.entries.get_mut(&key) else {
            return CacheLookup::Miss;
        };
        entry.last_access = tick;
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
            state.total_bytes = state.total_bytes.saturating_sub(old.bytes.len());
        }

        // Evict least-recently-used entries until we fit within both byte and count caps.
        while (state.total_bytes + size > self.max_bytes || state.entries.len() >= self.max_entries)
            && !state.entries.is_empty()
        {
            let Some((&victim_key, _)) = state.entries.iter().min_by_key(|(_, e)| e.last_access) else {
                break;
            };
            if let Some(removed) = state.entries.remove(&victim_key) {
                state.total_bytes = state.total_bytes.saturating_sub(removed.bytes.len());
            }
        }

        if state.total_bytes + size <= self.max_bytes {
            state.total_bytes += size;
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
        state.tick = state.tick.wrapping_add(1);
        let tick = state.tick;
        let entry = state.entries.get_mut(&key)?;
        entry.fresh_until = now + fresh_ttl;
        entry.stale_until = entry.fresh_until + stale_ttl;
        entry.last_access = tick;
        if let Some(et) = new_etag {
            entry.etag = Some(et);
        }
        Some(Arc::clone(&entry.bytes))
    }

    pub fn remove(&self, key: CacheKey) {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(old) = state.entries.remove(&key) {
            state.total_bytes = state.total_bytes.saturating_sub(old.bytes.len());
        }
    }

    pub fn clear(&self) {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        state.entries.clear();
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

/// Extracts optional Stremio protocol JSON cache hints (`cacheMaxAge`, `staleRevalidate`)
/// without running a full second JSON parse.
pub fn parse_stremio_cache_hints(bytes: &[u8]) -> CacheDirectives {
    let mut out = CacheDirectives::default();
    if bytes.len() < 16 {
        return out;
    }
    if let Some(secs) = find_json_u64_field(bytes, b"\"cacheMaxAge\"") {
        out.max_age = Some(Duration::from_secs(secs));
    }
    if let Some(secs) = find_json_u64_field(bytes, b"\"staleRevalidate\"") {
        out.stale_while_revalidate = Some(Duration::from_secs(secs));
    }
    out
}

fn find_json_u64_field(bytes: &[u8], key: &[u8]) -> Option<u64> {
    let pos = bytes.windows(key.len()).position(|w| w == key)?;
    let mut i = pos + key.len();
    while i < bytes.len() && bytes[i].is_ascii_whitespace() {
        i += 1;
    }
    if i >= bytes.len() || bytes[i] != b':' {
        return None;
    }
    i += 1;
    while i < bytes.len() && bytes[i].is_ascii_whitespace() {
        i += 1;
    }
    let start = i;
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        i += 1;
    }
    if i == start {
        return None;
    }
    std::str::from_utf8(&bytes[start..i]).ok()?.parse::<u64>().ok()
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
