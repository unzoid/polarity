use std::borrow::Borrow;
use std::collections::HashMap;
use std::future::Future;
use std::hash::Hash;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError, RwLock, Weak};
use std::time::{Duration, Instant};

use tokio::sync::OnceCell;

/// Retry window when a Data Canary guard keeps a Last-Known-Good (LKG) entry instead of
/// overwriting it with a suspicious empty/degraded upstream payload.
const LKG_RETRY_TTL: Duration = Duration::from_secs(5 * 60);

/// Number of random slots sampled during O(1) approximate-LRU eviction (Redis-style sampled LRU).
const EVICT_SAMPLES: usize = 16;

struct Slot<K, V> {
    key: K,
    value: V,
    expires_at: Instant,
    last_used: AtomicU64,
}

struct Inner<K, V> {
    index: HashMap<K, usize>,
    slots: Vec<Slot<K, V>>,
}

/// Outcome of a freshness-aware cache lookup (for Stale-While-Revalidate + LKG fallback).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CacheHit<V> {
    /// Entry exists and is within its TTL.
    Fresh(V),
    /// Entry exists but has expired (usable for SWR or LKG error fallback).
    Stale(V),
    /// No entry present.
    Miss,
}

/// TTL cache with:
/// - ±15% jitter (avoids synchronized expiry bursts),
/// - per-entry TTLs (volatility-matched expiration & negative caching),
/// - Last-Known-Good (LKG) Data Canary guards + stale-while-revalidate support,
/// - O(1) sampled-LRU eviction (never scans all entries under write lock),
/// - `Borrow<Q>` lookups (zero key allocation on hit),
/// - `RwLock`-backed concurrent reads with lock-free atomic LRU timestamps.
pub struct TtlCache<K, V> {
    ttl: Duration,
    capacity: usize,
    clock: AtomicU64,
    inner: RwLock<Inner<K, V>>,
}

/// Fast, zero-dependency splitmix64 PRNG over a global atomic counter.
#[inline]
fn next_rand() -> u64 {
    static COUNTER: AtomicU64 = AtomicU64::new(0x9E37_79B9_7F4A_7C15);
    let mut z = COUNTER.fetch_add(0x9E37_79B9_7F4A_7C15, Ordering::Relaxed);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// Fast, zero-dependency ±15% jitter factor using splitmix64.
pub(crate) fn jittered(ttl: Duration) -> Duration {
    if ttl.is_zero() {
        return Duration::ZERO;
    }
    let z = next_rand();
    // Map uniformly into [0.85, 1.15] in fixed-point basis points [8500, 11500].
    let bps = 8500 + (z % 3001);
    let nanos = (ttl.as_nanos() * (bps as u128)) / 10_000;
    Duration::from_nanos(nanos.min(u64::MAX as u128) as u64).max(Duration::from_nanos(1))
}

impl<K: Eq + Hash + Clone, V: Clone> TtlCache<K, V> {
    pub fn new(ttl: Duration, capacity: usize) -> Self {
        Self {
            ttl,
            capacity: capacity.max(1),
            clock: AtomicU64::new(1),
            inner: RwLock::new(Inner { index: HashMap::new(), slots: Vec::new() }),
        }
    }

    #[inline]
    fn tick(&self) -> u64 {
        self.clock.fetch_add(1, Ordering::Relaxed)
    }

    pub fn get<Q>(&self, key: &Q) -> Option<V>
    where
        K: Borrow<Q>,
        Q: Eq + Hash + ?Sized,
    {
        let inner = self.inner.read().unwrap_or_else(PoisonError::into_inner);
        let &idx = inner.index.get(key)?;
        let slot = &inner.slots[idx];
        if Instant::now() < slot.expires_at {
            slot.last_used.store(self.tick(), Ordering::Relaxed);
            Some(slot.value.clone())
        } else {
            None
        }
    }

    /// Returns `Fresh(v)` if live, `Stale(v)` if expired-but-retained, or `Miss`.
    pub fn get_with_freshness<Q>(&self, key: &Q) -> CacheHit<V>
    where
        K: Borrow<Q>,
        Q: Eq + Hash + ?Sized,
    {
        let inner = self.inner.read().unwrap_or_else(PoisonError::into_inner);
        let Some(&idx) = inner.index.get(key) else {
            return CacheHit::Miss;
        };
        let slot = &inner.slots[idx];
        slot.last_used.store(self.tick(), Ordering::Relaxed);
        if Instant::now() < slot.expires_at {
            CacheHit::Fresh(slot.value.clone())
        } else {
            CacheHit::Stale(slot.value.clone())
        }
    }

    /// Returns the stored entry even if expired (for LKG fallback on upstream failure).
    pub fn get_stale<Q>(&self, key: &Q) -> Option<V>
    where
        K: Borrow<Q>,
        Q: Eq + Hash + ?Sized,
    {
        let inner = self.inner.read().unwrap_or_else(PoisonError::into_inner);
        let &idx = inner.index.get(key)?;
        Some(inner.slots[idx].value.clone())
    }

    /// The live entry for `key`, or `make()` stored as it. Checks under a shared
    /// read lock first so hot hits don't block other readers; on a miss, acquires
    /// the write lock and re-checks so racing callers share the value one made.
    pub fn get_or_insert_with(&self, key: K, make: impl FnOnce() -> V) -> V {
        let now = Instant::now();
        {
            let inner = self.inner.read().unwrap_or_else(PoisonError::into_inner);
            if let Some(&idx) = inner.index.get(&key) {
                let slot = &inner.slots[idx];
                if now < slot.expires_at {
                    slot.last_used.store(self.tick(), Ordering::Relaxed);
                    return slot.value.clone();
                }
            }
        }
        let mut inner = self.inner.write().unwrap_or_else(PoisonError::into_inner);
        if let Some(&idx) = inner.index.get(&key) {
            let slot = &inner.slots[idx];
            if now < slot.expires_at {
                slot.last_used.store(self.tick(), Ordering::Relaxed);
                return slot.value.clone();
            }
        }
        let value = make();
        self.put_locked(&mut inner, key, value.clone(), self.ttl, now);
        value
    }

    pub fn insert(&self, key: K, value: V) {
        self.insert_with_ttl(key, value, self.ttl);
    }

    /// Insert with an explicit base TTL (jittered ±15%).
    pub fn insert_with_ttl(&self, key: K, value: V, ttl: Duration) {
        let mut inner = self.inner.write().unwrap_or_else(PoisonError::into_inner);
        let now = Instant::now();
        self.put_locked(&mut inner, key, value, ttl, now);
    }

    /// Data Canary Last-Known-Good guard (#620): if a previous entry exists and `accept(old, new)`
    /// returns `false` (e.g., an HTTP-200-empty payload trying to overwrite populated data), keeps
    /// the previous LKG value with a short retry TTL and returns the value that was kept.
    pub fn insert_if_valid(&self, key: K, value: V, ttl: Duration, accept: impl FnOnce(&V, &V) -> bool) -> V {
        let mut inner = self.inner.write().unwrap_or_else(PoisonError::into_inner);
        let now = Instant::now();
        if let Some(&idx) = inner.index.get(&key) {
            let existing = &mut inner.slots[idx];
            if !accept(&existing.value, &value) {
                existing.expires_at = now + jittered(LKG_RETRY_TTL.min(ttl));
                existing.last_used.store(self.tick(), Ordering::Relaxed);
                return existing.value.clone();
            }
            existing.value = value.clone();
            existing.expires_at = now + jittered(ttl);
            existing.last_used.store(self.tick(), Ordering::Relaxed);
            return value;
        }
        self.put_locked(&mut inner, key, value.clone(), ttl, now);
        value
    }

    fn put_locked(&self, inner: &mut Inner<K, V>, key: K, value: V, ttl: Duration, now: Instant) {
        let expires_at = now + jittered(ttl);
        let tick = self.tick();
        if let Some(&idx) = inner.index.get(&key) {
            let slot = &mut inner.slots[idx];
            slot.value = value;
            slot.expires_at = expires_at;
            slot.last_used.store(tick, Ordering::Relaxed);
            return;
        }
        if inner.slots.len() < self.capacity {
            let idx = inner.slots.len();
            inner.index.insert(key.clone(), idx);
            inner.slots.push(Slot { key, value, expires_at, last_used: AtomicU64::new(tick) });
            return;
        }
        // O(1) sampled-LRU eviction: sample up to EVICT_SAMPLES slots, preferring expired entries
        // first and then the least-recently-used slot.
        let len = inner.slots.len();
        let samples = EVICT_SAMPLES.min(len);
        let mut victim_idx = (next_rand() as usize) % len;
        let mut victim_expired = now >= inner.slots[victim_idx].expires_at;
        let mut victim_used = inner.slots[victim_idx].last_used.load(Ordering::Relaxed);
        for _ in 1..samples {
            let cand = (next_rand() as usize) % len;
            let slot = &inner.slots[cand];
            let cand_expired = now >= slot.expires_at;
            let cand_used = slot.last_used.load(Ordering::Relaxed);
            let better = match (cand_expired, victim_expired) {
                (true, false) => true,
                (false, true) => false,
                _ => cand_used < victim_used,
            };
            if better {
                victim_idx = cand;
                victim_expired = cand_expired;
                victim_used = cand_used;
            }
        }
        let old_key = std::mem::replace(&mut inner.slots[victim_idx].key, key.clone());
        inner.index.remove(&old_key);
        inner.index.insert(key, victim_idx);
        let slot = &mut inner.slots[victim_idx];
        slot.value = value;
        slot.expires_at = expires_at;
        slot.last_used.store(tick, Ordering::Relaxed);
    }
}

/// Cancellation-safe single-flight deduplicator: coalesces concurrent async fetches for the same
/// key into one upstream call, and automatically cleans up the entry on completion or task drop.
pub struct SingleFlight<K, V> {
    inflight: Mutex<HashMap<K, Weak<OnceCell<V>>>>,
}

impl<K: Eq + Hash + Clone, V: Clone> SingleFlight<K, V> {
    pub fn new() -> Self {
        Self { inflight: Mutex::new(HashMap::new()) }
    }

    /// Returns `true` if a fetch for `key` is currently in progress.
    pub fn is_inflight<Q>(&self, key: &Q) -> bool
    where
        K: Borrow<Q>,
        Q: Eq + Hash + ?Sized,
    {
        let map = self.inflight.lock().unwrap_or_else(PoisonError::into_inner);
        map.get(key).is_some_and(|w| w.strong_count() > 0)
    }

    pub async fn run<F, Fut, E>(&self, key: K, fetch: F) -> std::result::Result<V, E>
    where
        F: FnOnce() -> Fut,
        Fut: Future<Output = std::result::Result<V, E>>,
    {
        let cell = {
            let mut map = self.inflight.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some(existing) = map.get(&key).and_then(Weak::upgrade) {
                existing
            } else {
                let fresh = Arc::new(OnceCell::new());
                map.insert(key.clone(), Arc::downgrade(&fresh));
                fresh
            }
        };
        let guard = CleanupGuard { inflight: &self.inflight, key, cell };
        guard.cell.get_or_try_init(fetch).await.cloned()
    }
}

impl<K: Eq + Hash + Clone, V: Clone> Default for SingleFlight<K, V> {
    fn default() -> Self {
        Self::new()
    }
}

struct CleanupGuard<'a, K: Eq + Hash, V> {
    inflight: &'a Mutex<HashMap<K, Weak<OnceCell<V>>>>,
    key: K,
    cell: Arc<OnceCell<V>>,
}

impl<K: Eq + Hash, V> Drop for CleanupGuard<'_, K, V> {
    fn drop(&mut self) {
        let mut map = self.inflight.lock().unwrap_or_else(PoisonError::into_inner);
        // Holding the mutex prevents any new waiter from upgrading our Weak while we check.
        if Arc::strong_count(&self.cell) == 1 {
            if let Some(w) = map.get(&self.key) {
                if w.ptr_eq(&Arc::downgrade(&self.cell)) {
                    map.remove(&self.key);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jitter_stays_within_fifteen_percent_and_varies() {
        let base = Duration::from_secs(1000);
        let samples: Vec<Duration> = (0..64).map(|_| jittered(base)).collect();
        for d in &samples {
            assert!(*d >= Duration::from_secs(850) && *d <= Duration::from_secs(1150), "{d:?}");
        }
        let min = *samples.iter().min().unwrap();
        let max = *samples.iter().max().unwrap();
        assert!(max > min, "expected jitter variation, got min={min:?} max={max:?}");
    }

    #[test]
    fn per_entry_ttl_overrides_default() {
        let cache = TtlCache::new(Duration::from_secs(60), 8);
        cache.insert_with_ttl("gone", 1, Duration::ZERO);
        cache.insert_with_ttl("live", 2, Duration::from_secs(60));
        assert_eq!(cache.get("gone"), None);
        assert_eq!(cache.get("live"), Some(2));
        // Even an expired entry remains accessible via get_stale until overwritten or evicted.
        assert_eq!(cache.get_stale("gone"), Some(1));
        assert_eq!(cache.get_with_freshness("gone"), CacheHit::Stale(1));
        assert_eq!(cache.get_with_freshness("live"), CacheHit::Fresh(2));
        assert_eq!(cache.get_with_freshness("absent"), CacheHit::Miss);
    }

    #[test]
    fn lkg_guard_preserves_populated_entry_against_empty_overwrite() {
        let cache = TtlCache::new(Duration::from_secs(60), 8);
        cache.insert_with_ttl("show", vec!["ep1", "ep2", "ep3"], Duration::ZERO);
        // Expired, so get() misses and caller refetches upstream.
        assert_eq!(cache.get("show"), None);
        // Upstream returns HTTP 200 with an empty list: guard rejects overwrite and restores LKG.
        let kept = cache.insert_if_valid("show", Vec::new(), Duration::from_secs(3600), |old, new| {
            !(!old.is_empty() && new.is_empty())
        });
        assert_eq!(kept, vec!["ep1", "ep2", "ep3"]);
        assert_eq!(cache.get("show"), Some(vec!["ep1", "ep2", "ep3"]));
        // A valid update still overwrites normally.
        let updated =
            cache.insert_if_valid("show", vec!["ep1", "ep2", "ep3", "ep4"], Duration::from_secs(3600), |old, new| {
                !(!old.is_empty() && new.is_empty())
            });
        assert_eq!(updated.len(), 4);
    }

    #[test]
    fn capacity_enforced_and_updates_do_not_evict_others() {
        let cache: TtlCache<String, u32> = TtlCache::new(Duration::from_secs(60), 3);
        cache.insert("a".into(), 1);
        cache.insert("b".into(), 2);
        cache.insert("c".into(), 3);
        // Updating an existing key keeps all 3 entries intact.
        cache.insert("a".into(), 10);
        assert_eq!(cache.get("a"), Some(10));
        assert_eq!(cache.get("b"), Some(2));
        assert_eq!(cache.get("c"), Some(3));
        // Inserting a 4th key evicts one and keeps capacity bounded at 3.
        cache.insert("d".into(), 4);
        let live = ["a", "b", "c", "d"].into_iter().filter(|k| cache.get(*k).is_some()).count();
        assert_eq!(live, 3);
    }

    #[tokio::test]
    async fn singleflight_coalesces_and_cleans_up_on_drop() {
        let sf: SingleFlight<String, u32> = SingleFlight::new();
        let hits = Arc::new(AtomicU64::new(0));
        let h1 = hits.clone();
        let h2 = hits.clone();
        let (a, b) = tokio::join!(
            sf.run("k".into(), || async move {
                tokio::time::sleep(Duration::from_millis(20)).await;
                h1.fetch_add(1, Ordering::SeqCst);
                Ok::<u32, ()>(42)
            }),
            sf.run("k".into(), || async move {
                h2.fetch_add(1, Ordering::SeqCst);
                Ok::<u32, ()>(99)
            })
        );
        assert_eq!(a, Ok(42));
        assert_eq!(b, Ok(42));
        assert_eq!(hits.load(Ordering::SeqCst), 1);
        assert!(!sf.is_inflight("k"));
    }
}
