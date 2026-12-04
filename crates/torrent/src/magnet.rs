//! Validates add-on torrent hashes and tracker sources and builds magnet links.

const MAX_TRACKERS: usize = 20;

pub fn info_hash(raw: &str) -> Option<String> {
    let raw = raw.trim();
    if raw.len() == 40 && raw.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Some(raw.to_ascii_lowercase());
    }
    if raw.len() != 32 {
        return None;
    }
    let (mut bits, mut n, mut out) = (0u64, 0, String::with_capacity(40));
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
            out.push(char::from_digit(((bits >> n) & 0xf) as u32, 16).unwrap_or('0'));
        }
    }
    Some(out)
}

pub fn trackers(sources: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for url in sources.iter().filter_map(|s| s.strip_prefix("tracker:")).map(str::trim) {
        let scheme = url.split_once("://").map(|(s, _)| s.to_ascii_lowercase());
        if !matches!(scheme.as_deref(), Some("http" | "https" | "udp")) || url.chars().any(char::is_whitespace) {
            continue;
        }
        if !out.iter().any(|t| t == url) {
            out.push(url.to_owned());
            if out.len() == MAX_TRACKERS {
                break;
            }
        }
    }
    out
}

pub fn magnet(info_hash: &str, trackers: &[String]) -> String {
    let mut link = format!("magnet:?xt=urn:btih:{info_hash}");
    for t in trackers {
        link.push_str("&tr=");
        for b in t.bytes() {
            if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
                link.push(b as char);
            } else {
                link.push_str(&format!("%{b:02X}"));
            }
        }
    }
    link
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hashes_trackers_and_magnet_links() {
        let want = "0123456789abcdef0123456789abcdef01234567";
        for (raw, expected) in [
            ("0123456789ABCDEF0123456789abcdef01234567", Some(want)),
            ("AERUKZ4JVPG66AJDIVTYTK6N54ASGRLH", Some(want)),
            ("xyz", None),
            (&"g".repeat(40), None),
            ("AERUKZ4JVPG66AJDIVTYTK6N54ASGRL1", None),
        ] {
            assert_eq!(info_hash(raw).as_deref(), expected);
        }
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
        let many: Vec<String> = (0..50).map(|i| format!("tracker:udp://t{i}.example.org:80/announce")).collect();
        assert_eq!(trackers(&many).len(), MAX_TRACKERS);
        assert_eq!(
            magnet(want, &["udp://tracker.example.org:1337/announce".into()]),
            format!("magnet:?xt=urn:btih:{want}&tr=udp%3A%2F%2Ftracker.example.org%3A1337%2Fannounce")
        );
    }
}
