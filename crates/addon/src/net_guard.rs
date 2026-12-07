//! Shared SSRF, DNS-pinning, redirect-policy, and host-redaction helpers for HTTP clients
//! across `polar-addon`, `polar-app`, and native shells.

use std::error::Error;
use std::fmt;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::time::Duration;

use reqwest::dns::{Addrs, Name, Resolve, Resolving};
use reqwest::{redirect, Url};

/// Default DNS lookup timeout enforced by [`PublicIpResolver`] and [`NoMetadataIpResolver`].
pub const DEFAULT_DNS_TIMEOUT: Duration = Duration::from_secs(5);

/// Typed error returned by DNS resolvers and redirect policies when a target resolves to or names
/// a blocked network address (private, loopback, link-local, or cloud metadata).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlockedAddressError {
    reason: &'static str,
}

impl BlockedAddressError {
    pub const fn non_public() -> Self {
        Self { reason: "address is not public" }
    }

    pub const fn metadata() -> Self {
        Self { reason: "address is a blocked metadata or link-local endpoint" }
    }

    pub const fn private_redirect() -> Self {
        Self { reason: "redirected from a public origin to a private or local network address" }
    }

    pub const fn reason(&self) -> &'static str {
        self.reason
    }
}

impl fmt::Display for BlockedAddressError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.reason)
    }
}

impl Error for BlockedAddressError {}

/// Returns `true` if `err` or any error in its `.source()` chain is a [`BlockedAddressError`].
pub fn is_blocked_error(err: &(dyn Error + 'static)) -> bool {
    let mut cur: Option<&(dyn Error + 'static)> = Some(err);
    while let Some(e) = cur {
        if e.downcast_ref::<BlockedAddressError>().is_some() {
            return true;
        }
        cur = e.source();
    }
    false
}

/// Strips outer IPv6 brackets and trailing DNS root dots from a host string.
pub fn normalize_host(host: &str) -> &str {
    host.trim().trim_start_matches('[').trim_end_matches(']').trim_end_matches('.')
}

#[inline]
fn ends_with_ascii_ci(s: &str, suffix: &str) -> bool {
    let sb = s.as_bytes();
    let suf = suffix.as_bytes();
    sb.len() >= suf.len() && sb[sb.len() - suf.len()..].eq_ignore_ascii_case(suf)
}

#[inline]
fn matches_domain_ci(host: &str, domain: &str) -> bool {
    if host.eq_ignore_ascii_case(domain) {
        return true;
    }
    let hb = host.as_bytes();
    let db = domain.as_bytes();
    hb.len() > db.len() && hb[hb.len() - db.len() - 1] == b'.' && hb[hb.len() - db.len()..].eq_ignore_ascii_case(db)
}

#[inline]
fn ipv4_from_u16_pair(hi: u16, lo: u16) -> Ipv4Addr {
    Ipv4Addr::new((hi >> 8) as u8, hi as u8, (lo >> 8) as u8, lo as u8)
}

/// Extracts an embedded IPv4 address from transition/compat IPv6 formats when present:
/// IPv4-mapped (`::ffff:0:0/96`), IPv4-compatible (`::/96` except `::` and `::1`),
/// IPv4-translated (`::ffff:0:0:0/96`), NAT64 well-known (`64:ff9b::/96`),
/// 6to4 (`2002::/16`), and Teredo (`2001:0000::/32`).
fn embedded_ipv4(ip: Ipv6Addr) -> Option<Ipv4Addr> {
    if let Some(v4) = ip.to_ipv4_mapped() {
        return Some(v4);
    }
    let segs = ip.segments();
    // IPv4-compatible `::/96` (excluding `::` and `::1`).
    if segs[..6] == [0, 0, 0, 0, 0, 0] && !(segs[6] == 0 && segs[7] <= 1) {
        return Some(ipv4_from_u16_pair(segs[6], segs[7]));
    }
    // IPv4-translated `::ffff:0:0:0/96` (RFC 2765).
    if segs[..4] == [0, 0, 0, 0] && segs[4] == 0xffff && segs[5] == 0 {
        return Some(ipv4_from_u16_pair(segs[6], segs[7]));
    }
    // NAT64 well-known prefix `64:ff9b::/96` (RFC 6052).
    if segs[..6] == [0x0064, 0xff9b, 0, 0, 0, 0] {
        return Some(ipv4_from_u16_pair(segs[6], segs[7]));
    }
    // 6to4 `2002::/16` (RFC 3056).
    if segs[0] == 0x2002 {
        return Some(ipv4_from_u16_pair(segs[1], segs[2]));
    }
    // Teredo `2001:0000::/32` (RFC 4380) — client IPv4 is XOR-inverted in the last 32 bits.
    if segs[0] == 0x2001 && segs[1] == 0x0000 {
        return Some(ipv4_from_u16_pair(!segs[6], !segs[7]));
    }
    None
}

/// Returns `true` for cloud instance metadata / link-local IPv4 addresses.
pub fn is_metadata_v4(ip: Ipv4Addr) -> bool {
    ip.is_link_local()
        || ip == Ipv4Addr::new(100, 100, 100, 200) // Alibaba Cloud IMDS
        || ip == Ipv4Addr::new(192, 0, 0, 192) // Oracle Cloud IMDS
}

/// Returns `true` for cloud instance metadata / link-local IPv6 addresses (including IPv6 forms
/// embedding metadata IPv4 addresses).
pub fn is_metadata_v6(ip: Ipv6Addr) -> bool {
    if let Some(v4) = embedded_ipv4(ip) {
        if is_metadata_v4(v4) {
            return true;
        }
    }
    let segs = ip.segments();
    // AWS IPv6 IMDS (`fd00:ec2::254`) and IPv6 link-local (`fe80::/10`).
    ip == Ipv6Addr::new(0xfd00, 0x0ec2, 0, 0, 0, 0, 0, 0x0254) || (segs[0] & 0xffc0) == 0xfe80
}

/// Returns `true` if `ip` is a cloud metadata or link-local address that must never be contacted
/// even from local/LAN add-ons or streams.
pub fn is_metadata_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_metadata_v4(v4),
        IpAddr::V6(v6) => is_metadata_v6(v6),
    }
}

fn is_always_blocked_v4(ip: Ipv4Addr) -> bool {
    let a = ip.octets()[0];
    is_metadata_v4(ip) || a == 0 || ip.is_broadcast() || ip.is_multicast() || a >= 240
}

/// Returns `true` for addresses that must NEVER be contacted by any HTTP client (even direct
/// local/LAN add-ons): cloud metadata, link-local, `0.0.0.0/8`, unspecified `::`, broadcast,
/// multicast, reserved `240.0.0.0/4`, and IPv6 discard-only `100::/64`.
pub fn is_always_blocked_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_always_blocked_v4(v4),
        IpAddr::V6(v6) => {
            if is_metadata_v6(v6) {
                return true;
            }
            if let Some(v4) = embedded_ipv4(v6) {
                if is_always_blocked_v4(v4) {
                    return true;
                }
            }
            let segs = v6.segments();
            v6.is_unspecified()
                || v6.is_multicast()
                || (segs[0] == 0x0100 && segs[1] == 0 && segs[2] == 0 && segs[3] == 0)
        }
    }
}

/// Returns `true` for any non-public IPv4 address (loopback, RFC1918 private, `0.0.0.0/8`,
/// link-local/IMDS, CGNAT `100.64.0.0/10` incl. `100.100.100.200`, IETF protocol assignments
/// `192.0.0.0/24`, benchmarking `198.18.0.0/15`, multicast, broadcast, reserved `240.0.0.0/4`).
pub fn is_non_public_v4(ip: Ipv4Addr) -> bool {
    let [a, b, c, _] = ip.octets();
    a == 0
        || ip.is_loopback()
        || ip.is_private()
        || ip.is_link_local()
        || (a == 100 && (b & 0xc0) == 64)
        || (a == 192 && b == 0 && c == 0)
        || (a == 198 && (b == 18 || b == 19))
        || ip.is_broadcast()
        || ip.is_multicast()
        || a >= 240
}

/// Returns `true` for any non-public IPv6 address (loopback, unspecified, multicast, ULA
/// `fc00::/7` incl. `fd00:ec2::254`, link-local `fe80::/10`, site-local `fec0::/10`,
/// IPv4-mapped non-public, IPv4-compatible `::/96`, IPv4-translated `::ffff:0:0:0/96`,
/// NAT64 well-known `64:ff9b::/96` with non-public IPv4, NAT64 local-use `64:ff9b:1::/48`,
/// 6to4 `2002::/16`, Teredo `2001:0000::/32`, discard-only `100::/64`, benchmarking `2001:2::/48`).
pub fn is_non_public_v6(ip: Ipv6Addr) -> bool {
    if let Some(v4) = ip.to_ipv4_mapped() {
        return is_non_public_v4(v4);
    }
    let segs = ip.segments();
    // NAT64 well-known prefix `64:ff9b::/96` (RFC 6052): block non-public embedded IPv4 while
    // preserving public IPv4 reachability on IPv6-only NAT64/DNS64 mobile networks.
    if segs[..6] == [0x0064, 0xff9b, 0, 0, 0, 0] {
        return is_non_public_v4(ipv4_from_u16_pair(segs[6], segs[7]));
    }
    // NAT64 local-use prefix `64:ff9b:1::/48` (RFC 8215).
    if segs[0] == 0x0064 && segs[1] == 0xff9b && segs[2] == 0x0001 {
        return true;
    }
    ip.is_loopback()
        || ip.is_unspecified()
        || ip.is_multicast()
        || (segs[0] & 0xfe00) == 0xfc00 // Unique local (`fc00::/7`, includes `fd00:ec2::254`)
        || (segs[0] & 0xffc0) == 0xfe80 // Link-local (`fe80::/10`)
        || (segs[0] & 0xffc0) == 0xfec0 // Deprecated site-local (`fec0::/10`)
        || segs[..6] == [0, 0, 0, 0, 0, 0] // Deprecated IPv4-compatible (`::/96`)
        || (segs[..4] == [0, 0, 0, 0] && segs[4] == 0xffff && segs[5] == 0) // IPv4-translated
        || segs[0] == 0x2002 // Deprecated 6to4 (`2002::/16`)
        || (segs[0] == 0x2001 && segs[1] == 0x0000) // Teredo (`2001:0000::/32`)
        || (segs[0] == 0x0100 && segs[1] == 0 && segs[2] == 0 && segs[3] == 0) // Discard (`100::/64`)
        || (segs[0] == 0x2001 && segs[1] == 0x0002 && segs[2] == 0) // Benchmarking (`2001:2::/48`)
}

/// Returns `true` if `ip` is not a globally routable public address.
pub fn is_non_public_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_non_public_v4(v4),
        IpAddr::V6(v6) => is_non_public_v6(v6),
    }
}

/// Returns `true` if `ip` refers to the local loopback interface (including IPv4-mapped IPv6).
pub fn is_loopback_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => v4.is_loopback(),
        IpAddr::V6(v6) => v6.is_loopback() || v6.to_ipv4_mapped().is_some_and(|v4| v4.is_loopback()),
    }
}

const METADATA_DOMAINS: [&str; 5] = [
    "metadata.google.internal",
    "metadata.goog",
    "metadata.azure.internal",
    "instance-data",
    "instance-data.ec2.internal",
];

const LOCAL_DOMAINS: [&str; 9] =
    ["localhost", "local", "lan", "home", "internal", "home.arpa", "localdomain", "intranet", "corp"];

/// Returns `true` if `host` names a cloud metadata hostname or metadata/link-local IP literal.
pub fn is_metadata_host(host: &str) -> bool {
    let h = normalize_host(host);
    if h.is_empty() {
        return false;
    }
    if let Ok(ip) = h.parse::<IpAddr>() {
        return is_metadata_ip(ip);
    }
    METADATA_DOMAINS.iter().any(|d| matches_domain_ci(h, d))
}

/// Returns `true` if `host` is a local/private/internal/single-label DNS name (not an IP literal).
pub fn is_local_domain(host: &str) -> bool {
    let h = normalize_host(host);
    if h.is_empty() || h.parse::<IpAddr>().is_ok() {
        return false;
    }
    !h.contains('.')
        || LOCAL_DOMAINS.iter().any(|d| matches_domain_ci(h, d))
        || METADATA_DOMAINS.iter().any(|d| matches_domain_ci(h, d))
}

/// Returns `true` if `host` must never be contacted even for local/LAN add-ons or streams.
pub fn is_always_blocked_host(host: &str) -> bool {
    let h = normalize_host(host);
    if h.is_empty() {
        return true;
    }
    if let Ok(ip) = h.parse::<IpAddr>() {
        return is_always_blocked_ip(ip);
    }
    METADATA_DOMAINS.iter().any(|d| matches_domain_ci(h, d))
}

/// Returns `true` if `url`'s host is an always-blocked metadata/link-local/unspecified target.
pub fn is_always_blocked_url(url: &Url) -> bool {
    url.host_str().is_none_or(is_always_blocked_host)
}

/// Returns `true` if `host` is lexically non-public (empty, non-public IP literal, local/LAN
/// domain, single-label hostname, or cloud metadata hostname).
pub fn is_non_public_host_str(host: &str) -> bool {
    let h = normalize_host(host);
    if h.is_empty() {
        return true;
    }
    if let Ok(ip) = h.parse::<IpAddr>() {
        return is_non_public_ip(ip);
    }
    is_local_domain(h) || is_metadata_host(h)
}

/// Returns `true` if `url`'s host is lexically non-public.
pub fn is_non_public_host_literal(url: &Url) -> bool {
    url.host_str().is_none_or(is_non_public_host_str)
}

/// Returns `true` if `url` explicitly addresses this machine (`localhost`, `*.localhost`,
/// `127.0.0.0/8`, `::1`, or `::ffff:127.0.0.0/104`).
pub fn is_this_machine(url: &Url) -> bool {
    let Some(host) = url.host_str() else { return false };
    let h = normalize_host(host);
    if h.eq_ignore_ascii_case("localhost") || ends_with_ascii_ci(h, ".localhost") {
        return true;
    }
    h.parse::<IpAddr>().is_ok_and(is_loopback_ip)
}

/// What logs and the UI may show of a link's host: never paths, queries, credentials, loopback,
/// private/non-public IPs (including IPv4-mapped IPv6), or local network hostnames.
pub fn host_label(url: &Url) -> String {
    let Some(host) = url.host_str() else { return "unknown host".into() };
    if is_this_machine(url) {
        return "this computer".into();
    }
    if is_non_public_host_str(host) {
        return "a device on your network".into();
    }
    match url.port() {
        Some(p) => format!("{host}:{p}"),
        None => host.to_owned(),
    }
}

/// Validates a subtitle URL offered by an add-on.
///
/// - Requires `http` or `https`, no embedded credentials, and never an always-blocked
///   metadata/link-local/unspecified address.
/// - When `addon_manifest_url` is `None` or points to a public host, also requires the subtitle
///   URL itself to have a lexically public host (blocking remote add-ons from offering LAN/loopback
///   subtitle URLs).
pub fn is_allowed_subtitle_url(url: &str, addon_manifest_url: Option<&str>) -> bool {
    let Ok(parsed) = Url::parse(url.trim()) else { return false };
    if !matches!(parsed.scheme(), "http" | "https") {
        return false;
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return false;
    }
    if is_always_blocked_url(&parsed) {
        return false;
    }
    let addon_is_local = addon_manifest_url
        .and_then(|u| Url::parse(u.trim()).ok())
        .is_some_and(|u| !is_always_blocked_url(&u) && is_non_public_host_literal(&u));
    addon_is_local || !is_non_public_host_literal(&parsed)
}

/// `reqwest::dns::Resolve` that fails closed on DNS errors/timeouts/empty results and rejects any
/// hostname that resolves to a non-public IP address, pinning the validated public IPs directly
/// into `reqwest`/`hyper`'s connector.
#[derive(Debug, Clone)]
pub struct PublicIpResolver {
    timeout: Duration,
}

impl Default for PublicIpResolver {
    fn default() -> Self {
        Self { timeout: DEFAULT_DNS_TIMEOUT }
    }
}

impl PublicIpResolver {
    pub fn new(timeout: Duration) -> Self {
        Self { timeout }
    }
}

impl Resolve for PublicIpResolver {
    fn resolve(&self, name: Name) -> Resolving {
        let host = name.as_str().to_owned();
        let timeout = self.timeout;
        Box::pin(async move {
            let norm = normalize_host(&host);
            if is_non_public_host_str(norm) {
                return Err(Box::new(BlockedAddressError::non_public()) as Box<dyn Error + Send + Sync>);
            }
            if let Ok(ip) = norm.parse::<IpAddr>() {
                if is_non_public_ip(ip) {
                    return Err(Box::new(BlockedAddressError::non_public()) as Box<dyn Error + Send + Sync>);
                }
                let addrs: Addrs = Box::new(std::iter::once(SocketAddr::new(ip, 0)));
                return Ok(addrs);
            }
            let lookup = tokio::time::timeout(timeout, tokio::net::lookup_host((norm, 0))).await;
            let iter = match lookup {
                Ok(Ok(addrs)) => addrs,
                Ok(Err(e)) => return Err(Box::new(e) as Box<dyn Error + Send + Sync>),
                Err(_) => {
                    return Err(Box::new(std::io::Error::new(std::io::ErrorKind::TimedOut, "dns lookup timed out"))
                        as Box<dyn Error + Send + Sync>);
                }
            };
            let resolved: Vec<SocketAddr> = iter.collect();
            if resolved.is_empty() {
                return Err(Box::new(std::io::Error::new(
                    std::io::ErrorKind::AddrNotAvailable,
                    "dns returned no addresses",
                )) as Box<dyn Error + Send + Sync>);
            }
            if resolved.iter().any(|sa| is_non_public_ip(sa.ip())) {
                return Err(Box::new(BlockedAddressError::non_public()) as Box<dyn Error + Send + Sync>);
            }
            let addrs: Addrs = Box::new(resolved.into_iter());
            Ok(addrs)
        })
    }
}

/// `reqwest::dns::Resolve` for clients that permit explicitly configured local/LAN hosts while
/// still pinning DNS and blocking cloud metadata, link-local, `0.0.0.0/8`, multicast, and
/// broadcast targets.
#[derive(Debug, Clone)]
pub struct NoMetadataIpResolver {
    timeout: Duration,
}

impl Default for NoMetadataIpResolver {
    fn default() -> Self {
        Self { timeout: DEFAULT_DNS_TIMEOUT }
    }
}

impl NoMetadataIpResolver {
    pub fn new(timeout: Duration) -> Self {
        Self { timeout }
    }
}

impl Resolve for NoMetadataIpResolver {
    fn resolve(&self, name: Name) -> Resolving {
        let host = name.as_str().to_owned();
        let timeout = self.timeout;
        Box::pin(async move {
            let norm = normalize_host(&host);
            if is_always_blocked_host(norm) {
                return Err(Box::new(BlockedAddressError::metadata()) as Box<dyn Error + Send + Sync>);
            }
            if let Ok(ip) = norm.parse::<IpAddr>() {
                if is_always_blocked_ip(ip) {
                    return Err(Box::new(BlockedAddressError::metadata()) as Box<dyn Error + Send + Sync>);
                }
                let addrs: Addrs = Box::new(std::iter::once(SocketAddr::new(ip, 0)));
                return Ok(addrs);
            }
            let lookup = tokio::time::timeout(timeout, tokio::net::lookup_host((norm, 0))).await;
            let iter = match lookup {
                Ok(Ok(addrs)) => addrs,
                Ok(Err(e)) => return Err(Box::new(e) as Box<dyn Error + Send + Sync>),
                Err(_) => {
                    return Err(Box::new(std::io::Error::new(std::io::ErrorKind::TimedOut, "dns lookup timed out"))
                        as Box<dyn Error + Send + Sync>);
                }
            };
            let resolved: Vec<SocketAddr> = iter.collect();
            if resolved.is_empty() {
                return Err(Box::new(std::io::Error::new(
                    std::io::ErrorKind::AddrNotAvailable,
                    "dns returned no addresses",
                )) as Box<dyn Error + Send + Sync>);
            }
            if resolved.iter().any(|sa| is_always_blocked_ip(sa.ip())) {
                return Err(Box::new(BlockedAddressError::metadata()) as Box<dyn Error + Send + Sync>);
            }
            let addrs: Addrs = Box::new(resolved.into_iter());
            Ok(addrs)
        })
    }
}

/// Redirect policy allowing only public targets (and HTTPS-only when `https_only` is `true`).
/// Pair with [`PublicIpResolver`] to also pin DNS on every hop.
pub fn public_redirect_policy(max_redirects: usize, https_only: bool) -> redirect::Policy {
    redirect::Policy::custom(move |attempt| {
        if attempt.previous().len() >= max_redirects {
            return attempt.error("too many redirects");
        }
        let next = attempt.url();
        let scheme_ok = if https_only { next.scheme() == "https" } else { matches!(next.scheme(), "http" | "https") };
        if !scheme_ok {
            return attempt.error("unsupported redirect scheme");
        }
        if !next.username().is_empty() || next.password().is_some() {
            return attempt.error("redirected to an address with credentials");
        }
        if is_non_public_host_literal(next) {
            return attempt.error(BlockedAddressError::non_public());
        }
        attempt.follow()
    })
}

/// Redirect policy blocking metadata/link-local targets on every hop and blocking public-to-private
/// redirects while preserving local-to-local redirects for explicitly local/LAN origins.
pub fn public_to_private_redirect_policy(max_redirects: usize) -> redirect::Policy {
    redirect::Policy::custom(move |attempt| {
        if attempt.previous().len() >= max_redirects {
            return attempt.error("too many redirects");
        }
        let next = attempt.url();
        if !matches!(next.scheme(), "http" | "https") {
            return attempt.error("unsupported redirect scheme");
        }
        if is_always_blocked_url(next) {
            return attempt.error(BlockedAddressError::metadata());
        }
        let origin_is_public = attempt.previous().first().is_none_or(|origin| !is_non_public_host_literal(origin));
        if origin_is_public && is_non_public_host_literal(next) {
            return attempt.error(BlockedAddressError::private_redirect());
        }
        attempt.follow()
    })
}

/// Resolves `url` and returns `true` if it is non-public OR if DNS lookup fails/times out/returns
/// empty (fail-closed, intended for validating untrusted targets and redirect hops).
pub async fn url_resolves_non_public_fail_closed(url: &Url, timeout: Duration) -> bool {
    if is_non_public_host_literal(url) {
        return true;
    }
    let Some(host) = url.host_str() else { return true };
    let norm = normalize_host(host);
    if let Ok(ip) = norm.parse::<IpAddr>() {
        return is_non_public_ip(ip);
    }
    if timeout.is_zero() {
        return true;
    }
    let port = url.port_or_known_default().unwrap_or(80);
    match tokio::time::timeout(timeout, tokio::net::lookup_host((norm, port))).await {
        Ok(Ok(addrs)) => {
            let mut saw_any = false;
            for sa in addrs {
                saw_any = true;
                if is_non_public_ip(sa.ip()) {
                    return true;
                }
            }
            !saw_any
        }
        _ => true,
    }
}

/// Resolves `url` and returns `true` if it resolves to an always-blocked metadata/link-local/
/// unspecified IP OR if DNS lookup fails/times out/returns empty.
pub async fn url_resolves_always_blocked(url: &Url, timeout: Duration) -> bool {
    if is_always_blocked_url(url) {
        return true;
    }
    let Some(host) = url.host_str() else { return true };
    let norm = normalize_host(host);
    if let Ok(ip) = norm.parse::<IpAddr>() {
        return is_always_blocked_ip(ip);
    }
    if timeout.is_zero() {
        return true;
    }
    let port = url.port_or_known_default().unwrap_or(80);
    match tokio::time::timeout(timeout, tokio::net::lookup_host((norm, port))).await {
        Ok(Ok(addrs)) => {
            let mut saw_any = false;
            for sa in addrs {
                saw_any = true;
                if is_always_blocked_ip(sa.ip()) {
                    return true;
                }
            }
            !saw_any
        }
        _ => true,
    }
}

/// Checks whether an *origin* URL resolves to a local/private address (failing closed to `false`,
/// i.e. treating the origin as public, on DNS error/timeout so a lookup failure never upgrades a
/// public origin to local).
async fn url_resolves_non_public_origin(url: &Url, timeout: Duration) -> bool {
    if is_non_public_host_literal(url) {
        return true;
    }
    let Some(host) = url.host_str() else { return false };
    let norm = normalize_host(host);
    if let Ok(ip) = norm.parse::<IpAddr>() {
        return is_non_public_ip(ip);
    }
    if timeout.is_zero() {
        return false;
    }
    let port = url.port_or_known_default().unwrap_or(80);
    match tokio::time::timeout(timeout, tokio::net::lookup_host((norm, port))).await {
        Ok(Ok(addrs)) => addrs.into_iter().any(|sa| is_non_public_ip(sa.ip())),
        _ => false,
    }
}

/// Blocks SSRF redirects:
/// 1. Always blocks any metadata/link-local/`0.0.0.0/8` target (even from local origins).
/// 2. Blocks redirects from public origins to any non-public address (failing closed on DNS
///    timeout/error for `next`).
/// 3. Allows direct user-configured localhost/LAN origins to redirect to non-metadata local/LAN
///    targets.
pub async fn is_redirect_blocked(
    start: &Url,
    start_non_public: &mut Option<bool>,
    next: &Url,
    timeout: Duration,
) -> bool {
    if is_always_blocked_url(start) || url_resolves_always_blocked(next, timeout).await {
        return true;
    }
    if is_non_public_host_literal(start) {
        *start_non_public = Some(true);
        return false;
    }
    if !url_resolves_non_public_fail_closed(next, timeout).await {
        return false;
    }
    let origin_non_public = match *start_non_public {
        Some(v) => v,
        None => {
            let v = url_resolves_non_public_origin(start, timeout).await;
            *start_non_public = Some(v);
            v
        }
    };
    !origin_non_public
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::block;

    #[test]
    fn classifies_ipv4_ipv6_metadata_and_local_hosts() {
        for addr in [
            "0.0.0.0",
            "0.1.2.3",
            "127.0.0.1",
            "127.255.255.254",
            "10.0.0.1",
            "172.16.0.1",
            "172.31.255.254",
            "192.168.1.1",
            "169.254.169.254",
            "100.64.0.1",
            "100.100.100.200",
            "192.0.0.192",
            "198.18.0.1",
            "224.0.0.1",
            "240.0.0.1",
            "255.255.255.255",
            "::",
            "::1",
            "::127.0.0.1",
            "::169.254.169.254",
            "::ffff:127.0.0.1",
            "::ffff:192.168.1.10",
            "::ffff:0.0.0.0",
            "::ffff:0:127.0.0.1",
            "64:ff9b::127.0.0.1",
            "64:ff9b::169.254.169.254",
            "64:ff9b::10.0.0.1",
            "64:ff9b:1::1",
            "fe80::1",
            "fec0::1",
            "fc00::1",
            "fd00:ec2::254",
            "2002:7f00:0001::1",
            "2002:c0a8:0101::1",
            "2001:0000:4136:e378:8000:63bf:3fff:fdd2",
            "100::1",
            "2001:2::1",
            "ff02::1",
        ] {
            let ip: IpAddr = addr.parse().unwrap();
            assert!(is_non_public_ip(ip), "must classify {addr} as non-public");
        }

        for addr in [
            "1.1.1.1",
            "8.8.8.8",
            "93.184.216.34",
            "172.15.0.1",
            "172.32.0.1",
            "203.0.113.10",
            "2606:4700:4700::1111",
            "64:ff9b::93.184.216.34",
            "::ffff:93.184.216.34",
        ] {
            let ip: IpAddr = addr.parse().unwrap();
            assert!(!is_non_public_ip(ip), "must classify {addr} as public");
        }

        for meta in [
            "169.254.169.254",
            "169.254.0.1",
            "100.100.100.200",
            "192.0.0.192",
            "fd00:ec2::254",
            "fe80::1",
            "::ffff:169.254.169.254",
            "::ffff:100.100.100.200",
            "64:ff9b::169.254.169.254",
            "::169.254.169.254",
            "2002:a9fe:a9fe::1",
        ] {
            let ip: IpAddr = meta.parse().unwrap();
            assert!(is_metadata_ip(ip), "must classify {meta} as metadata/link-local");
            assert!(is_always_blocked_ip(ip), "must always block {meta}");
        }

        for host in [
            "localhost",
            "foo.localhost",
            "nas.local",
            "router.lan",
            "server.home",
            "api.internal",
            "box.home.arpa",
            "metadata.goog",
            "sub.metadata.goog",
            "metadata.google.internal",
            "printer",
        ] {
            assert!(is_non_public_host_str(host), "must classify {host} as non-public");
        }
        assert!(is_metadata_host("metadata.goog"));
        assert!(is_metadata_host("metadata.google.internal"));
        assert!(is_always_blocked_host("metadata.goog."));
        assert!(is_always_blocked_host("0.1.2.3"));
        assert!(!is_always_blocked_host("127.0.0.1"));
        assert!(!is_always_blocked_host("192.168.1.10"));
    }

    #[test]
    fn host_label_redacts_ipv4_mapped_and_local_domains() {
        for (u, expected) in [
            ("http://[::ffff:192.168.1.1]/x", "a device on your network"),
            ("http://[::ffff:127.0.0.1]:8080/x", "this computer"),
            ("http://localhost./x", "this computer"),
            ("http://sub.localhost/x", "this computer"),
            ("http://nas.local:8096/x", "a device on your network"),
            ("http://router.lan/x", "a device on your network"),
            ("http://box.home/x", "a device on your network"),
            ("http://svc.internal/x", "a device on your network"),
            ("http://media.home.arpa/x", "a device on your network"),
            ("http://100.100.100.200/x", "a device on your network"),
            ("http://[fd00:ec2::254]/x", "a device on your network"),
            ("https://cdn.example.com/a", "cdn.example.com"),
            ("https://cdn.example.com:8443/a", "cdn.example.com:8443"),
        ] {
            assert_eq!(host_label(&Url::parse(u).unwrap()), expected, "{u}");
        }
    }

    #[test]
    fn fail_closed_on_dns_timeout_and_blocks_local_to_metadata_redirects() {
        block(async {
            let public_origin = Url::parse("https://203.0.113.10/stream").unwrap();
            let unresolved = Url::parse("https://definitely-does-not-exist.invalid/video.mkv").unwrap();
            // Zero timeout -> fail closed for public origin!
            let mut cache = None;
            assert!(is_redirect_blocked(&public_origin, &mut cache, &unresolved, Duration::ZERO).await);
            // Real DNS error -> fail closed for public origin!
            let mut cache = None;
            assert!(is_redirect_blocked(&public_origin, &mut cache, &unresolved, Duration::from_secs(2)).await);

            // Local origin redirecting to metadata/link-local MUST be blocked!
            let local_origin = Url::parse("http://192.168.1.10:8096/start").unwrap();
            for meta in [
                "http://169.254.169.254/latest/meta-data/",
                "http://100.100.100.200/latest/meta-data/",
                "http://[fd00:ec2::254]/latest/meta-data/",
                "http://[fe80::1]/secret",
                "http://0.0.0.0:8080/secret",
                "http://metadata.goog/computeMetadata/v1/",
                "http://metadata.google.internal/computeMetadata/v1/",
            ] {
                let mut local_cache = None;
                assert!(
                    is_redirect_blocked(
                        &local_origin,
                        &mut local_cache,
                        &Url::parse(meta).unwrap(),
                        Duration::from_secs(1)
                    )
                    .await,
                    "local origin redirecting to {meta} must be blocked"
                );
            }

            // Subtitle URL validation
            assert!(is_allowed_subtitle_url(
                "https://subs.example.com/en.srt",
                Some("https://addon.example.com/manifest.json")
            ));
            assert!(!is_allowed_subtitle_url(
                "http://127.0.0.1:8080/secret",
                Some("https://addon.example.com/manifest.json")
            ));
            assert!(!is_allowed_subtitle_url(
                "http://192.168.1.1/admin",
                Some("https://addon.example.com/manifest.json")
            ));
            assert!(!is_allowed_subtitle_url(
                "http://169.254.169.254/latest",
                Some("https://addon.example.com/manifest.json")
            ));
            assert!(!is_allowed_subtitle_url(
                "http://169.254.169.254/latest",
                Some("http://127.0.0.1:7000/manifest.json")
            ));
            assert!(!is_allowed_subtitle_url("file:///etc/passwd", Some("http://127.0.0.1:7000/manifest.json")));
            assert!(!is_allowed_subtitle_url("https://user:pass@subs.example.com/en.srt", None));
            assert!(is_allowed_subtitle_url(
                "http://192.168.1.10:8096/sub.vtt",
                Some("http://192.168.1.10:8096/manifest.json")
            ));
        });
    }
}
