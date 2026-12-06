//! Tail-latency resilience & bounded progressive fan-out for remote Stremio addons.
//!
//! Provides:
//! * [`AddonHealth`] — per-origin EWMA latency + variance tracker, adaptive per-addon timeouts,
//!   3-state circuit breaker (`Closed` → `Open` → `HalfOpen`) with exponential cooldown, and a
//!   token-bucket rate limiter for tail-latency hedging.
//! * [`execute_hedged`] — races a single hedged duplicate when a healthy addon exceeds its
//!   adaptive tail threshold, cancelling the slower leg immediately.
//! * [`fan_out_streams`] & [`fan_out_subtitles`] — concurrency-capped (`Semaphore`), progressive
//!   (`FuturesUnordered`) fan-out backed by [`StreamAccumulator`] so callers never block on the
//!   slowest addon or pay `O(K² · N)` deep clones on partial updates.

use std::collections::hash_map::DefaultHasher;
use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::hash::{Hash, Hasher};
use std::pin::pin;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use futures::future::{select, Either};
use futures::stream::{FuturesUnordered, StreamExt};
use futures::FutureExt;
use tokio::sync::Semaphore;

use crate::client::{AddonClient, AddonError};
use crate::episode::WantedEpisode;
use crate::rank::{Asked, RankedStream, StreamAccumulator, StreamFilter};
use crate::types::{Subtitle, VideoFile};

/// Configuration for [`AddonHealth`] circuit breaking, adaptive timeouts, and hedging.
#[derive(Debug, Clone)]
pub struct HealthConfig {
    /// Consecutive transient failures (timeouts, connect errors, 5xx) before opening the circuit.
    pub failure_threshold: u32,
    /// Initial open-circuit cooldown before allowing a half-open probe.
    pub base_cooldown: Duration,
    /// Maximum exponential backoff cooldown.
    pub max_cooldown: Duration,
    /// Lower clamp for adaptive timeouts once EWMA is warm.
    pub min_adaptive_timeout: Duration,
    /// Default timeout for cold hosts (fewer than 3 latency samples).
    pub default_timeout: Duration,
    /// Tight timeout applied to half-open recovery probes.
    pub half_open_timeout: Duration,
    /// Lower/upper bounds for firing a hedged duplicate on a healthy slow tail.
    pub min_hedge_delay: Duration,
    pub max_hedge_delay: Duration,
    /// Maximum stored hedge tokens per host (each success refills 0.1 tokens → ≤10% hedge rate).
    pub max_hedge_tokens: f64,
}

impl Default for HealthConfig {
    fn default() -> Self {
        Self {
            failure_threshold: 3,
            base_cooldown: Duration::from_secs(15),
            max_cooldown: Duration::from_secs(120),
            min_adaptive_timeout: Duration::from_millis(2_500),
            default_timeout: Duration::from_secs(8),
            half_open_timeout: Duration::from_secs(3),
            min_hedge_delay: Duration::from_millis(800),
            max_hedge_delay: Duration::from_secs(3),
            max_hedge_tokens: 3.0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CircuitStateKind {
    Closed,
    Open,
    HalfOpen,
}

#[derive(Debug, Clone)]
enum CircuitState {
    Closed,
    Open { until: Instant, cooldown: Duration },
    HalfOpen { probe_in_flight: bool, cooldown: Duration },
}

#[derive(Debug, Clone)]
struct HostHealth {
    ewma_ms: f64,
    ewma_var_ms: f64,
    samples: u32,
    consecutive_failures: u32,
    circuit: CircuitState,
    hedge_tokens: f64,
}

impl Default for HostHealth {
    fn default() -> Self {
        Self {
            ewma_ms: 0.0,
            ewma_var_ms: 0.0,
            samples: 0,
            consecutive_failures: 0,
            circuit: CircuitState::Closed,
            hedge_tokens: 0.5,
        }
    }
}

/// Snapshot of timing parameters granted by [`AddonHealth::before_request`].
#[derive(Debug, Clone, Copy)]
pub struct RequestBudget {
    pub timeout: Duration,
    pub hedge_after: Option<Duration>,
    pub half_open_probe: bool,
}

/// Per-origin health tracker: EWMA latency, adaptive timeouts, 3-state circuit breaker, and
/// rate-limited hedge budget. Keys are normalized origins (scheme + host + port) so tokens in
/// addon URL paths are never stored.
pub struct AddonHealth {
    cfg: HealthConfig,
    hosts: Mutex<HashMap<String, HostHealth>>,
}

impl Default for AddonHealth {
    fn default() -> Self {
        Self::new(HealthConfig::default())
    }
}

/// Per-resource-class effective health parameters.
#[derive(Clone, Copy)]
struct EffectivePolicy {
    failure_threshold: u32,
    min_adaptive_timeout: Duration,
    default_timeout: Duration,
    half_open_timeout: Duration,
    min_hedge_delay: Duration,
    max_hedge_delay: Duration,
}

const STREAM_DEFAULT_FAILURE_THRESHOLD: u32 = 4;
const STREAM_DEFAULT_MIN_ADAPTIVE_TIMEOUT: Duration = Duration::from_secs(6);
const STREAM_DEFAULT_TIMEOUT: Duration = Duration::from_secs(10);
const STREAM_DEFAULT_HALF_OPEN_TIMEOUT: Duration = Duration::from_secs(6);
const STREAM_DEFAULT_MIN_HEDGE_DELAY: Duration = Duration::from_millis(2_500);
const STREAM_DEFAULT_MAX_HEDGE_DELAY: Duration = Duration::from_secs(5);
const COLD_EWMA_DEFAULT_MS: f64 = 500.0;

impl AddonHealth {
    pub fn new(cfg: HealthConfig) -> Self {
        Self { cfg, hosts: Mutex::new(HashMap::new()) }
    }

    /// Clears all recorded latencies and resets every circuit breaker to `Closed`.
    pub fn clear(&self) {
        self.hosts.lock().unwrap_or_else(PoisonError::into_inner).clear();
    }

    /// Normalizes a URL into its health key: `scheme://host[:port]` for root-hosted addons, or
    /// `scheme://host[:port]#<hashed_manifest_base>` for path-scoped addons on a shared host so
    /// one broken addon never trips the circuit breaker for healthy addons sharing a proxy/worker
    /// host, while never retaining raw tokens in memory or logs.
    pub fn origin_key(url: &str) -> String {
        if let Ok(parsed) = reqwest::Url::parse(url) {
            let scheme = parsed.scheme();
            let host = parsed.host_str().unwrap_or("unknown");
            let origin = match parsed.port() {
                Some(p) => format!("{scheme}://{host}:{p}"),
                None => format!("{scheme}://{host}"),
            };
            let base_path = manifest_base_path(parsed.path());
            if base_path.is_empty() {
                origin
            } else {
                let mut h = DefaultHasher::new();
                0x9e37_79b9_7f4a_7c15u64.hash(&mut h);
                base_path.hash(&mut h);
                format!("{origin}#{:016x}", h.finish())
            }
        } else {
            "unknown".into()
        }
    }

    /// Resource-class partitioned health key (`stream|<origin>` vs `other|<origin>`) so fast
    /// `/manifest.json` and `/meta/` replies never collapse `/stream/` adaptive timeouts or trigger
    /// premature hedges.
    pub fn resource_key(url: &str, is_stream: bool) -> String {
        let origin = Self::origin_key(url);
        if is_stream {
            format!("stream|{origin}")
        } else {
            format!("other|{origin}")
        }
    }

    pub fn stream_key(url: &str) -> String {
        Self::resource_key(url, true)
    }

    pub fn other_key(url: &str) -> String {
        Self::resource_key(url, false)
    }

    fn effective_policy(&self, key: &str) -> EffectivePolicy {
        let base_default = HealthConfig::default();
        if key.starts_with("stream|") {
            let min_hedge = if self.cfg.min_hedge_delay == base_default.min_hedge_delay {
                STREAM_DEFAULT_MIN_HEDGE_DELAY
            } else {
                self.cfg.min_hedge_delay
            };
            let max_hedge = if self.cfg.max_hedge_delay == base_default.max_hedge_delay {
                STREAM_DEFAULT_MAX_HEDGE_DELAY.max(min_hedge)
            } else {
                self.cfg.max_hedge_delay.max(min_hedge)
            };
            EffectivePolicy {
                failure_threshold: if self.cfg.failure_threshold == base_default.failure_threshold {
                    STREAM_DEFAULT_FAILURE_THRESHOLD
                } else {
                    self.cfg.failure_threshold
                },
                min_adaptive_timeout: if self.cfg.min_adaptive_timeout == base_default.min_adaptive_timeout {
                    STREAM_DEFAULT_MIN_ADAPTIVE_TIMEOUT
                } else {
                    self.cfg.min_adaptive_timeout
                },
                default_timeout: if self.cfg.default_timeout == base_default.default_timeout {
                    STREAM_DEFAULT_TIMEOUT
                } else {
                    self.cfg.default_timeout
                },
                half_open_timeout: if self.cfg.half_open_timeout == base_default.half_open_timeout {
                    STREAM_DEFAULT_HALF_OPEN_TIMEOUT
                } else {
                    self.cfg.half_open_timeout
                },
                min_hedge_delay: min_hedge,
                max_hedge_delay: max_hedge,
            }
        } else {
            EffectivePolicy {
                failure_threshold: self.cfg.failure_threshold,
                min_adaptive_timeout: self.cfg.min_adaptive_timeout,
                default_timeout: self.cfg.default_timeout,
                half_open_timeout: self.cfg.half_open_timeout,
                min_hedge_delay: self.cfg.min_hedge_delay,
                max_hedge_delay: self.cfg.max_hedge_delay,
            }
        }
    }

    /// Checks whether a request to `origin` is permitted, returning its adaptive timeout and
    /// optional hedge delay, or `None` if the circuit is currently open (0 ms fail-fast).
    pub fn before_request(&self, origin: &str, max_budget: Duration) -> Option<RequestBudget> {
        let now = Instant::now();
        let pol = self.effective_policy(origin);
        let mut hosts = self.hosts.lock().unwrap_or_else(PoisonError::into_inner);
        let h = hosts.entry(origin.to_owned()).or_default();

        match &mut h.circuit {
            CircuitState::Closed => {
                let timeout = Self::compute_timeout(h, pol, max_budget);
                let hedge_after = Self::compute_hedge_delay(h, pol, timeout);
                Some(RequestBudget { timeout, hedge_after, half_open_probe: false })
            }
            CircuitState::Open { until, cooldown } => {
                if now < *until {
                    return None;
                }
                let cd = *cooldown;
                h.circuit = CircuitState::HalfOpen { probe_in_flight: true, cooldown: cd };
                Some(RequestBudget {
                    timeout: pol.half_open_timeout.min(max_budget),
                    hedge_after: None,
                    half_open_probe: true,
                })
            }
            CircuitState::HalfOpen { probe_in_flight, .. } => {
                if *probe_in_flight {
                    return None;
                }
                *probe_in_flight = true;
                Some(RequestBudget {
                    timeout: pol.half_open_timeout.min(max_budget),
                    hedge_after: None,
                    half_open_probe: true,
                })
            }
        }
    }

    /// Forces a manual probe even when the circuit is currently `Open` (used for explicit
    /// user-triggered `bypass_cache` refresh so a broken/recovered addon can be re-checked).
    pub fn before_request_forced(&self, origin: &str, max_budget: Duration) -> RequestBudget {
        let pol = self.effective_policy(origin);
        let mut hosts = self.hosts.lock().unwrap_or_else(PoisonError::into_inner);
        let h = hosts.entry(origin.to_owned()).or_default();
        match &mut h.circuit {
            CircuitState::Closed => {
                let timeout = Self::compute_timeout(h, pol, max_budget);
                let hedge_after = Self::compute_hedge_delay(h, pol, timeout);
                RequestBudget { timeout, hedge_after, half_open_probe: false }
            }
            CircuitState::Open { cooldown, .. } => {
                let cd = *cooldown;
                h.circuit = CircuitState::HalfOpen { probe_in_flight: true, cooldown: cd };
                RequestBudget {
                    timeout: pol.default_timeout.min(max_budget),
                    hedge_after: None,
                    half_open_probe: true,
                }
            }
            CircuitState::HalfOpen { probe_in_flight, .. } => {
                let took_slot = !*probe_in_flight;
                if took_slot {
                    *probe_in_flight = true;
                }
                RequestBudget {
                    timeout: pol.default_timeout.min(max_budget),
                    hedge_after: None,
                    half_open_probe: took_slot,
                }
            }
        }
    }

    /// Records a successful response and its RTT, closing any half-open circuit and updating EWMA.
    pub fn record_success(&self, origin: &str, elapsed: Duration) {
        let ms = elapsed.as_secs_f64() * 1000.0;
        let mut hosts = self.hosts.lock().unwrap_or_else(PoisonError::into_inner);
        let h = hosts.entry(origin.to_owned()).or_default();
        if h.samples == 0 {
            h.ewma_ms = ms;
            h.ewma_var_ms = (ms * 0.25).powi(2);
        } else {
            const ALPHA: f64 = 0.25;
            let diff = ms - h.ewma_ms;
            h.ewma_ms += ALPHA * diff;
            h.ewma_var_ms = (1.0 - ALPHA) * (h.ewma_var_ms + ALPHA * diff * diff);
        }
        h.samples = h.samples.saturating_add(1);
        h.consecutive_failures = 0;
        h.circuit = CircuitState::Closed;
        h.hedge_tokens = (h.hedge_tokens + 0.15).min(self.cfg.max_hedge_tokens);
    }

    /// Records a transient failure (timeout, connect error, 5xx). Non-transient errors (e.g. 404,
    /// JSON decode error) should pass `transient = false` so they don't trip the circuit breaker.
    pub fn record_failure(&self, origin: &str, transient: bool) {
        let now = Instant::now();
        let pol = self.effective_policy(origin);
        let mut hosts = self.hosts.lock().unwrap_or_else(PoisonError::into_inner);
        let h = hosts.entry(origin.to_owned()).or_default();

        if !transient {
            if let CircuitState::HalfOpen { probe_in_flight, .. } = &mut h.circuit {
                *probe_in_flight = false;
            }
            return;
        }

        h.consecutive_failures = h.consecutive_failures.saturating_add(1);
        match &h.circuit {
            CircuitState::HalfOpen { cooldown, .. } => {
                let next_cd = (*cooldown * 2).min(self.cfg.max_cooldown);
                h.circuit = CircuitState::Open { until: now + next_cd, cooldown: next_cd };
            }
            CircuitState::Closed if h.consecutive_failures >= pol.failure_threshold => {
                let cd = self.cfg.base_cooldown;
                h.circuit = CircuitState::Open { until: now + cd, cooldown: cd };
            }
            _ => {}
        }
    }

    /// Releases a `HalfOpen` probe slot if the probing task was cancelled before recording a
    /// success or failure, preventing permanent circuit lockout.
    pub fn release_half_open_probe(&self, origin: &str) {
        let mut hosts = self.hosts.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(h) = hosts.get_mut(origin) {
            if let CircuitState::HalfOpen { probe_in_flight, .. } = &mut h.circuit {
                *probe_in_flight = false;
            }
        }
    }

    /// Consumes one hedge token if this host has enough healthy history and budget.
    pub fn try_acquire_hedge_token(&self, origin: &str) -> bool {
        let mut hosts = self.hosts.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(h) = hosts.get_mut(origin) else { return false };
        if !matches!(h.circuit, CircuitState::Closed) || h.samples < 3 || h.hedge_tokens < 1.0 {
            return false;
        }
        h.hedge_tokens -= 1.0;
        true
    }

    /// Returns `(circuit_allows_now, ewma_ms)` for the stream resource class of `manifest_url`.
    pub fn stream_priority(&self, manifest_url: &str) -> (bool, f64) {
        let key = Self::stream_key(manifest_url);
        let now = Instant::now();
        let hosts = self.hosts.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(h) = hosts.get(&key) else {
            return (true, COLD_EWMA_DEFAULT_MS);
        };
        let allows = match &h.circuit {
            CircuitState::Closed => true,
            CircuitState::Open { until, .. } => now >= *until,
            CircuitState::HalfOpen { probe_in_flight, .. } => !*probe_in_flight,
        };
        let ewma = if h.samples > 0 { h.ewma_ms } else { COLD_EWMA_DEFAULT_MS };
        (allows, ewma)
    }

    /// Whether the stream circuit for `manifest_url` is currently open (failing fast).
    pub fn is_stream_circuit_open(&self, manifest_url: &str) -> bool {
        let key = Self::stream_key(manifest_url);
        let hosts = self.hosts.lock().unwrap_or_else(PoisonError::into_inner);
        matches!(hosts.get(&key).map(|h| &h.circuit), Some(CircuitState::Open { until, .. }) if Instant::now() < *until)
    }

    pub fn circuit_state(&self, origin: &str) -> CircuitStateKind {
        let now = Instant::now();
        let hosts = self.hosts.lock().unwrap_or_else(PoisonError::into_inner);
        let state_of = |h: &HostHealth| match &h.circuit {
            CircuitState::Open { until, .. } if now < *until => CircuitStateKind::Open,
            CircuitState::Open { .. } | CircuitState::HalfOpen { .. } => CircuitStateKind::HalfOpen,
            CircuitState::Closed => CircuitStateKind::Closed,
        };
        if let Some(h) = hosts.get(origin) {
            return state_of(h);
        }
        if origin.contains("://") && !origin.starts_with("stream|") && !origin.starts_with("other|") {
            let base = Self::origin_key(origin);
            if let Some(h) = hosts.get(&base) {
                return state_of(h);
            }
            let stream_k = format!("stream|{base}");
            let other_k = format!("other|{base}");
            if origin.contains("/stream/") {
                if let Some(h) = hosts.get(&stream_k) {
                    return state_of(h);
                }
            } else {
                if let Some(h) = hosts.get(&stream_k) {
                    let st = state_of(h);
                    if st != CircuitStateKind::Closed || !hosts.contains_key(&other_k) {
                        return st;
                    }
                }
                if let Some(h) = hosts.get(&other_k) {
                    return state_of(h);
                }
            }
        }
        CircuitStateKind::Closed
    }

    fn compute_timeout(h: &HostHealth, pol: EffectivePolicy, max_budget: Duration) -> Duration {
        let ceiling = max_budget.min(pol.default_timeout);
        if h.samples < 3 {
            return ceiling;
        }
        let std_ms = h.ewma_var_ms.max(0.0).sqrt();
        let target_ms = (h.ewma_ms * 3.0).max(h.ewma_ms + 4.0 * std_ms);
        let adaptive = Duration::from_secs_f64((target_ms / 1000.0).max(0.0));
        adaptive.clamp(pol.min_adaptive_timeout.min(ceiling), ceiling)
    }

    fn compute_hedge_delay(h: &HostHealth, pol: EffectivePolicy, timeout: Duration) -> Option<Duration> {
        if h.samples < 3 || h.ewma_ms <= 0.0 || h.hedge_tokens < 1.0 {
            return None;
        }
        let raw = Duration::from_secs_f64((h.ewma_ms * 2.5) / 1000.0);
        let delay = raw.clamp(pol.min_hedge_delay, pol.max_hedge_delay);
        (delay < timeout).then_some(delay)
    }
}

/// Extracts the addon's manifest base path preceding a Stremio resource segment, or empty for root.
fn manifest_base_path(path: &str) -> &str {
    const MARKERS: &[&str] = &["/manifest.json", "/stream/", "/meta/", "/catalog/", "/subtitles/"];
    for marker in MARKERS {
        if let Some(idx) = path.find(marker) {
            return path[..idx].trim_end_matches('/');
        }
    }
    ""
}

/// Runs an idempotent request with a hard `timeout` and optional tail-latency hedging.
///
/// If the primary attempt has not finished by `hedge_after` and `allow_hedge()` returns `true`,
/// a second attempt is raced concurrently via `futures::future::select` (executor-agnostic, no
/// `tokio::spawn` needed). The first `Ok` wins immediately and cancels the other attempt.
pub async fn execute_hedged<T, E, F, Fut>(
    timeout: Duration,
    hedge_after: Option<Duration>,
    allow_hedge: impl FnOnce() -> bool,
    mut make_req: F,
    timeout_err: impl Fn() -> E,
) -> Result<T, E>
where
    F: FnMut() -> Fut,
    Fut: Future<Output = Result<T, E>>,
{
    let work = async {
        let mut primary = pin!(make_req());
        let Some(delay) = hedge_after else {
            return primary.await;
        };
        let timer = pin!(tokio::time::sleep(delay));
        match select(primary.as_mut(), timer).await {
            Either::Left((res, _)) => res,
            Either::Right(((), _)) => {
                if !allow_hedge() {
                    return primary.await;
                }
                let mut secondary = pin!(make_req());
                match select(primary.as_mut(), secondary.as_mut()).await {
                    Either::Left((Ok(v), _)) | Either::Right((Ok(v), _)) => Ok(v),
                    Either::Left((Err(_), _)) => secondary.await,
                    Either::Right((Err(_), _)) => primary.await,
                }
            }
        }
    };
    tokio::time::timeout(timeout, work).await.unwrap_or_else(|_| Err(timeout_err()))
}

// --- Bounded progressive fan-out ------------------------------------------

/// Controls bounded concurrency and timeouts for multi-addon fan-out.
#[derive(Debug, Clone)]
pub struct FanOutConfig {
    /// Maximum simultaneous in-flight addon requests across the fan-out.
    pub max_concurrency: usize,
    /// Upper timeout bound per addon request (adaptive timeouts may tighten this per host).
    pub per_request_timeout: Duration,
}

impl Default for FanOutConfig {
    fn default() -> Self {
        Self { max_concurrency: 12, per_request_timeout: Duration::from_secs(8) }
    }
}

/// One stream fetch task in a multi-addon fan-out.
#[derive(Debug, Clone)]
pub struct StreamJob {
    pub addon_name: String,
    pub manifest_url: String,
    pub kind: String,
    pub video_id: String,
}

/// Progressive snapshot emitted as addons complete during [`fan_out_streams`].
#[derive(Debug, Clone)]
pub struct StreamFanOutSnapshot {
    pub streams: Vec<Arc<RankedStream>>,
    pub hidden: usize,
    pub completed: usize,
    pub total: usize,
    pub failed_addons: Vec<String>,
}

/// Final result of [`fan_out_streams`].
#[derive(Debug, Clone)]
pub struct StreamFanOutResult {
    pub streams: Vec<RankedStream>,
    pub hidden: usize,
    pub failed_addons: Vec<String>,
}

/// Fetches streams across many `(addon, video_id)` jobs concurrently with a semaphore cap,
/// cache-hit fast lane, open-circuit skip, health-prioritized scheduling, per-host circuit
/// breakers, adaptive timeouts, optional hedging, and incremental zero-clone
/// [`StreamAccumulator`] ranking. Emits progressive snapshots via `on_progress` as slots arrive.
pub async fn fan_out_streams(
    client: &AddonClient,
    jobs: &[StreamJob],
    filter: StreamFilter,
    wanted: Option<WantedEpisode>,
    cfg: &FanOutConfig,
    mut on_progress: impl FnMut(StreamFanOutSnapshot),
) -> StreamFanOutResult {
    let total = jobs.len();
    if total == 0 {
        return StreamFanOutResult { streams: Vec::new(), hidden: 0, failed_addons: Vec::new() };
    }

    let mut acc = StreamAccumulator::new(total, filter, wanted);
    let mut completed = 0usize;
    let mut failed_addons = Vec::new();
    let mut succeeded_addons: HashSet<String> = HashSet::new();
    let mut net_slots: Vec<usize> = Vec::with_capacity(total);
    let mut had_cache_hit = false;

    // Fast lane: serve RAM/disk cache hits and skip open circuits BEFORE acquiring semaphore slots.
    for (slot, job) in jobs.iter().enumerate() {
        if let Some(cached) = client.try_cached_streams(&job.manifest_url, &job.kind, &job.video_id) {
            acc.set_slot_asked(
                slot,
                cached.iter().cloned().map(|stream| Asked {
                    addon: job.addon_name.clone(),
                    request: Some(job.video_id.clone()),
                    stream,
                }),
            );
            succeeded_addons.insert(job.addon_name.clone());
            failed_addons.retain(|name| name != &job.addon_name);
            completed += 1;
            had_cache_hit = true;
        } else if client.is_stream_circuit_open(&job.manifest_url) {
            if !succeeded_addons.contains(&job.addon_name) && !failed_addons.contains(&job.addon_name) {
                failed_addons.push(job.addon_name.clone());
            }
            completed += 1;
        } else {
            net_slots.push(slot);
        }
    }

    if had_cache_hit && !net_slots.is_empty() {
        let (streams, hidden) = acc.snapshot_arcs();
        on_progress(StreamFanOutSnapshot {
            streams,
            hidden,
            completed,
            total,
            failed_addons: failed_addons.clone(),
        });
    }

    if !net_slots.is_empty() {
        let primary_id = jobs.first().map(|j| j.video_id.as_str());
        // Prioritize primary ID + closed circuit + lowest EWMA latency while keeping original slot indices.
        net_slots.sort_by(|&a, &b| {
            let ja = &jobs[a];
            let jb = &jobs[b];
            let pa = primary_id.is_some_and(|p| ja.video_id == p);
            let pb = primary_id.is_some_and(|p| jb.video_id == p);
            let (ca, ea) = client.stream_health_priority(&ja.manifest_url);
            let (cb, eb) = client.stream_health_priority(&jb.manifest_url);
            pb.cmp(&pa).then(cb.cmp(&ca)).then(ea.total_cmp(&eb)).then(a.cmp(&b))
        });

        let sem = Arc::new(Semaphore::new(cfg.max_concurrency.max(1)));
        let timeout = cfg.per_request_timeout;

        let mut pending: FuturesUnordered<_> = net_slots
            .into_iter()
            .map(|slot| {
                let job = &jobs[slot];
                let sem = Arc::clone(&sem);
                async move {
                    let _permit = sem.acquire_owned().await.ok();
                    let res = client
                        .streams_with_options(&job.manifest_url, &job.kind, &job.video_id, timeout, false)
                        .await;
                    (slot, res)
                }
            })
            .collect();

        let apply_result = |slot: usize,
                            res: Result<Arc<[crate::types::Stream]>, AddonError>,
                            acc: &mut StreamAccumulator,
                            completed: &mut usize,
                            failed_addons: &mut Vec<String>,
                            succeeded_addons: &mut HashSet<String>| {
            *completed += 1;
            let job = &jobs[slot];
            match res {
                Ok(streams) => {
                    succeeded_addons.insert(job.addon_name.clone());
                    failed_addons.retain(|name| name != &job.addon_name);
                    acc.set_slot_asked(
                        slot,
                        streams.iter().cloned().map(|stream| Asked {
                            addon: job.addon_name.clone(),
                            request: Some(job.video_id.clone()),
                            stream,
                        }),
                    );
                }
                Err(_) => {
                    if !succeeded_addons.contains(&job.addon_name) && !failed_addons.contains(&job.addon_name) {
                        failed_addons.push(job.addon_name.clone());
                    }
                }
            }
        };

        while let Some((slot, res)) = pending.next().await {
            apply_result(slot, res, &mut acc, &mut completed, &mut failed_addons, &mut succeeded_addons);
            // Drain all other immediately-ready completions before computing & emitting a snapshot.
            while let Some(Some((slot2, res2))) = pending.next().now_or_never() {
                apply_result(slot2, res2, &mut acc, &mut completed, &mut failed_addons, &mut succeeded_addons);
            }
            if completed < total {
                let (streams, hidden) = acc.snapshot_arcs();
                on_progress(StreamFanOutSnapshot {
                    streams,
                    hidden,
                    completed,
                    total,
                    failed_addons: failed_addons.clone(),
                });
            }
        }
    }

    let (streams, hidden) = acc.finish();
    StreamFanOutResult { streams, hidden, failed_addons }
}

/// One subtitle fetch task in a multi-addon fan-out.
#[derive(Debug, Clone)]
pub struct SubtitleJob {
    pub addon_name: String,
    pub manifest_url: String,
    pub kind: String,
    pub video_id: String,
}

/// One addon's subtitle batch emitted progressively by [`fan_out_subtitles`].
#[derive(Debug, Clone)]
pub struct SubtitleBatch {
    pub addon_name: String,
    pub subtitles: Vec<Subtitle>,
}

/// Fetches subtitles across addons concurrently with bounded concurrency, adaptive timeouts,
/// circuit breakers, and progressive per-addon emission via `on_batch` (never stalling on a
/// hanging addon before delivering fast addons' tracks). Returns all collected batches in addon order.
pub async fn fan_out_subtitles(
    client: &AddonClient,
    jobs: &[SubtitleJob],
    file: &VideoFile,
    cfg: &FanOutConfig,
    mut on_batch: impl FnMut(&SubtitleBatch),
) -> Vec<SubtitleBatch> {
    let total = jobs.len();
    if total == 0 {
        return Vec::new();
    }
    let sem = Arc::new(Semaphore::new(cfg.max_concurrency.max(1)));
    let timeout = cfg.per_request_timeout;

    let mut pending: FuturesUnordered<_> = jobs
        .iter()
        .enumerate()
        .map(|(slot, job)| {
            let sem = Arc::clone(&sem);
            async move {
                let _permit = sem.acquire_owned().await.ok();
                let res =
                    client.subtitles_with_budget(&job.manifest_url, &job.kind, &job.video_id, file, timeout).await;
                (slot, res)
            }
        })
        .collect();

    let mut slots: Vec<Option<SubtitleBatch>> = vec![None; total];
    while let Some((slot, res)) = pending.next().await {
        if let Ok(subtitles) = res {
            let batch = SubtitleBatch { addon_name: jobs[slot].addon_name.clone(), subtitles };
            on_batch(&batch);
            slots[slot] = Some(batch);
        }
    }
    slots.into_iter().flatten().collect()
}

/// Whether an [`AddonError`] indicates a transient upstream/network outage that should count
/// toward opening an addon's circuit breaker.
pub(crate) fn is_transient_error(err: &AddonError) -> bool {
    match err {
        AddonError::Http(e) => {
            e.is_timeout() || e.is_connect() || e.status().is_some_and(|s| s.is_server_error() || s.as_u16() == 429)
        }
        AddonError::Decode(msg) => msg == "addon request timed out",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn circuit_breaker_opens_on_transient_failures_and_recovers_via_half_open() {
        let health = AddonHealth::new(HealthConfig {
            failure_threshold: 2,
            base_cooldown: Duration::from_millis(40),
            max_cooldown: Duration::from_millis(160),
            ..HealthConfig::default()
        });
        let origin = "https://addon.example.com";
        let budget = Duration::from_secs(8);

        assert!(health.before_request(origin, budget).is_some());
        // Non-transient (e.g. 404/decode) must not trip circuit.
        health.record_failure(origin, false);
        health.record_failure(origin, false);
        assert_eq!(health.circuit_state(origin), CircuitStateKind::Closed);

        // Two transient failures open the circuit.
        health.record_failure(origin, true);
        health.record_failure(origin, true);
        assert_eq!(health.circuit_state(origin), CircuitStateKind::Open);
        assert!(health.before_request(origin, budget).is_none(), "open circuit must fail fast");

        std::thread::sleep(Duration::from_millis(50));
        // Cooldown elapsed: 1 half-open probe allowed, concurrent second caller rejected.
        let probe = health.before_request(origin, budget).expect("half-open probe");
        assert!(probe.half_open_probe);
        assert!(health.before_request(origin, budget).is_none(), "only 1 probe at a time");

        // Cancelling the probe releases the slot so the origin is never permanently locked out.
        health.release_half_open_probe(origin);
        let probe2 = health.before_request(origin, budget).expect("re-acquired after cancel");
        assert!(probe2.half_open_probe);

        health.record_success(origin, Duration::from_millis(120));
        assert_eq!(health.circuit_state(origin), CircuitStateKind::Closed);
        assert!(health.before_request(origin, budget).is_some());
    }

    #[test]
    fn adaptive_timeout_tightens_for_fast_hosts() {
        let health = AddonHealth::default();
        let origin = "https://fast.example.com";
        // Cold host respects default_timeout (8s) even when caller passes a larger max_budget (20s).
        let cold = health.before_request(origin, Duration::from_secs(20)).unwrap();
        assert_eq!(cold.timeout, Duration::from_secs(8));
        for _ in 0..6 {
            health.record_success(origin, Duration::from_millis(150));
        }
        let permit = health.before_request(origin, Duration::from_secs(8)).unwrap();
        assert_eq!(permit.timeout, Duration::from_millis(2_500), "fast host tightens to min adaptive timeout");
    }

    #[test]
    fn shared_host_addons_have_isolated_health_keys_without_exposing_tokens() {
        let a_manifest = "https://proxy.example.invalid/addon-a/secret-tok-1/manifest.json";
        let a_stream = "https://proxy.example.invalid/addon-a/secret-tok-1/stream/series/tt1%3A1%3A1.json";
        let b_stream = "https://proxy.example.invalid/addon-b/secret-tok-2/stream/series/tt1%3A1%3A1.json";
        let root_stream = "https://proxy.example.invalid/stream/series/tt1%3A1%3A1.json";

        let ka = AddonHealth::origin_key(a_manifest);
        assert_eq!(ka, AddonHealth::origin_key(a_stream));
        let kb = AddonHealth::origin_key(b_stream);
        assert_ne!(ka, kb);
        assert!(!ka.contains("secret-tok-1") && !kb.contains("secret-tok-2"));
        assert_eq!(AddonHealth::origin_key(root_stream), "https://proxy.example.invalid");

        let health = AddonHealth::new(HealthConfig { failure_threshold: 2, ..HealthConfig::default() });
        health.record_failure(&ka, true);
        health.record_failure(&ka, true);
        assert_eq!(health.circuit_state(a_manifest), CircuitStateKind::Open);
        assert_eq!(health.circuit_state(b_stream), CircuitStateKind::Closed);
    }

    #[test]
    fn hedged_execution_returns_fast_secondary_on_slow_primary() {
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        rt.block_on(async {
            let calls = Arc::new(AtomicUsize::new(0));
            let res = execute_hedged(
                Duration::from_secs(2),
                Some(Duration::from_millis(30)),
                || true,
                || {
                    let n = calls.fetch_add(1, Ordering::SeqCst);
                    async move {
                        if n == 0 {
                            tokio::time::sleep(Duration::from_secs(5)).await;
                            Ok::<&str, &str>("slow")
                        } else {
                            tokio::time::sleep(Duration::from_millis(10)).await;
                            Ok::<&str, &str>("fast-hedge")
                        }
                    }
                },
                || "timeout",
            )
            .await;
            assert_eq!(res, Ok("fast-hedge"));
            assert_eq!(calls.load(Ordering::SeqCst), 2);
        });
    }

    #[test]
    fn health_partitions_stream_and_other_resource_classes_with_stream_defaults() {
        let health = AddonHealth::default();
        let manifest_url = "https://addon.example.invalid/manifest.json";
        let other_k = AddonHealth::other_key(manifest_url);
        let stream_k = AddonHealth::stream_key(manifest_url);
        assert_ne!(other_k, stream_k);

        // Many fast manifest replies must NOT collapse stream cold timeout (10s) to 2.5s.
        for _ in 0..8 {
            health.record_success(&other_k, Duration::from_millis(40));
        }
        let other_budget = health.before_request(&other_k, Duration::from_secs(20)).unwrap();
        assert_eq!(other_budget.timeout, Duration::from_millis(2_500));

        let cold_stream = health.before_request(&stream_k, Duration::from_secs(20)).unwrap();
        assert_eq!(cold_stream.timeout, Duration::from_secs(10), "cold stream must use 10s default");

        // Warm fast stream replies clamp at 6s min adaptive timeout and >= 2500ms hedge delay.
        for _ in 0..10 {
            health.record_success(&stream_k, Duration::from_millis(120));
        }
        let warm_stream = health.before_request(&stream_k, Duration::from_secs(20)).unwrap();
        assert_eq!(warm_stream.timeout, Duration::from_secs(6));
        assert_eq!(warm_stream.hedge_after, Some(Duration::from_millis(2_500)));

        // Stream failure threshold is 4 (3 failures keep Closed, 4th opens stream while other stays Closed).
        for _ in 0..3 {
            health.record_failure(&stream_k, true);
        }
        assert_eq!(health.circuit_state(&stream_k), CircuitStateKind::Closed);
        health.record_failure(&stream_k, true);
        assert_eq!(health.circuit_state(&stream_k), CircuitStateKind::Open);
        assert_eq!(health.circuit_state(&other_k), CircuitStateKind::Closed);
        assert!(health.is_stream_circuit_open(manifest_url));

        let (allows, _) = health.stream_priority(manifest_url);
        assert!(!allows);

        // clear() resets health circuits.
        health.clear();
        assert!(!health.is_stream_circuit_open(manifest_url));
        assert!(health.stream_priority(manifest_url).0);
    }

    #[test]
    fn fan_out_streams_excludes_addon_from_failed_when_another_id_succeeds() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        rt.block_on(async {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let base = format!("http://{}", listener.local_addr().unwrap());
            tokio::spawn(async move {
                while let Ok((mut sock, _)) = listener.accept().await {
                    tokio::spawn(async move {
                        let mut buf = vec![0u8; 4096];
                        let n = sock.read(&mut buf).await.unwrap_or(0);
                        let req = String::from_utf8_lossy(&buf[..n]);
                        let res = if req.contains("tt0000001") {
                            let body = r#"{"streams":[{"name":"AddonA","title":"1080p","url":"https://cdn.example.invalid/a.mkv"}]}"#;
                            format!(
                                "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                                body.len()
                            )
                        } else {
                            "HTTP/1.1 500 Internal Server Error\r\ncontent-length: 0\r\nconnection: close\r\n\r\n"
                                .to_owned()
                        };
                        let _ = sock.write_all(res.as_bytes()).await;
                    });
                }
            });

            let client = AddonClient::new();
            let manifest_url = format!("{base}/manifest.json");
            let jobs = vec![
                StreamJob {
                    addon_name: "AddonA".into(),
                    manifest_url: manifest_url.clone(),
                    kind: "series".into(),
                    video_id: "kitsu:99:1".into(),
                },
                StreamJob {
                    addon_name: "AddonA".into(),
                    manifest_url: manifest_url.clone(),
                    kind: "series".into(),
                    video_id: "tt0000001:1:1".into(),
                },
                StreamJob {
                    addon_name: "AddonFail".into(),
                    manifest_url,
                    kind: "series".into(),
                    video_id: "kitsu:88:1".into(),
                },
            ];
            let res = fan_out_streams(
                &client,
                &jobs,
                StreamFilter::default(),
                None,
                &FanOutConfig::default(),
                |_| {},
            )
            .await;
            assert_eq!(res.streams.len(), 1);
            assert_eq!(res.failed_addons, vec!["AddonFail".to_string()]);
        });
    }
}
