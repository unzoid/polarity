//! Bounded TTL cache with singleflight request coalescing for upstream enrichers
//! (`ratings`, `episode_ratings`, `trailers`, `introdb`, `seekr`, `streamcheck`).
//!
//! Concurrent misses for the same key share a single upstream future via a
//! `Weak<tokio::sync::OnceCell<_>>`, errors are never cached, and capacity is
//! strictly bounded so long sessions never leak memory.

use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

use tokio::sync::OnceCell;

use crate::locks::Locked;

struct Entry<V> {
    value: V,
    inserted_at: Instant,
    expires_at: Instant,
}

pub struct SingleflightCache<K, V> {
    max_entries: usize,
    entries: Mutex<HashMap<K, Entry<V>>>,
    inflight: Mutex<HashMap<K, Weak<OnceCell<V>>>>,
}

impl<K: Eq + Hash + Clone, V: Clone> SingleflightCache<K, V> {
    pub fn new(max_entries: usize) -> Self {
        Self {
            max_entries: max_entries.max(1),
            entries: Mutex::new(HashMap::new()),
            inflight: Mutex::new(HashMap::new()),
        }
    }

    pub fn get(&self, key: &K) -> Option<V> {
        let now = Instant::now();
        let entries = self.entries.locked();
        entries.get(key).filter(|e| e.expires_at > now).map(|e| e.value.clone())
    }

    pub fn insert(&self, key: K, value: V, ttl: Duration) {
        if ttl.is_zero() {
            return;
        }
        let now = Instant::now();
        let mut entries = self.entries.locked();
        if !entries.contains_key(&key) && entries.len() >= self.max_entries {
            entries.retain(|_, e| e.expires_at > now);
            if entries.len() >= self.max_entries {
                if let Some(oldest) =
                    entries.iter().min_by_key(|(_, e)| e.inserted_at).map(|(k, _)| k.clone())
                {
                    entries.remove(&oldest);
                }
            }
        }
        entries.insert(key, Entry { value, inserted_at: now, expires_at: now + ttl });
    }

    /// Returns a fresh cached value, or coalesces concurrent callers for `key` into a single `fetch`.
    /// `fetch` returns `Ok((value, ttl))` (cached only when `!ttl.is_zero()`), or `Err(e)` (never cached).
    pub async fn get_or_try_fetch<E, F, Fut>(&self, key: K, fetch: F) -> Result<V, E>
    where
        F: FnOnce() -> Fut,
        Fut: std::future::Future<Output = Result<(V, Duration), E>>,
    {
        if let Some(hit) = self.get(&key) {
            return Ok(hit);
        }

        let cell = {
            let mut inflight = self.inflight.locked();
            // Re-check cache after acquiring inflight lock to close the miss/insert race.
            if let Some(hit) = self.get(&key) {
                return Ok(hit);
            }
            if let Some(existing) = inflight.get(&key).and_then(Weak::upgrade) {
                existing
            } else {
                if inflight.len() >= self.max_entries {
                    inflight.retain(|_, w| w.strong_count() > 0);
                }
                let created = Arc::new(OnceCell::new());
                inflight.insert(key.clone(), Arc::downgrade(&created));
                created
            }
        };

        let result = cell
            .get_or_try_init(|| async {
                let (value, ttl) = fetch().await?;
                self.insert(key.clone(), value.clone(), ttl);
                Ok::<V, E>(value)
            })
            .await
            .cloned();

        // Remove our Weak entry once we finish if no other waiter holds this exact cell.
        {
            let mut inflight = self.inflight.locked();
            if let Some(weak) = inflight.get(&key) {
                if weak.strong_count() <= 1 && weak.as_ptr() == Arc::as_ptr(&cell) {
                    inflight.remove(&key);
                }
            }
        }

        result
    }

    /// Infallible variant of [`Self::get_or_try_fetch`].
    pub async fn get_or_fetch<F, Fut>(&self, key: K, fetch: F) -> V
    where
        F: FnOnce() -> Fut,
        Fut: std::future::Future<Output = (V, Duration)>,
    {
        match self.get_or_try_fetch::<std::convert::Infallible, _, _>(key, || async { Ok(fetch().await) }).await {
            Ok(v) => v,
            Err(never) => match never {},
        }
    }
}

/// Non-cryptographic fingerprint of an optional API key so cache keys change immediately when
/// a user fixes or swaps a key, without keeping raw keys in memory maps.
pub fn key_fingerprint(key: Option<&str>) -> u64 {
    match key {
        None => 0,
        Some(k) => {
            let mut h = std::collections::hash_map::DefaultHasher::new();
            k.hash(&mut h);
            h.finish() | 1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[tokio::test]
    async fn coalesces_concurrent_misses_and_bounds_capacity() {
        let cache: Arc<SingleflightCache<String, usize>> = Arc::new(SingleflightCache::new(2));
        let calls = Arc::new(AtomicUsize::new(0));
        let mut handles = Vec::new();
        for _ in 0..8 {
            let c = cache.clone();
            let n = calls.clone();
            handles.push(tokio::spawn(async move {
                c.get_or_fetch("a".into(), || async move {
                    tokio::time::sleep(Duration::from_millis(25)).await;
                    (n.fetch_add(1, Ordering::SeqCst) + 1, Duration::from_secs(60))
                })
                .await
            }));
        }
        for h in handles {
            assert_eq!(h.await.unwrap(), 1);
        }
        assert_eq!(calls.load(Ordering::SeqCst), 1);

        cache.insert("b".into(), 2, Duration::from_secs(60));
        cache.insert("c".into(), 3, Duration::from_secs(60));
        assert!(cache.entries.locked().len() <= 2);
    }

    #[tokio::test]
    async fn errors_are_never_cached() {
        let cache: SingleflightCache<String, usize> = SingleflightCache::new(4);
        let err: Result<usize, &str> = cache.get_or_try_fetch("x".into(), || async { Err("boom") }).await;
        assert_eq!(err, Err("boom"));
        let ok: Result<usize, &str> =
            cache.get_or_try_fetch("x".into(), || async { Ok((42, Duration::from_secs(60))) }).await;
        assert_eq!(ok, Ok(42));
    }
}
