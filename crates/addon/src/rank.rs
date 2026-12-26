//! Turn free-text stream rows ("Addon\n4k HDR", "Movie.2160p.WEB-DL 💾 12.4 GB") into
//! structured quality, so the UI can show *one* good default and a tidy grouped
//! list instead of a wall of emoji. Which source is the best match is the app's
//! to say (src/lib/playback/bestMatch.ts, #230): it knows the screen, the
//! connection and what played before. Here sources only come in a plain order.

use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;
use std::hash::{BuildHasherDefault, Hash, Hasher};
use std::sync::Arc;

use serde::Serialize;

use crate::episode::{file_episode_for_with_buf, wrong_season_pack, WantedEpisode};
use crate::types::Stream;

/// Fast inline non-cryptographic FxHash for hot dedup tables (avoids SipHash overhead & extra deps).
#[derive(Default)]
struct FxHasher(u64);

impl FxHasher {
    const K: u64 = 0x517cc1b727220a95;

    #[inline]
    fn add(&mut self, v: u64) {
        self.0 = (self.0.rotate_left(5) ^ v).wrapping_mul(Self::K);
    }
}

impl Hasher for FxHasher {
    #[inline]
    fn finish(&self) -> u64 {
        self.0
    }

    #[inline]
    fn write(&mut self, mut bytes: &[u8]) {
        while bytes.len() >= 8 {
            let chunk = u64::from_ne_bytes(bytes[..8].try_into().unwrap());
            self.add(chunk);
            bytes = &bytes[8..];
        }
        if bytes.len() >= 4 {
            let chunk = u32::from_ne_bytes(bytes[..4].try_into().unwrap()) as u64;
            self.add(chunk);
            bytes = &bytes[4..];
        }
        if bytes.len() >= 2 {
            let chunk = u16::from_ne_bytes(bytes[..2].try_into().unwrap()) as u64;
            self.add(chunk);
            bytes = &bytes[2..];
        }
        if let Some(&b) = bytes.first() {
            self.add(b as u64);
        }
    }

    #[inline]
    fn write_u8(&mut self, i: u8) {
        self.add(i as u64);
    }
    #[inline]
    fn write_u16(&mut self, i: u16) {
        self.add(i as u64);
    }
    #[inline]
    fn write_u32(&mut self, i: u32) {
        self.add(i as u64);
    }
    #[inline]
    fn write_u64(&mut self, i: u64) {
        self.add(i);
    }
    #[inline]
    fn write_usize(&mut self, i: usize) {
        self.add(i as u64);
    }
}

type FxBuildHasher = BuildHasherDefault<FxHasher>;
type FxHashSet<T> = HashSet<T, FxBuildHasher>;
type FxHashMap<K, V> = HashMap<K, V, FxBuildHasher>;

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct StreamQuality {
    /// Vertical resolution: 2160, 1080, 720, 480 — `None` if unknown.
    pub resolution: Option<u16>,
    pub hdr: bool,
    /// Dynamic HDR10+ metadata (scored above static HDR10 and safe as a fallback layer for DV).
    pub hdr10_plus: bool,
    pub dolby_vision: bool,
    pub codec: Option<&'static str>,
    pub size_bytes: Option<u64>,
    /// CAM / telesync rips.
    pub low_quality_source: bool,
    /// A link the player can open as is.
    pub direct: bool,
    /// Audio languages the row mentions (ISO 639-1, plus "multi"), from flags
    /// and words like "ITA" or "LATINO". Empty when it says nothing.
    pub languages: Vec<&'static str>,
    /// Only languages explicitly labelled as subtitles.
    pub subtitle_languages: Vec<&'static str>,
    /// Release details worth filtering on: "Remux", "Atmos", "HDR10+", "10-bit"…
    pub tags: Vec<&'static str>,
    /// Who made the file: the group named in the release ("[Group] Show - 01",
    /// "Movie.2024.1080p.WEB-DL-GROUP").
    pub source: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RankedStream {
    pub stream: Stream,
    pub addon: String,
    pub quality: StreamQuality,
    /// Short human label, e.g. "4K · HDR · 12.4 GB".
    pub label: String,
    /// The id the add-on was asked by (`tt…:1:5`, `kitsu:12:5`): which request brought this source.
    pub request_id: Option<String>,
    /// What the file's name says it is ("Season 1, Episode 5", "Episode 5"), when it says.
    pub file_episode: Option<String>,
    /// The file names another episode than the one asked for: listed last, never picked by itself.
    pub other_episode: bool,
}

/// Release tags, in the order they're shown, extracted in the single-pass token scanner.
const TAG_NAMES: &[&str] = &[
    "HDR10+", "Remux", "Atmos", "DTS:X", "TrueHD", "DTS-HD", "7.1", "5.1", "10-bit", "IMAX", "3D", "BluRay", "WEB-DL",
];
const BIT_HDR10_PLUS: u16 = 1 << 0;
const BIT_REMUX: u16 = 1 << 1;
const BIT_ATMOS: u16 = 1 << 2;
const BIT_DTSX: u16 = 1 << 3;
const BIT_TRUEHD: u16 = 1 << 4;
const BIT_DTSHD: u16 = 1 << 5;
const BIT_71: u16 = 1 << 6;
const BIT_51: u16 = 1 << 7;
const BIT_10BIT: u16 = 1 << 8;
const BIT_IMAX: u16 = 1 << 9;
const BIT_3D: u16 = 1 << 10;
const BIT_BLURAY: u16 = 1 << 11;
const BIT_WEBDL: u16 = 1 << 12;

// Codec priority bitmask: AV2 > AV1 > HEVC > H.264
const CODEC_AV2: u8 = 1 << 3;
const CODEC_AV1: u8 = 1 << 2;
const CODEC_HEVC: u8 = 1 << 1;
const CODEC_H264: u8 = 1 << 0;

#[inline]
fn is_word_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

#[inline]
fn is_word_boundary_before(text: &str, start: usize) -> bool {
    if start == 0 {
        return true;
    }
    if start > text.len() || !text.is_char_boundary(start) {
        return false;
    }
    let prev = text.as_bytes()[start - 1];
    if prev < 0x80 {
        !is_word_byte(prev)
    } else {
        !text[..start].chars().next_back().is_some_and(|c| c.is_alphanumeric() || c == '_')
    }
}

#[inline]
fn is_word_boundary_after(text: &str, end: usize) -> bool {
    if end >= text.len() {
        return true;
    }
    if !text.is_char_boundary(end) {
        return false;
    }
    let next = text.as_bytes()[end];
    if next < 0x80 {
        !is_word_byte(next)
    } else {
        !text[end..].chars().next().is_some_and(|c| c.is_alphanumeric() || c == '_')
    }
}

/// Checks whether `text[pos..]` starts with an optional single separator from `seps` followed by
/// `word_lower` (ASCII CI) and a word boundary. Returns end offset on match.
#[inline]
fn match_next_word(text: &str, pos: usize, seps: &[u8], word_lower: &[u8]) -> Option<usize> {
    let bytes = text.as_bytes();
    let len = bytes.len();
    let mut p = pos;
    if p < len && seps.contains(&bytes[p]) {
        p += 1;
    } else {
        return None;
    }
    let end = p + word_lower.len();
    if end <= len && bytes[p..end].eq_ignore_ascii_case(word_lower) && is_word_boundary_after(text, end) {
        Some(end)
    } else {
        None
    }
}

/// Checks whether `text[pos..]` starts with a single Unicode/ASCII whitespace followed by
/// `word_lower` (ASCII CI) and a word boundary.
#[inline]
fn match_ws_word(text: &str, pos: usize, word_lower: &[u8]) -> Option<usize> {
    let bytes = text.as_bytes();
    let len = bytes.len();
    if pos >= len {
        return None;
    }
    let p = if bytes[pos].is_ascii_whitespace() {
        pos + 1
    } else if bytes[pos] >= 0x80 && text.is_char_boundary(pos) {
        let ch = text[pos..].chars().next()?;
        if !ch.is_whitespace() {
            return None;
        }
        pos + ch.len_utf8()
    } else {
        return None;
    };
    let end = p + word_lower.len();
    if end <= len && bytes[p..end].eq_ignore_ascii_case(word_lower) && is_word_boundary_after(text, end) {
        Some(end)
    } else {
        None
    }
}

#[inline]
fn contains_ci(haystack: &[u8], needle_lower: &[u8]) -> bool {
    haystack.len() >= needle_lower.len()
        && haystack.windows(needle_lower.len()).any(|w| w.eq_ignore_ascii_case(needle_lower))
}

#[inline]
fn is_alnum_boundary_before(text: &str, start: usize) -> bool {
    if start == 0 {
        return true;
    }
    if start > text.len() || !text.is_char_boundary(start) {
        return false;
    }
    let prev = text.as_bytes()[start - 1];
    if prev < 0x80 {
        !prev.is_ascii_alphanumeric()
    } else {
        !text[..start].chars().next_back().is_some_and(char::is_alphanumeric)
    }
}

#[inline]
fn is_alnum_boundary_after(text: &str, end: usize) -> bool {
    if end >= text.len() {
        return true;
    }
    if !text.is_char_boundary(end) {
        return false;
    }
    let next = text.as_bytes()[end];
    if next < 0x80 {
        !next.is_ascii_alphanumeric()
    } else {
        !text[end..].chars().next().is_some_and(char::is_alphanumeric)
    }
}

/// Case-insensitive ASCII substring search requiring non-alphanumeric boundaries on alphanumeric edges.
fn contains_ci_bounded(haystack: &str, needle_lower: &str) -> bool {
    let nb = needle_lower.as_bytes();
    let hb = haystack.as_bytes();
    if nb.is_empty() || hb.len() < nb.len() {
        return false;
    }
    let need_before = nb[0].is_ascii_alphanumeric();
    let need_after = nb[nb.len() - 1].is_ascii_alphanumeric();
    for pos in 0..=(hb.len() - nb.len()) {
        if hb[pos..pos + nb.len()].eq_ignore_ascii_case(nb)
            && (!need_before || is_alnum_boundary_before(haystack, pos))
            && (!need_after || is_alnum_boundary_after(haystack, pos + nb.len()))
        {
            return true;
        }
    }
    false
}

/// Lowercased Unicode substring search requiring non-alphanumeric boundaries on alphanumeric edges.
fn contains_bounded(haystack: &str, needle: &str) -> bool {
    if needle.is_empty() || haystack.len() < needle.len() {
        return false;
    }
    let need_before = needle.chars().next().is_some_and(char::is_alphanumeric);
    let need_after = needle.chars().next_back().is_some_and(char::is_alphanumeric);
    let mut offset = 0;
    while let Some(rel) = haystack[offset..].find(needle) {
        let start = offset + rel;
        let end = start + needle.len();
        if (!need_before || is_alnum_boundary_before(haystack, start))
            && (!need_after || is_alnum_boundary_after(haystack, end))
        {
            return true;
        }
        let step = haystack[start..].chars().next().map_or(1, char::len_utf8);
        offset = start + step;
    }
    false
}

/// Fast zero-allocation scanner for `(?i)(\d+(?:[.,]\d+)?)\s?(TiB|GiB|MiB|TB|GB|MB)\b`.
fn scan_size_bytes(text: &str) -> Option<u64> {
    let bytes = text.as_bytes();
    let len = bytes.len();
    let mut i = 0;
    while i < len {
        if !bytes[i].is_ascii_digit() {
            i += 1;
            continue;
        }
        let start = i;
        while i < len && bytes[i].is_ascii_digit() {
            i += 1;
        }
        let mut comma_at: Option<usize> = None;
        if i + 1 < len && (bytes[i] == b'.' || bytes[i] == b',') && bytes[i + 1].is_ascii_digit() {
            if bytes[i] == b',' {
                comma_at = Some(i - start);
            }
            i += 1;
            while i < len && bytes[i].is_ascii_digit() {
                i += 1;
            }
        }
        let num_end = i;
        let mut u = num_end;
        if u < len {
            if bytes[u].is_ascii_whitespace() {
                u += 1;
            } else if bytes[u] >= 0x80 && text.is_char_boundary(u) {
                if let Some(ch) = text[u..].chars().next() {
                    if ch.is_whitespace() {
                        u += ch.len_utf8();
                    }
                }
            }
        }
        let unit = if u + 3 <= len
            && (bytes[u + 1] == b'i' || bytes[u + 1] == b'I')
            && (bytes[u + 2] == b'b' || bytes[u + 2] == b'B')
            && is_word_boundary_after(text, u + 3)
        {
            match bytes[u].to_ascii_uppercase() {
                b'T' => Some(1_099_511_627_776.0),
                b'G' => Some(1_073_741_824.0),
                b'M' => Some(1_048_576.0),
                _ => None,
            }
        } else if u + 2 <= len && (bytes[u + 1] == b'b' || bytes[u + 1] == b'B') && is_word_boundary_after(text, u + 2)
        {
            match bytes[u].to_ascii_uppercase() {
                b'T' => Some(1e12),
                b'G' => Some(1e9),
                b'M' => Some(1e6),
                _ => None,
            }
        } else {
            None
        };
        if let Some(unit) = unit {
            let parsed: Option<f64> = if let Some(rel) = comma_at {
                let nlen = num_end - start;
                if nlen <= 32 {
                    let mut buf = [0u8; 32];
                    buf[..nlen].copy_from_slice(&bytes[start..num_end]);
                    buf[rel] = b'.';
                    std::str::from_utf8(&buf[..nlen]).ok().and_then(|s| s.parse().ok())
                } else {
                    text[start..num_end].replace(',', ".").parse().ok()
                }
            } else {
                text[start..num_end].parse().ok()
            };
            if let Some(n) = parsed.filter(|&v| v.is_finite() && v > 0.0) {
                let total = (n * unit) as u64;
                if total > 0 {
                    return Some(total);
                }
            }
        }
    }
    None
}

fn strip_video_extension(name: &str) -> &str {
    const EXTS: &[&[u8]] = &[b".mkv", b".mp4", b".avi", b".ts", b".m2ts", b".webm", b".mov", b".flv"];
    let bytes = name.as_bytes();
    for ext in EXTS {
        if bytes.len() > ext.len() && bytes[bytes.len() - ext.len()..].eq_ignore_ascii_case(ext) {
            return &name[..bytes.len() - ext.len()];
        }
    }
    name
}

pub fn parse_quality(stream: &Stream) -> StreamQuality {
    // Prefer filename/title/description over stream.name so addon labels like "Addon 4K" don't override a 720p file.
    let hint_name = file_name(stream).map(strip_video_extension);
    let parts = [hint_name, stream.title.as_deref(), stream.description.as_deref(), stream.name.as_deref()];
    let needed: usize = parts.into_iter().flatten().map(|s| s.len() + 1).sum();
    if needed <= 512 {
        let mut stack = [0u8; 512];
        let mut pos = 0usize;
        for part in parts.into_iter().flatten() {
            if pos > 0 {
                stack[pos] = b' ';
                pos += 1;
            }
            let b = part.as_bytes();
            stack[pos..pos + b.len()].copy_from_slice(b);
            pos += b.len();
        }
        // SAFETY: `stack[..pos]` is assembled exclusively from valid UTF-8 `&str`s and ASCII `' '`.
        let text = unsafe { std::str::from_utf8_unchecked(&stack[..pos]) };
        parse_quality_from_text(stream, text)
    } else {
        let mut heap = String::with_capacity(needed);
        for part in parts.into_iter().flatten() {
            if !heap.is_empty() {
                heap.push(' ');
            }
            heap.push_str(part);
        }
        parse_quality_from_text(stream, &heap)
    }
}

fn parse_quality_with_buf(stream: &Stream, text: &mut String) -> StreamQuality {
    text.clear();
    let hint_name = file_name(stream).map(strip_video_extension);
    let parts = [hint_name, stream.title.as_deref(), stream.description.as_deref(), stream.name.as_deref()];
    let needed: usize = parts.into_iter().flatten().map(|s| s.len() + 1).sum();
    if text.capacity() < needed {
        text.reserve(needed - text.len());
    }
    for part in parts.into_iter().flatten() {
        if !text.is_empty() {
            text.push(' ');
        }
        text.push_str(part);
    }
    parse_quality_from_text(stream, text)
}

/// Single-pass zero-regex quality, tag, codec, and language parser.
fn parse_quality_from_text(stream: &Stream, text: &str) -> StreamQuality {
    let mut resolution: Option<u16> = None;
    let mut tag_bits: u16 = 0;
    let mut hdr = false;
    let mut dolby_vision = false;
    let mut low_quality_source = false;
    let mut has_dub = false;
    let mut codec_bits: u8 = 0;
    let mut langs: Vec<&'static str> = Vec::new();
    let mut subtitles = Vec::new();
    // None outside an explicitly labelled audio or subtitle list.
    let mut track_list = None;
    let mut push_lang = |l: &'static str| {
        if !langs.contains(&l) {
            langs.push(l);
        }
    };

    // Flag emojis (regional indicator pairs). Skipped completely on pure ASCII text.
    if !text.is_ascii() {
        let mut prev: Option<char> = None;
        for c in text.chars() {
            let ri = ('\u{1F1E6}'..='\u{1F1FF}').contains(&c);
            match (ri, prev) {
                (true, Some(p)) => {
                    let letter = |c: char| b'A' + (c as u32 - 0x1F1E6) as u8;
                    if let Some(l) = flag_language([letter(p), letter(c)]) {
                        push_lang(l);
                    }
                    prev = None;
                }
                (true, None) => prev = Some(c),
                (false, _) => prev = None,
            }
        }
    }

    let bytes = text.as_bytes();
    let len = bytes.len();
    let mut i = 0usize;
    let mut lower_buf = [0u8; 12];

    while i < len {
        if !is_word_byte(bytes[i]) {
            i += 1;
            continue;
        }
        let start = i;
        while i < len && is_word_byte(bytes[i]) {
            i += 1;
        }
        let end = i;
        let tok = &bytes[start..end];
        let wlen = end - start;

        // 1. Codec checks (`av2`, `av1`/`av01`, `hevc`/`x265`/`h265`/`h.265`/`h 265`, `x264`/`h264`/`h.264`/`h 264`/`avc`).
        if wlen >= 3 && codec_bits != (CODEC_AV2 | CODEC_AV1 | CODEC_HEVC | CODEC_H264) {
            if wlen == 3 {
                if tok.eq_ignore_ascii_case(b"av2") {
                    codec_bits |= CODEC_AV2;
                } else if tok.eq_ignore_ascii_case(b"av1") {
                    codec_bits |= CODEC_AV1;
                } else if tok.eq_ignore_ascii_case(b"avc") {
                    codec_bits |= CODEC_H264;
                }
            } else if wlen == 4 {
                if tok.eq_ignore_ascii_case(b"hevc")
                    || tok.eq_ignore_ascii_case(b"x265")
                    || tok.eq_ignore_ascii_case(b"h265")
                {
                    codec_bits |= CODEC_HEVC;
                } else if tok.eq_ignore_ascii_case(b"x264")
                    || tok.eq_ignore_ascii_case(b"h264")
                    || tok.eq_ignore_ascii_case(b"avc1")
                {
                    codec_bits |= CODEC_H264;
                } else if tok.eq_ignore_ascii_case(b"av01") {
                    codec_bits |= CODEC_AV1;
                }
            } else {
                let has_two = tok.contains(&b'2');
                if codec_bits & CODEC_HEVC == 0
                    && ((has_two && (contains_ci(tok, b"x265") || contains_ci(tok, b"h265")))
                        || (tok.iter().any(|&b| b == b'v' || b == b'V') && contains_ci(tok, b"hevc")))
                {
                    codec_bits |= CODEC_HEVC;
                }
                if has_two
                    && codec_bits & CODEC_H264 == 0
                    && (contains_ci(tok, b"x264") || contains_ci(tok, b"h264") || tok.eq_ignore_ascii_case(b"h264avc"))
                {
                    codec_bits |= CODEC_H264;
                }
            }
        }
        // Dotted / spaced / dashed codecs: `h.265`, `h 265`, `h-265`, `h.264`, `h 264`, `h-264`
        if end + 4 <= len
            && (bytes[end - 1] == b'h' || bytes[end - 1] == b'H')
            && (bytes[end] == b'.' || (wlen == 1 && matches!(bytes[end], b' ' | b'-')))
        {
            let after = &bytes[end + 1..end + 4];
            if (after == b"265" || after == b"264") && is_word_boundary_after(text, end + 4) {
                if after == b"265" {
                    codec_bits |= CODEC_HEVC;
                } else {
                    codec_bits |= CODEC_H264;
                }
            }
        }

        // Check word boundaries once for all whole-word tokens.
        if !is_word_boundary_before(text, start) || !is_word_boundary_after(text, end) {
            continue;
        }

        // 2. Numeric-start tokens: resolutions (incl. WxH, 1080i, 4320p, 8k), 7.1, 5.1, 10-bit, 3D.
        let first = tok[0];
        if first.is_ascii_digit() {
            match wlen {
                1 => {
                    if first == b'7' && match_next_word(text, end, b" .", b"1").is_some() {
                        tag_bits |= BIT_71;
                    } else if first == b'5' && match_next_word(text, end, b" .", b"1").is_some() {
                        tag_bits |= BIT_51;
                    }
                }
                2 => {
                    if tok.eq_ignore_ascii_case(b"8k") {
                        resolution.get_or_insert(4320);
                    } else if tok.eq_ignore_ascii_case(b"4k") {
                        resolution.get_or_insert(2160);
                    } else if tok == b"10" && match_next_word(text, end, b"-. ", b"bit").is_some() {
                        tag_bits |= BIT_10BIT;
                    } else if tok.eq_ignore_ascii_case(b"3d") {
                        tag_bits |= BIT_3D;
                    }
                }
                4 => {
                    if resolution.is_none() {
                        if tok.eq_ignore_ascii_case(b"720p") || tok.eq_ignore_ascii_case(b"720i") {
                            resolution = Some(720);
                        } else if tok.eq_ignore_ascii_case(b"576p") || tok.eq_ignore_ascii_case(b"576i") {
                            resolution = Some(576);
                        } else if tok.eq_ignore_ascii_case(b"480p") || tok.eq_ignore_ascii_case(b"480i") {
                            resolution = Some(480);
                        }
                    }
                }
                5 => {
                    if tok.eq_ignore_ascii_case(b"10bit") {
                        tag_bits |= BIT_10BIT;
                    } else if resolution.is_none() {
                        if tok.eq_ignore_ascii_case(b"4320p") {
                            resolution = Some(4320);
                        } else if tok.eq_ignore_ascii_case(b"2160p") {
                            resolution = Some(2160);
                        } else if tok.eq_ignore_ascii_case(b"1440p") {
                            resolution = Some(1440);
                        } else if tok.eq_ignore_ascii_case(b"1080p") || tok.eq_ignore_ascii_case(b"1080i") {
                            resolution = Some(1080);
                        }
                    }
                }
                7 if resolution.is_none() => {
                    if tok.eq_ignore_ascii_case(b"854x480")
                        || tok.eq_ignore_ascii_case(b"720x480")
                        || tok.eq_ignore_ascii_case(b"640x480")
                    {
                        resolution = Some(480);
                    } else if tok.eq_ignore_ascii_case(b"720x576") {
                        resolution = Some(576);
                    }
                }
                8 if resolution.is_none() => {
                    if tok.eq_ignore_ascii_case(b"1280x720") {
                        resolution = Some(720);
                    }
                }
                9 if resolution.is_none() => {
                    if tok.eq_ignore_ascii_case(b"7680x4320") {
                        resolution = Some(4320);
                    } else if tok.eq_ignore_ascii_case(b"3840x2160") {
                        resolution = Some(2160);
                    } else if tok.eq_ignore_ascii_case(b"2560x1440") {
                        resolution = Some(1440);
                    } else if tok.eq_ignore_ascii_case(b"1920x1080") {
                        resolution = Some(1080);
                    }
                }
                _ => {}
            }
            continue;
        }

        // 3. Alphabetic / alphanumeric whole-word tokens (tags, HDR/DV/CAM/Dub, UHD, languages).
        // Handle `HDR10+` / `HDR10Plus*` (no trailing `\b` required on `plus`).
        if wlen >= 5 && tok[..5].eq_ignore_ascii_case(b"hdr10") {
            if (wlen == 5 && bytes.get(end) == Some(&b'+')) || (wlen >= 9 && tok[5..9].eq_ignore_ascii_case(b"plus")) {
                tag_bits |= BIT_HDR10_PLUS;
                hdr = true;
            } else if wlen == 5 {
                hdr = true;
            }
            continue;
        }

        // Handle attached channel layouts like `DDP5.1`, `DD5.1`, `AAC5.1`, `DDP7.1`, `DTS5.1`, `TrueHD7.1`.
        if wlen >= 3
            && (tok[wlen - 1] == b'5' || tok[wlen - 1] == b'7')
            && match_next_word(text, end, b". ", b"1").is_some()
        {
            let prefix = &tok[..wlen - 1];
            let is_audio_prefix = prefix.eq_ignore_ascii_case(b"ddp")
                || prefix.eq_ignore_ascii_case(b"dd")
                || prefix.eq_ignore_ascii_case(b"aac")
                || prefix.eq_ignore_ascii_case(b"ac3")
                || prefix.eq_ignore_ascii_case(b"eac3")
                || prefix.eq_ignore_ascii_case(b"dts")
                || prefix.eq_ignore_ascii_case(b"dtshd")
                || prefix.eq_ignore_ascii_case(b"truehd")
                || prefix.eq_ignore_ascii_case(b"flac")
                || prefix.eq_ignore_ascii_case(b"opus")
                || prefix.eq_ignore_ascii_case(b"lpcm")
                || prefix.eq_ignore_ascii_case(b"pcm");
            if is_audio_prefix {
                if tok[wlen - 1] == b'7' {
                    tag_bits |= BIT_71;
                } else {
                    tag_bits |= BIT_51;
                }
                if prefix.eq_ignore_ascii_case(b"dtshd") {
                    tag_bits |= BIT_DTSHD;
                } else if prefix.eq_ignore_ascii_case(b"truehd") {
                    tag_bits |= BIT_TRUEHD;
                }
                continue;
            }
        }

        if wlen > 11 || !tok.iter().all(u8::is_ascii_alphabetic) {
            continue;
        }

        // Keep labelled track lists separate. "JPN Audio / ENG Subs" does
        // not advertise an English dub. End a list at the next unrelated tag.
        let word = &text[start..end];
        let marker = |s: &str| ["sub", "subs", "subtitle", "subtitles"].iter().any(|m| s.eq_ignore_ascii_case(m));
        if marker(word) || word.eq_ignore_ascii_case("audio") {
            track_list = Some(marker(word));
            continue;
        }
        let next = text[end..]
            .trim_start_matches([' ', '.', '_', '-'])
            .split(|c: char| !c.is_ascii_alphabetic())
            .next()
            .unwrap_or_default();
        let suffix = marker(next);
        let audio_suffix = next.eq_ignore_ascii_case("audio") || next.eq_ignore_ascii_case("dub");
        if track_list.is_some() || suffix || audio_suffix {
            let lower = word.to_ascii_lowercase();
            let lang = word_language_ci(&lower)
                .or_else(|| upper_language_name(&word.to_ascii_uppercase()))
                .or_else(|| track_language_code(&lower));
            if let Some(l) = lang {
                if suffix || (track_list == Some(true) && !audio_suffix) {
                    if !subtitles.contains(&l) {
                        subtitles.push(l);
                    }
                } else {
                    push_lang(l);
                }
                continue;
            }
        }
        track_list = None;

        // Case-sensitive exact tags / ALL-CAPS full language names before lowercasing.
        if wlen == 3 && tok == b"WEB" {
            tag_bits |= BIT_WEBDL;
        } else if wlen >= 5 && tok.iter().all(u8::is_ascii_uppercase) {
            if let Some(l) = upper_language_name(&text[start..end]) {
                push_lang(l);
                continue;
            }
        }

        for (dst, &src) in lower_buf[..wlen].iter_mut().zip(tok) {
            *dst = src.to_ascii_lowercase();
        }
        // SAFETY: `tok` is pure ASCII alphabetic.
        let lower = unsafe { std::str::from_utf8_unchecked(&lower_buf[..wlen]) };

        match lower {
            // Resolution
            "uhd" => {
                resolution.get_or_insert(2160);
            }
            // HDR / DV / CAM / Dub
            "hdr" => hdr = true,
            "dv" | "dovi" | "dolbyvision" => dolby_vision = true,
            "dolby" => {
                if match_ws_word(text, end, b"vision").is_some() {
                    dolby_vision = true;
                }
            }
            "cam" | "camrip" | "hdcam" | "telesync" | "hdts" => low_quality_source = true,
            "ts" => {
                // Ignore `.ts` transport-stream file extension (e.g. `Show.S01E01.1080p.HDTV.ts`).
                let is_ts_ext = start > 0
                    && bytes[start - 1] == b'.'
                    && tok == b"ts"
                    && (end == len || bytes[end].is_ascii_whitespace());
                if !is_ts_ext {
                    low_quality_source = true;
                }
            }
            "tc" => {
                // Ignore bracketed `[TC]` Traditional Chinese subtitle tag on anime releases.
                let is_bracketed_sub = start > 0 && end < len && bytes[start - 1] == b'[' && bytes[end] == b']';
                if !is_bracketed_sub {
                    low_quality_source = true;
                }
            }
            "dub" | "dubs" | "dubbed" => has_dub = true,
            // Release tags
            "remux" => tag_bits |= BIT_REMUX,
            "atmos" => tag_bits |= BIT_ATMOS,
            "dtsx" => tag_bits |= BIT_DTSX,
            "dtshd" => tag_bits |= BIT_DTSHD,
            "dts" => {
                if match_next_word(text, end, b":-. ", b"x").is_some() {
                    tag_bits |= BIT_DTSX;
                } else if match_next_word(text, end, b"-. ", b"hd").is_some() {
                    tag_bits |= BIT_DTSHD;
                }
            }
            "truehd" => tag_bits |= BIT_TRUEHD,
            "true" => {
                if match_ws_word(text, end, b"hd").is_some() {
                    tag_bits |= BIT_TRUEHD;
                }
            }
            "imax" => tag_bits |= BIT_IMAX,
            "bluray" | "bdrip" | "brrip" | "bd" | "bdremux" => tag_bits |= BIT_BLURAY,
            "blu" => {
                if match_next_word(text, end, b"-. ", b"ray").is_some() {
                    tag_bits |= BIT_BLURAY;
                }
            }
            "webdl" | "webrip" => tag_bits |= BIT_WEBDL,
            "web" => {
                if match_next_word(text, end, b"-. ", b"dl").is_some()
                    || match_next_word(text, end, b"-. ", b"rip").is_some()
                {
                    tag_bits |= BIT_WEBDL;
                }
            }
            // Languages
            "multi" => {
                if let Some(end_audio) = followed_by_audio(text, end) {
                    push_lang("multi");
                    i = end_audio;
                } else if is_multi_subs_after(&text[end..]) {
                    if !subtitles.contains(&"multi") {
                        subtitles.push("multi");
                    }
                } else {
                    push_lang("multi");
                }
            }
            "multiaudio" | "dualaudio" => push_lang("multi"),
            "dual" => {
                if let Some(end_audio) = followed_by_audio(text, end) {
                    push_lang("multi");
                    i = end_audio;
                }
            }
            other => {
                if let Some(l) = word_language_ci(other) {
                    push_lang(l);
                }
                for l in subtitle_word(other) {
                    if !subtitles.contains(l) {
                        subtitles.push(l);
                    }
                }
            }
        }
    }

    // A dub that doesn't say which: English, as anime releases mean it.
    if langs.iter().all(|&l| l == "multi") && has_dub {
        langs.push("en");
    }

    let codec = if codec_bits & CODEC_AV2 != 0 {
        Some("AV2")
    } else if codec_bits & CODEC_AV1 != 0 {
        Some("AV1")
    } else if codec_bits & CODEC_HEVC != 0 {
        Some("HEVC")
    } else if codec_bits & CODEC_H264 != 0 {
        Some("H.264")
    } else {
        None
    };

    let mut tags = Vec::with_capacity(tag_bits.count_ones() as usize);
    let mut bits = tag_bits;
    while bits != 0 {
        let idx = bits.trailing_zeros() as usize;
        tags.push(TAG_NAMES[idx]);
        bits &= bits - 1;
    }

    // The add-on's exact size (`behaviorHints.videoSize`) before the rounded one in its text.
    let size_bytes = video_size(stream).or_else(|| scan_size_bytes(text));
    let hdr10_plus = tag_bits & BIT_HDR10_PLUS != 0;

    StreamQuality {
        resolution,
        hdr: hdr10_plus || hdr,
        hdr10_plus,
        dolby_vision,
        codec,
        size_bytes,
        low_quality_source,
        direct: stream.url.as_deref().is_some_and(|s| !s.trim().is_empty()),
        languages: langs,
        subtitle_languages: subtitles,
        tags,
        source: release_source(stream),
    }
}

/// `behaviorHints.filename`: the video file's name, when the add-on knows it.
fn file_name(stream: &Stream) -> Option<&str> {
    let name = stream.behavior_hints.as_ref()?.get("filename")?.as_str()?.trim();
    (!name.is_empty()).then_some(name)
}

/// `behaviorHints.videoSize`: the video file's size in bytes, when the add-on knows it.
fn video_size(stream: &Stream) -> Option<u64> {
    stream.behavior_hints.as_ref()?.get("videoSize")?.as_u64().filter(|n| *n > 0)
}

/// Dash-words that end release names without being a group.
const NOT_GROUPS: &[&str] =
    &["DL", "RIP", "WEB", "HD", "SDR", "HDR", "X264", "X265", "H264", "H265", "AAC", "DDP", "AC3", "DTS"];

/// Who made or carried the file (see `StreamQuality::source`).
fn release_source(stream: &Stream) -> Option<String> {
    let release = [stream.title.as_deref(), stream.description.as_deref()]
        .into_iter()
        .flatten()
        .find_map(|t| t.lines().next().map(str::trim).filter(|l| !l.is_empty()));
    // A row that only says "Film (2010)" leaves the file's name to say who made it.
    [release, file_name(stream)].into_iter().flatten().find_map(group_of)
}

/// Fast zero-regex extraction of leading `[Group]` or trailing `-GROUP[tag].mkv`.
fn group_of(release: &str) -> Option<String> {
    // 1. "[Group] Show - 01 (1080p).mkv": anime groups lead in brackets (`^\[([^\]\[]{2,24})\]`).
    if let Some(rest) = release.strip_prefix('[') {
        if let Some(end) = rest.find(']') {
            let inner = &rest[..end];
            let char_len = if inner.is_ascii() { inner.len() } else { inner.chars().count() };
            if (2..=24).contains(&char_len) && !inner.contains('[') {
                let g = inner.trim();
                if !g.bytes().all(|b| b.is_ascii_digit() || b == b'p') {
                    return Some(g.to_owned());
                }
            }
        }
    }

    // 2. "Movie.2024.1080p.WEB-DL.H.264-GROUP[tag].mkv": other groups trail a dash.
    if !release.as_bytes().contains(&b'-') {
        return None;
    }
    let mut s = release.trim_end();
    for ext in [".mkv", ".mp4", ".avi", ".ts", ".m2ts", ".webm"] {
        if let Some(stripped) = s.strip_suffix(ext) {
            s = stripped;
            break;
        }
    }
    loop {
        let trimmed = s.trim_end();
        if let Some(before_close) = trimmed.strip_suffix(']') {
            if let Some(open) = before_close.rfind('[') {
                if !before_close[open + 1..].contains(']') {
                    s = &before_close[..open];
                    continue;
                }
            }
        }
        break;
    }
    let bytes = s.as_bytes();
    let end = bytes.len();
    let mut start = end;
    while start > 0 && (bytes[start - 1].is_ascii_alphanumeric() || bytes[start - 1] == b'_') {
        start -= 1;
    }
    let glen = end - start;
    if !(2..=20).contains(&glen) || start == 0 || bytes[start - 1] != b'-' || !bytes[start].is_ascii_alphanumeric() {
        return None;
    }
    let g = &s[start..end];
    if g.bytes().all(|b| b.is_ascii_digit()) || NOT_GROUPS.iter().any(|ng| g.eq_ignore_ascii_case(ng)) {
        return None;
    }
    Some(g.to_owned())
}

// Two-letter words are too ambiguous in titles. Accept them only in track labels.
fn track_language_code(lower: &str) -> Option<&'static str> {
    const CODES: &[&str] = &[
        "en", "es", "fr", "de", "it", "pt", "nl", "sv", "da", "no", "fi", "pl", "cs", "sk", "hu", "ro", "bg", "hr",
        "sr", "sl", "el", "tr", "ru", "uk", "ar", "he", "fa", "hi", "ta", "te", "th", "vi", "id", "ms", "ja", "ko",
        "zh",
    ];
    CODES.iter().copied().find(|&code| code == lower)
}

fn word_language_ci(lower: &str) -> Option<&'static str> {
    Some(match lower {
        "eng" => "en",
        "ita" => "it",
        "fre" | "fra" | "truefrench" | "vff" | "vfq" | "vfi" => "fr",
        "ger" | "deu" => "de",
        "spa" | "esp" | "castellano" | "latino" => "es",
        "rus" => "ru",
        "hindi" => "hi",
        "tamil" => "ta",
        "telugu" => "te",
        "jap" | "jpn" => "ja",
        "kor" => "ko",
        "chi" | "zho" => "zh",
        "dut" | "nld" => "nl",
        "ara" => "ar",
        "heb" => "he",
        "por" | "dublado" => "pt",
        "pol" | "lektor" => "pl",
        "tur" => "tr",
        "swe" => "sv",
        "ukr" => "uk",
        "hun" => "hu",
        "cze" | "ces" => "cs",
        "slk" => "sk",
        _ => return None,
    })
}

fn upper_language_name(word: &str) -> Option<&'static str> {
    Some(match word {
        "ENGLISH" => "en",
        "ITALIAN" => "it",
        "FRENCH" => "fr",
        "GERMAN" => "de",
        "SPANISH" => "es",
        "RUSSIAN" => "ru",
        "JAPANESE" => "ja",
        "KOREAN" => "ko",
        "CHINESE" => "zh",
        "PORTUGUESE" => "pt",
        "POLISH" => "pl",
        "TURKISH" => "tr",
        "DUTCH" => "nl",
        "SWEDISH" => "sv",
        "UKRAINIAN" => "uk",
        "ARABIC" => "ar",
        "HUNGARIAN" => "hu",
        "CZECH" => "cs",
        "FLEMISH" => "nl",
        "DANISH" => "da",
        "NORWEGIAN" => "no",
        "FINNISH" => "fi",
        "GREEK" => "el",
        "ROMANIAN" => "ro",
        "BULGARIAN" => "bg",
        "CROATIAN" => "hr",
        "SERBIAN" => "sr",
        "SLOVAK" => "sk",
        "HEBREW" => "he",
        "PERSIAN" => "fa",
        "THAI" => "th",
        "VIETNAMESE" => "vi",
        "INDONESIAN" => "id",
        _ => return None,
    })
}

/// Languages of the subtitles a single word tells of, such as `VOSTFR`. What is spoken there is another one.
fn subtitle_word(lower: &str) -> &'static [&'static str] {
    match lower {
        "vostfr" | "subfrench" => &["fr"],
        "engsub" | "engsubs" | "esub" | "esubs" => &["en"],
        "nlsub" | "nlsubs" => &["nl"],
        "swesub" | "swesubs" => &["sv"],
        "korsub" | "korsubs" => &["ko"],
        "vose" => &["es"],
        "legendado" => &["pt"],
        "napisy" => &["pl"],
        "nordic" => &["da", "no", "sv", "fi"],
        "msub" | "msubs" | "multisub" | "multisubs" => &["multi"],
        _ => &[],
    }
}

/// Flag emoji (a pair of regional indicators) → the country's main language.
fn flag_language(country: [u8; 2]) -> Option<&'static str> {
    Some(match &country {
        b"GB" | b"US" | b"AU" | b"CA" | b"IE" | b"NZ" => "en",
        b"IT" => "it",
        b"FR" | b"BE" => "fr",
        b"DE" | b"AT" | b"CH" => "de",
        b"ES" | b"MX" | b"AR" | b"CO" | b"CL" => "es",
        b"PT" | b"BR" => "pt",
        b"RU" => "ru",
        b"UA" => "uk",
        b"PL" => "pl",
        b"NL" => "nl",
        b"SE" => "sv",
        b"NO" => "no",
        b"DK" => "da",
        b"FI" => "fi",
        b"GR" => "el",
        b"TR" => "tr",
        b"CZ" => "cs",
        b"SK" => "sk",
        b"HU" => "hu",
        b"RO" => "ro",
        b"BG" => "bg",
        b"HR" => "hr",
        b"RS" => "sr",
        b"SI" => "sl",
        b"LT" => "lt",
        b"LV" => "lv",
        b"EE" => "et",
        b"JP" => "ja",
        b"KR" => "ko",
        b"CN" | b"TW" | b"HK" => "zh",
        b"IN" => "hi",
        b"TH" => "th",
        b"VN" => "vi",
        b"ID" => "id",
        b"MY" => "ms",
        b"SA" | b"AE" | b"EG" => "ar",
        b"IL" => "he",
        b"IR" => "fa",
        _ => return None,
    })
}

#[inline]
fn followed_by_audio(text: &str, pos: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    let len = bytes.len();
    let mut p = pos;
    if p < len && matches!(bytes[p], b'-' | b'.' | b' ') {
        p += 1;
    }
    if p + 5 <= len && bytes[p..p + 5].eq_ignore_ascii_case(b"audio") && is_word_boundary_after(text, p + 5) {
        Some(p + 5)
    } else {
        None
    }
}

/// "Multi" that's about the subtitles ("Multi-Subs", "Multi Sub", "MULTi.SUBS"),
/// as anime releases with Japanese audio say: not multi-language audio.
#[inline]
fn is_multi_subs_after(after: &str) -> bool {
    after.trim_start_matches(['-', '.', '_', ' ']).as_bytes().get(..3).is_some_and(|s| s.eq_ignore_ascii_case(b"sub"))
}

/// Packed `u32` sort key matching `other_episode.cmp(&b).then(listing_order(&a.quality, &b.quality))`.
#[inline]
fn packed_sort_key(other_episode: bool, q: &StreamQuality) -> u32 {
    ((other_episode as u32) << 18)
        | ((q.low_quality_source as u32) << 17)
        | (((u16::MAX - q.resolution.unwrap_or(0)) as u32) << 1)
        | ((!q.direct) as u32)
}

#[inline]
fn has_playable_target(stream: &Stream) -> bool {
    stream.url.as_deref().is_some_and(|s| !s.trim().is_empty())
        || stream.info_hash.as_deref().is_some_and(|s| !s.trim().is_empty())
        || stream.yt_id.as_deref().is_some_and(|s| !s.trim().is_empty())
        || stream.external_url.as_deref().is_some_and(|s| !s.trim().is_empty())
}

/// The order sources come in before the app scores them: CAM rips last, then the
/// tallest picture first, direct links before the rest at the same height. Of a file
/// found twice, the copy kept is the first in this order.
#[cfg(test)]
fn listing_order(a: &StreamQuality, b: &StreamQuality) -> std::cmp::Ordering {
    a.low_quality_source
        .cmp(&b.low_quality_source)
        .then(b.resolution.unwrap_or(0).cmp(&a.resolution.unwrap_or(0)))
        .then(b.direct.cmp(&a.direct))
}

pub fn label(q: &StreamQuality) -> String {
    let mut out = String::with_capacity(40);
    let sep = |out: &mut String| {
        if !out.is_empty() {
            out.push_str(" · ");
        }
    };
    if let Some(r) = q.resolution {
        if r == 2160 {
            out.push_str("4K");
        } else {
            let _ = write!(out, "{r}p");
        }
    }
    if q.dolby_vision {
        sep(&mut out);
        out.push_str("Dolby Vision");
    } else if q.hdr10_plus {
        sep(&mut out);
        out.push_str("HDR10+");
    } else if q.hdr {
        sep(&mut out);
        out.push_str("HDR");
    }
    if let Some(c) = q.codec {
        sep(&mut out);
        out.push_str(c);
    }
    if let Some(b) = q.size_bytes {
        sep(&mut out);
        if b >= 1_000_000_000 {
            let _ = write!(out, "{:.1} GB", b as f64 / 1e9);
        } else {
            let _ = write!(out, "{} MB", b / 1_000_000);
        }
    }
    if out.is_empty() {
        "Unknown quality".into()
    } else {
        out
    }
}

/// The user's source filters (Settings → Sources). Anything a stream doesn't
/// say about itself (unknown resolution or size) passes: hiding every
/// unlabelled source would hide most direct links.
#[derive(Debug, Clone, Default)]
pub struct StreamFilter {
    /// Hide anything taller than this, e.g. 1080. `None` = any.
    pub max_resolution: Option<u16>,
    /// Hide files larger than this. `None` = any.
    pub max_size_bytes: Option<u64>,
    /// Hide CAM / telesync rips.
    pub hide_cam: bool,
    /// Hide sources whose name or title contains any of these words
    /// (case-insensitive, whole words), e.g. `["HC", "3D"]`.
    pub exclude_words: Vec<String>,
}

struct PreparedExclude {
    words: Vec<String>,
    phrases: Vec<String>,
    all_ascii: bool,
}

impl PreparedExclude {
    fn new(exclude_words: &[String]) -> Option<Self> {
        if exclude_words.is_empty() {
            return None;
        }
        let mut phrases = Vec::new();
        let mut words = Vec::new();
        let mut all_ascii = true;
        for ex in exclude_words {
            let ex = ex.trim();
            if ex.is_empty() {
                continue;
            }
            if !ex.is_ascii() {
                all_ascii = false;
            }
            let lowered = ex.to_lowercase();
            if lowered.chars().any(|c| !c.is_alphanumeric()) {
                phrases.push(lowered);
            } else {
                words.push(lowered);
            }
        }
        (!phrases.is_empty() || !words.is_empty()).then_some(Self { words, phrases, all_ascii })
    }

    fn matches(&self, stream: &Stream, buf: &mut String) -> bool {
        let fields =
            [stream.name.as_deref(), stream.title.as_deref(), stream.description.as_deref(), file_name(stream)];
        if self.all_ascii {
            // Zero-allocation ASCII fast path: scan each field directly.
            if !self.words.is_empty() {
                for f in fields.into_iter().flatten() {
                    if f.is_ascii() {
                        let bytes = f.as_bytes();
                        let len = bytes.len();
                        let mut i = 0;
                        while i < len {
                            if !bytes[i].is_ascii_alphanumeric() {
                                i += 1;
                                continue;
                            }
                            let start = i;
                            while i < len && bytes[i].is_ascii_alphanumeric() {
                                i += 1;
                            }
                            let tok = &bytes[start..i];
                            if self.words.iter().any(|w| w.len() == tok.len() && tok.eq_ignore_ascii_case(w.as_bytes()))
                            {
                                return true;
                            }
                        }
                    } else if f
                        .split(|c: char| !c.is_alphanumeric())
                        .filter(|w| !w.is_empty())
                        .any(|w| self.words.iter().any(|ex| w.eq_ignore_ascii_case(ex)))
                    {
                        return true;
                    }
                }
            }
            if !self.phrases.is_empty() {
                let mut count = 0usize;
                for f in fields.into_iter().flatten() {
                    count += 1;
                    if self.phrases.iter().any(|p| contains_ci_bounded(f, p)) {
                        return true;
                    }
                }
                if count > 1 {
                    buf.clear();
                    for f in fields.into_iter().flatten() {
                        if !buf.is_empty() {
                            buf.push(' ');
                        }
                        buf.push_str(f);
                    }
                    if self.phrases.iter().any(|p| contains_ci_bounded(buf.as_str(), p)) {
                        return true;
                    }
                }
            }
            return false;
        }

        // Non-ASCII exclude term fallback (Unicode case folding).
        buf.clear();
        for f in fields.into_iter().flatten() {
            if !buf.is_empty() {
                buf.push(' ');
            }
            for ch in f.chars() {
                buf.extend(ch.to_lowercase());
            }
        }
        self.phrases.iter().any(|p| contains_bounded(buf.as_str(), p.as_str()))
            || (!self.words.is_empty()
                && buf
                    .split(|c: char| !c.is_alphanumeric())
                    .any(|w| !w.is_empty() && self.words.iter().any(|ex| ex == w)))
    }
}

impl StreamFilter {
    pub fn allows(&self, stream: &Stream, q: &StreamQuality) -> bool {
        let mut buf = String::new();
        self.allows_with_buf(stream, q, PreparedExclude::new(&self.exclude_words).as_ref(), &mut buf)
    }

    fn allows_with_buf(
        &self,
        stream: &Stream,
        q: &StreamQuality,
        exclude: Option<&PreparedExclude>,
        buf: &mut String,
    ) -> bool {
        !self.max_resolution.zip(q.resolution).is_some_and(|(max, r)| r > max)
            && !self.max_size_bytes.zip(q.size_bytes).is_some_and(|(max, s)| s > max)
            && !(self.hide_cam && q.low_quality_source)
            && !exclude.is_some_and(|ex| ex.matches(stream, buf))
    }
}

/// Borrowed torrent dedup key: ASCII case-insensitive info hash + optional file index, zero heap allocation.
#[derive(Clone, Copy)]
struct TorrentKey<'a> {
    hash: &'a str,
    file_idx: Option<u32>,
}

impl PartialEq for TorrentKey<'_> {
    fn eq(&self, other: &Self) -> bool {
        self.file_idx == other.file_idx && self.hash.eq_ignore_ascii_case(other.hash)
    }
}

impl Eq for TorrentKey<'_> {}

impl Hash for TorrentKey<'_> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.file_idx.hash(state);
        for &b in self.hash.as_bytes() {
            b.to_ascii_lowercase().hash(state);
        }
    }
}

/// Rank streams from many addons: CAM rips last, tallest picture first. Duplicates (same URL, or the same
/// add-on, name and title) collapse to the first copy in that order. Streams with nothing playable (no URL, torrent or
/// YouTube id) are dropped.
pub fn rank_streams(streams: impl IntoIterator<Item = (String, Stream)>) -> Vec<RankedStream> {
    rank_streams_filtered(streams, &StreamFilter::default()).0
}

/// [`rank_streams`], minus whatever `filter` rules out. Also returns how many
/// were hidden, so the UI can say so instead of looking like fewer results.
pub fn rank_streams_filtered(
    streams: impl IntoIterator<Item = (String, Stream)>,
    filter: &StreamFilter,
) -> (Vec<RankedStream>, usize) {
    rank_asked(streams.into_iter().map(|(addon, stream)| Asked { addon, request: None, stream }), filter, None)
}

/// One add-on's answer to one request.
pub struct Asked {
    pub addon: String,
    /// The id the add-on was asked by.
    pub request: Option<String>,
    pub stream: Stream,
}

/// Parses quality and episode information once for a batch of [`Asked`] streams so incremental
/// add-on partial updates don't re-run regex parsing on already-arrived add-ons.
pub fn prepare_asked(streams: impl IntoIterator<Item = Asked>, wanted: Option<&WantedEpisode>) -> Vec<RankedStream> {
    let iter = streams.into_iter();
    let (lower, _) = iter.size_hint();
    let mut out = Vec::with_capacity(lower);
    let mut text_buf = String::with_capacity(256);
    let mut name_spans = Vec::new();
    for Asked { addon, request, stream } in iter {
        if !has_playable_target(&stream) {
            continue;
        }
        let quality = parse_quality_with_buf(&stream, &mut text_buf);
        let file = wanted.and_then(|w| file_episode_for_with_buf(&stream, w, &mut name_spans));
        let (file_episode, other_episode) = match (file, wanted) {
            (Some(f), Some(w)) => (Some(f.label(Some(w))), !f.fits(w)),
            (Some(f), None) => (Some(f.label(None)), false),
            (None, Some(w)) => match wrong_season_pack(&stream, w) {
                Some(label) => (Some(label), true),
                None => (None, false),
            },
            (None, None) => (None, false),
        };
        out.push(RankedStream {
            label: label(&quality),
            quality,
            addon,
            request_id: request,
            file_episode,
            other_episode,
            stream,
        });
    }
    out
}

/// Ranks, deduplicates and filters pre-parsed [`RankedStream`] entries in one zero-clone fused pass.
pub fn rank_prepared(mut ranked: Vec<RankedStream>, filter: &StreamFilter) -> (Vec<RankedStream>, usize) {
    // Another episode's files last; the copy kept of a file found twice is then the right episode's.
    ranked.sort_by_key(|r| packed_sort_key(r.other_episode, &r.quality));

    let prepared_exclude = PreparedExclude::new(&filter.exclude_words);
    let (keep, hidden) = compute_keep_mask(&ranked, filter, prepared_exclude.as_ref());

    let mut idx = 0usize;
    ranked.retain(|_| {
        let k = keep[idx];
        idx += 1;
        k
    });
    (ranked, hidden)
}

/// Single fused pass computing dedup + filter keep mask using borrowed keys (zero `String` clones).
fn compute_keep_mask<T: AsRef<RankedStream>>(
    ranked: &[T],
    filter: &StreamFilter,
    exclude: Option<&PreparedExclude>,
) -> (Vec<bool>, usize) {
    let mut exclude_buf = String::new();
    compute_keep_mask_with(ranked, |_, r| filter.allows_with_buf(&r.stream, &r.quality, exclude, &mut exclude_buf))
}

fn compute_keep_mask_with<T: AsRef<RankedStream>>(
    ranked: &[T],
    mut passes_filter: impl FnMut(usize, &RankedStream) -> bool,
) -> (Vec<bool>, usize) {
    let n = ranked.len();
    let mut keep = vec![false; n];
    let mut seen_urls: FxHashSet<&str> = FxHashSet::with_capacity_and_hasher(n, FxBuildHasher::default());
    let mut seen_torrents: FxHashSet<TorrentKey<'_>> = FxHashSet::default();
    type RowKey<'a> = (&'a str, Option<&'a str>, &'a str, Option<u32>, Option<&'a str>);
    let mut seen_rows: FxHashMap<RowKey<'_>, Option<&str>> =
        FxHashMap::with_capacity_and_hasher(n, FxBuildHasher::default());
    let mut hidden = 0usize;

    for (i, item) in ranked.iter().enumerate() {
        let r = item.as_ref();
        let url = r.stream.url.as_deref().map(str::trim).filter(|s| !s.is_empty());
        let info_hash = r.stream.info_hash.as_deref().map(str::trim).filter(|s| !s.is_empty());
        let ext_url = r.stream.external_url.as_deref().map(str::trim).filter(|s| !s.is_empty());
        // 1. URL, torrent file, or external URL dedup
        if let Some(u) = url {
            if !seen_urls.insert(u) {
                continue;
            }
        } else if let Some(hash) = info_hash {
            let key = TorrentKey { hash, file_idx: r.stream.file_idx };
            if !seen_torrents.insert(key) {
                continue;
            }
        } else if let Some(eu) = ext_url {
            if !seen_urls.insert(eu) {
                continue;
            }
        }
        // 2. Same file from the same add-on under another link (asked by two ids for one episode).
        // Preserve distinct mirror URLs/infoHashes from the SAME `request_id` so generic titles like
        // "1080p" from one addon request are never collapsed.
        if let Some(title) = r.stream.title.as_deref().or(r.stream.description.as_deref()) {
            let row_key = (r.addon.as_str(), r.stream.name.as_deref(), title, r.stream.file_idx, file_name(&r.stream));
            let cur_req = r.request_id.as_deref();
            let has_distinct_media_id = url.is_some() || info_hash.is_some();
            if let Some(&prev_req) = seen_rows.get(&row_key) {
                let same_explicit_request = matches!((prev_req, cur_req), (Some(p), Some(c)) if p == c);
                if !(same_explicit_request && has_distinct_media_id) {
                    continue;
                }
            } else {
                seen_rows.insert(row_key, cur_req);
            }
        }
        // 3. Filter after de-duplicating, so the hidden count is of distinct sources.
        if passes_filter(i, r) {
            keep[i] = true;
        } else {
            hidden += 1;
        }
    }
    (keep, hidden)
}

impl AsRef<RankedStream> for RankedStream {
    fn as_ref(&self) -> &RankedStream {
        self
    }
}

#[derive(Clone)]
struct SlotEntry {
    ranked: Arc<RankedStream>,
    sort_key: u32,
    passes_filter: bool,
}

impl AsRef<RankedStream> for SlotEntry {
    fn as_ref(&self) -> &RankedStream {
        &self.ranked
    }
}

/// Incremental multi-wave stream accumulator for progressive addon fan-out.
///
/// Stores pre-parsed, pre-filtered, pre-sorted streams per addon slot behind `Arc<RankedStream>`
/// and compiles `exclude_words` once, avoiding `O(K² · N)` deep clones of `Stream` and
/// `behavior_hints` across progressive updates while preserving addon-slot tie-breaking order.
pub struct StreamAccumulator {
    slots: Vec<Vec<SlotEntry>>,
    filter: StreamFilter,
    exclude: Option<PreparedExclude>,
    wanted: Option<WantedEpisode>,
    text_buf: String,
    exclude_buf: String,
    name_spans: Vec<(usize, usize)>,
}

impl StreamAccumulator {
    pub fn new(num_slots: usize, filter: StreamFilter, wanted: Option<WantedEpisode>) -> Self {
        let exclude = PreparedExclude::new(&filter.exclude_words);
        Self {
            slots: vec![Vec::new(); num_slots],
            filter,
            exclude,
            wanted,
            text_buf: String::with_capacity(256),
            exclude_buf: String::new(),
            name_spans: Vec::new(),
        }
    }

    /// Returns `true` iff at least one stream across all slots passed the filter and matches the
    /// requested episode (`!other_episode`).
    pub fn has_playable_match(&self) -> bool {
        self.slots.iter().flatten().any(|e| e.passes_filter && !e.ranked.other_episode)
    }

    /// Parses, filters, and pre-sorts one addon slot's answers (in slot order).
    pub fn set_slot_asked(&mut self, slot: usize, streams: impl IntoIterator<Item = Asked>) {
        if slot >= self.slots.len() {
            self.slots.resize_with(slot + 1, Vec::new);
        }
        let iter = streams.into_iter();
        let (lower, _) = iter.size_hint();
        let mut parsed = Vec::with_capacity(lower);
        let wanted = self.wanted.as_ref();
        for Asked { addon, request, stream } in iter {
            if !has_playable_target(&stream) {
                continue;
            }
            let quality = parse_quality_with_buf(&stream, &mut self.text_buf);
            let file = wanted.and_then(|w| file_episode_for_with_buf(&stream, w, &mut self.name_spans));
            let (file_episode, other_episode) = match (file, wanted) {
                (Some(f), Some(w)) => (Some(f.label(Some(w))), !f.fits(w)),
                (Some(f), None) => (Some(f.label(None)), false),
                (None, Some(w)) => match wrong_season_pack(&stream, w) {
                    Some(label) => (Some(label), true),
                    None => (None, false),
                },
                (None, None) => (None, false),
            };
            let sort_key = packed_sort_key(other_episode, &quality);
            let passes_filter =
                self.filter.allows_with_buf(&stream, &quality, self.exclude.as_ref(), &mut self.exclude_buf);
            parsed.push(SlotEntry {
                ranked: Arc::new(RankedStream {
                    label: label(&quality),
                    quality,
                    addon,
                    request_id: request,
                    file_episode,
                    other_episode,
                    stream,
                }),
                sort_key,
                passes_filter,
            });
        }
        parsed.sort_by_key(|e| e.sort_key);
        self.slots[slot] = parsed;
    }

    /// Records already-prepared streams into `slot`.
    pub fn set_slot_prepared(&mut self, slot: usize, streams: Vec<RankedStream>) {
        if slot >= self.slots.len() {
            self.slots.resize_with(slot + 1, Vec::new);
        }
        let mut parsed: Vec<SlotEntry> = streams
            .into_iter()
            .map(|r| {
                let sort_key = packed_sort_key(r.other_episode, &r.quality);
                let passes_filter =
                    self.filter.allows_with_buf(&r.stream, &r.quality, self.exclude.as_ref(), &mut self.exclude_buf);
                SlotEntry { ranked: Arc::new(r), sort_key, passes_filter }
            })
            .collect();
        parsed.sort_by_key(|e| e.sort_key);
        self.slots[slot] = parsed;
    }

    /// Returns a zero-deep-clone ranked/deduplicated/filtered snapshot (`Arc` refcount bumps only).
    pub fn snapshot_arcs(&self) -> (Vec<Arc<RankedStream>>, usize) {
        let total: usize = self.slots.iter().map(Vec::len).sum();
        let mut merged: Vec<&SlotEntry> = Vec::with_capacity(total);
        for slot in &self.slots {
            merged.extend(slot.iter());
        }
        // Each slot is already sorted by `sort_key`; Rust's stable merge sort combines runs in O(N log K).
        merged.sort_by_key(|e| e.sort_key);
        let (keep, hidden) = compute_keep_mask_with(&merged, |i, _| merged[i].passes_filter);
        let mut out = Vec::with_capacity(merged.len().saturating_sub(hidden));
        for (entry, keep_it) in merged.into_iter().zip(keep) {
            if keep_it {
                out.push(Arc::clone(&entry.ranked));
            }
        }
        (out, hidden)
    }

    /// Returns an owned ranked snapshot without consuming the accumulator (for partial updates).
    pub fn snapshot(&self) -> (Vec<RankedStream>, usize) {
        let (arcs, hidden) = self.snapshot_arcs();
        (arcs.into_iter().map(|a| (*a).clone()).collect(), hidden)
    }

    /// Consumes the accumulator into the final ranked list without cloning any `RankedStream`.
    pub fn finish(self) -> (Vec<RankedStream>, usize) {
        let total: usize = self.slots.iter().map(Vec::len).sum();
        let mut merged: Vec<SlotEntry> = Vec::with_capacity(total);
        for slot in self.slots {
            merged.extend(slot);
        }
        merged.sort_by_key(|e| e.sort_key);
        let (keep, hidden) = compute_keep_mask_with(&merged, |i, _| merged[i].passes_filter);
        let mut out = Vec::with_capacity(merged.len().saturating_sub(hidden));
        for (entry, keep_it) in merged.into_iter().zip(keep) {
            if keep_it {
                out.push(Arc::try_unwrap(entry.ranked).unwrap_or_else(|a| (*a).clone()));
            }
        }
        (out, hidden)
    }
}

/// [`rank_streams_filtered`] for the answers to an episode's requests: each
/// source keeps the id it was asked by, and a file that names another episode
/// than `wanted` goes after every other source.
pub fn rank_asked(
    streams: impl IntoIterator<Item = Asked>,
    filter: &StreamFilter,
    wanted: Option<&WantedEpisode>,
) -> (Vec<RankedStream>, usize) {
    rank_prepared(prepare_asked(streams, wanted), filter)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stream(name: &str, title: &str) -> Stream {
        Stream {
            name: Some(name.into()),
            title: Some(title.into()),
            url: Some(format!("https://example.com/{title}")),
            ..Default::default()
        }
    }
    fn hinted(title: &str, hints: serde_json::Value) -> Stream {
        Stream { behavior_hints: Some(hints), ..stream("Addon", title) }
    }

    #[test]
    fn ordering_dedup_torrents_and_episode_placement() {
        let q = |resolution, direct, low_quality_source| StreamQuality {
            resolution,
            direct,
            low_quality_source,
            ..Default::default()
        };
        let mut list =
            [q(Some(1080), false, false), q(Some(2160), true, true), q(None, true, false), q(Some(1080), true, false)];
        list.sort_by(listing_order);
        assert_eq!(
            list,
            [q(Some(1080), true, false), q(Some(1080), false, false), q(None, true, false), q(Some(2160), true, true)]
        );

        let cams = rank_streams([
            ("a".into(), stream("Addon 1080p", "Movie.2024.HDCAM.x264")),
            ("a".into(), stream("Addon 720p", "Movie.2024.720p.WEB")),
        ]);
        assert!(cams[0].label.starts_with("720p"));

        let asked = |request: &str, title: &str| Asked {
            addon: "a".into(),
            request: Some(request.into()),
            stream: stream("Addon\n1080p", title),
        };
        let want = WantedEpisode::from_ids(["tt0000001:1:5", "kitsu:12:5"], &[]).unwrap();
        let (ranked, _) = rank_asked(
            [
                asked("kitsu:12:5", "[Group] Made Up Show - 06 (2160p)"),
                asked("tt0000001:1:5", "Made.Up.Show.S01E05.720p.WEB"),
                asked("tt0000001:1:5", "Made.Up.Show.S01.1080p.WEB"),
                asked("kitsu:12:5", "[Group] Made Up Show - 05 (480p)"),
            ],
            &StreamFilter::default(),
            Some(&want),
        );
        let rows: Vec<_> = ranked
            .iter()
            .map(|r| (r.request_id.as_deref().unwrap(), r.file_episode.as_deref(), r.other_episode))
            .collect();
        assert_eq!(
            rows,
            [
                ("tt0000001:1:5", None, false),
                ("tt0000001:1:5", Some("Season 1, Episode 5"), false),
                ("kitsu:12:5", Some("Episode 5"), false),
                ("kitsu:12:5", Some("Episode 6"), true),
            ]
        );
        let (film, _) = rank_asked([asked("tt0000002", "Made Up Film - 06 (2160p)")], &StreamFilter::default(), None);
        assert!(!film[0].other_episode && film[0].file_episode.is_none());

        // Same file under two links collapses per add-on, keeps second add-on and other size.
        let a = stream("Addon\n1080p", "Show.S01E01.1080p.WEB\n💾 1.0 GB");
        let b = Stream { url: Some("https://example.com/other-link".into()), ..a.clone() };
        let other = Stream {
            url: Some("https://example.com/third".into()),
            title: Some("Show.S01E01.1080p.WEB\n💾 1.1 GB".into()),
            ..a.clone()
        };
        let from_b = Stream { url: Some("https://example.org/b".into()), ..a.clone() };
        let urls: Vec<_> = rank_streams([("a".into(), a), ("a".into(), b), ("a".into(), other), ("b".into(), from_b)])
            .into_iter()
            .filter_map(|r| r.stream.url)
            .collect();
        assert_eq!(urls.len(), 3, "{urls:?}");
        assert!(
            urls.iter().any(|u| u == "https://example.org/b") && urls.iter().any(|u| u == "https://example.com/third")
        );

        // Torrents dedupe case-insensitively per file_idx and rank below direct links.
        let torrent = |idx: Option<u32>, title: &str, hash: &str| Stream {
            name: Some("Addon\n1080p".into()),
            title: Some(title.into()),
            info_hash: Some(hash.into()),
            file_idx: idx,
            ..Default::default()
        };
        let ranked = rank_streams([
            ("a".into(), torrent(Some(1), "Show.S01E01.1080p.WEB", "0123456789ABCDEF0123456789abcdef01234567")),
            ("b".into(), torrent(Some(1), "Other", "0123456789abcdef0123456789abcdef01234567")),
            ("a".into(), torrent(Some(2), "Show.S01E02.1080p.WEB", "0123456789ABCDEF0123456789abcdef01234567")),
            ("a".into(), stream("Addon\n1080p", "Show.S01E01.1080p.WEB.direct")),
        ]);
        assert_eq!(ranked.len(), 3);
        assert!(ranked[0].quality.direct && ranked[0].stream.url.is_some());
        assert!(ranked[1..].iter().all(|r| !r.quality.direct && r.stream.info_hash.is_some()));
    }

    #[test]
    fn parses_quality_hints_sources_hdr_and_codecs() {
        for (title, expected) in [
            ("[Studio] Show - 47 (1080p) [A1B2C3D4].mkv\n💾 1.4 GB", Some("Studio")),
            ("Movie.2024.1080p.WEB-DL.DDP5.1.H.264-ACME\n💾 6 GB", Some("ACME")),
            ("Movie.2024.2160p.BluRay.x265-ACME[tag]", Some("ACME")),
            ("Show.S01E01.1080p.WEB-DL", None),
            ("Show S01E01 1080p WEB-DL\n💾 1 GB", None),
        ] {
            assert_eq!(parse_quality(&stream("Addon\n1080p", title)).source.as_deref(), expected, "{title}");
        }
        let q = parse_quality(&hinted(
            "Film (2010)",
            serde_json::json!({ "filename": "Film.2010.1080p.BluRay.x265-ACME.mkv", "videoSize": 4_512_345_678u64 }),
        ));
        assert_eq!(
            (q.resolution, q.codec, q.size_bytes, q.source.as_deref()),
            (Some(1080), Some("HEVC"), Some(4_512_345_678), Some("ACME"))
        );
        assert_eq!(label(&q), "1080p · HEVC · 4.5 GB");

        for (hints, expected) in [
            (serde_json::json!({ "videoSize": 4_412_345_678u64 }), Some(4_412_345_678)),
            (serde_json::json!({ "videoSize": 0 }), Some(4_400_000_000)),
            (serde_json::json!({ "videoSize": "big" }), Some(4_400_000_000)),
            (serde_json::json!({ "videoSize": -1 }), Some(4_400_000_000)),
            (serde_json::json!({ "filename": "  " }), Some(4_400_000_000)),
        ] {
            assert_eq!(parse_quality(&hinted("Film.2010.720p.WEB\n💾 4.4 GB", hints)).size_bytes, expected);
        }

        let q = parse_quality(&stream("Addon\n4k HDR", "Show.S01E01.2160p.WEB-DL.DV.HDR.H265\n💾 12.4 GB"));
        assert_eq!(
            (q.resolution, q.hdr, q.dolby_vision, q.direct, q.codec, q.size_bytes),
            (Some(2160), true, true, true, Some("HEVC"), Some(12_400_000_000))
        );
        assert_eq!(label(&q), "4K · Dolby Vision · HEVC · 12.4 GB");

        let q = parse_quality(&stream("Addon\n4k", "Film.2026.2160p.WEB-DL.HDR10+.AV2-GROUP\n💾 9.5 GB"));
        assert!(q.hdr && q.hdr10_plus && !q.dolby_vision && q.codec == Some("AV2"));
        assert_eq!(label(&q), "4K · HDR10+ · AV2 · 9.5 GB");
        let plus = parse_quality(&stream("Addon", "Film.2026.2160p.HDR10Plus.AV1-GROUP"));
        assert!(plus.hdr && plus.hdr10_plus && plus.codec == Some("AV1"));
    }

    #[test]
    fn finds_languages_tags_multi_subs_and_dubs() {
        let tracks = parse_quality(&stream("Addon", "JPN Audio / ENG Subs"));
        assert_eq!(tracks.languages, ["ja"]);
        assert_eq!(tracks.subtitle_languages, ["en"]);
        let tracks = parse_quality(&stream("Addon", "English Audio | Subtitles: Dutch, FRA"));
        assert_eq!(tracks.languages, ["en"]);
        assert_eq!(tracks.subtitle_languages, ["nl", "fr"]);
        let tracks = parse_quality(&stream("Addon", "Audio: Japanese | Subs: EN, NL"));
        assert_eq!(tracks.languages, ["ja"]);
        assert_eq!(tracks.subtitle_languages, ["en", "nl"]);
        for (title, spoken, read) in [
            ("Show.S01E01.VOSTFR.1080p.WEB", vec![], vec!["fr"]),
            ("Film.2024.NORDiC.1080p.BluRay", vec![], vec!["da", "no", "sv", "fi"]),
            ("Show.S01E01.1080p.WEB.MSubs", vec![], vec!["multi"]),
            ("[Group] Show - 01 (1080p) [Multi-Subs]", vec![], vec!["multi"]),
            ("Film.2024.DANISH.1080p.BluRay.NLSubs", vec!["da"], vec!["nl"]),
            ("Film.2024.PL.Lektor.1080p", vec!["pl"], vec![]),
        ] {
            let tracks = parse_quality(&stream("Addon", title));
            assert_eq!((tracks.languages, tracks.subtitle_languages), (spoken, read), "{title}");
        }
        let langs = |title: &str| parse_quality(&stream("Addon\n1080p", title)).languages;
        let q = parse_quality(&stream(
            "Addon 4k",
            "Movie.2024.2160p.BluRay.REMUX.HDR10+.TrueHD.Atmos.7.1.MULTi\n💾 60 GB 🇮🇹 / 🇬🇧",
        ));
        assert_eq!(q.languages, ["it", "en", "multi"]);
        for tag in ["Remux", "Atmos", "HDR10+", "7.1", "BluRay"] {
            assert!(q.tags.contains(&tag), "{tag}");
        }
        let job = parse_quality(&stream("Addon 1080p", "The.Italian.Job.2003.1080p.WEB-DL.x264"));
        assert!(job.languages.is_empty() && job.tags == ["WEB-DL"]);
        assert_eq!(langs("Film.2019.ITALIAN.1080p.WEBRip"), ["it"]);

        for title in [
            "[Studio] Kurogane Rite S01 [1080p][HEVC x265 10bit][Multi-Subs]\n💾 9 GB",
            "[Studio] Elsewind - 12 [1080p HEVC x265 10Bit][AAC] (Multi Subs)\n💾 400 MB",
            "Paleblade.HNAW.S02E01.1080p.WEB.H264.MULTi.SUBS-GROUP\n💾 1.4 GB",
            "[Studio] Tontonmaru - 01 [1080p][Multiple Subtitle][ENG][POR-BR]\n💾 1.4 GB",
        ] {
            assert!(!langs(title).contains(&"multi"), "{title}");
        }
        for (title, expected) in [
            ("[Studio] Ember Hunter [Dual Audio][1080p][HEVC 10bit x265][AAC][Multi Sub]", &["multi"][..]),
            ("Movie.2024.1080p.BluRay.MULTi.AUDIO.x264", &["multi"]),
            ("Movie.2024.2160p.REMUX.MULTi\n🇮🇹 / 🇬🇧", &["it", "en", "multi"]),
            ("[Studio] Elsewind - 01 (NF WEB 1080p AVC AAC) [English Dub]", &["en"]),
            ("Paleblade Hundred-Night Ash War S01E01 1080p WEB H264 (Dub)\n💾 1.2 GB", &["en"]),
            ("One.Piece.1089.1080p.WEB.x264-Dubbed\n💾 1.4 GB", &["en"]),
            ("[Dual Audio] Kurogane Rite S01 Dubs 1080p", &["multi", "en"]),
            ("Kazeori Arashi-hen 001 [Hindi Dub] 720p", &["hi"]),
            ("Tower of Glass S01E01 1080p Dub\n🇪🇸", &["es"]),
            ("Kurogane Rite 01 1080p Dublado", &["pt"]),
            ("Dubai Bling S01E01 1080p WEB", &[]),
            ("[Studio] Kurogane Rite - 47 (1080p) [A1B2C3D4].mkv\n💾 1.4 GB", &[]),
        ] {
            assert_eq!(langs(title), expected, "{title}");
        }
    }

    #[test]
    fn filters_hide_and_count() {
        let all = || {
            vec![
                ("a".to_string(), stream("T 4k", "Movie.2160p.HC.x265 💾 30 GB")),
                ("a".to_string(), stream("T 1080p", "Movie.1080p.WEB 💾 4 GB")),
                ("a".to_string(), stream("T 720p", "Movie.HDCAM.720p")),
                ("a".to_string(), stream("Direct", "Movie")),
            ]
        };
        for (filter, expected) in [
            (StreamFilter { max_resolution: Some(1080), ..Default::default() }, (3, 1)),
            (StreamFilter { max_size_bytes: Some(10_000_000_000), ..Default::default() }, (3, 1)),
            (StreamFilter { exclude_words: vec!["hc".into()], ..Default::default() }, (3, 1)),
            (StreamFilter { exclude_words: vec!["ire".into()], ..Default::default() }, (4, 0)),
        ] {
            let (kept, hidden) = rank_streams_filtered(all(), &filter);
            assert_eq!((kept.len(), hidden), expected);
        }
        let (kept, _) = rank_streams_filtered(all(), &StreamFilter { hide_cam: true, ..Default::default() });
        assert!(kept.iter().all(|r| !r.quality.low_quality_source));
    }

    #[test]
    fn single_pass_parses_spaced_tags_dotted_codecs_and_phrase_excludes() {
        let q = parse_quality(&stream(
            "Addon",
            "Film.2025.1080p.Blu-Ray.True HD.DTS-HD.5 1.10-bit.Dolby Vision.H.265-STUDIO\n💾 8,5 GB",
        ));
        assert_eq!(q.resolution, Some(1080));
        assert_eq!(q.codec, Some("HEVC"));
        assert!(q.dolby_vision);
        assert_eq!(q.size_bytes, Some(8_500_000_000));
        assert_eq!(q.source.as_deref(), Some("STUDIO"));
        for tag in ["TrueHD", "DTS-HD", "5.1", "10-bit", "BluRay"] {
            assert!(q.tags.contains(&tag), "missing {tag} in {:?}", q.tags);
        }

        let filter = StreamFilter { exclude_words: vec!["sample clip".into(), "3D".into()], ..Default::default() };
        let (kept, hidden) = rank_streams_filtered(
            [
                ("a".into(), stream("Addon", "Film 1080p Sample Clip")),
                ("a".into(), stream("Addon", "Film 1080p 3D SBS")),
                ("a".into(), stream("Addon", "Film 1080p WEB-DL")),
            ],
            &filter,
        );
        assert_eq!((kept.len(), hidden), (1, 2));
    }

    #[test]
    fn stream_accumulator_matches_rank_asked_across_progressive_waves() {
        let filter = StreamFilter {
            max_resolution: Some(2160),
            hide_cam: true,
            exclude_words: vec!["HC".into()],
            ..Default::default()
        };
        let want = WantedEpisode::from_ids(["tt0000001:1:5"], &[]).unwrap();
        let waves: Vec<Vec<Asked>> = vec![
            vec![
                Asked {
                    addon: "a".into(),
                    request: Some("tt0000001:1:5".into()),
                    stream: stream("A", "Show.S01E05.1080p.WEB"),
                },
                Asked {
                    addon: "a".into(),
                    request: Some("tt0000001:1:5".into()),
                    stream: stream("A", "Show.S01E06.2160p.WEB"),
                },
            ],
            vec![
                Asked {
                    addon: "b".into(),
                    request: Some("tt0000001:1:5".into()),
                    stream: stream("B", "Show.S01E05.2160p.WEB"),
                },
                Asked {
                    addon: "b".into(),
                    request: Some("tt0000001:1:5".into()),
                    stream: stream("B", "Show.S01E05.1080p.HC"),
                },
                Asked {
                    addon: "b".into(),
                    request: Some("tt0000001:1:5".into()),
                    stream: stream("B", "Show.S01E05.720p.HDCAM"),
                },
            ],
        ];
        let mut acc = StreamAccumulator::new(2, filter.clone(), Some(want.clone()));
        // Arrive out of order: slot 1 before slot 0.
        acc.set_slot_asked(
            1,
            waves[1].iter().map(|a| Asked {
                addon: a.addon.clone(),
                request: a.request.clone(),
                stream: a.stream.clone(),
            }),
        );
        let (mid, mid_hidden) = acc.snapshot_arcs();
        assert_eq!((mid.len(), mid_hidden), (1, 2));
        acc.set_slot_asked(
            0,
            waves[0].iter().map(|a| Asked {
                addon: a.addon.clone(),
                request: a.request.clone(),
                stream: a.stream.clone(),
            }),
        );
        let (final_streams, final_hidden) = acc.finish();

        let all: Vec<Asked> = waves.into_iter().flatten().collect();
        let (expected, expected_hidden) = rank_asked(all, &filter, Some(&want));
        assert_eq!(final_hidden, expected_hidden);
        assert_eq!(
            final_streams.iter().map(|r| (&r.addon, &r.stream.url, r.other_episode)).collect::<Vec<_>>(),
            expected.iter().map(|r| (&r.addon, &r.stream.url, r.other_episode)).collect::<Vec<_>>()
        );
    }

    #[test]
    fn c6_ts_tc_resolutions_iec_sizes_dedup_languages_channels_codecs_and_excludes() {
        // .ts file extension and [TC] bracketed sub tag are NOT CAM/TS; actual TS/TC still are.
        let ts_file = parse_quality(&hinted(
            "Silver.Harbor.S01E01.1080p.HDTV.ts",
            serde_json::json!({ "filename": "Silver.Harbor.S01E01.1080p.HDTV.ts" }),
        ));
        assert!(!ts_file.low_quality_source);
        let tc_anime = parse_quality(&stream("Addon", "[GrpA] Silver Harbor - 05 [1080p][TC].mkv"));
        assert!(!tc_anime.low_quality_source);
        let real_ts = parse_quality(&stream("Addon", "Film.2025.1080p.TS.x264.mkv"));
        assert!(real_ts.low_quality_source);
        let real_tc = parse_quality(&stream("Addon", "Film.2025.1080p.TC.x264.mkv"));
        assert!(real_tc.low_quality_source);

        // WxH, 1080i, 4320p, 8k and preferring filename/title over stream.name.
        assert_eq!(
            parse_quality(&stream("Addon", "[GrpA] Silver Harbor - 05 (1920x1080 HEVC FLAC).mkv")).resolution,
            Some(1080)
        );
        assert_eq!(parse_quality(&stream("Addon", "[GrpA] Silver Harbor - 05 (1280x720).mkv")).resolution, Some(720));
        assert_eq!(parse_quality(&stream("Addon", "Film.3840x2160.HEVC.mkv")).resolution, Some(2160));
        assert_eq!(parse_quality(&stream("Addon", "Broadcast.1080i.H 264.mkv")).resolution, Some(1080));
        assert_eq!(parse_quality(&stream("Addon", "Demo.4320p.AV01.mkv")).resolution, Some(4320));
        assert_eq!(parse_quality(&stream("Addon", "Demo.8K.AV01.mkv")).resolution, Some(4320));
        // Addon named "Addon 4K" must not override a 720p title/filename.
        assert_eq!(parse_quality(&stream("Addon 4K", "Silver.Harbor.S01E05.720p.WEB.mkv")).resolution, Some(720));

        // IEC sizes (GiB/MiB/TiB) and rejecting 0 MB.
        assert_eq!(
            parse_quality(&stream("Addon", "Show.1080p 💾 1.42 GiB")).size_bytes,
            Some((1.42 * 1_073_741_824.0) as u64)
        );
        assert_eq!(parse_quality(&stream("Addon", "Show.720p 💾 450 MiB")).size_bytes, Some(450 * 1_048_576));
        assert_eq!(parse_quality(&stream("Addon", "Show.720p 💾 0 MB")).size_bytes, None);

        // TorrentKey distinguishes file_idx None vs Some(0); seen_rows distinguishes file_idx/filename.
        let pack_none = Stream {
            name: Some("Addon 1080p".into()),
            title: Some("Silver.Harbor.S01.Complete".into()),
            info_hash: Some("abcdef0123456789abcdef0123456789abcdef01".into()),
            file_idx: None,
            ..Default::default()
        };
        let pack_zero = Stream { file_idx: Some(0), ..pack_none.clone() };
        let pack_one = Stream {
            file_idx: Some(1),
            behavior_hints: Some(serde_json::json!({ "filename": "Silver.Harbor.S01E02.mkv" })),
            ..pack_none.clone()
        };
        let ranked = rank_streams([("a".into(), pack_none), ("a".into(), pack_zero), ("a".into(), pack_one)]);
        assert_eq!(ranked.len(), 3);

        // ISO 639-2 codes and VOSTFR not mapped to French audio.
        assert_eq!(parse_quality(&stream("Addon", "Show.S01E01.JPN.1080p")).languages, ["ja"]);
        assert_eq!(parse_quality(&stream("Addon", "Show.S01E01.FRA.1080p")).languages, ["fr"]);
        assert_eq!(parse_quality(&stream("Addon", "Show.S01E01.DUT.NLD.1080p")).languages, ["nl"]);
        assert_eq!(parse_quality(&stream("Addon", "Show.S01E01.CHI.ZHO.ARA.1080p")).languages, ["zh", "ar"]);
        assert!(parse_quality(&stream("Addon", "Show.S01E01.VOSTFR.1080p")).languages.is_empty());

        // Attached channel layouts (DDP5.1, DD5.1, AAC5.1, DDP7.1) and codec fixes (av01, H 264, H 265, no avc false positive).
        assert!(parse_quality(&stream("Addon", "Film.1080p.DDP5.1.H 265")).tags.contains(&"5.1"));
        assert_eq!(parse_quality(&stream("Addon", "Film.1080p.DDP5.1.H 265")).codec, Some("HEVC"));
        assert!(parse_quality(&stream("Addon", "Film.1080p.DD5.1.H 264")).tags.contains(&"5.1"));
        assert_eq!(parse_quality(&stream("Addon", "Film.1080p.DD5.1.H 264")).codec, Some("H.264"));
        assert!(parse_quality(&stream("Addon", "Film.1080p.AAC5.1")).tags.contains(&"5.1"));
        assert!(parse_quality(&stream("Addon", "Film.1080p.DDP7.1.AV01")).tags.contains(&"7.1"));
        assert_eq!(parse_quality(&stream("Addon", "Film.1080p.DDP7.1.AV01")).codec, Some("AV1"));
        assert_eq!(parse_quality(&stream("Addon", "Traveller.Cavcreek.1080p")).codec, None);

        // PreparedExclude checks behaviorHints.filename and punctuated terms with boundary checks.
        let ex_stream = hinted("Generic Title", serde_json::json!({ "filename": "Show.S01E01.HARDCODED.mkv" }));
        let (kept, hidden) = rank_streams_filtered(
            [("a".into(), ex_stream)],
            &StreamFilter { exclude_words: vec!["hardcoded".into()], ..Default::default() },
        );
        assert_eq!((kept.len(), hidden), (0, 1));

        for (term, should_hide, should_keep) in [
            ("WEB-DL", "Show.S01E01.1080p.WEB-DL.x264.mkv", "Show.S01E01.1080p.MyWEB-DLer.mkv"),
            ("HDR10+", "Movie.2160p.HDR10+.HEVC.mkv", "Movie.2160p.HDR10.HEVC.mkv"),
            ("5.1", "Movie.1080p.DTS.5.1.mkv", "Movie.1080p.15.1.5.10.mkv"),
            ("H.265", "Show.S01E01.1080p.H.265.mkv", "Show.S01E01.1080p.H.2650.mkv"),
            ("10-bit", "Anime_10-bit_1080p.mkv", "Anime_10-bitter_1080p.mkv"),
            ("DTS-HD", "Movie.2160p.DTS-HD.MA.mkv", "Movie.2160p.DTS.mkv"),
            ("Blu-Ray", "Movie.1080p.Blu-Ray.mkv", "Movie.1080p.WEBRip.mkv"),
        ] {
            let filter = StreamFilter { exclude_words: vec![term.into()], ..Default::default() };
            let (kept_hide, hidden_hide) = rank_streams_filtered([("a".into(), stream("A", should_hide))], &filter);
            assert_eq!((kept_hide.len(), hidden_hide), (0, 1), "term={term} should hide {should_hide}");
            let (kept_keep, hidden_keep) = rank_streams_filtered([("a".into(), stream("A", should_keep))], &filter);
            assert_eq!((kept_keep.len(), hidden_keep), (1, 0), "term={term} should keep {should_keep}");
        }

        // Wrong-season-only pack is flagged as other_episode = true while same-season pack stays false.
        let want = WantedEpisode::from_ids(["tt0000001:1:5"], &[]).unwrap();
        let (ranked, _) = rank_asked(
            [
                Asked {
                    addon: "a".into(),
                    request: Some("tt0000001:1:5".into()),
                    stream: stream("A", "Silver.Harbor.S04.1080p.WEB-DL"),
                },
                Asked {
                    addon: "a".into(),
                    request: Some("tt0000001:1:5".into()),
                    stream: stream("A", "Silver.Harbor.S01.1080p.WEB-DL"),
                },
            ],
            &StreamFilter::default(),
            Some(&want),
        );
        assert_eq!(ranked.len(), 2);
        assert!(!ranked[0].other_episode && ranked[0].file_episode.is_none());
        assert!(ranked[1].other_episode && ranked[1].file_episode.as_deref() == Some("Season 4"));
    }

    #[test]
    fn utf8_panics_external_url_mirror_dedup_and_has_playable_match() {
        // C2 & C3 regressions: dotted/spaced `h` before multi-byte UTF-8 and non-ASCII filenames never panic.
        for title in [
            "Silver.Harbor.1080p.English.🇬🇧",
            "Silver.Harbor.1080p.English. 💾 2.4 GB",
            "Silver.Harbor.1080p.French.🇫🇷",
            "Silver.Harbor.1080p.Watch.🔥",
            "Silver.Harbor h 🎬 1080p",
            "Silver.Harbor.S01.1080p\n💾 60 GB 🇮🇹 / 🇬🇧",
        ] {
            let q = parse_quality(&stream("AddonA", title));
            assert_eq!(q.resolution, Some(1080), "{title}");
        }
        for fname in ["Silver.Harbor.S01E01.🔥", "Silver.Harbor.🎬", "日本語テスト", "Кириллица"] {
            let q = parse_quality(&hinted("Silver.Harbor.1080p", serde_json::json!({ "filename": fname })));
            assert_eq!(q.resolution, Some(1080), "{fname}");
        }
        assert!(!is_word_boundary_before("🇬🇧", 1));
        assert!(!is_word_boundary_after("🇬🇧", 1));

        // C11: `external_url`-only streams are preserved in both `rank_streams_filtered` and `StreamAccumulator`.
        let ext = Stream {
            external_url: Some("https://addon.example.invalid/watch/1".into()),
            name: Some("AddonA".into()),
            title: Some("Watch on AddonA 1080p".into()),
            ..Default::default()
        };
        let (kept, hidden) = rank_streams_filtered([("AddonA".into(), ext.clone())], &StreamFilter::default());
        assert_eq!((kept.len(), hidden), (1, 0));
        assert_eq!(kept[0].stream.external_url.as_deref(), Some("https://addon.example.invalid/watch/1"));

        let mut ext_acc = StreamAccumulator::new(1, StreamFilter::default(), None);
        ext_acc.set_slot_asked(0, [Asked { addon: "AddonA".into(), request: Some("tt0000001".into()), stream: ext }]);
        assert_eq!(ext_acc.snapshot_arcs().0.len(), 1);

        // C11: `seen_rows` preserves distinct mirror URLs from the SAME `request_id`, while collapsing
        // cross-`request_id` duplicates (`tt...` vs `kitsu:...`).
        let m1 = Stream {
            name: Some("AddonA".into()),
            title: Some("1080p".into()),
            url: Some("https://mirror1.example.invalid/v.mkv".into()),
            ..Default::default()
        };
        let m2 = Stream { url: Some("https://mirror2.example.invalid/v.mkv".into()), ..m1.clone() };
        let cross = Stream { url: Some("https://mirror3.example.invalid/v.mkv".into()), ..m1.clone() };
        let (deduped, _) = rank_asked(
            [
                Asked { addon: "AddonA".into(), request: Some("tt0000001:1:5".into()), stream: m1 },
                Asked { addon: "AddonA".into(), request: Some("tt0000001:1:5".into()), stream: m2 },
                Asked { addon: "AddonA".into(), request: Some("kitsu:12:5".into()), stream: cross },
            ],
            &StreamFilter::default(),
            None,
        );
        let urls: Vec<_> = deduped.iter().filter_map(|r| r.stream.url.as_deref()).collect();
        assert_eq!(urls, ["https://mirror1.example.invalid/v.mkv", "https://mirror2.example.invalid/v.mkv"]);

        // Empty-string `url` constructed in Rust never collides in `seen_urls` and never wipes torrent streams.
        let t1 = Stream {
            url: Some("".into()),
            info_hash: Some("0123456789abcdef0123456789abcdef01234567".into()),
            title: Some("Silver.Harbor.1080p.A".into()),
            ..Default::default()
        };
        let t2 = Stream {
            url: Some("   ".into()),
            info_hash: Some("abcdef0123456789abcdef0123456789abcdef01".into()),
            title: Some("Silver.Harbor.1080p.B".into()),
            ..Default::default()
        };
        assert_eq!(rank_streams([("AddonA".into(), t1), ("AddonA".into(), t2)]).len(), 2);

        // O7: `StreamAccumulator::has_playable_match` requires a stream that passes filter AND `!other_episode`.
        let want = WantedEpisode::from_ids(["tt0000001:1:5"], &[]).unwrap();
        let filter = StreamFilter { hide_cam: true, ..Default::default() };
        let mut acc = StreamAccumulator::new(3, filter, Some(want));
        assert!(!acc.has_playable_match());
        // Slot 0: wrong episode only -> still false.
        acc.set_slot_asked(
            0,
            [Asked {
                addon: "AddonA".into(),
                request: Some("tt0000001:1:5".into()),
                stream: stream("AddonA", "Silver.Harbor.S01E06.1080p.WEB"),
            }],
        );
        assert!(!acc.has_playable_match());
        // Slot 1: filtered-out CAM -> still false.
        acc.set_slot_asked(
            1,
            [Asked {
                addon: "AddonB".into(),
                request: Some("tt0000001:1:5".into()),
                stream: stream("AddonB", "Silver.Harbor.S01E05.720p.HDCAM"),
            }],
        );
        assert!(!acc.has_playable_match());
        // Slot 2: matching unfiltered stream -> true!
        acc.set_slot_asked(
            2,
            [Asked {
                addon: "AddonC".into(),
                request: Some("tt0000001:1:5".into()),
                stream: stream("AddonC", "Silver.Harbor.S01E05.1080p.WEB"),
            }],
        );
        assert!(acc.has_playable_match());
    }
}
