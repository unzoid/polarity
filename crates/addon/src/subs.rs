//! Subtitle conversion. Addons mostly serve SRT; `<track>` only plays WebVTT.

use std::borrow::Cow;

/// Convert subtitle bytes (SRT or VTT, any line endings, optional BOM) to WebVTT in a single pass.
pub fn to_vtt(bytes: &[u8]) -> String {
    let decoded = decode(bytes);
    let stripped = decoded.trim_start_matches('\u{feff}');
    let trimmed = stripped.trim_start();
    let is_vtt = trimmed.starts_with("WEBVTT");
    let stripped = if is_vtt { trimmed } else { stripped };
    let bytes_s = stripped.as_bytes();
    let has_cr = bytes_s.contains(&b'\r');
    if is_vtt && !has_cr {
        return if stripped.len() == decoded.len() { decoded.into_owned() } else { stripped.to_owned() };
    }
    let mut out = String::with_capacity(stripped.len() + if is_vtt { 0 } else { 16 });
    if !is_vtt {
        out.push_str("WEBVTT\n\n");
    }
    let mut start = 0;
    while start <= bytes_s.len() {
        let rest = &bytes_s[start..];
        let (end, line_end, at_eof, step) = if let Some(off) = rest.iter().position(|&b| b == b'\n') {
            let lf = start + off;
            if has_cr && lf > start && bytes_s[lf - 1] == b'\r' {
                // Fast CRLF path: check if there's an interior bare `\r` before `\r\n`.
                let seg = &bytes_s[start..lf - 1];
                if let Some(cr) = seg.iter().position(|&b| b == b'\r') {
                    (start + cr, start + cr, false, 1)
                } else {
                    (lf - 1, lf - 1, false, 2)
                }
            } else if has_cr {
                let seg = &bytes_s[start..lf];
                if let Some(cr) = seg.iter().position(|&b| b == b'\r') {
                    (start + cr, start + cr, false, 1)
                } else {
                    (lf, lf, false, 1)
                }
            } else {
                (lf, lf, false, 1)
            }
        } else if has_cr {
            if let Some(cr) = rest.iter().position(|&b| b == b'\r') {
                (start + cr, start + cr, false, 1)
            } else {
                (bytes_s.len(), bytes_s.len(), true, 0)
            }
        } else {
            (bytes_s.len(), bytes_s.len(), true, 0)
        };
        let line = &stripped[start..line_end];
        if at_eof && line.is_empty() && !is_vtt {
            break;
        }
        if !is_vtt && line.as_bytes().contains(&b',') && line.contains("-->") {
            // 00:00:01,000 --> 00:00:02,500  →  00:00:01.000 --> 00:00:02.500
            let mut first = true;
            for seg in line.split(',') {
                if !first {
                    out.push('.');
                }
                first = false;
                out.push_str(seg);
            }
        } else {
            out.push_str(line);
        }
        if !at_eof {
            out.push('\n');
            start = end + step;
        } else {
            if !is_vtt {
                out.push('\n');
            }
            break;
        }
    }
    out
}

/// UTF-16 when it starts with a byte-order mark, else UTF-8 if valid (zero-copy), else Windows-1252 (the
/// usual encoding of older SRT files: Latin-1 plus curly quotes, dashes and € in 0x80–0x9F).
fn decode(bytes: &[u8]) -> Cow<'_, str> {
    let utf16 = |be: bool| {
        let iter =
            bytes[2..]
                .as_chunks::<2>()
                .0
                .iter()
                .map(|&p| if be { u16::from_be_bytes(p) } else { u16::from_le_bytes(p) });
        let mut out = String::with_capacity(bytes.len() / 2);
        for ch in char::decode_utf16(iter) {
            out.push(ch.unwrap_or(char::REPLACEMENT_CHARACTER));
        }
        Cow::Owned(out)
    };
    match bytes {
        [0xFF, 0xFE, ..] => utf16(false),
        [0xFE, 0xFF, ..] => utf16(true),
        _ => match std::str::from_utf8(bytes) {
            Ok(s) => Cow::Borrowed(s),
            Err(_) => {
                let mut out = String::with_capacity(bytes.len() + bytes.len() / 8);
                for &b in bytes {
                    out.push(windows_1252(b));
                }
                Cow::Owned(out)
            }
        },
    }
}

/// Windows-1252: Latin-1, except 0x80–0x9F; its five unassigned bytes stay as Latin-1 does.
fn windows_1252(b: u8) -> char {
    const HIGH: [char; 32] = [
        '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8d}', 'Ž', '\u{8f}', '\u{90}', '‘',
        '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '\u{9d}', 'ž', 'Ÿ',
    ];
    match b {
        0x80..=0x9F => HIGH[(b - 0x80) as usize],
        _ => b as char,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_srt() {
        let srt = "\u{feff}1\r\n00:00:01,000 --> 00:00:02,500\r\nHello, world\r\n\r\n";
        let vtt = to_vtt(srt.as_bytes());
        assert!(vtt.starts_with("WEBVTT\n\n1\n00:00:01.000 --> 00:00:02.500\nHello, world\n"));
    }

    #[test]
    fn keeps_vtt_and_decodes_latin1() {
        assert_eq!(to_vtt(b"WEBVTT\n\nx"), "WEBVTT\n\nx");
        assert_eq!(to_vtt(b"\n  WEBVTT\n\nx"), "WEBVTT\n\nx");
        assert_eq!(to_vtt(b"\r\n\tWEBVTT\r\n\r\nx"), "WEBVTT\n\nx");
        assert_eq!(to_vtt("\u{feff}\n  WEBVTT\n\nx".as_bytes()), "WEBVTT\n\nx");
        assert!(to_vtt(&[b'c', b'a', b'f', 0xE9]).ends_with("caf\u{e9}\n"));
    }

    #[test]
    fn decodes_windows_1252_and_utf16() {
        // “Hi” – in Windows-1252: curly quotes and an en dash, not control characters.
        assert!(to_vtt(&[0x93, b'H', b'i', 0x94, b' ', 0x96]).ends_with("\u{201c}Hi\u{201d} \u{2013}\n"));
        let text = "1\r\n00:00:01,000 --> 00:00:02,000\r\nÉté\r\n";
        let le: Vec<u8> = [0xFF, 0xFE].into_iter().chain(text.encode_utf16().flat_map(u16::to_le_bytes)).collect();
        let be: Vec<u8> = [0xFE, 0xFF].into_iter().chain(text.encode_utf16().flat_map(u16::to_be_bytes)).collect();
        for bytes in [le, be] {
            assert_eq!(to_vtt(&bytes), "WEBVTT\n\n1\n00:00:01.000 --> 00:00:02.000\nÉté\n");
        }
    }
}
