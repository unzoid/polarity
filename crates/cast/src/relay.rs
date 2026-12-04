//! Cast Phase 2 relay detection helpers.
//!
//! Chromecast receivers on the LAN cannot reach loopback addresses (`127.0.0.1`, `localhost`,
//! `[::1]`), local filesystem paths (`file://`), or streams that require custom HTTP headers
//! (`Authorization`, `Cookie`, `Referer`, etc.). Callers classify every playback target with
//! [`CastMediaTarget::classify`] or [`needs_lan_relay`] so incompatible sources are routed
//! through `polar_torrent::MediaRelay`'s scoped LAN token instead of failing on the TV.

use std::net::{Ipv4Addr, Ipv6Addr};

use crate::messages::Load;

/// Why a media source cannot be fetched directly by a Chromecast receiver.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RelayReason {
    /// Local filesystem path or `file://` URI.
    LocalFile,
    /// Loopback or unspecified bind address (`127.0.0.0/8`, `localhost`, `::1`, `0.0.0.0`, `::`).
    LoopbackUrl,
    /// Stream requires custom HTTP headers that Cast's Default Media Receiver cannot attach.
    CustomHeaders,
}

/// Routing decision for a media source handed to Google Cast.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CastMediaTarget {
    /// Reachable directly by the Cast receiver with no LAN relay needed.
    Direct { url: String },
    /// Must be published via `MediaRelay::lan_grant` before issuing Cast `LOAD`.
    LanRelay { source_url: String, headers: Vec<(String, String)>, reasons: Vec<RelayReason> },
}

impl CastMediaTarget {
    /// Classifies `url` + `headers` into either [`CastMediaTarget::Direct`] or [`CastMediaTarget::LanRelay`].
    pub fn classify(url: impl Into<String>, headers: Vec<(String, String)>) -> Self {
        let url = url.into();
        let reasons = relay_reasons(&url, &headers);
        if reasons.is_empty() {
            CastMediaTarget::Direct { url }
        } else {
            CastMediaTarget::LanRelay { source_url: url, headers, reasons }
        }
    }

    /// Returns `true` when this target must go through a LAN media relay.
    pub fn needs_relay(&self) -> bool {
        matches!(self, CastMediaTarget::LanRelay { .. })
    }

    /// Returns the direct URL when no LAN relay is needed.
    pub fn direct_url(&self) -> Option<&str> {
        match self {
            CastMediaTarget::Direct { url } => Some(url),
            CastMediaTarget::LanRelay { .. } => None,
        }
    }

    /// Returns the reasons a LAN relay is required (empty for [`CastMediaTarget::Direct`]).
    pub fn reasons(&self) -> &[RelayReason] {
        match self {
            CastMediaTarget::Direct { .. } => &[],
            CastMediaTarget::LanRelay { reasons, .. } => reasons,
        }
    }

    /// Builds a Cast [`Load`] payload, requiring a valid non-loopback `relay_url` whenever
    /// this target is [`CastMediaTarget::LanRelay`].
    pub fn into_load(
        &self,
        relay_url: Option<String>,
        title: String,
        subtitle: String,
        image: Option<String>,
        start: f64,
    ) -> Result<Load, &'static str> {
        let url = match self {
            CastMediaTarget::Direct { url } => url.clone(),
            CastMediaTarget::LanRelay { .. } => {
                let relayed = relay_url.ok_or("a LAN relay URL is required to cast this source")?;
                if needs_lan_relay(&relayed, &[]) {
                    return Err("LAN relay URL must be a non-loopback HTTP(S) address reachable by the TV");
                }
                relayed
            }
        };
        Ok(Load { url, title, subtitle, image, start })
    }
}

/// Returns `true` if `url` + `headers` cannot be fetched directly by a Chromecast receiver
/// and must be served through `MediaRelay`'s scoped LAN token.
pub fn needs_lan_relay(url: &str, headers: &[(String, String)]) -> bool {
    !relay_reasons(url, headers).is_empty()
}

/// Returns all reasons `url` + `headers` require a LAN relay (empty when directly castable).
pub fn relay_reasons(url: &str, headers: &[(String, String)]) -> Vec<RelayReason> {
    let mut reasons = Vec::new();
    let trimmed = url.trim();

    if is_local_file_path(trimmed) {
        reasons.push(RelayReason::LocalFile);
    } else if is_loopback_http_url(trimmed) {
        reasons.push(RelayReason::LoopbackUrl);
    }

    if has_custom_headers(headers) {
        reasons.push(RelayReason::CustomHeaders);
    }

    reasons
}

fn has_custom_headers(headers: &[(String, String)]) -> bool {
    headers.iter().any(|(k, v)| !k.trim().is_empty() && !v.trim().is_empty())
}

fn is_local_file_path(url: &str) -> bool {
    if url.is_empty() {
        return true;
    }
    if let Some((scheme, _)) = url.split_once("://") {
        return scheme.eq_ignore_ascii_case("file");
    }
    // No scheme delimiter (`://`) -> filesystem path (Unix `/...`, Windows `C:\...`, UNC `\\...`, or relative).
    true
}

fn is_loopback_http_url(url: &str) -> bool {
    let Some((scheme, rest)) = url.split_once("://") else {
        return false;
    };
    if !scheme.eq_ignore_ascii_case("http") && !scheme.eq_ignore_ascii_case("https") {
        return false;
    }
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let hostport = authority.rsplit_once('@').map(|(_, h)| h).unwrap_or(authority);
    if hostport.is_empty() {
        return false;
    }

    if let Some(after_open) = hostport.strip_prefix('[') {
        let Some(close) = after_open.find(']') else {
            return false;
        };
        let raw_v6 = &after_open[..close];
        // Strip optional IPv6 zone identifier (`%eth0` or `%25eth0`).
        let v6_str = raw_v6.split('%').next().unwrap_or(raw_v6);
        if let Ok(v6) = v6_str.parse::<Ipv6Addr>() {
            return is_loopback_v6(v6);
        }
        return false;
    }

    let host = match hostport.rsplit_once(':') {
        Some((h, p)) if p.bytes().all(|b| b.is_ascii_digit()) => h,
        _ => hostport,
    };
    let host = host.trim_end_matches('.');
    if host.eq_ignore_ascii_case("localhost") || host.to_ascii_lowercase().ends_with(".localhost") {
        return true;
    }
    if let Ok(v4) = host.parse::<Ipv4Addr>() {
        return v4.is_loopback() || v4.is_unspecified();
    }
    false
}

fn is_loopback_v6(v6: Ipv6Addr) -> bool {
    if v6.is_loopback() || v6.is_unspecified() {
        return true;
    }
    v6.to_ipv4_mapped().is_some_and(|v4| v4.is_loopback() || v4.is_unspecified())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_loopback_urls_local_files_and_custom_headers() {
        // Direct public & LAN HTTP(S) URLs without custom headers need no relay.
        for direct in [
            "https://media.example.com/movie.mp4",
            "http://media.example.com:8080/live/index.m3u8",
            "http://192.0.2.50:49152/lan/tok123/media.mp4",
            "https://[2001:db8::1]:8443/video.mkv",
        ] {
            assert!(!needs_lan_relay(direct, &[]), "expected direct: {direct}");
            assert_eq!(CastMediaTarget::classify(direct, vec![]), CastMediaTarget::Direct { url: direct.into() });
        }

        // Loopback addresses (IPv4, IPv6, IPv4-mapped IPv6, localhost, 0.0.0.0) require LAN relay.
        for loopback in [
            "http://127.0.0.1:51234/abc/1/video.mkv",
            "http://127.0.1.1:8080/stream.mp4",
            "http://localhost:9000/video.mp4",
            "https://media.localhost:8443/video.mp4",
            "http://[::1]:51234/abc/1/video.mp4",
            "http://[0:0:0:0:0:0:0:1]:8080/a.mp4",
            "http://[::ffff:127.0.0.1]:8080/a.mp4",
            "http://0.0.0.0:8080/a.mp4",
            "http://[::]:8080/a.mp4",
        ] {
            assert!(needs_lan_relay(loopback, &[]), "expected relay for loopback: {loopback}");
            let target = CastMediaTarget::classify(loopback, vec![]);
            assert!(target.needs_relay());
            assert_eq!(target.reasons(), &[RelayReason::LoopbackUrl]);
        }

        // Local file URIs and filesystem paths require LAN relay.
        for local in [
            "file:///Users/alice/Movies/film.mkv",
            "file://localhost/tmp/offline.mp4",
            "/var/media/offline.mp4",
            r"C:\Media\offline.mp4",
            "downloads/episode.mkv",
        ] {
            assert!(needs_lan_relay(local, &[]), "expected relay for local path: {local}");
            let target = CastMediaTarget::classify(local, vec![]);
            assert!(target.needs_relay());
            assert_eq!(target.reasons(), &[RelayReason::LocalFile]);
        }

        // Public URL with custom headers requires LAN relay.
        let hdrs = vec![("Authorization".into(), "Bearer secret".into())];
        assert!(needs_lan_relay("https://media.example.com/protected.mp4", &hdrs));
        let target = CastMediaTarget::classify("https://media.example.com/protected.mp4", hdrs.clone());
        assert_eq!(target.reasons(), &[RelayReason::CustomHeaders]);

        // Blank header pairs do not trigger a relay unnecessarily.
        let blank_hdrs = vec![("  ".into(), "x".into()), ("Authorization".into(), "   ".into())];
        assert!(!needs_lan_relay("https://media.example.com/public.mp4", &blank_hdrs));

        // Combined reasons (loopback + custom headers).
        let combo = CastMediaTarget::classify("http://127.0.0.1:9999/a.mp4", hdrs);
        assert_eq!(combo.reasons(), &[RelayReason::LoopbackUrl, RelayReason::CustomHeaders]);
    }

    #[test]
    fn into_load_enforces_non_loopback_relay_url() {
        let direct = CastMediaTarget::classify("https://media.example.com/film.mp4", vec![]);
        let load = direct.into_load(None, "Film".into(), String::new(), None, 12.0).unwrap();
        assert_eq!(load.url, "https://media.example.com/film.mp4");

        let local = CastMediaTarget::classify("file:///tmp/offline.mp4", vec![]);
        assert!(local.into_load(None, "Offline".into(), String::new(), None, 0.0).is_err());
        assert!(local
            .into_load(
                Some("http://127.0.0.1:45000/lan/tok/media.mp4".into()),
                "Offline".into(),
                String::new(),
                None,
                0.0
            )
            .is_err());

        let relayed = local
            .into_load(
                Some("http://192.0.2.10:45000/lan/tok/media.mp4".into()),
                "Offline".into(),
                String::new(),
                None,
                45.0,
            )
            .unwrap();
        assert_eq!(relayed.url, "http://192.0.2.10:45000/lan/tok/media.mp4");
        assert_eq!(relayed.start, 45.0);
    }
}
