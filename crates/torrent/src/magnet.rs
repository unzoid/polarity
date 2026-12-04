//! What an add-on's torrent stream names (`infoHash`, `fileIdx`, `sources`),
//! checked and turned into the magnet link the engine opens.

/// The most trackers taken from one stream: enough for any real list, and an
/// add-on can't make the engine contact hundreds of hosts.
const MAX_TRACKERS: usize = 20;

const HEX_LOWER: &[u8; 16] = b"0123456789abcdef";
const HEX_UPPER: &[u8; 16] = b"0123456789ABCDEF";

/// A 40-character hex info hash, lower case, from hex or the 32-character
/// base32 form; `None` for anything else.
pub fn info_hash(raw: &str) -> Option<String> {
    let raw = raw.trim();
    if raw.len() == 40 && raw.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Some(raw.to_ascii_lowercase());
    }
    if raw.len() == 32 {
        let mut bits: u64 = 0;
        let mut n = 0;
        let mut out = String::with_capacity(40);
        for b in raw.bytes() {
            let v = match b.to_ascii_uppercase() {
                c @ b'A'..=b'Z' => c - b'A',
                c @ b'2'..=b'7' => c - b'2' + 26,
                _ => return None,
            };
            bits = (bits << 5) | u64::from(v);
            n += 5;
            while n >= 4 {
                n -= 4;
                out.push(HEX_LOWER[((bits >> n) & 0xf) as usize] as char);
            }
        }
        return Some(out);
    }
    None
}

/// The trackers among a stream's `sources` (`tracker:<url>`): http, https and
/// udp announce links only, at most [`MAX_TRACKERS`], each once.
///
/// Prefers lower-latency `udp://` trackers ahead of `https://` and `http://`
/// when a stream lists more than [`MAX_TRACKERS`].
pub fn trackers(sources: &[String]) -> Vec<String> {
    let mut udp: Vec<&str> = Vec::new();
    let mut https: Vec<&str> = Vec::new();
    let mut http: Vec<&str> = Vec::new();
    for s in sources {
        let Some(url) = s.strip_prefix("tracker:") else { continue };
        let url = url.trim();
        let Some((scheme, _)) = url.split_once("://") else { continue };
        if url.bytes().any(|b| b.is_ascii_whitespace()) || url.chars().any(char::is_whitespace) {
            continue;
        }
        let bucket = if scheme.eq_ignore_ascii_case("udp") {
            &mut udp
        } else if scheme.eq_ignore_ascii_case("https") {
            &mut https
        } else if scheme.eq_ignore_ascii_case("http") {
            &mut http
        } else {
            continue;
        };
        if bucket.len() < MAX_TRACKERS && !bucket.contains(&url) {
            bucket.push(url);
        }
        if udp.len() == MAX_TRACKERS {
            break;
        }
    }
    let total = (udp.len() + https.len() + http.len()).min(MAX_TRACKERS);
    let mut out = Vec::with_capacity(total);
    for url in udp.into_iter().chain(https).chain(http).take(MAX_TRACKERS) {
        out.push(url.to_owned());
    }
    out
}

/// `magnet:?xt=urn:btih:<hash>` with the trackers as `tr` parameters.
pub fn magnet(info_hash: &str, trackers: &[String]) -> String {
    let extra: usize = trackers.iter().map(|t| 4 + t.len() + 12).sum();
    let mut link = String::with_capacity(20 + info_hash.len() + extra);
    link.push_str("magnet:?xt=urn:btih:");
    link.push_str(info_hash);
    for t in trackers {
        link.push_str("&tr=");
        push_percent_encoded(&mut link, t);
    }
    link
}

fn push_percent_encoded(out: &mut String, s: &str) {
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push('%');
            out.push(HEX_UPPER[(b >> 4) as usize] as char);
            out.push(HEX_UPPER[(b & 0xf) as usize] as char);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_and_base32_hashes() {
        let hex = "0123456789ABCDEF0123456789abcdef01234567";
        assert_eq!(info_hash(hex).as_deref(), Some("0123456789abcdef0123456789abcdef01234567"));
        // The same 20 bytes in base32.
        assert_eq!(
            info_hash("AERUKZ4JVPG66AJDIVTYTK6N54ASGRLH").as_deref(),
            Some("0123456789abcdef0123456789abcdef01234567")
        );
        assert_eq!(info_hash("xyz"), None);
        assert_eq!(info_hash(&"g".repeat(40)), None);
        assert_eq!(info_hash("AERUKZ4JVPG66AJDIVTYTK6N54ASGRL1"), None);
    }

    #[test]
    fn only_tracker_sources_with_web_or_udp_links() {
        let sources: Vec<String> = [
            "tracker:udp://tracker.example.org:1337/announce",
            "tracker:https://tracker.example.com/announce",
            "tracker:udp://tracker.example.org:1337/announce",
            "dht:0123456789abcdef0123456789abcdef01234567",
            "tracker:file:///etc/passwd",
            "tracker:http://bad host.invalid/announce",
            "https://media.example.com/film.mkv",
        ]
        .map(String::from)
        .to_vec();
        assert_eq!(
            trackers(&sources),
            ["udp://tracker.example.org:1337/announce", "https://tracker.example.com/announce"]
        );
    }

    #[test]
    fn trackers_are_capped_and_prefer_udp() {
        let mut sources: Vec<String> = (0..25).map(|i| format!("tracker:http://h{i}.example.org:80/announce")).collect();
        sources.extend((0..5).map(|i| format!("tracker:udp://u{i}.example.org:1337/announce")));
        let picked = trackers(&sources);
        assert_eq!(picked.len(), MAX_TRACKERS);
        assert!(picked[..5].iter().all(|t| t.starts_with("udp://")));
    }

    #[test]
    fn magnet_link_encodes_trackers() {
        let link =
            magnet("0123456789abcdef0123456789abcdef01234567", &["udp://tracker.example.org:1337/announce".into()]);
        assert_eq!(
            link,
            "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567&tr=udp%3A%2F%2Ftracker.example.org%3A1337%2Fannounce"
        );
    }
}
