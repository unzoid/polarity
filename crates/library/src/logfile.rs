//! The app's log file (critique M14): `polar.log` in the app's log folder,
//! moved to `polar.log.1` when it passes a size, so the two never hold more
//! than about twice that. `src-tauri/src/logging.rs` hands it to `tracing`.
//!
//! What goes in is what the app writes there: hosts and plain reasons, never
//! keys, add-on links or titles. Links that slip in anyway (an error that
//! quotes its URL) are cut to their host on the way, as Copy Details does: add-on
//! and stream links carry keys and tokens (#195). A file that can't be opened or
//! written is skipped quietly: logging must never stop the app.

use std::borrow::Cow;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const ROTATE_BACKOFF: Duration = Duration::from_secs(5);

/// A log file that starts over (keeping one old copy) past `max` bytes.
/// Cheap to clone; every clone writes to the same file.
#[derive(Clone)]
pub struct LogFile {
    inner: Arc<Mutex<Inner>>,
    /// The user's home folder as it may appear in a line (both slash kinds), written as `~`.
    /// Stored outside the mutex so redaction runs without holding the file lock.
    home: Arc<[String]>,
}

struct Inner {
    path: PathBuf,
    max: u64,
    open: Option<(File, u64)>,
    /// Cooldown after a failed rotation rename (e.g. locked `.1` file on Windows).
    rotate_retry_after: Option<Instant>,
}

impl LogFile {
    pub fn new(path: impl Into<PathBuf>, max: u64) -> Self {
        LogFile {
            inner: Arc::new(Mutex::new(Inner { path: path.into(), max, open: None, rotate_retry_after: None })),
            home: Arc::from([]),
        }
    }

    /// Paths under `home` are written from `~`, so the log never carries the user's name
    /// (`C:\Users\<name>\…`): people are asked to send its lines with bug reports (test report 1,
    /// item 30), and Copy Details hides the home folder the same way.
    pub fn hiding_home(mut self, home: &Path) -> Self {
        let h = home.to_string_lossy().trim_end_matches(['/', '\\']).to_owned();
        if h.len() > 1 {
            let mut variants = vec![h.replace('/', "\\"), h.replace('\\', "/")];
            variants.dedup();
            self.home = Arc::from(variants);
        }
        self
    }

    /// The older half, `<name>.1`.
    pub fn previous(path: &Path) -> PathBuf {
        let mut name = path.file_name().unwrap_or_default().to_owned();
        name.push(".1");
        path.with_file_name(name)
    }
}

impl Inner {
    fn open_append(&self) -> io::Result<File> {
        match OpenOptions::new().create(true).append(true).open(&self.path) {
            Ok(f) => Ok(f),
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                if let Some(dir) = self.path.parent() {
                    fs::create_dir_all(dir)?;
                }
                OpenOptions::new().create(true).append(true).open(&self.path)
            }
            Err(e) => Err(e),
        }
    }

    fn try_rotate(&mut self) -> bool {
        let prev = LogFile::previous(&self.path);
        match fs::rename(&self.path, &prev) {
            Ok(()) => {
                self.rotate_retry_after = None;
                true
            }
            Err(_) => {
                // On Windows, replacing an existing `.1` can fail if a previous file is read-only
                // or transiently locked; try removing `.1` once before backing off.
                if fs::remove_file(&prev).is_ok() && fs::rename(&self.path, &prev).is_ok() {
                    self.rotate_retry_after = None;
                    return true;
                }
                self.rotate_retry_after = Some(Instant::now() + ROTATE_BACKOFF);
                false
            }
        }
    }

    fn can_rotate_now(&self) -> bool {
        self.rotate_retry_after.is_none_or(|until| Instant::now() >= until)
    }

    fn file(&mut self, adding: u64) -> io::Result<&mut File> {
        let full = matches!(&self.open, Some((_, size)) if *size > 0 && size + adding > self.max);
        if full && self.can_rotate_now() {
            self.open = None;
            let _ = self.try_rotate();
        }
        if self.open.is_none() {
            let file = self.open_append()?;
            let size = file.metadata()?.len();
            if size > 0 && size + adding > self.max && self.can_rotate_now() {
                drop(file);
                let _ = self.try_rotate();
                let reopened = self.open_append()?;
                let reopened_size = reopened.metadata()?.len();
                self.open = Some((reopened, reopened_size));
            } else {
                self.open = Some((file, size));
            }
        }
        let (file, size) = self.open.as_mut().expect("opened above");
        *size += adding;
        Ok(file)
    }
}

/// `text` with every link (`scheme://…`) cut to `<host>`, or None when there is none. The
/// user name and password, path, query and fragment are what carry keys; the host stays, to
/// say which server it was.
fn hide_links(text: &str) -> Option<String> {
    if !text.contains("://") {
        return None;
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(sep) = rest.find("://") {
        let scheme_len =
            rest[..sep].bytes().rev().take_while(|b| b.is_ascii_alphanumeric() || b"+.-".contains(b)).count();
        let start = sep - scheme_len;
        let after = &rest[sep + 3..];
        out.push_str(&rest[..start]);
        if scheme_len == 0 {
            // Not a link after all ("a :// b"): kept as it was.
            out.push_str("://");
            rest = after;
            continue;
        }
        // An IPv6 host's brackets belong to the link; a sentence's comma or full stop doesn't.
        let from = if after.starts_with('[') { after.find(']').map_or(0, |i| i + 1) } else { 0 };
        let end = after[from..]
            .find(|c: char| c.is_whitespace() || "\"'<>`)]}|^".contains(c))
            .map_or(after.len(), |i| i + from);
        let end = after[..end].trim_end_matches(['.', ',', ';', ':', '!', '?']).len().max(from);
        let link = &after[..end];
        let authority = &link[..link.find(['/', '?', '#']).unwrap_or(link.len())];
        out.push('<');
        out.push_str(&host_shown(authority.rsplit('@').next().unwrap_or_default()));
        out.push('>');
        rest = &after[end..];
    }
    out.push_str(rest);
    Some(out)
}

/// A link's host as the log names it: addresses on the user's own network aren't written
/// (AGENTS.md: no LAN addresses in logs), as in Copy Details (`src/lib/playback/startLog.ts`).
fn host_shown(host_port: &str) -> Cow<'_, str> {
    let host = match host_port.rsplit_once(':') {
        Some((h, port)) if !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit()) && !h.ends_with(':') => h,
        _ => host_port,
    };
    let host = host.trim_start_matches('[').trim_end_matches(']').trim_end_matches('.');
    if host.eq_ignore_ascii_case("localhost") || ends_with_ci(host, ".localhost") {
        return Cow::Borrowed("this computer");
    }
    if let Ok(ip) = host.parse::<std::net::IpAddr>() {
        if is_loopback_ip(ip) {
            return Cow::Borrowed("this computer");
        }
        if is_non_public_ip(ip) {
            return Cow::Borrowed("a device on your network");
        }
        return Cow::Borrowed(host_port);
    }
    if is_local_domain(host) {
        return Cow::Borrowed("a device on your network");
    }
    Cow::Borrowed(host_port)
}

fn ends_with_ci(s: &str, suffix: &str) -> bool {
    let sb = s.as_bytes();
    let suf = suffix.as_bytes();
    sb.len() >= suf.len() && sb[sb.len() - suf.len()..].eq_ignore_ascii_case(suf)
}

fn is_local_domain(host: &str) -> bool {
    const LOCAL: [&str; 8] =
        ["local", "lan", "home", "internal", "home.arpa", "localdomain", "metadata.goog", "metadata.google.internal"];
    LOCAL.iter().any(|d| host.eq_ignore_ascii_case(d) || ends_with_ci(host, &format!(".{d}")))
}

fn is_loopback_ip(ip: std::net::IpAddr) -> bool {
    match ip {
        std::net::IpAddr::V4(v4) => v4.is_loopback(),
        std::net::IpAddr::V6(v6) => v6.is_loopback() || v6.to_ipv4_mapped().is_some_and(|v4| v4.is_loopback()),
    }
}

fn is_non_public_v4(v4: std::net::Ipv4Addr) -> bool {
    let [a, b, ..] = v4.octets();
    a == 0
        || v4.is_loopback()
        || v4.is_private()
        || v4.is_link_local()
        || (a == 100 && (b & 0xc0) == 64)
        || v4.is_broadcast()
        || v4.is_multicast()
        || a >= 240
}

fn is_non_public_ip(ip: std::net::IpAddr) -> bool {
    match ip {
        std::net::IpAddr::V4(v4) => is_non_public_v4(v4),
        std::net::IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                return is_non_public_v4(v4);
            }
            let segs = v6.segments();
            // Deprecated IPv4-compatible `::a.b.c.d`
            if segs[0..6] == [0, 0, 0, 0, 0, 0] {
                return true;
            }
            // NAT64 well-known `64:ff9b::/96` (check embedded IPv4) and local-use `64:ff9b:1::/48`
            if segs[0] == 0x0064 && segs[1] == 0xff9b {
                if segs[2] == 1 {
                    return true;
                }
                if segs[2..6] == [0, 0, 0, 0] {
                    let b = v6.octets();
                    let embedded = std::net::Ipv4Addr::new(b[12], b[13], b[14], b[15]);
                    return is_non_public_v4(embedded);
                }
            }
            // 6to4 (`2002::/16`) and Teredo (`2001:0000::/32`)
            if segs[0] == 0x2002 || (segs[0] == 0x2001 && segs[1] == 0x0000) {
                return true;
            }
            v6.is_loopback()
                || v6.is_unspecified()
                || v6.is_multicast()
                || (segs[0] & 0xfe00) == 0xfc00
                || (segs[0] & 0xffc0) == 0xfe80
                || (segs[0] & 0xffc0) == 0xfec0
        }
    }
}

/// Redacts URLs (`scheme://…` -> `<host>` / `<a device on your network>` / `<this computer>`)
/// using the same rules as `LogFile`.
pub fn redact_links(text: &str) -> Cow<'_, str> {
    match hide_links(text) {
        Some(out) => Cow::Owned(out),
        None => Cow::Borrowed(text),
    }
}

/// Strictly redacts filesystem paths (including space-containing paths), emails, URLs (including
/// path-embedded add-on tokens and URL-wrapped private/link-local/IPv6 addresses), and bare
/// non-public IPv4/IPv6 literals before text crosses into diagnostics reports, UI, or share sheets.
pub fn redact_diagnostics_text(input: &str, extra_paths: &[String]) -> String {
    // 1. Expand caller-supplied roots into `/` and `\` variants so space-containing paths match first.
    let mut path_variants: Vec<String> = Vec::new();
    for p in extra_paths {
        let trimmed = p.trim().trim_end_matches(['/', '\\']);
        if trimmed.len() <= 1 {
            continue;
        }
        let fwd = trimmed.replace('\\', "/");
        let bck = trimmed.replace('/', "\\");
        if !path_variants.contains(&fwd) {
            path_variants.push(fwd);
        }
        if !path_variants.contains(&bck) {
            path_variants.push(bck);
        }
    }
    // Longest paths first so nested roots don't leave fragments behind.
    path_variants.sort_by_key(|a| std::cmp::Reverse(a.len()));

    let mut out = input.to_owned();
    for p in &path_variants {
        if out.contains(p.as_str()) {
            out = out.replace(p.as_str(), "[redacted-path]");
        }
    }

    // 2. Reuse LogFile's URL redaction: strips userinfo, paths (add-on tokens), queries, fragments,
    //    and redacts private/link-local/loopback/IPv6-ULA/IPv4-mapped/local-domain hosts.
    if let Some(linked) = hide_links(&out) {
        out = linked;
    }

    // 3. Redact remaining filesystem paths (including those with spaces, e.g. `/Users/alice/Application Support/Foo`)
    //    and per-token emails / bare non-public IPv4 & IPv6 literals.
    out.lines()
        .map(|line| {
            let no_paths = redact_filesystem_paths(line);
            no_paths.split(' ').map(redact_diag_token).collect::<Vec<_>>().join(" ")
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn redact_filesystem_paths(line: &str) -> String {
    const PREFIXES: &[&str] = &[
        "/Users/",
        "/home/",
        "/var/",
        "/private/",
        "/tmp/",
        "/Library/",
        "/Applications/",
        "C:\\",
        "c:\\",
        "C:/",
        "c:/",
    ];
    let mut out = String::with_capacity(line.len());
    let mut cursor = 0usize;
    while cursor < line.len() {
        let rest = &line[cursor..];
        let mut earliest: Option<(usize, &str)> = None;
        for &pref in PREFIXES {
            if let Some(idx) = rest.find(pref) {
                let abs = cursor + idx;
                let prev_ok = abs == 0
                    || line[..abs].chars().next_back().is_some_and(|c| {
                        c.is_whitespace() || matches!(c, '(' | '[' | '{' | '"' | '\'' | '=' | ':' | ',' | ';')
                    });
                if prev_ok && earliest.is_none_or(|(best, _)| idx < best) {
                    earliest = Some((idx, pref));
                }
            }
        }
        let Some((rel, pref)) = earliest else {
            out.push_str(rest);
            break;
        };
        let start = cursor + rel;
        out.push_str(&line[cursor..start]);
        let after = &line[start..];
        let mut end = after.len();
        let mut i = pref.len();
        let bytes = after.as_bytes();
        while i < bytes.len() {
            let b = bytes[i];
            if matches!(b, b'"' | b'\'' | b')' | b']' | b'}' | b',' | b';' | b'<' | b'>' | b'\r' | b'\n') {
                end = i;
                break;
            }
            if b == b':' && (i + 1 >= bytes.len() || bytes[i + 1].is_ascii_whitespace()) {
                end = i;
                break;
            }
            if b.is_ascii_whitespace() {
                // Continue across single spaces ONLY when the remaining segment still looks like a path
                // continuation (e.g. `Application Support/Polarity/file.json`), stopping before prose words
                // like `couldn't be read` once no further `/` or `\` appears in the next segment.
                let next_ws = after[i + 1..]
                    .find(['"', '\'', ')', ']', '}', ',', ';', '<', '>', '\r', '\n'])
                    .map_or(after.len(), |k| i + 1 + k);
                let tail = &after[i + 1..next_ws];
                let has_more_sep = tail.contains('/') || tail.contains('\\');
                if !has_more_sep {
                    end = i;
                    break;
                }
            }
            i += 1;
        }
        out.push_str("[redacted-path]");
        cursor = start + end;
    }
    out
}

fn redact_diag_token(token: &str) -> String {
    const OUTER: [char; 10] = ['(', ')', '{', '}', '"', '\'', ',', ';', '<', '>'];
    let trimmed = token.trim_matches(OUTER).trim_end_matches('.');
    if trimmed.is_empty() {
        return token.to_owned();
    }
    if looks_like_email(trimmed) || looks_like_non_public_ip_token(trimmed) {
        return token.replace(trimmed, "[redacted]");
    }
    let inner = trimmed.trim_matches(['[', ']']);
    if !inner.is_empty() && (looks_like_email(inner) || looks_like_non_public_ip_token(inner)) {
        return token.replace(inner, "[redacted]");
    }
    if let Some((k, v)) = trimmed.split_once('=') {
        let v_clean = v.trim_matches(OUTER).trim_end_matches('.');
        if !v_clean.is_empty() && (looks_like_email(v_clean) || looks_like_non_public_ip_token(v_clean)) {
            return token.replace(trimmed, &format!("{k}=[redacted]"));
        }
    }
    token.to_owned()
}

fn looks_like_email(s: &str) -> bool {
    s.split_once('@').is_some_and(|(local, domain)| {
        !local.is_empty() && !local.contains("://") && domain.contains('.') && domain.len() >= 3
    })
}

fn looks_like_non_public_ip_token(s: &str) -> bool {
    let s = s.trim_end_matches('.');
    let host = if let Some(rest) = s.strip_prefix('[') {
        let Some((h, tail)) = rest.split_once(']') else {
            return false;
        };
        if !tail.is_empty()
            && !tail.strip_prefix(':').is_some_and(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
        {
            return false;
        }
        h
    } else if s.matches(':').count() == 1 {
        let Some((h, port)) = s.split_once(':') else {
            return false;
        };
        if port.is_empty() || !port.bytes().all(|b| b.is_ascii_digit()) {
            return false;
        }
        h
    } else {
        s
    };
    let host = host.split('%').next().unwrap_or(host).trim_end_matches('.');
    host.parse::<std::net::IpAddr>().is_ok_and(is_non_public_ip)
}

/// `buf` with links cut to their host and the home folder written as `~`, or None when it
/// has neither.
fn hide(buf: &[u8], home: &[String]) -> Option<Vec<u8>> {
    let text = String::from_utf8_lossy(buf);
    let linked = hide_links(&text);
    let text = linked.as_deref().unwrap_or(&text);
    match hide_home(text, home) {
        Some(out) => Some(out.into_bytes()),
        None => linked.map(String::into_bytes),
    }
}

/// `text` with the home folder written as `~`, or None when it isn't in it.
fn hide_home(text: &str, home: &[String]) -> Option<String> {
    if home.is_empty() || !home.iter().any(|h| text.contains(h.as_str())) {
        return None;
    }
    let mut current = Cow::Borrowed(text);
    for h in home {
        if !current.contains(h.as_str()) {
            continue;
        }
        let src = current.as_ref();
        let mut out = String::with_capacity(src.len());
        let mut cursor = 0;
        let mut replaced = false;
        while let Some(rel) = src[cursor..].find(h.as_str()) {
            let at = cursor + rel;
            let end = at + h.len();
            // Only the whole folder: `C:\Users\Ada` isn't in `C:\Users\Adam`.
            if src[end..].chars().next().is_some_and(|c| c.is_alphanumeric() || "._-".contains(c)) {
                out.push_str(&src[cursor..end]);
            } else {
                out.push_str(&src[cursor..at]);
                out.push('~');
                replaced = true;
            }
            cursor = end;
        }
        if replaced {
            out.push_str(&src[cursor..]);
            current = Cow::Owned(out);
        }
    }
    match current {
        Cow::Owned(s) => Some(s),
        Cow::Borrowed(_) => None,
    }
}

impl Write for LogFile {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        // Redact outside the global mutex so concurrent loggers don't serialize on string scans.
        let hidden = hide(buf, &self.home);
        let bytes = hidden.as_deref().unwrap_or(buf);
        let mut inner = self.inner.lock().unwrap_or_else(|p| p.into_inner());
        match inner.file(bytes.len() as u64).and_then(|f| f.write_all(bytes)) {
            Ok(()) => {}
            // Try a fresh handle next time (the folder may have been removed).
            Err(_) => inner.open = None,
        }
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        let mut inner = self.inner.lock().unwrap_or_else(|p| p.into_inner());
        if let Some((file, _)) = inner.open.as_mut() {
            let _ = file.flush();
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("polar-logfile-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn rotation_reopen_long_lines_and_blocked_folders() {
        let d = dir("rotate");
        let path = d.join("logs").join("polar.log");
        let mut log = LogFile::new(&path, 20);
        log.write_all(b"0123456789\n").unwrap();
        log.write_all(b"abcdefgh\n").unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "0123456789\nabcdefgh\n");
        log.write_all(b"next\n").unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "next\n");
        assert_eq!(fs::read_to_string(LogFile::previous(&path)).unwrap(), "0123456789\nabcdefgh\n");
        log.write_all(b"0123456789abcdef\n").unwrap();
        assert_eq!(fs::read_to_string(LogFile::previous(&path)).unwrap(), "next\n");

        // Pre-existing full file moves aside first; line longer than limit still writes; blocked dir ignored.
        let p2 = d.join("reopen.log");
        fs::write(&p2, "x".repeat(30)).unwrap();
        let mut log2 = LogFile::new(&p2, 20);
        log2.clone().write_all(b"hello\n").unwrap();
        log2.flush().unwrap();
        assert_eq!(fs::read_to_string(&p2).unwrap(), "hello\n");
        assert_eq!(fs::read_to_string(LogFile::previous(&p2)).unwrap().len(), 30);

        let p3 = d.join("long.log");
        LogFile::new(&p3, 4).write_all(b"longer than four\n").unwrap();
        assert_eq!(fs::read_to_string(&p3).unwrap(), "longer than four\n");

        fs::write(d.join("file"), "").unwrap();
        LogFile::new(d.join("file").join("polar.log"), 100).write_all(b"lost\n").unwrap();
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn redacts_home_folders_and_links() {
        let d = dir("redact");
        let path = d.join("home.log");
        let mut log = LogFile::new(&path, 1000).hiding_home(Path::new(r"C:\Users\Ada"));
        log.write_all(br"ERROR polar_lib::store: can't read C:\Users\Ada\AppData\Roaming\app\polar.json").unwrap();
        log.write_all(b"\nand C:/Users/Ada/x, but not C:\\Users\\Adam\n").unwrap();
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.starts_with(r"ERROR polar_lib::store: can't read ~\AppData\Roaming\app\polar.json"), "{text}");
        assert!(text.contains("and ~/x") && text.contains(r"but not C:\Users\Adam"), "{text}");

        let path2 = d.join("links.log");
        let mut log = LogFile::new(&path2, 10_000).hiding_home(Path::new("/home/ada"));
        for line in [
            &b"WARN polar_addon: error sending request for url (https://addon.example.com/a8Fk2LmQ9xZ3pR7tY1wB/stream/movie/tt0000000.json)\n"[..],
            b"manifest https://user:TOKEN@media.example.com/manifest.json?apikey=xxx#frag failed, then \"http://192.0.2.1:11470/x?token=xxx\"\n",
            b"a :// b, file at /home/ada/.config/app\n",
            b"server http://192.168.1.20:11470/x, http://[fd00::1]:80/ and http://localhost:3000/y\n",
        ] {
            log.write_all(line).unwrap();
        }
        let text = fs::read_to_string(&path2).unwrap();
        for secret in ["a8Fk2LmQ9xZ3pR7tY1wB", "TOKEN", "apikey", "xxx", "tt0000000", "frag", "user"] {
            assert!(!text.contains(secret), "{secret} in {text}");
        }
        for shown in [
            "for url (<addon.example.com>)",
            "manifest <media.example.com> failed, then \"<192.0.2.1:11470>\"",
            "a :// b, file at ~/.config/app",
            "server <a device on your network>, <a device on your network> and <this computer>",
        ] {
            assert!(text.contains(shown), "{shown} missing from {text}");
        }
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn redact_diagnostics_text_strips_embedded_tokens_ips_ipv6_and_space_paths() {
        let raw = "Storage: /Users/alice/Library/Application Support/Polarity/polarity.json couldn't be read\n\
                   Addon: https://addon.example.com/a8Fk2LmQ9xZ3pR7tY1wB/stream/movie/tt0000001.json\n\
                   LanUrl: http://192.168.1.42:8096/token/video.mkv and http://[::ffff:192.168.1.1]/x\n\
                   Imds: 169.254.169.254 and fd00:ec2::254 and fe80::1 and [fd12::1]:8080\n\
                   LocalDomain: http://nas.local:8096/secret\n\
                   Email: alice@example.com";
        let clean = redact_diagnostics_text(raw, &[]);
        for secret in [
            "/Users/alice",
            "Application Support",
            "a8Fk2LmQ9xZ3pR7tY1wB",
            "192.168.1.42",
            "192.168.1.1",
            "169.254.169.254",
            "fd00:ec2::254",
            "fe80::1",
            "fd12::1",
            "nas.local",
            "alice@example.com",
        ] {
            assert!(!clean.contains(secret), "leaked {secret} in:\n{clean}");
        }
        assert!(clean.contains("<addon.example.com>"), "{clean}");
        assert!(clean.contains("<a device on your network>"), "{clean}");
    }
}
