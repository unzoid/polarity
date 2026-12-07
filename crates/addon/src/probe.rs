//! A look at a stream before the player gets it. Some add-ons redirect to a CDN
//! link created on demand, and that link can answer 400 for a moment until it's
//! ready; mpv gives up on the first error ("loading failed"). And when the file
//! can't be served at all, some add-ons redirect to a short "failed" /
//! "downloading" clip instead of an error. So: follow the redirects, retry a
//! not-ready link a few times, spot those clips, and hand the player the warmed
//! final link.
//!
//! Every step is reported as a [`ProbeEvent`] while it happens, for the player's
//! loading screen. Events name hosts only, never paths or queries: add-on and
//! CDN links often carry account tokens or the add-on's config there.

use std::collections::hash_map::DefaultHasher;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::sync::{Arc, LazyLock, Mutex, PoisonError};
use std::time::{Duration, Instant};

use reqwest::{header, StatusCode, Url};
use serde::Serialize;

pub use crate::net_guard::host_label;
use crate::net_guard::{
    is_always_blocked_url, is_blocked_error, is_non_public_host_literal, is_redirect_blocked, is_this_machine,
    NoMetadataIpResolver, PublicIpResolver,
};

fn build_probe_client(connect_timeout: Duration, public_only: bool) -> Option<reqwest::Client> {
    let builder = reqwest::Client::builder()
        .connect_timeout(connect_timeout)
        .tcp_nodelay(true)
        .tcp_keepalive(Duration::from_secs(30))
        .http2_adaptive_window(true)
        .http2_keep_alive_interval(Duration::from_secs(25))
        .http2_keep_alive_timeout(Duration::from_secs(10))
        .http2_keep_alive_while_idle(true)
        .pool_idle_timeout(Duration::from_secs(60))
        .pool_max_idle_per_host(6)
        .user_agent("mpv")
        // Followed by hand, so each hop can be reported.
        .redirect(reqwest::redirect::Policy::none());
    let builder = if public_only {
        builder.dns_resolver(Arc::new(PublicIpResolver::new(connect_timeout)))
    } else {
        builder.dns_resolver(Arc::new(NoMetadataIpResolver::new(connect_timeout)))
    };
    builder.build().ok()
}

/// Shared probe clients so readiness checks and playback probes reuse TLS state and connection pools,
/// with DNS pinning via `PublicIpResolver` (for public origins) or `NoMetadataIpResolver` (for direct LAN/local origins).
static HTTP_PUBLIC: LazyLock<Option<reqwest::Client>> =
    LazyLock::new(|| build_probe_client(Duration::from_secs(8), true));
static HTTP_PUBLIC_FAST: LazyLock<Option<reqwest::Client>> = LazyLock::new(|| build_probe_client(READY_DEADLINE, true));
static HTTP_LOCAL: LazyLock<Option<reqwest::Client>> =
    LazyLock::new(|| build_probe_client(Duration::from_secs(8), false));
static HTTP_LOCAL_FAST: LazyLock<Option<reqwest::Client>> = LazyLock::new(|| build_probe_client(READY_DEADLINE, false));

pub(crate) fn shared_client(connect_timeout: Duration, public_only: bool) -> Option<reqwest::Client> {
    match (public_only, connect_timeout <= READY_DEADLINE) {
        (true, true) => HTTP_PUBLIC_FAST.clone(),
        (true, false) => HTTP_PUBLIC.clone(),
        (false, true) => HTTP_LOCAL_FAST.clone(),
        (false, false) => HTTP_LOCAL.clone(),
    }
}

/// How long a successful probe/readiness resolution is memoized so pressing Play right after
/// `readiness()` skips repeating the full redirect + range chain (0 extra RTTs) without holding
/// onto short-lived signed redirect URLs for minutes.
pub const PROBE_CACHE_TTL: Duration = Duration::from_secs(45);
const PROBE_CACHE_MAX: usize = 64;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct ProbeCacheKey(u64, u64);

fn probe_cache_key(url: &str, headers: &[(String, String)], placeholders: bool) -> ProbeCacheKey {
    let mut sorted: Vec<(&str, &str)> = headers.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    sorted.sort_unstable();

    let mut h1 = DefaultHasher::new();
    0x9e37_79b9_7f4a_7c15u64.hash(&mut h1);
    url.hash(&mut h1);
    placeholders.hash(&mut h1);
    sorted.hash(&mut h1);

    let mut h2 = DefaultHasher::new();
    0xbf58_476d_1ce4_e5b9u64.hash(&mut h2);
    url.len().hash(&mut h2);
    url.hash(&mut h2);
    placeholders.hash(&mut h2);
    sorted.hash(&mut h2);

    ProbeCacheKey(h1.finish(), h2.finish())
}

#[derive(Clone)]
struct CachedProbe {
    input_url: String,
    final_url: String,
    response_event: ProbeEvent,
    expires_at: Instant,
    tick: u64,
}

#[derive(Default)]
struct ProbeCache {
    entries: HashMap<ProbeCacheKey, CachedProbe>,
    tick: u64,
}

static PROBE_CACHE: LazyLock<Mutex<ProbeCache>> = LazyLock::new(|| Mutex::new(ProbeCache::default()));

fn cache_get(key: ProbeCacheKey) -> Option<CachedProbe> {
    let now = Instant::now();
    let mut cache = PROBE_CACHE.lock().unwrap_or_else(PoisonError::into_inner);
    cache.tick = cache.tick.wrapping_add(1);
    let tick = cache.tick;
    let entry = cache.entries.get_mut(&key)?;
    if now >= entry.expires_at {
        cache.entries.remove(&key);
        return None;
    }
    entry.tick = tick;
    Some(entry.clone())
}

fn cache_put(key: ProbeCacheKey, input_url: String, final_url: String, response_event: ProbeEvent) {
    let now = Instant::now();
    let mut cache = PROBE_CACHE.lock().unwrap_or_else(PoisonError::into_inner);
    cache.tick = cache.tick.wrapping_add(1);
    let tick = cache.tick;
    if cache.entries.len() >= PROBE_CACHE_MAX && !cache.entries.contains_key(&key) {
        cache.entries.retain(|_, v| now < v.expires_at);
        if cache.entries.len() >= PROBE_CACHE_MAX {
            if let Some((&oldest, _)) = cache.entries.iter().min_by_key(|(_, v)| v.tick) {
                cache.entries.remove(&oldest);
            }
        }
    }
    cache
        .entries
        .insert(key, CachedProbe { input_url, final_url, response_event, expires_at: now + PROBE_CACHE_TTL, tick });
}

/// Drops any memoized probe entry for `(url, headers)` (e.g., if playback fails and retries).
pub fn invalidate(url: &str, headers: &[(String, String)]) {
    let mut cache = PROBE_CACHE.lock().unwrap_or_else(PoisonError::into_inner);
    cache.entries.remove(&probe_cache_key(url, headers, true));
    cache.entries.remove(&probe_cache_key(url, headers, false));
}

/// Drops every memoized probe entry whose input URL or resolved `final_url` matches `url`.
/// Called on mid-watch stream errors / premature EOF so retries re-resolve fresh signed URLs.
pub fn invalidate_url(url: &str) {
    if url.is_empty() {
        return;
    }
    let mut cache = PROBE_CACHE.lock().unwrap_or_else(PoisonError::into_inner);
    cache.entries.retain(|_, v| v.input_url != url && v.final_url != url);
}

/// Clears all memoized probe results.
pub fn clear_cache() {
    PROBE_CACHE.lock().unwrap_or_else(PoisonError::into_inner).entries.clear();
}

/// One step of the probe, as it happens.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum ProbeEvent {
    /// A request went out; `attempt` counts tries of the whole chain, from 1.
    Request { host: String, attempt: u32 },
    /// The server sent us on to another link.
    Redirect { from: String, to: String, status: u16, ms: u64 },
    /// The server answered (not a redirect).
    Response {
        host: String,
        status: u16,
        /// "Not Found", "Service Unavailable"…
        reason: Option<String>,
        /// Without parameters: `video/x-matroska`.
        content_type: Option<String>,
        /// Container or payload sniffed from the first 1 KB without extra RTT (e.g. `matroska`, `mp4 (dvhe)`, `hls`, `html`).
        #[serde(skip_serializing_if = "Option::is_none")]
        container: Option<String>,
        /// The whole file's size in bytes, when the server says.
        size: Option<u64>,
        ms: u64,
    },
    /// Waiting before the next try: the link may not be ready yet.
    Retry { after_ms: u64 },
    /// No answer at all (name lookup, connection, TLS, timeout). The player still
    /// tries the link itself and reports its own error.
    Unreachable { host: String, error: String, ms: u64 },
    /// Not checked (a server on this machine answers for itself).
    Skipped { reason: String },
}

/// Timings of a probe. [`Probe::default`] is what the app uses; tests shorten it.
#[derive(Debug, Clone)]
pub struct Probe {
    /// Waits between tries while a fresh link gets ready.
    pub retry_after: Vec<Duration>,
    pub connect_timeout: Duration,
    pub timeout: Duration,
    /// The whole check, retries and redirects included: past it the player tries the link as it is
    /// (a slow server answering 503 four times could otherwise hold playback for over a minute).
    pub deadline: Duration,
    /// Sent with every request, redirects included (`polar_player::headers` picks them).
    pub headers: Vec<(String, String)>,
    /// Whether a small video counts as a "not ready yet" clip: yes for an add-on's stream for a title,
    /// no for a link the user chose (Watch a Link), which may well be a short video (#474).
    pub placeholders: bool,
}

impl Default for Probe {
    fn default() -> Self {
        Self {
            // About 2.6 s in all for faster failover while still tolerating CDN warm-up.
            retry_after: [300, 800, 1500].map(Duration::from_millis).to_vec(),
            connect_timeout: Duration::from_secs(8),
            timeout: Duration::from_secs(20),
            deadline: Duration::from_secs(25),
            headers: Vec::new(),
            placeholders: true,
        }
    }
}

/// Whether a source's link would start playing now (#21), from one look at it ahead of time:
/// the same request pressing Play makes, once, with a short deadline and no retries.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "state", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum Readiness {
    /// It answered with the video, `ms` after the request went out (redirects included).
    Ready { ms: u64 },
    /// It didn't: why, in a few plain words ("Not ready at the source", "Didn't answer").
    NotReady { reason: String },
    /// No answer before [`READY_DEADLINE`]. Not a failure: a server that opens the file on demand
    /// can take seconds for the first byte, and the player waits far longer than this check.
    Slow { ms: u64 },
    /// Not checked (not a web link).
    Unchecked,
}

/// How long a readiness check waits: a link slower than this isn't "ready to play".
pub const READY_DEADLINE: Duration = Duration::from_secs(3);

/// One look at `url` with the player's `headers`: see [`Readiness`].
pub async fn readiness(url: &str, headers: Vec<(String, String)>) -> Readiness {
    let probe = Probe {
        retry_after: Vec::new(),
        connect_timeout: READY_DEADLINE,
        timeout: READY_DEADLINE,
        deadline: READY_DEADLINE,
        headers,
        placeholders: true,
    };
    probe.readiness(url).await
}

impl Probe {
    /// [`readiness`] with these timings (tests shorten them). A server on this machine is
    /// checked too: it's quick, and a self-hosted one is a source like any other.
    pub async fn readiness(&self, url: &str) -> Readiness {
        let Ok(start) = Url::parse(url) else { return Readiness::Unchecked };
        let input_url = start.as_str().to_owned();
        let key = probe_cache_key(&input_url, &self.headers, self.placeholders);
        if cache_get(key).is_some() {
            return Readiness::Ready { ms: 0 };
        }
        let started = Instant::now();
        let mut events = Vec::new();
        let result = self.check(start, &mut |e| events.push(e)).await;
        let outcome = judge(result.clone(), &events, ms(started));
        if matches!(outcome, Readiness::Ready { .. }) {
            if let Ok(final_url) = result {
                if let Some(resp) = events.iter().rev().find(|e| matches!(e, ProbeEvent::Response { .. })) {
                    cache_put(key, input_url, final_url, resp.clone());
                }
            }
        }
        outcome
    }
}

/// What a probe's outcome and steps say about the link being ready.
fn judge(result: Result<String, String>, events: &[ProbeEvent], ms: u64) -> Readiness {
    let not_ready = |reason: &str| Readiness::NotReady { reason: reason.into() };
    let response = events.iter().rev().find_map(|e| match e {
        ProbeEvent::Response { status, content_type, container, .. } => {
            Some((*status, content_type.as_deref(), container.as_deref()))
        }
        _ => None,
    });
    match (result, events.last()) {
        (Err(why), _) if why.contains("placeholder") => not_ready("Not ready at the source"),
        (Err(why), _) if why.contains("page, not a video") => not_ready("Answered with a page, not a video"),
        (Err(_), _) => match response {
            Some((status, _, _)) => Readiness::NotReady { reason: format!("The link answered {status}") },
            None => not_ready("Didn't answer"),
        },
        (Ok(_), Some(ProbeEvent::Skipped { .. })) | (Ok(_), None) => Readiness::Unchecked,
        (Ok(_), Some(ProbeEvent::Unreachable { error, .. })) if error == LATE || error.starts_with("timed out") => {
            Readiness::Slow { ms }
        }
        (Ok(_), Some(ProbeEvent::Unreachable { .. })) => not_ready("Didn't answer"),
        (Ok(_), _) => match response {
            Some((_, Some(t), c)) if is_page(t) && !matches!(c, Some("hls" | "dash")) => {
                not_ready("Answered with a page, not a video")
            }
            Some((_, t, Some(c))) if is_sniffed_page(c) && !t.is_some_and(is_manifest_content_type) => {
                not_ready("Answered with a page, not a video")
            }
            Some(_) => Readiness::Ready { ms },
            None => Readiness::Unchecked,
        },
    }
}

/// Explicit HLS or DASH manifest MIME types that must never be treated as web/XML error pages.
fn is_manifest_content_type(content_type: &str) -> bool {
    let lower;
    let t = if content_type.bytes().any(|b| b.is_ascii_uppercase()) {
        lower = content_type.to_ascii_lowercase();
        lower.as_str()
    } else {
        content_type
    };
    t.contains("mpegurl") || t.contains("dash+xml")
}

/// A web page or an API's answer rather than something to play. HLS and DASH manifests are text and
/// XML too, and play.
fn is_page(content_type: &str) -> bool {
    if is_manifest_content_type(content_type) {
        return false;
    }
    let lower;
    let t = if content_type.bytes().any(|b| b.is_ascii_uppercase()) {
        lower = content_type.to_ascii_lowercase();
        lower.as_str()
    } else {
        content_type
    };
    t.starts_with("text/") || t.contains("json") || t.contains("xml")
}

/// What [`ProbeEvent::Unreachable`] says when the check's deadline passed before an answer.
const LATE: &str = "no answer in time";

/// Smaller than real shorts/episodes (status clips are ~100 KB; 3–5 min shorts are 4–9 MB).
const PLACEHOLDER_MAX_BYTES: u64 = 2 * 1024 * 1024;
const MAX_REDIRECTS: usize = 10;

/// The URL the player should open, or why this source won't play (in plain words).
/// `headers` are the add-on's, as the player will send them; `placeholders`: see [`Probe::placeholders`].
pub async fn prepare(
    url: &str,
    headers: Vec<(String, String)>,
    placeholders: bool,
    on: impl FnMut(ProbeEvent),
) -> Result<String, String> {
    Probe { headers, placeholders, ..Probe::default() }.run(url, on).await
}

impl Probe {
    pub async fn run(&self, url: &str, mut on: impl FnMut(ProbeEvent)) -> Result<String, String> {
        let Ok(start) = Url::parse(url) else { return Ok(url.to_owned()) };
        if is_this_machine(&start) {
            on(ProbeEvent::Skipped { reason: "a server on this computer".into() });
            return Ok(url.to_owned());
        }
        let input_url = start.as_str().to_owned();
        let key = probe_cache_key(&input_url, &self.headers, self.placeholders);
        if let Some(hit) = cache_get(key) {
            on(ProbeEvent::Request { host: host_label(&start), attempt: 1 });
            on(hit.response_event);
            return Ok(hit.final_url);
        }
        let mut last_event: Option<ProbeEvent> = None;
        let res = self
            .check(start, &mut |e| {
                last_event = Some(e.clone());
                on(e);
            })
            .await;
        if let (Ok(ref final_url), Some(ProbeEvent::Response { status, .. })) = (&res, &last_event) {
            if (200..300).contains(status) {
                cache_put(key, input_url, final_url.clone(), last_event.unwrap());
            }
        }
        res
    }

    /// [`Probe::run`] without the shortcut for servers on this machine (tests serve from one).
    async fn check(&self, start: Url, on: &mut impl FnMut(ProbeEvent)) -> Result<String, String> {
        if !matches!(start.scheme(), "http" | "https") {
            return Err("The source sent the player to a link it doesn't open. Choose another source.".into());
        }
        if is_always_blocked_url(&start) {
            return Err("The source points to a private or local network address. Choose another source.".into());
        }
        let origin_is_local = is_non_public_host_literal(&start);
        let Some(http) = shared_client(self.connect_timeout, !origin_is_local) else {
            return Ok(start.into());
        };

        let clamped_deadline = self.deadline.min(Duration::from_secs(3600));
        let until =
            Instant::now().checked_add(clamped_deadline).unwrap_or_else(|| Instant::now() + Duration::from_secs(25));
        let late = |url: &Url, on: &mut dyn FnMut(ProbeEvent)| {
            on(ProbeEvent::Unreachable {
                host: host_label(url),
                error: LATE.into(),
                ms: clamped_deadline.as_millis() as u64,
            });
            Ok(url.to_string())
        };
        let mut last = None;
        let mut last_unreachable: Option<Url> = None;
        let mut next_retry_override: Option<Duration> = None;
        let mut start_non_public: Option<bool> = origin_is_local.then_some(true);
        'attempts: for attempt in 0..=self.retry_after.len() {
            if attempt > 0 {
                let wait = next_retry_override.take().unwrap_or(self.retry_after[attempt - 1]);
                if Instant::now().checked_add(wait).is_none_or(|t| t >= until) {
                    if last.is_none() {
                        if let Some(fallback) = last_unreachable.take() {
                            return Ok(fallback.into());
                        }
                    }
                    break;
                }
                on(ProbeEvent::Retry { after_ms: wait.as_millis() as u64 });
                tokio::time::sleep(wait).await;
            }
            let mut url = start.clone();
            on(ProbeEvent::Request { host: host_label(&url), attempt: attempt as u32 + 1 });
            let mut hops = 0;
            let mut send_range = true;
            let (res, took) = loop {
                let sent = Instant::now();
                let Some(left) = until.checked_duration_since(sent).filter(|d| !d.is_zero()) else {
                    return late(&url, on);
                };
                // Enforce the tighter of remaining deadline and per-request timeout.
                let req_timeout = left.min(self.timeout);
                let mut req = http.get(url.clone()).timeout(req_timeout);
                if send_range {
                    req = req.header(header::RANGE, "bytes=0-1023");
                }
                let cross_origin = !same_origin(&start, &url);
                for (k, v) in &self.headers {
                    if cross_origin && is_sensitive_auth_header(k) {
                        continue;
                    }
                    req = req.header(k.as_str(), v.as_str());
                }
                let mut res = match req.send().await {
                    Ok(r) => r,
                    Err(e) => {
                        if is_blocked_error(&e) {
                            return Err(
                                "The source points to a private or local network address. Choose another source."
                                    .into(),
                            );
                        }
                        on(ProbeEvent::Unreachable { host: host_label(&url), error: describe(&e), ms: ms(sent) });
                        // Retry transient connect/TLS/timeout errors within the probe deadline before
                        // falling back to handing the URL directly to the player.
                        let can_retry = is_transient_send_error(&e)
                            && self
                                .retry_after
                                .get(attempt)
                                .is_some_and(|wait| Instant::now().checked_add(*wait).is_some_and(|t| t < until));
                        if can_retry {
                            last_unreachable = Some(url.clone());
                            continue 'attempts;
                        }
                        // Unreachable from here: let the player try, it reports its own error.
                        return Ok(url.into());
                    }
                };
                let status = res.status();
                if status == StatusCode::RANGE_NOT_SATISFIABLE && send_range {
                    // Server rejected byte-range on a dynamic stream: retry once without Range.
                    send_range = false;
                    continue;
                }
                let next = status
                    .is_redirection()
                    .then(|| res.headers().get(header::LOCATION)?.to_str().ok().and_then(|l| url.join(l).ok()))
                    .flatten();
                let Some(next) = next else { break (res, ms(sent)) };
                // Drain small redirect bodies so HTTP/1.1 keep-alive connections return to the pool.
                if res.content_length().is_some_and(|n| n > 0 && n <= 4096) {
                    let _ = tokio::time::timeout(Duration::from_millis(50), async {
                        while let Ok(Some(_)) = res.chunk().await {}
                    })
                    .await;
                }
                // The player opens whatever this ends on: a file, a share or one of mpv's own protocols never.
                if !matches!(next.scheme(), "http" | "https") {
                    return Err("The source sent the player to a link it doesn't open. Choose another source.".into());
                }
                let lookup_timeout =
                    until.checked_duration_since(Instant::now()).unwrap_or(Duration::ZERO).min(self.connect_timeout);
                if is_redirect_blocked(&start, &mut start_non_public, &next, lookup_timeout).await {
                    return Err(
                        "The source redirected to a private or local network address. Choose another source.".into()
                    );
                }
                hops += 1;
                if hops > MAX_REDIRECTS {
                    return Err(
                        "The source sent the player round in circles (too many redirects). Choose another source."
                            .into(),
                    );
                }
                on(ProbeEvent::Redirect {
                    from: host_label(&url),
                    to: host_label(&next),
                    status: status.as_u16(),
                    ms: ms(sent),
                });
                url = next;
            };
            let status = res.status();
            let ctype = content_type(&res);
            let size = total_size(&res);
            let retry_after_hdr = res
                .headers()
                .get(header::RETRY_AFTER)
                .and_then(|v| v.to_str().ok())
                .and_then(|s| s.trim().parse::<u64>().ok())
                .map(|secs| Duration::from_secs(secs).min(clamped_deadline));
            let drain_small_206 =
                status == StatusCode::PARTIAL_CONTENT && res.content_length().is_some_and(|n| n <= 1024);
            let sniffed = if status.is_success() {
                sniff_head(res, until.checked_duration_since(Instant::now()), drain_small_206).await
            } else {
                None
            };
            let is_video = ctype.as_deref().is_some_and(|t| t.starts_with("video/"))
                || sniffed.as_ref().is_some_and(SniffedContainer::is_video);
            let placeholder = self.placeholders && is_video && size.is_some_and(|n| n < PLACEHOLDER_MAX_BYTES);
            let is_manifest_mime = ctype.as_deref().is_some_and(is_manifest_content_type);
            let is_page_response = !is_manifest_mime
                && !sniffed.as_ref().is_some_and(SniffedContainer::is_manifest)
                && (sniffed.as_ref().is_some_and(SniffedContainer::is_error_page)
                    || ctype.as_deref().is_some_and(is_page));
            let container = sniffed.as_ref().map(|s| s.label());
            on(ProbeEvent::Response {
                host: host_label(&url),
                status: status.as_u16(),
                reason: status.canonical_reason().map(str::to_owned),
                content_type: ctype,
                container: container.clone(),
                size,
                ms: took,
            });
            if status.is_success() {
                if placeholder {
                    return Err(
                        "This source isn't ready (it sent a placeholder clip instead of the video). Choose another source."
                            .into(),
                    );
                }
                if is_page_response {
                    return Err("The source answered with a web page, not a video. Choose another source.".into());
                }
                return Ok(url.into());
            }
            // Permanent client/server errors won't change by waiting.
            if matches!(
                status,
                StatusCode::UNAUTHORIZED
                    | StatusCode::FORBIDDEN
                    | StatusCode::NOT_FOUND
                    | StatusCode::METHOD_NOT_ALLOWED
                    | StatusCode::GONE
                    | StatusCode::URI_TOO_LONG
                    | StatusCode::RANGE_NOT_SATISFIABLE
                    | StatusCode::UNPROCESSABLE_ENTITY
                    | StatusCode::UNAVAILABLE_FOR_LEGAL_REASONS
                    | StatusCode::NOT_IMPLEMENTED
            ) {
                return Err(format!("The source answered {status}. Choose another source."));
            }
            if matches!(status, StatusCode::TOO_MANY_REQUESTS | StatusCode::SERVICE_UNAVAILABLE) {
                next_retry_override = retry_after_hdr;
            }
            last = Some(status);
            last_unreachable = None;
        }
        if last.is_none() {
            if let Some(fallback) = last_unreachable {
                return Ok(fallback.into());
            }
        }
        Err(match last {
            Some(s) => {
                format!("The source kept answering {s}. Choose another source, or try this one again in a minute.")
            }
            None => "The source didn't answer.".into(),
        })
    }
}

fn ms(since: Instant) -> u64 {
    since.elapsed().as_millis() as u64
}

fn is_transient_send_error(e: &reqwest::Error) -> bool {
    e.is_timeout() || e.is_connect() || e.is_request() || e.is_body()
}

fn same_origin(a: &Url, b: &Url) -> bool {
    a.scheme() == b.scheme() && a.host_str() == b.host_str() && a.port_or_known_default() == b.port_or_known_default()
}

fn is_sensitive_auth_header(name: &str) -> bool {
    name.eq_ignore_ascii_case("authorization")
        || name.eq_ignore_ascii_case("cookie")
        || name.eq_ignore_ascii_case("proxy-authorization")
}

/// A transport error in a few words, without the URL reqwest puts in its message.
fn describe(e: &reqwest::Error) -> String {
    let kind = if e.is_timeout() {
        "timed out"
    } else if e.is_connect() {
        "couldn't connect"
    } else {
        "request failed"
    };
    // The innermost cause says what actually happened ("Connection refused",
    // "failed to lookup address information", "invalid peer certificate").
    let mut inner = None;
    let mut cause = std::error::Error::source(e);
    while let Some(c) = cause {
        inner = Some(c);
        cause = c.source();
    }
    match inner.map(|c| c.to_string()).filter(|d| !d.contains("://")) {
        Some(detail) => format!("{kind}: {detail}"),
        None => kind.to_owned(),
    }
}

/// Container or masquerading error payload detected from the first 1 KB of the stream probe.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SniffedContainer {
    Matroska,
    Webm,
    /// MP4/MOV container with optional notable ISO BMFF brand (`dvhe`/`dvh1`/`dby1`/`av01`).
    Mp4 {
        brand: Option<String>,
    },
    MpegTs,
    Hls,
    Dash,
    Avi,
    Flv,
    Ogg,
    /// HTML or JSON error page sent with a misleading 200/206 `application/octet-stream` or `video/*` header.
    ErrorPage(&'static str),
}

impl SniffedContainer {
    pub fn label(&self) -> String {
        match self {
            Self::Mp4 { brand: Some(b) } => format!("mp4 ({b})"),
            Self::Mp4 { brand: None } => "mp4".into(),
            Self::ErrorPage(kind) => (*kind).into(),
            _ => match self {
                Self::Matroska => "matroska",
                Self::Webm => "webm",
                Self::MpegTs => "mpegts",
                Self::Hls => "hls",
                Self::Dash => "dash",
                Self::Avi => "avi",
                Self::Flv => "flv",
                Self::Ogg => "ogg",
                _ => unreachable!(),
            }
            .into(),
        }
    }

    pub fn is_video(&self) -> bool {
        !self.is_manifest() && !self.is_error_page()
    }

    pub fn is_manifest(&self) -> bool {
        matches!(self, Self::Hls | Self::Dash)
    }

    pub fn is_error_page(&self) -> bool {
        matches!(self, Self::ErrorPage(_))
    }
}

fn is_sniffed_page(label: &str) -> bool {
    matches!(label, "html" | "json" | "xml")
}

fn needs_more_sniff_bytes(buf: &[u8]) -> bool {
    if buf.len() >= 1024 {
        return false;
    }
    // MPEG-TS (188-byte packets) / BDAV M2TS (192-byte packets) require >= 197 bytes for sync verification.
    if buf.first() == Some(&0x47) || buf.get(4) == Some(&0x47) {
        return buf.len() < 197;
    }
    // XML / DASH manifests (`<?xml ...><!-- ... --><MPD ...>`) may have `<MPD` past byte 32.
    let no_bom = buf.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(buf);
    let trimmed = no_bom.iter().position(|b| !b.is_ascii_whitespace()).map(|i| &no_bom[i..]).unwrap_or(&[]);
    if trimmed.is_empty() || trimmed.starts_with(b"<") {
        let head = String::from_utf8_lossy(trimmed);
        let low = head.to_ascii_lowercase();
        if low.contains("<mpd")
            || low.starts_with("<!doctype html")
            || low.starts_with("<html")
            || low.starts_with("<head")
        {
            return false;
        }
        return true;
    }
    false
}

/// Read at most 1024 bytes from an already-opened probe response (zero extra RTT).
///
/// For `206 Partial Content` responses of `<= 1024` bytes (`drain_small_206 = true`), drains the
/// full small range so HTTP/1.1 keep-alive connections return cleanly to the pool and BDAV M2TS
/// sync checks (`>= 197` bytes) always have enough bytes. For `200 OK` (potentially gigabytes),
/// stops early once enough magic bytes are read (keeping up to 1024 bytes for XML/DASH/MPEG-TS).
async fn sniff_head(
    mut res: reqwest::Response,
    budget: Option<Duration>,
    drain_small_206: bool,
) -> Option<SniffedContainer> {
    let wait = budget?.min(Duration::from_millis(500));
    if wait.is_zero() {
        return None;
    }
    let mut buf = Vec::with_capacity(1024);
    let _ = tokio::time::timeout(wait, async {
        while buf.len() < 1024 {
            let Ok(Some(chunk)) = res.chunk().await else { break };
            buf.extend_from_slice(&chunk[..(1024 - buf.len()).min(chunk.len())]);
            if !drain_small_206 && buf.len() >= 32 && !needs_more_sniff_bytes(&buf) {
                break;
            }
        }
        if drain_small_206 {
            // Ensure EOF is consumed so hyper returns the HTTP/1.1 connection to the pool.
            let _ = res.chunk().await;
        }
    })
    .await;
    sniff_container(&buf)
}

/// Inspect magic bytes from the start of a stream response.
pub fn sniff_container(bytes: &[u8]) -> Option<SniffedContainer> {
    if bytes.len() < 4 {
        return None;
    }
    if bytes.starts_with(&[0x1A, 0x45, 0xDF, 0xA3]) {
        let is_webm = bytes.windows(4).any(|w| w.eq_ignore_ascii_case(b"webm"));
        return Some(if is_webm { SniffedContainer::Webm } else { SniffedContainer::Matroska });
    }
    if bytes.len() >= 12 && &bytes[4..8] == b"ftyp" {
        let end = (u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) as usize).clamp(12, bytes.len());
        let notable = [b"dby1", b"dvhe", b"dvh1", b"av01"];
        let brand = std::iter::once(&bytes[8..12])
            .chain(bytes.get(16..end).unwrap_or(&[]).as_chunks::<4>().0.iter().map(|c| c.as_slice()))
            .find(|c| notable.iter().any(|b| b.as_slice() == *c))
            .map(|c| String::from_utf8_lossy(c).into_owned());
        return Some(SniffedContainer::Mp4 { brand });
    }
    if bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"AVI " {
        return Some(SniffedContainer::Avi);
    }
    if bytes.starts_with(b"FLV") {
        return Some(SniffedContainer::Flv);
    }
    if bytes.starts_with(b"OggS") {
        return Some(SniffedContainer::Ogg);
    }
    if (bytes.len() >= 189 && bytes[0] == 0x47 && bytes[188] == 0x47)
        || (bytes.len() >= 197 && bytes[4] == 0x47 && bytes[196] == 0x47)
    {
        return Some(SniffedContainer::MpegTs);
    }
    let bytes_no_bom = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    let trimmed = bytes_no_bom.iter().position(|b| !b.is_ascii_whitespace()).map(|i| &bytes_no_bom[i..]).unwrap_or(&[]);
    let head = String::from_utf8_lossy(&trimmed[..trimmed.len().min(1024)]);
    let low = head.to_ascii_lowercase();
    if low.starts_with("#extm3u") {
        Some(SniffedContainer::Hls)
    } else if low.contains("<mpd") {
        Some(SniffedContainer::Dash)
    } else if low.starts_with("<!doctype html") || low.starts_with("<html") || low.starts_with("<head") {
        Some(SniffedContainer::ErrorPage("html"))
    } else if low.starts_with("<?xml") {
        Some(SniffedContainer::ErrorPage("xml"))
    } else if trimmed.starts_with(b"{") && head.contains(':') && head.contains('"') {
        Some(SniffedContainer::ErrorPage("json"))
    } else {
        None
    }
}

fn content_type(res: &reqwest::Response) -> Option<String> {
    let t = res.headers().get(header::CONTENT_TYPE)?.to_str().ok()?;
    Some(t.split(';').next()?.trim().to_ascii_lowercase()).filter(|t| !t.is_empty())
}

fn total_size(res: &reqwest::Response) -> Option<u64> {
    if res.status() == StatusCode::PARTIAL_CONTENT {
        return content_range(res.headers().get(header::CONTENT_RANGE)?.to_str().ok()?)?.1;
    }
    res.status().is_success().then(|| res.content_length()).flatten()
}

/// A `Content-Range` header (`bytes 100-199/1000`): the first byte sent, and
/// the whole file's size when the server knows it (`/*` when it doesn't).
pub fn content_range(value: &str) -> Option<(u64, Option<u64>)> {
    let (span, total) = value.trim().strip_prefix("bytes")?.trim().split_once('/')?;
    let (start, end) = span.split_once('-')?;
    let start = start.trim().parse().ok()?;
    end.trim().parse::<u64>().ok().filter(|end| *end >= start)?;
    Some((start, total.trim().parse().ok()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::block;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    async fn serve_raw(respond: impl Fn(&str, &str, usize) -> (Duration, Vec<u8>) + Send + Sync + 'static) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let (hits, respond) = (Arc::new(AtomicUsize::new(0)), Arc::new(respond));
        tokio::spawn(async move {
            loop {
                let (mut sock, _) = listener.accept().await.unwrap();
                let (respond, hits) = (respond.clone(), hits.clone());
                tokio::spawn(async move {
                    let mut buf = vec![0u8; 4096];
                    let n = sock.read(&mut buf).await.unwrap_or(0);
                    let head = String::from_utf8_lossy(&buf[..n]);
                    let path = head.split_whitespace().nth(1).unwrap_or("/").to_owned();
                    let hit = if path.starts_with("/flaky") { hits.fetch_add(1, Ordering::SeqCst) } else { 0 };
                    let (delay, bytes) = respond(&path, &head.to_ascii_lowercase(), hit);
                    if !delay.is_zero() {
                        tokio::time::sleep(delay).await;
                    }
                    let _ = sock.write_all(&bytes).await;
                    let _ = sock.shutdown().await;
                });
            }
        });
        base
    }

    async fn serve(respond: impl Fn(&str, usize) -> String + Send + Sync + 'static) -> String {
        serve_raw(move |path, _, hit| (Duration::ZERO, respond(path, hit).into_bytes())).await
    }

    fn answer(status: &str, headers: &[(&str, &str)]) -> String {
        let mut s = format!("HTTP/1.1 {status}\r\nConnection: close\r\n");
        for (k, v) in headers {
            s += &format!("{k}: {v}\r\n");
        }
        s + "\r\n"
    }

    fn video_206(ctype: &str, total: &str) -> String {
        answer("206 Partial Content", &[("Content-Type", ctype), ("Content-Range", &format!("bytes 0-1023/{total}"))])
    }

    fn quick() -> Probe {
        Probe { retry_after: vec![Duration::from_millis(5); 3], ..Probe::default() }
    }

    fn no_retry() -> Probe {
        Probe { retry_after: vec![], ..Probe::default() }
    }

    async fn run(url: &str) -> (Result<String, String>, Vec<ProbeEvent>) {
        let mut events = vec![];
        let r = quick().check(Url::parse(url).unwrap(), &mut |e| events.push(e)).await;
        (r, events)
    }

    fn dead_port_url(path: &str) -> String {
        // Port 0 on loopback fails immediately at TCP connect across Windows, macOS, and Linux
        // without triggering Windows' ~2 s Winsock SYN retry on closed ephemeral ports.
        format!("http://127.0.0.1:0{path}")
    }

    #[test]
    fn pure_helpers_content_range_host_labels_events_and_sniffing() {
        for (v, exp) in [
            ("bytes 0-1023/136909", Some((0, Some(136909)))),
            (" bytes 500-999/*", Some((500, None))),
            ("bytes */136909", None),
            ("bytes 9-3/10", None),
            ("items 0-1/2", None),
        ] {
            assert_eq!(content_range(v), exp, "{v}");
        }

        for (u, exp) in [
            ("https://cdn.example.com/a/b?c=d", "cdn.example.com"),
            ("https://user:pass@cdn.example.com:8443/x", "cdn.example.com:8443"),
            ("http://192.168.1.20:8096/x", "a device on your network"),
            ("http://10.0.0.5/x", "a device on your network"),
            ("http://[fd00::1]/x", "a device on your network"),
            ("http://localhost:11470/x", "this computer"),
            ("http://8.8.8.8/x", "8.8.8.8"),
        ] {
            assert_eq!(host_label(&Url::parse(u).unwrap()), exp, "{u}");
        }

        let e = ProbeEvent::Response {
            host: "h".into(),
            status: 206,
            reason: None,
            content_type: Some("video/mp4".into()),
            container: Some("mp4 (dvhe)".into()),
            size: Some(1),
            ms: 3,
        };
        let json = serde_json::to_value(&e).unwrap();
        assert_eq!(
            (&json["kind"], &json["contentType"], &json["container"]),
            (&serde_json::json!("response"), &serde_json::json!("video/mp4"), &serde_json::json!("mp4 (dvhe)"))
        );

        let mut ts = vec![0u8; 200];
        (ts[0], ts[188]) = (0x47, 0x47);
        for (bytes, exp) in [
            (&[0x1A, 0x45, 0xDF, 0xA3, 0x9F, 0x42, 0x86][..], Some(SniffedContainer::Matroska)),
            (b"\x1A\x45\xDF\xA3\x42\x82\x84webm", Some(SniffedContainer::Webm)),
            (
                b"\x00\x00\x00\x18ftypisom\x00\x00\x02\x00dvheav01",
                Some(SniffedContainer::Mp4 { brand: Some("dvhe".into()) }),
            ),
            (&ts, Some(SniffedContainer::MpegTs)),
            (b"#EXTM3U\n#EXT-X-VERSION:3\n", Some(SniffedContainer::Hls)),
            (b"<?xml version=\"1.0\"?><MPD></MPD>", Some(SniffedContainer::Dash)),
            (b"  <!DOCTYPE html><html><body>Error 522</body></html>", Some(SniffedContainer::ErrorPage("html"))),
            (br#"{"error":"rate limited"}"#, Some(SniffedContainer::ErrorPage("json"))),
        ] {
            assert_eq!(sniff_container(bytes), exp);
        }

        for c in [
            SniffedContainer::Matroska,
            SniffedContainer::Webm,
            SniffedContainer::Mp4 { brand: None },
            SniffedContainer::Mp4 { brand: Some("dvhe".into()) },
            SniffedContainer::MpegTs,
            SniffedContainer::Avi,
            SniffedContainer::Flv,
            SniffedContainer::Ogg,
        ] {
            assert!(c.is_video() && !c.is_manifest(), "{c:?}");
        }
        for c in [SniffedContainer::Hls, SniffedContainer::Dash] {
            assert!(!c.is_video() && c.is_manifest(), "{c:?}");
        }
        let err = SniffedContainer::ErrorPage("html");
        assert!(!err.is_video() && !err.is_manifest());
    }

    #[test]
    fn redirects_retries_headers_placeholders_and_errors() {
        block(async {
            // Add-on headers forwarded across redirect hops.
            let hdr_base = serve_raw(|_, head, _| {
                let reply = if !head.contains("\r\nreferer: https://site.example/\r\n") {
                    answer("403 Forbidden", &[])
                } else if head.starts_with("get /start") {
                    answer("302 Found", &[("Location", "/file.mkv")])
                } else {
                    answer(
                        "206 Partial Content",
                        &[("Content-Range", "bytes 0-1023/900000000"), ("Content-Length", "0")],
                    )
                };
                (Duration::ZERO, reply.into_bytes())
            })
            .await;
            let url = format!("{hdr_base}/start");
            assert!(run(&url).await.0.is_err());
            let with = Probe { headers: vec![("Referer".into(), "https://site.example/".into())], ..quick() }
                .check(Url::parse(&url).unwrap(), &mut |_| {})
                .await;
            assert_eq!(with.unwrap(), format!("{hdr_base}/file.mkv"));

            // Shared multi-route server covering redirects, retries, status codes, placeholders, pages, manifests & loops.
            let base = serve(|path, hit| match path {
                "/start/secret-token/file.mkv" => answer("302 Found", &[("Location", "/cdn/file.mkv?sig=abc")]),
                "/cdn/file.mkv?sig=abc" => video_206("video/x-matroska; charset=binary", "4000000000"),
                "/flaky" if hit < 2 => answer("400 Bad Request", &[]),
                "/flaky" => answer("200 OK", &[("Content-Type", "video/mp4")]),
                "/gone" => answer("404 Not Found", &[]),
                "/busy" => answer("503 Service Unavailable", &[]),
                "/clip" => video_206("video/mp4", "136909"),
                "/again" => answer("302 Found", &[("Location", "/again")]),
                "/fake.mkv" => format!(
                    "{}<!DOCTYPE html><html><body>Access denied</body></html>",
                    answer("200 OK", &[("Content-Type", "application/octet-stream")])
                ),
                "/err.txt" => format!(
                    "{}Unexpected provider response. Please try again.",
                    answer("200 OK", &[("Content-Type", "text/plain; charset=utf-8")])
                ),
                "/playlist.m3u8" => format!(
                    "{}#EXTM3U\n#EXT-X-VERSION:3\n#EXTINF:6.0,\nseg0.ts\n",
                    answer("200 OK", &[("Content-Type", "text/plain"), ("Content-Length", "47")])
                ),
                "/film.mkv" => video_206("video/x-matroska", "4000000000"),
                "/start" => answer("302 Found", &[("Location", "/film.mkv")]),
                "/page" => answer("200 OK", &[("Content-Type", "text/html; charset=utf-8"), ("Content-Length", "0")]),
                "/live.m3u8" => {
                    answer("200 OK", &[("Content-Type", "application/vnd.apple.mpegurl"), ("Content-Length", "0")])
                }
                "/film.mpd" => answer("200 OK", &[("Content-Type", "application/dash+xml"), ("Content-Length", "0")]),
                _ => answer("404 Not Found", &[]),
            })
            .await;

            // Redirect + redaction + response details.
            let (r, events) = run(&format!("{base}/start/secret-token/file.mkv")).await;
            assert_eq!(r.unwrap(), format!("{base}/cdn/file.mkv?sig=abc"));
            let text = format!("{events:?}");
            assert!(
                !text.contains("secret-token")
                    && !text.contains("sig=")
                    && !text.contains(base.trim_start_matches("http://")),
                "{text}"
            );
            assert!(matches!(events[0], ProbeEvent::Request { attempt: 1, .. }));
            assert!(matches!(events[1], ProbeEvent::Redirect { status: 302, .. }));
            assert!(
                matches!(&events[2], ProbeEvent::Response { status: 206, content_type: Some(ct), size: Some(4_000_000_000), .. } if ct == "video/x-matroska")
            );

            // Flaky link succeeds after 2 retries; 404 gives up at once; 503 retries all 4 attempts.
            let (r, events) = run(&format!("{base}/flaky")).await;
            assert!(r.is_ok(), "{r:?}");
            assert_eq!(events.iter().filter(|e| matches!(e, ProbeEvent::Retry { .. })).count(), 2);
            assert!(events.contains(&ProbeEvent::Request { host: "this computer".into(), attempt: 3 }));

            let (r, events) = run(&format!("{base}/gone")).await;
            assert_eq!(r.unwrap_err(), "The source answered 404 Not Found. Choose another source.");
            assert!(!events.iter().any(|e| matches!(e, ProbeEvent::Retry { .. })));
            assert!(
                matches!(&events[1], ProbeEvent::Response { status: 404, reason: Some(r), .. } if r == "Not Found")
            );

            let (r, events) = run(&format!("{base}/busy")).await;
            assert!(r.unwrap_err().starts_with("The source kept answering 503 Service Unavailable"));
            assert_eq!(events.iter().filter(|e| matches!(e, ProbeEvent::Request { .. })).count(), 4);

            // Placeholder rejected by default, allowed when `placeholders: false`.
            let clip_url = format!("{base}/clip");
            assert!(run(&clip_url).await.0.unwrap_err().contains("placeholder"));
            assert_eq!(
                Probe { placeholders: false, ..quick() }.check(Url::parse(&clip_url).unwrap(), &mut |_| {}).await,
                Ok(clip_url)
            );

            // Redirect loop & non-http redirects.
            let (r, events) = run(&format!("{base}/again")).await;
            assert!(r.unwrap_err().contains("too many redirects"));
            assert_eq!(events.iter().filter(|e| matches!(e, ProbeEvent::Redirect { .. })).count(), MAX_REDIRECTS);
            for to in ["file:///etc/hosts", "edl://x", "smb://192.0.2.1/share/film.mkv"] {
                let redir = serve(move |_, _| answer("302 Found", &[("Location", to)])).await;
                assert_eq!(
                    run(&format!("{redir}/start")).await.0.unwrap_err(),
                    "The source sent the player to a link it doesn't open. Choose another source."
                );
            }

            // Masquerading HTML/text pages rejected; small text/plain HLS manifest allowed.
            let (r, events) = run(&format!("{base}/fake.mkv")).await;
            assert!(r.unwrap_err().contains("web page, not a video"));
            assert!(matches!(events.last(), Some(ProbeEvent::Response { container: Some(c), .. }) if c == "html"));
            assert!(run(&format!("{base}/err.txt")).await.0.unwrap_err().contains("web page, not a video"));
            let hls = format!("{base}/playlist.m3u8");
            assert_eq!(run(&hls).await.0.unwrap(), hls);

            // Readiness across statuses, manifests, invalid URL, dead port, and local shortcut.
            for path in ["/playlist.m3u8", "/start", "/live.m3u8", "/film.mpd"] {
                assert!(
                    matches!(no_retry().readiness(&format!("{base}{path}")).await, Readiness::Ready { .. }),
                    "{path}"
                );
            }
            for (path, reason) in [
                ("/fake.mkv", "Answered with a page, not a video"),
                ("/err.txt", "Answered with a page, not a video"),
                ("/clip", "Not ready at the source"),
                ("/gone", "The link answered 404"),
                ("/busy", "The link answered 503"),
                ("/page", "Answered with a page, not a video"),
            ] {
                assert_eq!(
                    no_retry().readiness(&format!("{base}{path}")).await,
                    Readiness::NotReady { reason: reason.into() },
                    "{path}"
                );
            }
            assert_eq!(Probe::default().readiness("not a link").await, Readiness::Unchecked);

            // Placeholder clip served as application/octet-stream is sniffed as mp4.
            let oct = serve_raw(|_, _, _| {
                let mut reply = video_206("application/octet-stream", "136909").into_bytes();
                reply.extend_from_slice(b"\x00\x00\x00\x18ftypisom\x00\x00\x02\x00isommp41");
                (Duration::ZERO, reply)
            })
            .await;
            let oct_url = format!("{oct}/placeholder.bin");
            let (r, events) = run(&oct_url).await;
            assert!(r.unwrap_err().contains("placeholder"));
            assert!(matches!(events.last(), Some(ProbeEvent::Response { container: Some(c), .. }) if c == "mp4"));
            assert_eq!(
                no_retry().readiness(&oct_url).await,
                Readiness::NotReady { reason: "Not ready at the source".into() }
            );

            // Unreachable port & localhost skip.
            let dead = dead_port_url("/x?token=abc");
            assert_eq!(Probe::default().readiness(&dead).await, Readiness::NotReady { reason: "Didn't answer".into() });
            let (r, events) = run(&dead).await;
            assert_eq!(r.unwrap(), dead);
            assert!(
                matches!(&events[1], ProbeEvent::Unreachable { error, .. } if error.starts_with("couldn't connect") && !error.contains("token") && !error.contains("127.0.0.1"))
            );

            let mut skip_ev = vec![];
            let r = prepare("http://127.0.0.1:7878/file.mp4", Vec::new(), true, |e| skip_ev.push(e)).await;
            assert_eq!(r.unwrap(), "http://127.0.0.1:7878/file.mp4");
            assert!(matches!(skip_ev[..], [ProbeEvent::Skipped { .. }]));
        })
    }

    #[test]
    fn timings_deadlines_and_slow_servers() {
        let p = Probe::default();
        assert!(p.timeout >= Duration::from_secs(15) && p.deadline > p.timeout, "{p:?}");
        block(async {
            // Slow 503 hits deadline and hands link to player.
            // Keep `delay + retry_after < deadline < 2 * delay` (80 + 5 < 130 < 160) so attempt 2
            // always starts and always hits the mid-request deadline even under OS timer quantization.
            let busy =
                serve_raw(|_, _, _| (Duration::from_millis(80), answer("503 Service Unavailable", &[]).into_bytes()))
                    .await;
            let busy_url = format!("{busy}/busy");
            let started = Instant::now();
            let mut events = vec![];
            let r = Probe { deadline: Duration::from_millis(130), timeout: Duration::from_secs(5), ..quick() }
                .check(Url::parse(&busy_url).unwrap(), &mut |e| events.push(e))
                .await;
            assert!(started.elapsed() < Duration::from_millis(500) && r.unwrap() == busy_url);
            assert!(events.iter().any(|e| matches!(e, ProbeEvent::Unreachable { .. })));

            // Slow first byte within timeout still plays.
            let slow_ok =
                serve_raw(|_, _, _| (Duration::from_millis(100), video_206("video/mp4", "3000000000").into_bytes()))
                    .await;
            let ok_url = format!("{slow_ok}/film.mp4");
            let mut events = vec![];
            let r = Probe { timeout: Duration::from_secs(2), deadline: Duration::from_secs(3), ..quick() }
                .check(Url::parse(&ok_url).unwrap(), &mut |e| events.push(e))
                .await;
            assert_eq!(r.unwrap(), ok_url);
            assert_eq!(events.iter().filter(|e| matches!(e, ProbeEvent::Request { .. })).count(), 1);
            assert!(matches!(events.last(), Some(ProbeEvent::Response { status: 206, ms, .. }) if *ms >= 100));

            // Silent server reports Readiness::Slow.
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let silent = format!("http://{}/slow", listener.local_addr().unwrap());
            tokio::spawn(async move {
                let mut held = vec![];
                loop {
                    held.push(listener.accept().await.unwrap().0);
                }
            });
            let short = Duration::from_millis(40);
            let probe = Probe {
                retry_after: vec![],
                connect_timeout: short,
                timeout: short,
                deadline: short,
                headers: vec![],
                placeholders: true,
            };
            assert!(matches!(probe.readiness(&silent).await, Readiness::Slow { .. }));
        })
    }

    async fn dav(to: impl Fn(&str) -> String + Send + Sync + 'static) -> String {
        let loc = Arc::new(std::sync::OnceLock::<String>::new());
        let loc_in = loc.clone();
        let base = serve_raw(move |_, head, _| {
            let reply = if head.starts_with("get /start") {
                answer("302 Found", &[("Location", loc_in.get().unwrap().as_str())])
            } else if !head.contains("\r\nauthorization: basic dxnlcjpzzwnyzxq=\r\n") {
                answer("401 Unauthorized", &[("WWW-Authenticate", "Basic realm=\"files\"")])
            } else {
                video_206("video/x-matroska", "2000000000")
            };
            (Duration::ZERO, reply.into_bytes())
        })
        .await;
        let _ = loc.set(to(&base));
        base
    }

    #[test]
    fn webdav_credentials_across_redirects_and_missing_auth() {
        block(async {
            let base = dav(|b| b.replace("http://", "http://user:secret@") + "/dav/film.mkv").await;
            let (r, events) = run(&format!("{base}/start")).await;
            assert_eq!(r.unwrap(), base.replace("http://", "http://user:secret@") + "/dav/film.mkv");
            assert!(matches!(events.last(), Some(ProbeEvent::Response { status: 206, .. })));
            let text = format!("{events:?}");
            assert!(!text.contains("secret") && !text.contains("user"), "{text}");

            let base = dav(|_| "/dav/film.mkv".into()).await;
            let start = base.replace("http://", "http://user:secret@");
            assert_eq!(run(&format!("{start}/start")).await.0.unwrap(), format!("{start}/dav/film.mkv"));

            let base = dav(|b| format!("{b}/dav/film.mkv")).await;
            let (r, events) = run(&format!("{base}/start")).await;
            assert_eq!(r.unwrap_err(), "The source answered 401 Unauthorized. Choose another source.");
            assert!(!events.iter().any(|e| matches!(e, ProbeEvent::Retry { .. })));
        })
    }
    #[test]
    fn readiness_is_memoized_and_invalidated() {
        block(async {
            clear_cache();
            let hits = Arc::new(AtomicUsize::new(0));
            let hits_srv = Arc::clone(&hits);
            let base = serve(move |_, _| {
                hits_srv.fetch_add(1, Ordering::SeqCst);
                answer(
                    "206 Partial Content",
                    &[
                        ("Content-Type", "video/x-matroska"),
                        ("Content-Range", "bytes 0-1023/4000000000"),
                        ("Content-Length", "0"),
                    ],
                )
            })
            .await;
            let url = format!("{base}/cached-film.mkv");
            let probe = Probe { retry_after: vec![], ..Probe::default() };
            assert!(matches!(probe.readiness(&url).await, Readiness::Ready { .. }));
            assert_eq!(hits.load(Ordering::SeqCst), 1);

            // Second readiness check hits the 45s probe cache (0 network requests).
            assert_eq!(probe.readiness(&url).await, Readiness::Ready { ms: 0 });
            assert_eq!(hits.load(Ordering::SeqCst), 1);

            // After invalidation, the probe re-fetches from the server.
            invalidate(&url, &[]);
            assert!(matches!(probe.readiness(&url).await, Readiness::Ready { .. }));
            assert_eq!(hits.load(Ordering::SeqCst), 2);
        })
    }

    #[test]
    fn non_2xx_followed_by_deadline_fallback_is_never_cached_as_ready() {
        block(async {
            clear_cache();
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let base = format!("http://{}", listener.local_addr().unwrap());
            let hits = Arc::new(AtomicUsize::new(0));
            let hits_srv = hits.clone();
            tokio::spawn(async move {
                loop {
                    let Ok((mut sock, _)) = listener.accept().await else { return };
                    let hits_srv = hits_srv.clone();
                    tokio::spawn(async move {
                        let mut buf = vec![0u8; 4096];
                        let _ = sock.read(&mut buf).await;
                        if hits_srv.fetch_add(1, Ordering::SeqCst) > 0 {
                            tokio::time::sleep(Duration::from_secs(2)).await;
                        }
                        let _ = sock.write_all(answer("503 Service Unavailable", &[]).as_bytes()).await;
                        let _ = sock.shutdown().await;
                    });
                }
            });
            let url = format!("{base}/slow-503");
            let probe = Probe { deadline: Duration::from_millis(80), timeout: Duration::from_secs(5), ..quick() };
            let mut last_event = None;
            let res = probe
                .check(Url::parse(&url).unwrap(), &mut |e| {
                    last_event = Some(e);
                })
                .await;
            // Fallback returns Ok(url) with last_event = Unreachable (after earlier 503 Response).
            assert_eq!(res.unwrap(), url);
            assert!(matches!(last_event, Some(ProbeEvent::Unreachable { .. })), "{last_event:?}");
            // Must NOT be cached as Ready.
            let key = probe_cache_key(&url, &probe.headers, probe.placeholders);
            assert!(cache_get(key).is_none());
        })
    }

    #[test]
    fn c5_sniffing_416_retry_cross_origin_auth_strip_and_short_video_threshold() {
        // Short text starting with 'G' (0x47) must NOT sniff as MPEG-TS.
        assert_eq!(sniff_container(b"Gateway Timeout"), None);
        assert_eq!(sniff_container(b"Gone"), None);
        let mut bdav = vec![0u8; 200];
        (bdav[4], bdav[196]) = (0x47, 0x47);
        assert_eq!(sniff_container(&bdav), Some(SniffedContainer::MpegTs));

        block(async {
            // 5 MB anime short passes PLACEHOLDER_MAX_BYTES (2 MB), while 500 KB clip still fails.
            let sizes = serve(|path, _| match path {
                "/short.mp4" => video_206("video/mp4", "5242880"),
                "/tiny.mp4" => video_206("video/mp4", "500000"),
                _ => answer("404 Not Found", &[]),
            })
            .await;
            let short_url = format!("{sizes}/short.mp4");
            assert_eq!(run(&short_url).await.0.unwrap(), short_url);
            assert!(run(&format!("{sizes}/tiny.mp4")).await.0.unwrap_err().contains("placeholder"));

            // HTTP 416 retries once without Range header and succeeds.
            let no_range = serve_raw(|_, head, _| {
                let reply = if head.contains("\r\nrange:") {
                    answer("416 Range Not Satisfiable", &[])
                } else {
                    answer("200 OK", &[("Content-Type", "video/mp4"), ("Content-Length", "5242880")])
                };
                (Duration::ZERO, reply.into_bytes())
            })
            .await;
            let nr_url = format!("{no_range}/dynamic.mp4");
            assert_eq!(no_retry().check(Url::parse(&nr_url).unwrap(), &mut |_| {}).await.unwrap(), nr_url);

            // Cross-origin redirect strips Authorization / Cookie / Proxy-Authorization headers.
            let target = serve_raw(|_, head, _| {
                let leaked = head.contains("\r\nauthorization:")
                    || head.contains("\r\ncookie:")
                    || head.contains("\r\nproxy-authorization:");
                let reply =
                    if leaked { answer("400 Bad Request", &[]) } else { video_206("video/x-matroska", "4000000000") };
                (Duration::ZERO, reply.into_bytes())
            })
            .await;
            let target_file = format!("{target}/signed.mkv");
            let origin = serve(move |_, _| answer("302 Found", &[("Location", target_file.as_str())])).await;
            let p = Probe {
                headers: vec![
                    ("Authorization".into(), "Bearer secret".into()),
                    ("Cookie".into(), "sid=abc".into()),
                    ("Proxy-Authorization".into(), "Basic xyz".into()),
                    ("Referer".into(), "https://site.example/".into()),
                ],
                ..no_retry()
            };
            let resolved = p.check(Url::parse(&format!("{origin}/go")).unwrap(), &mut |_| {}).await.unwrap();
            assert_eq!(resolved, format!("{target}/signed.mkv"));
        });
    }

    #[test]
    fn dash_chunked_200_and_manifest_mime_never_rejected_as_web_page() {
        // Long XML comment pushing `<MPD` past byte 256 (within 1024-byte sniff window).
        let long_comment = "a".repeat(320);
        let dash_xml = format!("<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<!-- {long_comment} -->\n<MPD xmlns=\"urn:mpeg:dash:schema:mpd:2011\"></MPD>");
        assert_eq!(sniff_container(dash_xml.as_bytes()), Some(SniffedContainer::Dash));

        block(async {
            // Chunked 200 OK where chunk 1 is only the 39-byte XML declaration and chunk 2 has <MPD>.
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let base = format!("http://{}", listener.local_addr().unwrap());
            tokio::spawn(async move {
                loop {
                    let Ok((mut sock, _)) = listener.accept().await else { return };
                    tokio::spawn(async move {
                        let mut buf = vec![0u8; 4096];
                        let n = sock.read(&mut buf).await.unwrap_or(0);
                        let req = String::from_utf8_lossy(&buf[..n]);
                        let is_huge_comment = req.contains("/huge.mpd");
                        let _ = sock
                            .write_all(
                                b"HTTP/1.1 200 OK\r\nContent-Type: application/dash+xml\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n",
                            )
                            .await;
                        let c1 = b"<?xml version=\"1.0\" encoding=\"utf-8\"?>\n";
                        let _ = sock.write_all(format!("{:x}\r\n", c1.len()).as_bytes()).await;
                        let _ = sock.write_all(c1).await;
                        let _ = sock.write_all(b"\r\n").await;
                        tokio::time::sleep(Duration::from_millis(10)).await;
                        let c2 = if is_huge_comment {
                            format!("<!-- {} --><MPD></MPD>", "x".repeat(1200))
                        } else {
                            format!("<!-- {} -->\n<MPD></MPD>", "y".repeat(300))
                        };
                        let _ = sock.write_all(format!("{:x}\r\n", c2.len()).as_bytes()).await;
                        let _ = sock.write_all(c2.as_bytes()).await;
                        let _ = sock.write_all(b"\r\n0\r\n\r\n").await;
                        let _ = sock.shutdown().await;
                    });
                }
            });

            let url = format!("{base}/manifest.mpd");
            assert_eq!(no_retry().check(Url::parse(&url).unwrap(), &mut |_| {}).await.unwrap(), url);
            assert!(matches!(no_retry().readiness(&url).await, Readiness::Ready { .. }));

            // Even if `<MPD` is past 1024 bytes, explicit `application/dash+xml` MIME is never an error page.
            let huge = format!("{base}/huge.mpd");
            assert_eq!(no_retry().check(Url::parse(&huge).unwrap(), &mut |_| {}).await.unwrap(), huge);
            assert!(matches!(no_retry().readiness(&huge).await, Readiness::Ready { .. }));
        });
    }

    #[test]
    fn ssrf_redirect_guard_blocks_public_to_private_and_allows_local_to_local() {
        use crate::net_guard::is_non_public_ip;
        for addr in [
            "127.0.0.1",
            "127.255.255.254",
            "0.0.0.0",
            "0.1.2.3",
            "10.0.0.1",
            "172.16.0.1",
            "172.31.255.254",
            "192.168.1.1",
            "169.254.169.254",
            "100.100.100.200",
            "::1",
            "::",
            "::127.0.0.1",
            "fe80::1",
            "fec0::1",
            "fc00::1",
            "fd12:3456::1",
            "fd00:ec2::254",
            "::ffff:127.0.0.1",
            "::ffff:192.168.1.10",
            "64:ff9b::127.0.0.1",
            "64:ff9b:1::1",
            "2002:7f00:0001::1",
            "2001:0000:4136:e378:8000:63bf:3fff:fdd2",
        ] {
            assert!(is_non_public_ip(addr.parse().unwrap()), "must classify {addr} as non-public");
        }
        for addr in ["1.1.1.1", "8.8.8.8", "172.15.0.1", "172.32.0.1", "2606:4700:4700::1111"] {
            assert!(!is_non_public_ip(addr.parse().unwrap()), "must classify {addr} as public");
        }

        block(async {
            let public_origin = Url::parse("https://203.0.113.10/stream").unwrap();
            let timeout = Duration::from_secs(2);
            for target in [
                "http://127.0.0.1:8080/secret",
                "http://localhost:8080/secret",
                "http://[::1]:8080/secret",
                "http://0.0.0.0:8080/secret",
                "http://0.1.2.3:8080/secret",
                "http://169.254.169.254/latest/meta-data/",
                "http://100.100.100.200/latest/meta-data/",
                "http://[fd00:ec2::254]/latest/meta-data/",
                "http://10.0.0.5/internal",
                "http://172.16.0.5/internal",
                "http://192.168.1.1/admin",
                "http://[fc00::1]/internal",
                "http://[fe80::1]/internal",
                "http://router.lan/admin",
                "http://nas.home/admin",
                "http://svc.internal/admin",
                "http://box.home.arpa/admin",
                "http://metadata.goog/computeMetadata/v1/",
                "http://metadata.google.internal/computeMetadata/v1/",
            ] {
                let mut cache = None;
                assert!(
                    is_redirect_blocked(&public_origin, &mut cache, &Url::parse(target).unwrap(), timeout).await,
                    "public origin redirecting to {target} must be blocked"
                );
            }
            let mut cache = None;
            assert!(
                !is_redirect_blocked(
                    &public_origin,
                    &mut cache,
                    &Url::parse("https://198.51.100.20/video.mkv").unwrap(),
                    timeout,
                )
                .await
            );

            // Direct user-configured LAN / localhost origins may still redirect to non-metadata local targets.
            for (local_origin, local_target) in [
                ("http://127.0.0.1:8080/start", "http://127.0.0.1:9090/video.mkv"),
                ("http://192.168.1.10:8096/start", "http://192.168.1.20:8096/video.mkv"),
            ] {
                let mut local_cache = None;
                assert!(
                    !is_redirect_blocked(
                        &Url::parse(local_origin).unwrap(),
                        &mut local_cache,
                        &Url::parse(local_target).unwrap(),
                        timeout,
                    )
                    .await
                );
            }

            // Direct metadata start URLs are rejected immediately (never handed to player).
            for blocked_start in [
                "http://169.254.169.254/latest/meta-data/",
                "http://100.100.100.200/latest/meta-data/",
                "http://[fd00:ec2::254]/latest/meta-data/",
                "http://0.0.0.0:8080/video.mkv",
                "http://metadata.google.internal/computeMetadata/v1/",
            ] {
                assert!(
                    no_retry().check(Url::parse(blocked_start).unwrap(), &mut |_| {}).await.is_err(),
                    "blocked start {blocked_start} must return Err"
                );
            }
        });
    }

    #[test]
    fn huge_retry_after_header_never_panics_and_respects_deadline() {
        block(async {
            let base = serve(|path, _| match path {
                "/max-429" => answer("429 Too Many Requests", &[("Retry-After", "18446744073709551615")]),
                "/max-503" => answer("503 Service Unavailable", &[("Retry-After", "999999999999")]),
                _ => answer("404 Not Found", &[]),
            })
            .await;

            for path in ["/max-429", "/max-503"] {
                let started = Instant::now();
                let mut events = vec![];
                let res = Probe {
                    retry_after: vec![Duration::from_millis(5)],
                    deadline: Duration::from_millis(200),
                    timeout: Duration::from_millis(200),
                    ..quick()
                }
                .check(Url::parse(&format!("{base}{path}")).unwrap(), &mut |e| events.push(e))
                .await;
                assert!(res.is_err(), "expected err for {path}, got {res:?}");
                assert!(started.elapsed() < Duration::from_secs(1), "must not sleep for unbounded Retry-After");
                assert!(!events.iter().any(|e| matches!(e, ProbeEvent::Retry { .. })), "must not retry past deadline");
            }
        });
    }

    #[test]
    fn invalidate_url_matches_input_or_final_url_and_retries_transient_reset() {
        assert_eq!(PROBE_CACHE_TTL, Duration::from_secs(45));
        block(async {
            clear_cache();
            // 1. Redirector -> signed final URL: invalidate_url(final_url) must evict the cached entry.
            let target_hits = Arc::new(AtomicUsize::new(0));
            let target_hits_srv = Arc::clone(&target_hits);
            let target = serve(move |_, _| {
                target_hits_srv.fetch_add(1, Ordering::SeqCst);
                video_206("video/mp4", "3000000000")
            })
            .await;
            let final_url = format!("{target}/signed-cdn.mp4?tok=1");
            let final_url_srv = final_url.clone();
            let redir = serve(move |_, _| answer("302 Found", &[("Location", final_url_srv.as_str())])).await;
            let input_url = format!("{redir}/resolve");

            let probe = Probe { retry_after: vec![], ..Probe::default() };
            assert!(matches!(probe.readiness(&input_url).await, Readiness::Ready { .. }));
            assert_eq!(probe.readiness(&input_url).await, Readiness::Ready { ms: 0 });
            assert_eq!(target_hits.load(Ordering::SeqCst), 1);

            // Invalidating by the resolved final CDN URL must clear the cache keyed by input_url.
            invalidate_url(&final_url);
            assert!(matches!(probe.readiness(&input_url).await, Readiness::Ready { .. }));
            assert_eq!(target_hits.load(Ordering::SeqCst), 2);

            // Invalidating by input URL also works.
            invalidate_url(&input_url);
            assert!(matches!(probe.readiness(&input_url).await, Readiness::Ready { .. }));
            assert_eq!(target_hits.load(Ordering::SeqCst), 3);

            // 2. Transient mid-connect/close error on attempt 1 recovers on retry within deadline.
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let flaky_base = format!("http://{}", listener.local_addr().unwrap());
            let attempts = Arc::new(AtomicUsize::new(0));
            let attempts_srv = Arc::clone(&attempts);
            tokio::spawn(async move {
                loop {
                    let Ok((mut sock, _)) = listener.accept().await else { return };
                    let n = attempts_srv.fetch_add(1, Ordering::SeqCst);
                    tokio::spawn(async move {
                        let mut buf = vec![0u8; 4096];
                        let _ = sock.read(&mut buf).await;
                        if n == 0 {
                            // Abrupt close before HTTP headers -> transient send error.
                            drop(sock);
                            return;
                        }
                        let _ = sock.write_all(video_206("video/x-matroska", "2000000000").as_bytes()).await;
                        let _ = sock.shutdown().await;
                    });
                }
            });
            let flaky_url = format!("{flaky_base}/flaky.mkv");
            let mut events = vec![];
            let res = quick().check(Url::parse(&flaky_url).unwrap(), &mut |e| events.push(e)).await;
            assert_eq!(res.unwrap(), flaky_url);
            assert!(attempts.load(Ordering::SeqCst) >= 2, "must retry transient send error");
            assert!(events.iter().any(|e| matches!(e, ProbeEvent::Retry { .. })));
            assert!(matches!(events.last(), Some(ProbeEvent::Response { status: 206, .. })));
        });
    }
}
