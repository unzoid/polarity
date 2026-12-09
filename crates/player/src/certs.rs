//! Builds a single PEM bundle from Android certificate directories, stripping expired roots
//! whose ASN.1 DER `notAfter` can be parsed (prevents mbedTLS chain validation failures).

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub const ANDROID_CERT_DIRS: &[&str] = &["/apex/com.android.conscrypt/cacerts", "/system/etc/security/cacerts"];

pub const MACOS_CA_FILES: &[&str] = &["/etc/ssl/cert.pem", "/private/etc/ssl/cert.pem"];

pub fn macos_ca_file() -> Option<PathBuf> {
    let env = std::env::var_os("SSL_CERT_FILE").filter(|v| !v.is_empty()).map(PathBuf::from);
    let fallbacks: Vec<&Path> = MACOS_CA_FILES.iter().map(Path::new).collect();
    resolve_ca_file(env.as_deref(), &fallbacks)
}

/// Returns a `--tls-ca-file` path for mpv on macOS, or `None` when `SSL_CERT_DIR` points at an
/// existing directory so FFmpeg keeps OpenSSL's default lookup (which honors both `SSL_CERT_FILE`
/// and `SSL_CERT_DIR`).
pub fn macos_mpv_ca_file() -> Option<PathBuf> {
    let env_file = std::env::var_os("SSL_CERT_FILE").filter(|v| !v.is_empty()).map(PathBuf::from);
    let env_dir = std::env::var_os("SSL_CERT_DIR");
    let fallbacks: Vec<&Path> = MACOS_CA_FILES.iter().map(Path::new).collect();
    resolve_mpv_ca_file(env_file.as_deref(), env_dir.as_deref(), &fallbacks)
}

pub fn resolve_ca_file(env_override: Option<&Path>, fallbacks: &[&Path]) -> Option<PathBuf> {
    env_override.into_iter().chain(fallbacks.iter().copied()).find(|p| p.is_file()).map(Path::to_path_buf)
}

pub fn resolve_mpv_ca_file(env_file: Option<&Path>, env_dir: Option<&OsStr>, fallbacks: &[&Path]) -> Option<PathBuf> {
    if env_dir.filter(|v| !v.is_empty()).is_some_and(|v| std::env::split_paths(v).any(|p| p.is_dir())) {
        return None;
    }
    resolve_ca_file(env_file, fallbacks)
}

pub fn pem_bundle_from_first(dirs: &[&Path]) -> std::io::Result<String> {
    let mut last_err = None;
    for dir in dirs {
        match pem_bundle(dir) {
            Ok(pem) if !pem.is_empty() => return Ok(pem),
            Ok(_) => {}
            Err(e) => last_err = Some(e),
        }
    }
    last_err.map_or_else(|| Ok(String::new()), Err)
}

pub fn pem_bundle(dir: &Path) -> std::io::Result<String> {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
    pem_bundle_at(dir, now)
}

pub fn pem_bundle_at(dir: &Path, now_unix: i64) -> std::io::Result<String> {
    const BEGIN: &str = "-----BEGIN CERTIFICATE-----";
    const END: &str = "-----END CERTIFICATE-----";
    let mut files: Vec<_> = std::fs::read_dir(dir)?.filter_map(|e| e.ok()).map(|e| e.path()).collect();
    files.sort();
    let mut out = String::new();
    for file in files {
        let Ok(text) = std::fs::read_to_string(&file) else { continue };
        let mut rest = text.as_str();
        while let Some(start) = rest.find(BEGIN) {
            let Some(len) = rest[start..].find(END) else { break };
            let end = start + len + END.len();
            let block = &rest[start..end];
            let body = &block[BEGIN.len()..block.len() - END.len()];
            if !(now_unix > 0 && cert_not_after_unix(body).is_some_and(|exp| exp < now_unix)) {
                out.push_str(block);
                out.push('\n');
            }
            rest = &rest[end..];
        }
    }
    Ok(out)
}

fn cert_not_after_unix(b64: &str) -> Option<i64> {
    let der = decode_base64(b64)?;
    let (cert_inner, _) = read_tlv(&der, Some(0x30))?;
    let (mut tbs, _) = read_tlv(cert_inner, Some(0x30))?;
    if tbs.first() == Some(&0xA0) {
        (_, tbs) = read_tlv(tbs, None)?;
    }
    for _ in 0..3 {
        (_, tbs) = read_tlv(tbs, None)?;
    }
    let (validity, _) = read_tlv(tbs, Some(0x30))?;
    let (_, after_not_before) = read_tlv(validity, None)?;
    let (tag, not_after_bytes, _) = read_tag_tlv(after_not_before)?;
    parse_asn1_time(tag, not_after_bytes)
}

fn read_tag_tlv(input: &[u8]) -> Option<(u8, &[u8], &[u8])> {
    let (&tag, &len_byte) = (input.first()?, input.get(1)?);
    let (len, hdr) = if len_byte & 0x80 == 0 {
        (len_byte as usize, 2)
    } else {
        let count = (len_byte & 0x7F) as usize;
        if count == 0 || count > 4 || input.len() < 2 + count {
            return None;
        }
        let len = input[2..2 + count].iter().fold(0usize, |acc, &b| (acc << 8) | b as usize);
        (len, 2 + count)
    };
    let end = hdr.checked_add(len)?;
    (end <= input.len()).then(|| (tag, &input[hdr..end], &input[end..]))
}

fn read_tlv(input: &[u8], expected: Option<u8>) -> Option<(&[u8], &[u8])> {
    let (tag, value, rest) = read_tag_tlv(input)?;
    expected.is_none_or(|e| e == tag).then_some((value, rest))
}

fn parse_asn1_time(tag: u8, bytes: &[u8]) -> Option<i64> {
    let s = std::str::from_utf8(bytes).ok()?;
    let num = |i: usize, len: usize| s.get(i..i + len)?.parse::<i64>().ok();
    let (year, off) = match tag {
        0x17 if s.len() >= 13 && s.ends_with('Z') => {
            let yy = num(0, 2)?;
            (if yy >= 50 { 1900 + yy } else { 2000 + yy }, 2)
        }
        0x18 if s.len() >= 15 && s.ends_with('Z') => (num(0, 4)?, 4),
        _ => return None,
    };
    let [month, day, hour, min, sec] = [0, 2, 4, 6, 8].map(|d| num(off + d, 2));
    let (month, day, hour, min, sec) = (month?, day?, hour?, min?, sec?);
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) || hour > 23 || min > 59 || sec > 60 {
        return None;
    }
    Some(days_from_civil(year, month, day) * 86_400 + hour * 3600 + min * 60 + sec)
}

fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let y = year - i64::from(month <= 2);
    let (era, yoe) = (y.div_euclid(400), y.rem_euclid(400));
    let doy = (153 * (month + if month > 2 { -3 } else { 9 }) + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn decode_base64(input: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(input.len() * 3 / 4);
    let (mut buf, mut bits) = (0u32, 0u8);
    for b in input.bytes().filter(|&b| !b.is_ascii_whitespace() && b != b'=') {
        let val = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        };
        buf = (buf << 6) | val as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(((buf >> bits) & 0xFF) as u8);
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn block(body: &str) -> String {
        format!("-----BEGIN CERTIFICATE-----\n{body}\n-----END CERTIFICATE-----")
    }

    fn tlv(tag: u8, content: &[u8]) -> Vec<u8> {
        let mut out = vec![tag];
        if content.len() < 128 {
            out.push(content.len() as u8);
        } else {
            let bytes = (content.len() as u32).to_be_bytes();
            let i = bytes.iter().position(|&b| b != 0).unwrap_or(3);
            out.push(0x80 | (4 - i) as u8);
            out.extend_from_slice(&bytes[i..]);
        }
        out.extend_from_slice(content);
        out
    }

    fn encode_base64(bytes: &[u8]) -> String {
        const T: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        bytes
            .chunks(3)
            .flat_map(|c| {
                let n =
                    ((c[0] as u32) << 16) | ((*c.get(1).unwrap_or(&0) as u32) << 8) | *c.get(2).unwrap_or(&0) as u32;
                [
                    T[((n >> 18) & 63) as usize] as char,
                    T[((n >> 12) & 63) as usize] as char,
                    if c.len() > 1 { T[((n >> 6) & 63) as usize] as char } else { '=' },
                    if c.len() > 2 { T[(n & 63) as usize] as char } else { '=' },
                ]
            })
            .collect()
    }

    fn synthetic_cert_pem(not_after_utc: &str) -> String {
        let validity = [tlv(0x17, b"200101000000Z"), tlv(0x17, not_after_utc.as_bytes())].concat();
        let tbs = [tlv(0xA0, &tlv(0x02, &[2])), tlv(0x02, &[1]), tlv(0x30, &[]), tlv(0x30, &[]), tlv(0x30, &validity)]
            .concat();
        block(&encode_base64(&tlv(0x30, &tlv(0x30, &tbs))))
    }

    #[test]
    fn keeps_only_certificate_blocks_in_file_order() {
        let dir = std::env::temp_dir().join(format!("polar-certs-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for (name, body) in [
            ("b.0", format!("{}\nCertificate:\n    Data: text dump\n", block("BBB"))),
            ("a.0", format!("{}\n{}\n", block("AAA"), block("CCC"))),
            ("c.0", "no certificate here".into()),
            ("d.0", "-----BEGIN CERTIFICATE-----\ncut off".into()),
        ] {
            std::fs::write(dir.join(name), body).unwrap();
        }
        let pem = pem_bundle(&dir);
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(pem.unwrap(), format!("{}\n{}\n{}\n", block("AAA"), block("CCC"), block("BBB")));
    }

    #[test]
    fn filters_expired_roots_and_prefers_first_non_empty_dir() {
        let base = std::env::temp_dir().join(format!("polar-certs-apex-{}", std::process::id()));
        let (apex, legacy, missing) = (base.join("apex"), base.join("legacy"), base.join("missing"));
        std::fs::create_dir_all(&apex).unwrap();
        std::fs::create_dir_all(&legacy).unwrap();

        let (expired, valid) = (synthetic_cert_pem("210930140115Z"), synthetic_cert_pem("350604110438Z"));
        std::fs::write(apex.join("01-expired.0"), &expired).unwrap();
        std::fs::write(apex.join("02-valid.0"), &valid).unwrap();
        std::fs::write(legacy.join("01-legacy.0"), block("LEGACY")).unwrap();

        let filtered = pem_bundle_at(&apex, days_from_civil(2026, 1, 1) * 86_400).unwrap();
        assert!(!filtered.contains(&expired) && filtered.contains(&valid));
        let from_apex = pem_bundle_from_first(&[&missing, &apex, &legacy]).unwrap();
        assert!(from_apex.contains(&valid) && !from_apex.contains("LEGACY"));
        assert!(pem_bundle_from_first(&[&missing, &legacy]).unwrap().contains("LEGACY"));
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn resolve_ca_file_prefers_existing_override_then_first_existing_fallback() {
        let base = std::env::temp_dir().join(format!("polar-ca-file-{}", std::process::id()));
        std::fs::create_dir_all(&base).unwrap();
        let (env_ca, first, second) = (base.join("env.pem"), base.join("first.pem"), base.join("second.pem"));
        let missing = base.join("missing.pem");
        for file in [&env_ca, &first, &second] {
            std::fs::write(file, block("CA")).unwrap();
        }

        assert_eq!(resolve_ca_file(Some(&env_ca), &[&first, &second]), Some(env_ca.clone()));
        assert_eq!(resolve_ca_file(Some(&missing), &[&missing, &first, &second]), Some(first.clone()));
        assert_eq!(resolve_ca_file(Some(&base), &[&second]), Some(second.clone()));
        assert_eq!(resolve_ca_file(None, &[&base, &missing]), None);
        assert_eq!(resolve_ca_file(None, &[]), None);

        let joined_dirs = std::env::join_paths([missing.as_path(), base.as_path()]).unwrap();
        assert_eq!(resolve_mpv_ca_file(Some(&env_ca), Some(base.as_os_str()), &[&first]), None);
        assert_eq!(resolve_mpv_ca_file(None, Some(joined_dirs.as_os_str()), &[&first]), None);
        assert_eq!(resolve_mpv_ca_file(None, Some(OsStr::new("")), &[&first]), Some(first.clone()));
        assert_eq!(resolve_mpv_ca_file(None, Some(missing.as_os_str()), &[&first]), Some(first.clone()));
        assert_eq!(resolve_mpv_ca_file(None, Some(env_ca.as_os_str()), &[&first]), Some(first.clone()));
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn missing_folder_is_an_error() {
        assert!(pem_bundle(Path::new("/nonexistent/polar-certs")).is_err());
    }
}
