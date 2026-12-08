//! Fribb/anime-lists (https://github.com/Fribb/anime-lists): one JSON file
//! mapping each anime's AniList, MyAnimeList, Kitsu and AniDB ids to its
//! IMDb, TMDB and TVDB ids. Downloaded at runtime, cached locally, refreshed weekly.

use std::borrow::{Borrow, Cow};
use std::collections::HashMap;
use std::fmt;
use std::hash::{BuildHasherDefault, Hash, Hasher};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, RwLock as StdRwLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::de::{self, Deserializer, IgnoredAny, SeqAccess, Visitor};
use serde::{Deserialize, Serialize};
use tokio::sync::Mutex;

/// How long the file is used before downloading it again.
pub const TTL: Duration = Duration::from_secs(7 * 24 * 60 * 60);
/// After a failed download, how long to keep the old file before trying again.
const RETRY: Duration = Duration::from_secs(60 * 60);
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(60);
const FILE: &str = "anime-list-mini.json";
const META_EXT: &str = "json.meta";
const URL: &str = "https://raw.githubusercontent.com/Fribb/anime-lists/master/anime-list-mini.json";

static TMP_SEQ: AtomicU64 = AtomicU64::new(0);

/// Fast non-cryptographic hasher for trusted local ID maps (`u32` and compact IMDb IDs).
#[derive(Default)]
struct FxHasher(u64);

impl Hasher for FxHasher {
    #[inline]
    fn write(&mut self, mut bytes: &[u8]) {
        const K: u64 = 0x517cc1b727220a95;
        while bytes.len() >= 8 {
            let v =
                u64::from_ne_bytes([bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5], bytes[6], bytes[7]]);
            self.0 = (self.0.rotate_left(5) ^ v).wrapping_mul(K);
            bytes = &bytes[8..];
        }
        if bytes.len() >= 4 {
            let v = u32::from_ne_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) as u64;
            self.0 = (self.0.rotate_left(5) ^ v).wrapping_mul(K);
            bytes = &bytes[4..];
        }
        for &b in bytes {
            self.0 = (self.0.rotate_left(5) ^ u64::from(b)).wrapping_mul(K);
        }
    }

    #[inline]
    fn write_u32(&mut self, i: u32) {
        const K: u64 = 0x517cc1b727220a95;
        self.0 = (self.0.rotate_left(5) ^ u64::from(i)).wrapping_mul(K);
    }

    #[inline]
    fn finish(&self) -> u64 {
        self.0
    }
}

type FxHashMap<K, V> = HashMap<K, V, BuildHasherDefault<FxHasher>>;

/// What to look a show up by.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AnimeKey {
    Anilist(u32),
    Mal(u32),
    Kitsu(u32),
    /// `tt…`. Several entries (a show's seasons) can share one; the TV entry for its first season is chosen.
    Imdb(String),
}

/// One anime's ids, named as ani.zip names them in its `mappings`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct AnimeMapping {
    #[serde(rename = "type", skip_serializing_if = "Option::is_none")]
    pub ty: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub anilist_id: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mal_id: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kitsu_id: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub anidb_id: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub imdb_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub themoviedb_id: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thetvdb_id: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub season: Option<SeasonNumbers>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub episode_offset: Option<SeasonNumbers>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct SeasonNumbers {
    #[serde(default, deserialize_with = "first_u32", skip_serializing_if = "Option::is_none")]
    pub tvdb: Option<u32>,
    #[serde(default, deserialize_with = "first_u32", skip_serializing_if = "Option::is_none")]
    pub tmdb: Option<u32>,
}

/// Borrowed view of the fields needed to construct a catalog card without allocating an [`AnimeMapping`].
#[derive(Debug, Clone, Copy)]
pub struct CardMapping<'a> {
    pub imdb_id: Option<&'a str>,
    pub kitsu_id: Option<u32>,
    pub mal_id: Option<u32>,
    pub themoviedb_id: Option<u32>,
    pub season: Option<SeasonNumbers>,
}

/// Compact representation of known Fribb `type` values with zero heap allocation for standard kinds.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
enum EntryType {
    #[default]
    None,
    Tv,
    Movie,
    Ova,
    Ona,
    Special,
    Music,
    Unknown,
    Other(Box<str>),
}

impl EntryType {
    #[inline]
    fn from_str_val(s: &str) -> Self {
        match s {
            "TV" => Self::Tv,
            "MOVIE" => Self::Movie,
            "OVA" => Self::Ova,
            "ONA" => Self::Ona,
            "SPECIAL" => Self::Special,
            "MUSIC" => Self::Music,
            "UNKNOWN" => Self::Unknown,
            other => Self::Other(other.into()),
        }
    }

    #[inline]
    fn as_str(&self) -> Option<&str> {
        match self {
            Self::None => None,
            Self::Tv => Some("TV"),
            Self::Movie => Some("MOVIE"),
            Self::Ova => Some("OVA"),
            Self::Ona => Some("ONA"),
            Self::Special => Some("SPECIAL"),
            Self::Music => Some("MUSIC"),
            Self::Unknown => Some("UNKNOWN"),
            Self::Other(s) => Some(s),
        }
    }

    #[inline]
    fn is_series(&self) -> bool {
        matches!(self, Self::Tv | Self::Ona)
    }

    #[inline]
    fn is_movie(&self) -> bool {
        matches!(self, Self::Movie)
    }
}

fn deserialize_entry_type<'de, D: Deserializer<'de>>(d: D) -> Result<EntryType, D::Error> {
    struct EntryTypeVisitor;
    impl<'de> Visitor<'de> for EntryTypeVisitor {
        type Value = EntryType;
        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("optional anime type string")
        }
        fn visit_none<E: de::Error>(self) -> Result<Self::Value, E> {
            Ok(EntryType::None)
        }
        fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
            Ok(EntryType::None)
        }
        fn visit_some<D2: Deserializer<'de>>(self, d: D2) -> Result<Self::Value, D2::Error> {
            d.deserialize_str(self)
        }
        fn visit_str<E: de::Error>(self, v: &str) -> Result<Self::Value, E> {
            Ok(EntryType::from_str_val(v))
        }
    }
    d.deserialize_option(EntryTypeVisitor)
}

/// Inline compact IMDb ID (`"tt..."`, 100% inline for IDs up to 15 bytes -> zero heap allocs).
#[derive(Debug, Clone)]
enum CompactImdb {
    Inline { len: u8, buf: [u8; 15] },
    Heap(Box<str>),
}

impl CompactImdb {
    #[inline]
    fn from_tt(s: &str) -> Option<Self> {
        Self::from_tt_bytes(s.as_bytes())
    }

    #[inline]
    fn from_tt_bytes(b: &[u8]) -> Option<Self> {
        if b.len() < 2 || b[0] != b't' || b[1] != b't' {
            return None;
        }
        if b.len() <= 15 {
            // Fast check for ASCII (all real IMDb IDs are ASCII `"tt" + digits`).
            if b.is_ascii() {
                let mut buf = [0u8; 15];
                buf[..b.len()].copy_from_slice(b);
                return Some(Self::Inline { len: b.len() as u8, buf });
            }
            let s = std::str::from_utf8(b).ok()?;
            let mut buf = [0u8; 15];
            buf[..s.len()].copy_from_slice(s.as_bytes());
            Some(Self::Inline { len: s.len() as u8, buf })
        } else {
            let s = std::str::from_utf8(b).ok()?;
            Some(Self::Heap(s.into()))
        }
    }

    #[inline]
    fn as_str(&self) -> &str {
        match self {
            Self::Inline { len, buf } => {
                // SAFETY: `CompactImdb::from_tt` only copies valid UTF-8 `&str` bytes.
                unsafe { std::str::from_utf8_unchecked(&buf[..usize::from(*len)]) }
            }
            Self::Heap(s) => s,
        }
    }
}

impl PartialEq for CompactImdb {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        self.as_str() == other.as_str()
    }
}

impl Eq for CompactImdb {}

impl Hash for CompactImdb {
    #[inline]
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.as_str().hash(state);
    }
}

impl Borrow<str> for CompactImdb {
    #[inline]
    fn borrow(&self) -> &str {
        self.as_str()
    }
}

/// Zero-allocation serde deserializer accepting `null`, `u32`, or `[u32, ...]` and keeping the first `u32`.
fn first_u32<'de, D: Deserializer<'de>>(d: D) -> Result<Option<u32>, D::Error> {
    struct FirstU32Visitor;
    impl<'de> Visitor<'de> for FirstU32Visitor {
        type Value = Option<u32>;
        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("null, u32, or sequence of u32")
        }
        #[inline]
        fn visit_none<E: de::Error>(self) -> Result<Self::Value, E> {
            Ok(None)
        }
        #[inline]
        fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
            Ok(None)
        }
        #[inline]
        fn visit_u64<E: de::Error>(self, v: u64) -> Result<Self::Value, E> {
            u32::try_from(v).map(Some).map_err(|_| E::custom("u32 overflow"))
        }
        #[inline]
        fn visit_i64<E: de::Error>(self, v: i64) -> Result<Self::Value, E> {
            u32::try_from(v).map(Some).map_err(|_| E::custom("negative or overflow u32"))
        }
        fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
            let first = seq.next_element::<u32>()?;
            while seq.next_element::<IgnoredAny>()?.is_some() {}
            Ok(first)
        }
    }
    d.deserialize_any(FirstU32Visitor)
}

/// Zero-allocation serde deserializer accepting `null`, `"tt..."`, or `["tt...", ...]` and keeping the first `"tt..."`.
fn first_imdb<'de, D: Deserializer<'de>>(d: D) -> Result<Option<CompactImdb>, D::Error> {
    struct FirstImdbVisitor;
    impl<'de> Visitor<'de> for FirstImdbVisitor {
        type Value = Option<CompactImdb>;
        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("null, IMDb string, or sequence of IMDb strings")
        }
        #[inline]
        fn visit_none<E: de::Error>(self) -> Result<Self::Value, E> {
            Ok(None)
        }
        #[inline]
        fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
            Ok(None)
        }
        #[inline]
        fn visit_str<E: de::Error>(self, v: &str) -> Result<Self::Value, E> {
            Ok(CompactImdb::from_tt(v))
        }
        fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
            let mut found = None;
            while let Some(s) = seq.next_element::<Cow<'de, str>>()? {
                if let Some(id) = CompactImdb::from_tt(&s) {
                    found = Some(id);
                    break;
                }
            }
            if found.is_some() {
                while seq.next_element::<IgnoredAny>()?.is_some() {}
            }
            Ok(found)
        }
    }
    d.deserialize_any(FirstImdbVisitor)
}

/// An entry as the file has it. Any id may come as one value or a list
/// (a film's TMDB id is a list, a show's a number); a list gives its first.
#[derive(Deserialize)]
struct Raw {
    #[serde(rename = "type", default, deserialize_with = "deserialize_entry_type")]
    ty: EntryType,
    #[serde(default, deserialize_with = "first_u32")]
    anilist_id: Option<u32>,
    #[serde(default, deserialize_with = "first_u32")]
    mal_id: Option<u32>,
    #[serde(default, deserialize_with = "first_u32")]
    kitsu_id: Option<u32>,
    #[serde(default, deserialize_with = "first_u32")]
    anidb_id: Option<u32>,
    #[serde(default, deserialize_with = "first_imdb")]
    imdb_id: Option<CompactImdb>,
    themoviedb_id: Option<RawTmdb>,
    #[serde(default, deserialize_with = "first_u32")]
    tvdb_id: Option<u32>,
    season: Option<SeasonNumbers>,
    episode_offset: Option<SeasonNumbers>,
}

#[derive(Deserialize)]
struct RawTmdb {
    #[serde(default, deserialize_with = "first_u32")]
    tv: Option<u32>,
    #[serde(default, deserialize_with = "first_u32")]
    movie: Option<u32>,
}

/// Compact internal entry stored in [`Index::entries`], avoiding heap `String`s for standard types and IMDb IDs.
struct CompactEntry {
    ty: EntryType,
    anilist_id: Option<u32>,
    mal_id: Option<u32>,
    kitsu_id: Option<u32>,
    anidb_id: Option<u32>,
    imdb_id: Option<CompactImdb>,
    themoviedb_id: Option<u32>,
    thetvdb_id: Option<u32>,
    season: Option<SeasonNumbers>,
    episode_offset: Option<SeasonNumbers>,
}

impl CompactEntry {
    #[inline]
    fn to_mapping(&self) -> AnimeMapping {
        AnimeMapping {
            ty: self.ty.as_str().map(str::to_owned),
            anilist_id: self.anilist_id,
            mal_id: self.mal_id,
            kitsu_id: self.kitsu_id,
            anidb_id: self.anidb_id,
            imdb_id: self.imdb_id.as_ref().map(|s| s.as_str().to_owned()),
            themoviedb_id: self.themoviedb_id,
            thetvdb_id: self.thetvdb_id,
            season: self.season,
            episode_offset: self.episode_offset,
        }
    }

    #[inline]
    fn to_card_mapping(&self) -> CardMapping<'_> {
        CardMapping {
            imdb_id: self.imdb_id.as_ref().map(CompactImdb::as_str),
            kitsu_id: self.kitsu_id,
            mal_id: self.mal_id,
            themoviedb_id: self.themoviedb_id,
            season: self.season,
        }
    }
}

/// Inline 4-entry / heap multi-entry index list (same 24-byte size as `Vec<u32>`, eliminating ~98% of
/// heap `Vec` allocations during Fribb index construction!).
enum IndexList {
    Inline { len: u8, items: [u32; 4] },
    Many(Vec<u32>),
}

impl IndexList {
    #[inline]
    fn one(idx: u32) -> Self {
        Self::Inline { len: 1, items: [idx, 0, 0, 0] }
    }

    #[inline]
    fn push(&mut self, idx: u32) {
        match self {
            Self::Inline { len, items } => {
                let n = usize::from(*len);
                if n < 4 {
                    items[n] = idx;
                    *len += 1;
                } else {
                    let mut v = Vec::with_capacity(8);
                    v.extend_from_slice(items);
                    v.push(idx);
                    *self = Self::Many(v);
                }
            }
            Self::Many(v) => v.push(idx),
        }
    }

    #[inline]
    fn first(&self) -> u32 {
        match self {
            Self::Inline { items, .. } => items[0],
            Self::Many(v) => v[0],
        }
    }

    #[inline]
    fn as_slice(&self) -> &[u32] {
        match self {
            Self::Inline { len, items } => &items[..usize::from(*len)],
            Self::Many(v) => v.as_slice(),
        }
    }

    #[inline]
    fn sort_by_rank(&mut self, entries: &[CompactEntry]) {
        match self {
            Self::Inline { len, items } => {
                let n = usize::from(*len);
                if n > 1 {
                    items[..n].sort_unstable_by_key(|&i| (rank(&entries[i as usize]), i));
                }
            }
            Self::Many(v) => {
                if v.len() > 1 {
                    v.sort_unstable_by_key(|&i| (rank(&entries[i as usize]), i));
                }
            }
        }
    }
}

#[derive(Default)]
struct Index {
    entries: Vec<CompactEntry>,
    anilist: FxHashMap<u32, u32>,
    mal: FxHashMap<u32, u32>,
    kitsu: FxHashMap<u32, u32>,
    /// All entries sharing an IMDb id, sorted by [`rank`] (TV seasons in order first).
    /// `imdb_all.get(id).map(IndexList::first)` also serves single-entry `AnimeKey::Imdb` lookups.
    imdb_all: FxHashMap<CompactImdb, IndexList>,
    /// All TV entries sharing a TMDB TV id, sorted by [`rank`].
    tmdb_tv_all: FxHashMap<u32, IndexList>,
    /// All movie entries sharing a TMDB movie id, sorted by [`rank`].
    tmdb_movie_all: FxHashMap<u32, IndexList>,
    /// Entries that didn't parse.
    skipped: usize,
}

enum FastErr {
    /// Escaped string or unexpected value type: fall back to `serde_json` for this single element.
    Fallback,
    /// Hard JSON syntax error (unterminated array/object).
    Syntax,
}

/// Single-pass zero-copy JSON byte scanner for Fribb `anime-list-mini.json` objects.
struct FastParser<'a> {
    b: &'a [u8],
    i: usize,
}

type OptU32Pair = (Option<u32>, Option<u32>);

impl<'a> FastParser<'a> {
    #[inline]
    fn skip_ws(&mut self) {
        let b = self.b;
        let mut i = self.i;
        while i < b.len() && b[i].is_ascii_whitespace() {
            i += 1;
        }
        self.i = i;
    }

    #[inline]
    fn peek(&self) -> Option<u8> {
        self.b.get(self.i).copied()
    }

    #[inline]
    fn parse_plain_str(&mut self) -> Result<&'a [u8], FastErr> {
        if self.peek() != Some(b'"') {
            return Err(FastErr::Fallback);
        }
        let b = self.b;
        let start = self.i + 1;
        let mut i = start;
        while i < b.len() {
            let c = b[i];
            if c == b'"' {
                self.i = i + 1;
                return Ok(&b[start..i]);
            }
            if c == b'\\' || c < 0x20 {
                return Err(FastErr::Fallback);
            }
            i += 1;
        }
        Err(FastErr::Syntax)
    }

    #[inline]
    fn expect_null(&mut self) -> Result<(), FastErr> {
        if self.b.get(self.i..self.i + 4) == Some(b"null") {
            self.i += 4;
            Ok(())
        } else {
            Err(FastErr::Fallback)
        }
    }

    #[inline]
    fn parse_u32_lit(&mut self) -> Result<u32, FastErr> {
        let b = self.b;
        let start = self.i;
        let mut i = start;
        let mut val: u64 = 0;
        while i < b.len() {
            let d = b[i].wrapping_sub(b'0');
            if d > 9 {
                break;
            }
            val = val * 10 + u64::from(d);
            if val > u64::from(u32::MAX) {
                return Err(FastErr::Fallback);
            }
            i += 1;
        }
        if i == start {
            return Err(FastErr::Fallback);
        }
        // Reject floats / exponents cleanly via fallback.
        if i < b.len() && matches!(b[i], b'.' | b'e' | b'E') {
            return Err(FastErr::Fallback);
        }
        self.i = i;
        Ok(val as u32)
    }

    #[inline]
    fn parse_first_u32(&mut self) -> Result<Option<u32>, FastErr> {
        self.skip_ws();
        match self.peek() {
            Some(b'0'..=b'9') => Ok(Some(self.parse_u32_lit()?)),
            Some(b'n') => {
                self.expect_null()?;
                Ok(None)
            }
            Some(b'[') => {
                self.i += 1;
                self.skip_ws();
                if self.peek() == Some(b']') {
                    self.i += 1;
                    return Ok(None);
                }
                let first = self.parse_u32_lit()?;
                loop {
                    self.skip_ws();
                    match self.peek() {
                        Some(b']') => {
                            self.i += 1;
                            return Ok(Some(first));
                        }
                        Some(b',') => {
                            self.i += 1;
                            self.skip_ws();
                            self.skip_value()?;
                        }
                        _ => return Err(FastErr::Fallback),
                    }
                }
            }
            _ => Err(FastErr::Fallback),
        }
    }

    #[inline]
    fn parse_first_imdb(&mut self) -> Result<Option<CompactImdb>, FastErr> {
        self.skip_ws();
        match self.peek() {
            Some(b'n') => {
                self.expect_null()?;
                Ok(None)
            }
            Some(b'"') => {
                let s = self.parse_plain_str()?;
                Ok(CompactImdb::from_tt_bytes(s))
            }
            Some(b'[') => {
                self.i += 1;
                self.skip_ws();
                if self.peek() == Some(b']') {
                    self.i += 1;
                    return Ok(None);
                }
                let mut found = None;
                loop {
                    self.skip_ws();
                    if found.is_none() {
                        let s = self.parse_plain_str()?;
                        found = CompactImdb::from_tt_bytes(s);
                    } else {
                        self.skip_value()?;
                    }
                    self.skip_ws();
                    match self.peek() {
                        Some(b']') => {
                            self.i += 1;
                            return Ok(found);
                        }
                        Some(b',') => self.i += 1,
                        _ => return Err(FastErr::Fallback),
                    }
                }
            }
            _ => Err(FastErr::Fallback),
        }
    }

    #[inline]
    fn parse_two_u32_obj(&mut self, k1: &[u8], k2: &[u8]) -> Result<Option<OptU32Pair>, FastErr> {
        self.skip_ws();
        match self.peek() {
            Some(b'n') => {
                self.expect_null()?;
                Ok(None)
            }
            Some(b'{') => {
                self.i += 1;
                self.skip_ws();
                let (mut v1, mut v2) = (None, None);
                if self.peek() == Some(b'}') {
                    self.i += 1;
                    return Ok(Some((None, None)));
                }
                loop {
                    self.skip_ws();
                    let key = self.parse_plain_str()?;
                    self.skip_ws();
                    if self.peek() != Some(b':') {
                        return Err(FastErr::Fallback);
                    }
                    self.i += 1;
                    if key == k1 {
                        v1 = self.parse_first_u32()?;
                    } else if key == k2 {
                        v2 = self.parse_first_u32()?;
                    } else {
                        self.skip_ws();
                        self.skip_value()?;
                    }
                    self.skip_ws();
                    match self.peek() {
                        Some(b',') => self.i += 1,
                        Some(b'}') => {
                            self.i += 1;
                            return Ok(Some((v1, v2)));
                        }
                        _ => return Err(FastErr::Fallback),
                    }
                }
            }
            _ => Err(FastErr::Fallback),
        }
    }

    fn skip_value(&mut self) -> Result<(), FastErr> {
        self.skip_ws();
        let b = self.b;
        match self.peek() {
            Some(b'"') => {
                let mut i = self.i + 1;
                let mut escape = false;
                while i < b.len() {
                    let c = b[i];
                    if escape {
                        escape = false;
                    } else if c == b'\\' {
                        escape = true;
                    } else if c == b'"' {
                        self.i = i + 1;
                        return Ok(());
                    }
                    i += 1;
                }
                Err(FastErr::Syntax)
            }
            Some(b'{') | Some(b'[') => {
                let mut depth = 0usize;
                let mut in_str = false;
                let mut escape = false;
                let mut i = self.i;
                while i < b.len() {
                    let c = b[i];
                    if in_str {
                        if escape {
                            escape = false;
                        } else if c == b'\\' {
                            escape = true;
                        } else if c == b'"' {
                            in_str = false;
                        }
                        i += 1;
                        continue;
                    }
                    match c {
                        b'"' => in_str = true,
                        b'{' | b'[' => depth += 1,
                        b'}' | b']' => {
                            depth = depth.checked_sub(1).ok_or(FastErr::Syntax)?;
                            if depth == 0 {
                                self.i = i + 1;
                                return Ok(());
                            }
                        }
                        _ => {}
                    }
                    i += 1;
                }
                Err(FastErr::Syntax)
            }
            Some(_) => {
                let start = self.i;
                let mut i = start;
                while i < b.len() && !matches!(b[i], b',' | b'}' | b']' | b' ' | b'\t' | b'\r' | b'\n') {
                    i += 1;
                }
                if i == start {
                    return Err(FastErr::Syntax);
                }
                self.i = i;
                Ok(())
            }
            None => Err(FastErr::Syntax),
        }
    }

    /// Parses one Fribb JSON object directly into `(CompactEntry, is_movie)` with zero heap allocations.
    #[inline]
    fn parse_entry_object(&mut self) -> Result<(CompactEntry, Option<u32>, Option<u32>), FastErr> {
        if self.peek() != Some(b'{') {
            return Err(FastErr::Fallback);
        }
        self.i += 1;
        let mut ty = EntryType::None;
        let mut anilist_id = None;
        let mut mal_id = None;
        let mut kitsu_id = None;
        let mut anidb_id = None;
        let mut imdb_id = None;
        let mut tmdb: Option<(Option<u32>, Option<u32>)> = None;
        let mut thetvdb_id = None;
        let mut season: Option<SeasonNumbers> = None;
        let mut episode_offset: Option<SeasonNumbers> = None;

        self.skip_ws();
        if self.peek() == Some(b'}') {
            self.i += 1;
            let entry = CompactEntry {
                ty,
                anilist_id,
                mal_id,
                kitsu_id,
                anidb_id,
                imdb_id,
                themoviedb_id: None,
                thetvdb_id,
                season,
                episode_offset,
            };
            return Ok((entry, None, None));
        }

        loop {
            self.skip_ws();
            let key = self.parse_plain_str()?;
            self.skip_ws();
            if self.peek() != Some(b':') {
                return Err(FastErr::Fallback);
            }
            self.i += 1;
            match key {
                b"type" => {
                    self.skip_ws();
                    match self.peek() {
                        Some(b'n') => {
                            self.expect_null()?;
                            ty = EntryType::None;
                        }
                        Some(b'"') => {
                            let s = self.parse_plain_str()?;
                            ty = match s {
                                b"TV" => EntryType::Tv,
                                b"MOVIE" => EntryType::Movie,
                                b"OVA" => EntryType::Ova,
                                b"ONA" => EntryType::Ona,
                                b"SPECIAL" => EntryType::Special,
                                b"MUSIC" => EntryType::Music,
                                b"UNKNOWN" => EntryType::Unknown,
                                other => {
                                    let utf8 = std::str::from_utf8(other).map_err(|_| FastErr::Fallback)?;
                                    EntryType::Other(utf8.into())
                                }
                            };
                        }
                        _ => return Err(FastErr::Fallback),
                    }
                }
                b"anilist_id" => anilist_id = self.parse_first_u32()?,
                b"mal_id" => mal_id = self.parse_first_u32()?,
                b"kitsu_id" => kitsu_id = self.parse_first_u32()?,
                b"anidb_id" => anidb_id = self.parse_first_u32()?,
                b"imdb_id" => imdb_id = self.parse_first_imdb()?,
                b"themoviedb_id" => tmdb = self.parse_two_u32_obj(b"tv", b"movie")?,
                b"tvdb_id" => thetvdb_id = self.parse_first_u32()?,
                b"season" => {
                    season = self.parse_two_u32_obj(b"tvdb", b"tmdb")?.map(|(tvdb, tmdb)| SeasonNumbers { tvdb, tmdb });
                }
                b"episode_offset" => {
                    episode_offset =
                        self.parse_two_u32_obj(b"tvdb", b"tmdb")?.map(|(tvdb, tmdb)| SeasonNumbers { tvdb, tmdb });
                }
                _ => {
                    self.skip_ws();
                    self.skip_value()?;
                }
            }
            self.skip_ws();
            match self.peek() {
                Some(b',') => self.i += 1,
                Some(b'}') => {
                    self.i += 1;
                    let (tmdb_tv, tmdb_movie) = tmdb.unwrap_or((None, None));
                    let themoviedb_id = if ty.is_movie() { tmdb_movie.or(tmdb_tv) } else { tmdb_tv.or(tmdb_movie) };
                    let entry = CompactEntry {
                        ty,
                        anilist_id,
                        mal_id,
                        kitsu_id,
                        anidb_id,
                        imdb_id,
                        themoviedb_id,
                        thetvdb_id,
                        season,
                        episode_offset,
                    };
                    return Ok((entry, tmdb_tv, tmdb_movie));
                }
                _ => return Err(FastErr::Fallback),
            }
        }
    }
}

impl Index {
    #[inline]
    fn push_entry(&mut self, entry: CompactEntry, tmdb_tv: Option<u32>, tmdb_movie: Option<u32>) -> Option<()> {
        let i = u32::try_from(self.entries.len()).ok()?;
        if let Some(id) = entry.anilist_id {
            self.anilist.entry(id).or_insert(i);
        }
        if let Some(id) = entry.mal_id {
            self.mal.entry(id).or_insert(i);
        }
        if let Some(id) = entry.kitsu_id {
            self.kitsu.entry(id).or_insert(i);
        }
        if let Some(imdb) = &entry.imdb_id {
            if let Some(group) = self.imdb_all.get_mut(imdb.as_str()) {
                group.push(i);
            } else {
                self.imdb_all.insert(imdb.clone(), IndexList::one(i));
            }
        }
        if let Some(tv_id) = tmdb_tv {
            match self.tmdb_tv_all.get_mut(&tv_id) {
                Some(group) => group.push(i),
                None => {
                    self.tmdb_tv_all.insert(tv_id, IndexList::one(i));
                }
            }
        }
        if let Some(movie_id) = tmdb_movie {
            match self.tmdb_movie_all.get_mut(&movie_id) {
                Some(group) => group.push(i),
                None => {
                    self.tmdb_movie_all.insert(movie_id, IndexList::one(i));
                }
            }
        }
        self.entries.push(entry);
        Some(())
    }

    /// Entries that don't parse are skipped, so one odd entry can't cost
    /// the rest, and counted in a warning, so a change of format can't
    /// empty the index unnoticed. `None` if the file isn't a JSON list at all.
    fn parse(bytes: &[u8]) -> Option<Self> {
        let trimmed = bytes.trim_ascii();
        if trimmed.first() != Some(&b'[') || trimmed.last() != Some(&b']') {
            return None;
        }
        let inner = trimmed[1..trimmed.len() - 1].trim_ascii();
        if inner.is_empty() {
            return None;
        }
        let cap = inner.len() / 160 + 1;
        let mut index = Index {
            entries: Vec::with_capacity(cap),
            anilist: FxHashMap::with_capacity_and_hasher(cap, Default::default()),
            mal: FxHashMap::with_capacity_and_hasher(cap, Default::default()),
            kitsu: FxHashMap::with_capacity_and_hasher(cap, Default::default()),
            imdb_all: FxHashMap::with_capacity_and_hasher(cap / 2, Default::default()),
            tmdb_tv_all: FxHashMap::with_capacity_and_hasher(cap / 3, Default::default()),
            tmdb_movie_all: FxHashMap::with_capacity_and_hasher(cap / 6, Default::default()),
            skipped: 0,
        };
        let mut p = FastParser { b: inner, i: 0 };
        loop {
            p.skip_ws();
            let elem_start = p.i;
            match p.parse_entry_object() {
                Ok((entry, tmdb_tv, tmdb_movie)) => {
                    index.push_entry(entry, tmdb_tv, tmdb_movie)?;
                }
                Err(FastErr::Fallback) => {
                    p.i = elem_start;
                    p.skip_value().ok()?;
                    let elem = inner[elem_start..p.i].trim_ascii();
                    match serde_json::from_slice::<Raw>(elem) {
                        Ok(raw) => {
                            let (tmdb_tv, tmdb_movie) =
                                raw.themoviedb_id.as_ref().map_or((None, None), |t| (t.tv, t.movie));
                            let themoviedb_id =
                                if raw.ty.is_movie() { tmdb_movie.or(tmdb_tv) } else { tmdb_tv.or(tmdb_movie) };
                            let entry = CompactEntry {
                                ty: raw.ty,
                                anilist_id: raw.anilist_id,
                                mal_id: raw.mal_id,
                                kitsu_id: raw.kitsu_id,
                                anidb_id: raw.anidb_id,
                                imdb_id: raw.imdb_id,
                                themoviedb_id,
                                thetvdb_id: raw.tvdb_id,
                                season: raw.season,
                                episode_offset: raw.episode_offset,
                            };
                            index.push_entry(entry, tmdb_tv, tmdb_movie)?;
                        }
                        Err(_) => {
                            serde_json::from_slice::<IgnoredAny>(elem).ok()?;
                            index.skipped += 1;
                        }
                    }
                }
                Err(FastErr::Syntax) => return None,
            }
            p.skip_ws();
            if p.i >= inner.len() {
                break;
            }
            if p.peek() != Some(b',') {
                return None;
            }
            p.i += 1;
            p.skip_ws();
            if p.i >= inner.len() {
                // Reject trailing comma.
                return None;
            }
        }

        let entries = &index.entries;
        for group in
            index.imdb_all.values_mut().chain(index.tmdb_tv_all.values_mut()).chain(index.tmdb_movie_all.values_mut())
        {
            group.sort_by_rank(entries);
        }
        if index.skipped > 0 {
            tracing::warn!("anime lists: {} entries skipped", index.skipped);
        }
        (!index.entries.is_empty()).then_some(index)
    }

    #[inline]
    fn get_entry(&self, idx: u32) -> Option<&CompactEntry> {
        self.entries.get(idx as usize)
    }

    #[inline]
    fn find_entry(&self, key: &AnimeKey) -> Option<&CompactEntry> {
        let idx = match key {
            AnimeKey::Anilist(id) => *self.anilist.get(id)?,
            AnimeKey::Mal(id) => *self.mal.get(id)?,
            AnimeKey::Kitsu(id) => *self.kitsu.get(id)?,
            AnimeKey::Imdb(id) => self.imdb_all.get(id.as_str())?.first(),
        };
        self.get_entry(idx)
    }

    #[inline]
    fn find_imdb_entry(&self, imdb_id: &str) -> Option<&CompactEntry> {
        let idx = self.imdb_all.get(imdb_id)?.first();
        self.get_entry(idx)
    }

    #[inline]
    fn find_anilist_or_mal_entry(&self, anilist_id: u32, mal_id: Option<u32>) -> Option<&CompactEntry> {
        if let Some(&idx) = self.anilist.get(&anilist_id) {
            return self.get_entry(idx);
        }
        if let Some(mal) = mal_id {
            if let Some(&idx) = self.mal.get(&mal) {
                return self.get_entry(idx);
            }
        }
        None
    }

    fn find(&self, key: &AnimeKey) -> Option<AnimeMapping> {
        self.find_entry(key).map(CompactEntry::to_mapping)
    }

    fn find_all_for_imdb(&self, imdb_id: &str) -> Vec<AnimeMapping> {
        self.imdb_all
            .get(imdb_id)
            .map(|idxs| {
                idxs.as_slice().iter().filter_map(|&i| self.get_entry(i).map(CompactEntry::to_mapping)).collect()
            })
            .unwrap_or_default()
    }

    fn find_for_season(&self, imdb_id: &str, season: u32) -> Option<AnimeMapping> {
        let idxs = self.imdb_all.get(imdb_id)?.as_slice();
        let chosen = idxs
            .iter()
            .filter_map(|&i| self.get_entry(i))
            .find(|e| e.season.and_then(|s| s.tvdb) == Some(season))
            .or_else(|| {
                idxs.iter().filter_map(|&i| self.get_entry(i)).find(|e| e.season.and_then(|s| s.tmdb) == Some(season))
            })
            .or_else(|| {
                if season == 1 {
                    idxs.iter()
                        .filter_map(|&i| self.get_entry(i))
                        .find(|e| e.season.is_none())
                        .or_else(|| idxs.first().and_then(|&i| self.get_entry(i)))
                } else {
                    None
                }
            })?;
        Some(chosen.to_mapping())
    }

    fn find_for_episode(&self, imdb_id: &str, season: u32, episode: u32) -> Option<AnimeMapping> {
        let idxs = self.imdb_all.get(imdb_id)?.as_slice();
        let tvdb_matches: Vec<&CompactEntry> = idxs
            .iter()
            .filter_map(|&i| self.get_entry(i))
            .filter(|e| e.season.and_then(|s| s.tvdb) == Some(season))
            .collect();
        let (candidates, prefer_tvdb) = if !tvdb_matches.is_empty() {
            (tvdb_matches, true)
        } else {
            let tmdb_matches: Vec<&CompactEntry> = idxs
                .iter()
                .filter_map(|&i| self.get_entry(i))
                .filter(|e| e.season.and_then(|s| s.tmdb) == Some(season))
                .collect();
            if !tmdb_matches.is_empty() {
                (tmdb_matches, false)
            } else if season == 1 {
                let fallback: Vec<&CompactEntry> =
                    idxs.iter().filter_map(|&i| self.get_entry(i)).filter(|e| e.season.is_none()).collect();
                if !fallback.is_empty() {
                    (fallback, true)
                } else {
                    return idxs.first().and_then(|&i| self.get_entry(i)).map(CompactEntry::to_mapping);
                }
            } else {
                return None;
            }
        };
        let offset_of = |e: &CompactEntry| -> u32 {
            let Some(o) = e.episode_offset else { return 0 };
            (if prefer_tvdb { o.tvdb.or(o.tmdb) } else { o.tmdb.or(o.tvdb) }).unwrap_or(0)
        };
        let chosen = candidates
            .iter()
            .copied()
            .enumerate()
            .filter(|&(_, e)| offset_of(e) < episode)
            .max_by_key(|&(i, e)| (offset_of(e), std::cmp::Reverse(i)))
            .map(|(_, e)| e)
            .or_else(|| candidates.iter().copied().min_by_key(|e| offset_of(e)))?;
        Some(chosen.to_mapping())
    }

    fn find_all_for_tmdb(&self, ty: &str, tmdb_id: u32) -> Vec<AnimeMapping> {
        let map = if ty == "movie" { &self.tmdb_movie_all } else { &self.tmdb_tv_all };
        map.get(&tmdb_id)
            .map(|idxs| {
                idxs.as_slice().iter().filter_map(|&i| self.get_entry(i).map(CompactEntry::to_mapping)).collect()
            })
            .unwrap_or_default()
    }

    #[inline]
    fn is_anime_imdb(&self, imdb_id: &str) -> bool {
        self.imdb_all.contains_key(imdb_id)
    }

    #[inline]
    fn is_anime_tmdb(&self, ty: &str, tmdb_id: u32) -> bool {
        let map = if ty == "movie" { &self.tmdb_movie_all } else { &self.tmdb_tv_all };
        map.contains_key(&tmdb_id)
    }
}

/// Scoped read-only handle into the loaded Fribb index for batched zero-lock-churn lookups.
#[derive(Clone, Copy)]
pub struct AnimeIndexRef<'a>(&'a Index);

impl<'a> AnimeIndexRef<'a> {
    #[inline]
    pub fn find(&self, key: &AnimeKey) -> Option<AnimeMapping> {
        self.0.find(key)
    }

    #[inline]
    pub fn find_imdb(&self, imdb_id: &str) -> Option<AnimeMapping> {
        self.0.find_imdb_entry(imdb_id).map(CompactEntry::to_mapping)
    }

    #[inline]
    pub fn find_anilist_or_mal(&self, anilist_id: u32, mal_id: Option<u32>) -> Option<AnimeMapping> {
        self.0.find_anilist_or_mal_entry(anilist_id, mal_id).map(CompactEntry::to_mapping)
    }

    /// Zero-allocation lookup of card mapping fields by AniList id (with MAL fallback).
    #[inline]
    pub fn card_mapping(&self, anilist_id: u32, mal_id: Option<u32>) -> Option<CardMapping<'a>> {
        self.0.find_anilist_or_mal_entry(anilist_id, mal_id).map(CompactEntry::to_card_mapping)
    }

    #[inline]
    pub fn is_anime_imdb(&self, imdb_id: &str) -> bool {
        self.0.is_anime_imdb(imdb_id)
    }

    #[inline]
    pub fn is_anime_tmdb(&self, ty: &str, tmdb_id: u32) -> bool {
        self.0.is_anime_tmdb(ty, tmdb_id)
    }

    #[inline]
    pub fn find_for_episode(&self, imdb_id: &str, season: u32, episode: u32) -> Option<AnimeMapping> {
        self.0.find_for_episode(imdb_id, season, episode)
    }
}

/// Which of the entries sharing an IMDb id stands for the show: TV/ONA series before
/// specials/movies, then the earliest TVDB season, then the oldest AniList id.
#[inline]
fn rank(m: &CompactEntry) -> (bool, u32, u32) {
    let season = m.season.and_then(|s| s.tvdb.or(s.tmdb)).unwrap_or(1);
    (!m.ty.is_series(), season, m.anilist_id.unwrap_or(u32::MAX))
}

#[derive(Default, Clone, Serialize, Deserialize)]
struct HttpMeta {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    etag: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    last_modified: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    fetched_epoch_secs: Option<u64>,
}

enum DownloadOutcome {
    Updated { index: Arc<Index>, meta: HttpMeta },
    NotModified,
    Failed,
}

#[derive(Default)]
struct State {
    index: Option<Arc<Index>>,
    /// When the file in use was downloaded or revalidated.
    fetched: Option<SystemTime>,
    tried: Option<SystemTime>,
    meta: HttpMeta,
}

struct Inner {
    path: PathBuf,
    url: String,
    http: reqwest::Client,
    state: StdRwLock<State>,
    /// Serializes cold-start disk load and network refreshes without holding `state.write()`.
    refresh_lock: Mutex<()>,
    /// Deduplicates background stale-while-revalidate tasks.
    refreshing: AtomicBool,
}

pub struct AnimeLists {
    inner: Arc<Inner>,
}

impl AnimeLists {
    /// Keeps its file in `cache_dir` (the app's cache folder).
    pub fn new(cache_dir: PathBuf) -> Self {
        Self::with_url(cache_dir, URL)
    }

    /// Reuses an existing shared HTTP connection pool.
    pub fn with_client(cache_dir: PathBuf, http: reqwest::Client) -> Self {
        Self::build(cache_dir, URL, http)
    }

    fn with_url(cache_dir: PathBuf, url: &str) -> Self {
        let http = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(5))
            .timeout(DOWNLOAD_TIMEOUT)
            .http2_adaptive_window(true)
            .pool_idle_timeout(Duration::from_secs(90))
            .redirect(reqwest::redirect::Policy::limited(5))
            .user_agent(concat!("polarity/", env!("CARGO_PKG_VERSION")))
            .build()
            .unwrap_or_default();
        Self::build(cache_dir, url, http)
    }

    fn build(cache_dir: PathBuf, url: &str, http: reqwest::Client) -> Self {
        Self {
            inner: Arc::new(Inner {
                path: cache_dir.join(FILE),
                url: url.into(),
                http,
                state: StdRwLock::new(State::default()),
                refresh_lock: Mutex::new(()),
                refreshing: AtomicBool::new(false),
            }),
        }
    }

    pub fn path(&self) -> &PathBuf {
        &self.inner.path
    }

    pub async fn find(&self, key: &AnimeKey) -> Option<AnimeMapping> {
        self.with_lookup(|idx| idx?.find(key)).await
    }

    /// Zero-key-allocation lookup by IMDb id (`"tt..."`).
    pub async fn find_imdb(&self, imdb_id: &str) -> Option<AnimeMapping> {
        self.with_lookup(|idx| idx?.find_imdb(imdb_id)).await
    }

    /// Runs `f` with a shared read view of the loaded index (single `RwLock` acquisition for batch callers).
    /// When the index is already loaded in memory but stale (≥ 7 days), serves the stale index immediately
    /// and triggers a single background refresh (stale-while-revalidate) so callers never stall on GitHub I/O.
    pub async fn with_lookup<T>(&self, f: impl FnOnce(Option<AnimeIndexRef<'_>>) -> T) -> T {
        let now = SystemTime::now();
        // Fast synchronous path: borrow directly under `std::sync::RwLock::read` with zero `Arc` refcount churn!
        {
            let state = self.inner.state.read().unwrap_or_else(|e| e.into_inner());
            if let Some(idx) = state.index.as_deref() {
                if Inner::is_stale_and_retryable(&state, now) {
                    self.inner.spawn_background_refresh(now);
                }
                return f(Some(AnimeIndexRef(idx)));
            }
            if state.tried.is_some_and(|t| age(now, t) < RETRY) {
                return f(None);
            }
        }
        let idx = self.cold_load_swr(now).await;
        f(idx.as_deref().map(AnimeIndexRef))
    }

    /// Runs `f` against the locally cached index (in RAM or loaded from disk) without ever
    /// triggering a blocking network download. Returns `f(None)` immediately when no cached
    /// file exists on disk yet.
    pub async fn with_local_lookup<T>(&self, f: impl FnOnce(Option<AnimeIndexRef<'_>>) -> T) -> T {
        let now = SystemTime::now();
        {
            let state = self.inner.state.read().unwrap_or_else(|e| e.into_inner());
            if let Some(idx) = state.index.as_deref() {
                if Inner::is_stale_and_retryable(&state, now) {
                    self.inner.spawn_background_refresh(now);
                }
                return f(Some(AnimeIndexRef(idx)));
            }
        }
        if !self.inner.path.exists() {
            return f(None);
        }
        let idx = self.cold_load_disk_only(now).await;
        f(idx.as_deref().map(AnimeIndexRef))
    }

    /// Ensures the local index is loaded/downloaded so subsequent lookups are instant.
    pub async fn warm(&self) {
        self.with_lookup(|_| ()).await;
    }

    /// All entries (seasons, cours, movies) sharing an IMDb id, sorted by rank (TV seasons in order first).
    pub async fn find_all_for_imdb(&self, imdb_id: &str) -> Vec<AnimeMapping> {
        self.with_lookup(|idx| idx.map(|i| i.0.find_all_for_imdb(imdb_id)).unwrap_or_default()).await
    }

    /// All entries sharing a TMDB id (`"series"` or `"movie"`).
    pub async fn find_all_for_tmdb(&self, ty: &str, tmdb_id: u32) -> Vec<AnimeMapping> {
        self.with_lookup(|idx| idx.map(|i| i.0.find_all_for_tmdb(ty, tmdb_id)).unwrap_or_default()).await
    }

    /// Whether an IMDb id is known as an anime in the local index.
    pub async fn is_anime_imdb(&self, imdb_id: &str) -> bool {
        self.with_lookup(|idx| idx.is_some_and(|i| i.is_anime_imdb(imdb_id))).await
    }

    /// Best mapping for a specific TVDB/TMDB season of an IMDb show (for fillers, AniSkip, MAL/AniList sync).
    pub async fn find_for_season(&self, imdb_id: &str, season: u32) -> Option<AnimeMapping> {
        self.with_lookup(|idx| idx?.0.find_for_season(imdb_id, season)).await
    }

    /// Best mapping for a specific `(season, episode)` of an IMDb show, respecting `episode_offset`
    /// for split-cour seasons sharing one IMDb/TVDB season number.
    pub async fn find_for_episode(&self, imdb_id: &str, season: u32, episode: u32) -> Option<AnimeMapping> {
        self.with_lookup(|idx| idx?.0.find_for_episode(imdb_id, season, episode)).await
    }

    /// Deterministic lookup at `now` (awaits any due refresh, without holding `state.write()` across I/O).
    #[cfg_attr(not(test), allow(dead_code))]
    async fn find_at(&self, key: &AnimeKey, now: SystemTime) -> Option<AnimeMapping> {
        let idx = self.get_index_sync(now).await;
        idx.as_deref()?.find(key)
    }

    /// Forgets the list and deletes the file; it is downloaded again when next needed.
    pub async fn clear(&self) {
        let _guard = self.inner.refresh_lock.lock().await;
        {
            let mut state = self.inner.state.write().unwrap_or_else(|e| e.into_inner());
            *state = State::default();
        }
        let _ = tokio::fs::remove_file(&self.inner.path).await;
        let _ = tokio::fs::remove_file(meta_path(&self.inner.path)).await;
    }

    /// Size of the cache file in bytes (0 when there is none).
    pub async fn size(&self) -> u64 {
        tokio::fs::metadata(&self.inner.path).await.map_or(0, |m| m.len())
    }

    /// Cold-start load path (serialized via `refresh_lock`, never holding `state.write()` across I/O).
    async fn cold_load_swr(&self, now: SystemTime) -> Option<Arc<Index>> {
        let _guard = self.inner.refresh_lock.lock().await;
        {
            let state = self.inner.state.read().unwrap_or_else(|e| e.into_inner());
            if let Some(idx) = state.index.clone() {
                if Inner::is_stale_and_retryable(&state, now) {
                    self.inner.spawn_background_refresh(now);
                }
                return Some(idx);
            }
            // Prevent offline thundering herd: if another cold-start waiter already attempted
            // and failed within `RETRY`, return immediately without re-trying disk + network.
            if state.tried.is_some_and(|t| age(now, t) < RETRY) {
                return None;
            }
        }
        // Try loading from disk first; if present (even if stale), publish immediately and refresh in background!
        if let Some((index, fetched, meta)) = self.inner.load_from_disk().await {
            let stale = fetched.is_none_or(|t| age(now, t) >= TTL);
            {
                let mut state = self.inner.state.write().unwrap_or_else(|e| e.into_inner());
                state.index = Some(index.clone());
                state.fetched = fetched;
                state.meta = meta;
            }
            if stale {
                self.inner.spawn_background_refresh(now);
            }
            return Some(index);
        }
        // Nothing on disk: must download synchronously for the first time (outside `state.write()`).
        self.inner.run_download_under_lock(now).await;
        self.inner.state.read().unwrap_or_else(|e| e.into_inner()).index.clone()
    }

    /// Cold-start disk-only load path: never performs a blocking network download.
    async fn cold_load_disk_only(&self, now: SystemTime) -> Option<Arc<Index>> {
        let _guard = self.inner.refresh_lock.lock().await;
        {
            let state = self.inner.state.read().unwrap_or_else(|e| e.into_inner());
            if let Some(idx) = state.index.clone() {
                if Inner::is_stale_and_retryable(&state, now) {
                    self.inner.spawn_background_refresh(now);
                }
                return Some(idx);
            }
        }
        let (index, fetched, meta) = self.inner.load_from_disk().await?;
        let stale = fetched.is_none_or(|t| age(now, t) >= TTL);
        {
            let mut state = self.inner.state.write().unwrap_or_else(|e| e.into_inner());
            state.index = Some(index.clone());
            state.fetched = fetched;
            state.meta = meta;
        }
        if stale {
            self.inner.spawn_background_refresh(now);
        }
        Some(index)
    }

    /// Test helper for SWR verification at arbitrary `now`.
    #[cfg(test)]
    async fn get_index_swr(&self, now: SystemTime) -> Option<Arc<Index>> {
        {
            let state = self.inner.state.read().unwrap_or_else(|e| e.into_inner());
            if let Some(idx) = state.index.clone() {
                if Inner::is_stale_and_retryable(&state, now) {
                    self.inner.spawn_background_refresh(now);
                }
                return Some(idx);
            }
        }
        self.cold_load_swr(now).await
    }

    /// Synchronous refresh variant used by deterministic tests (`find_at`): still never holds `state.write()`
    /// across disk/network/parse I/O so concurrent readers are never blocked.
    #[cfg_attr(not(test), allow(dead_code))]
    async fn get_index_sync(&self, now: SystemTime) -> Option<Arc<Index>> {
        {
            let state = self.inner.state.read().unwrap_or_else(|e| e.into_inner());
            if state.index.is_some() && !Inner::is_stale_and_retryable(&state, now) {
                return state.index.clone();
            }
        }
        let _guard = self.inner.refresh_lock.lock().await;
        let need_disk = self.inner.state.read().unwrap_or_else(|e| e.into_inner()).index.is_none();
        if need_disk {
            if let Some((index, fetched, meta)) = self.inner.load_from_disk().await {
                let mut state = self.inner.state.write().unwrap_or_else(|e| e.into_inner());
                state.index = Some(index);
                state.fetched = fetched;
                state.meta = meta;
            }
        }
        let should_download = {
            let state = self.inner.state.read().unwrap_or_else(|e| e.into_inner());
            Inner::is_stale_and_retryable(&state, now)
        };
        if should_download {
            self.inner.run_download_under_lock(now).await;
        }
        self.inner.state.read().unwrap_or_else(|e| e.into_inner()).index.clone()
    }
}

impl Inner {
    #[inline]
    fn is_stale_and_retryable(state: &State, now: SystemTime) -> bool {
        state.fetched.is_none_or(|t| age(now, t) >= TTL) && state.tried.is_none_or(|t| age(now, t) >= RETRY)
    }

    fn spawn_background_refresh(self: &Arc<Self>, now: SystemTime) {
        if self.refreshing.compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire).is_err() {
            return;
        }
        let inner = Arc::clone(self);
        tokio::spawn(async move {
            let _reset = ResetBool(&inner.refreshing);
            let _guard = inner.refresh_lock.lock().await;
            let should_download = {
                let state = inner.state.read().unwrap_or_else(|e| e.into_inner());
                Inner::is_stale_and_retryable(&state, now)
            };
            if should_download {
                inner.run_download_under_lock(now).await;
            }
        });
    }

    /// Performs a conditional download + parse outside `state.write()`, swapping state under a microsecond write lock.
    /// Caller must hold `self.refresh_lock`.
    async fn run_download_under_lock(&self, now: SystemTime) {
        let (etag, last_modified, has_index) = {
            let mut state = self.state.write().unwrap_or_else(|e| e.into_inner());
            state.tried = Some(now);
            (state.meta.etag.clone(), state.meta.last_modified.clone(), state.index.is_some())
        };
        let cond_etag = has_index.then_some(etag).flatten();
        let cond_lm = has_index.then_some(last_modified).flatten();

        match self.download(cond_etag.as_deref(), cond_lm.as_deref(), now).await {
            DownloadOutcome::Updated { index, meta } => {
                let mut state = self.state.write().unwrap_or_else(|e| e.into_inner());
                state.index = Some(index);
                state.fetched = Some(now);
                state.tried = Some(now);
                state.meta = meta;
            }
            DownloadOutcome::NotModified => {
                let updated_meta = {
                    let mut state = self.state.write().unwrap_or_else(|e| e.into_inner());
                    state.fetched = Some(now);
                    state.tried = Some(now);
                    state.meta.fetched_epoch_secs = epoch_secs(now);
                    state.meta.clone()
                };
                self.write_http_meta(&updated_meta).await;
            }
            DownloadOutcome::Failed => {}
        }
    }

    /// Reads and parses the kept file + optional sidecar HTTP metadata in ONE `spawn_blocking` call
    /// (eliminating chunked `tokio::fs` thread-pool hops), bounded to [`MAX_ANIME_LIST_BYTES`].
    async fn load_from_disk(&self) -> Option<(Arc<Index>, Option<SystemTime>, HttpMeta)> {
        let path = self.path.clone();
        tokio::task::spawn_blocking(move || {
            let modified = std::fs::metadata(&path).ok().and_then(|m| m.modified().ok());
            let bytes = crate::read_file_capped(&path, MAX_ANIME_LIST_BYTES)?;
            let index = Index::parse(&bytes)?;
            let http_meta = crate::read_file_capped(&meta_path(&path), MAX_HTTP_META_BYTES)
                .and_then(|b| serde_json::from_slice::<HttpMeta>(&b).ok())
                .unwrap_or_default();
            let meta_fetched = http_meta.fetched_epoch_secs.map(|s| UNIX_EPOCH + Duration::from_secs(s));
            let fetched = match (meta_fetched, modified) {
                (Some(a), Some(b)) => Some(a.max(b)),
                (a, b) => a.or(b),
            };
            Some((Arc::new(index), fetched, http_meta))
        })
        .await
        .ok()?
    }

    async fn write_http_meta(&self, meta: &HttpMeta) {
        if let Ok(meta_bytes) = serde_json::to_vec(meta) {
            let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
            let mpath = meta_path(&self.path);
            let mtmp = mpath.with_extension(format!("meta.tmp.{}.{seq}", std::process::id()));
            if tokio::fs::write(&mtmp, &meta_bytes).await.is_err() || tokio::fs::rename(&mtmp, &mpath).await.is_err() {
                let _ = tokio::fs::remove_file(&mtmp).await;
            }
        }
    }

    /// Downloads the list (sending `If-None-Match` / `If-Modified-Since` when cached) and, if it parses,
    /// atomically replaces the file without an extra 6 MB `.to_vec()` copy.
    async fn download(&self, etag: Option<&str>, last_modified: Option<&str>, now: SystemTime) -> DownloadOutcome {
        let mut req = self.http.get(&self.url).timeout(DOWNLOAD_TIMEOUT);
        if let Some(tag) = etag {
            req = req.header("If-None-Match", tag);
        }
        if let Some(lm) = last_modified {
            req = req.header("If-Modified-Since", lm);
        }
        let Ok(res) = req.send().await else { return DownloadOutcome::Failed };
        if res.status().as_u16() == 304 {
            return DownloadOutcome::NotModified;
        }
        let Ok(res) = res.error_for_status() else { return DownloadOutcome::Failed };
        let meta = HttpMeta {
            etag: res.headers().get("etag").and_then(|v| v.to_str().ok()).map(str::to_owned),
            last_modified: res.headers().get("last-modified").and_then(|v| v.to_str().ok()).map(str::to_owned),
            fetched_epoch_secs: epoch_secs(now),
        };
        let Ok(bytes) = crate::read_response_capped(res, MAX_ANIME_LIST_BYTES).await else {
            return DownloadOutcome::Failed;
        };
        let Some((index, bytes)) = parse_keep(bytes).await else { return DownloadOutcome::Failed };
        if let Some(dir) = self.path.parent() {
            let _ = tokio::fs::create_dir_all(dir).await;
        }
        let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let tmp = self.path.with_extension(format!("json.tmp.{}.{seq}", std::process::id()));
        if tokio::fs::write(&tmp, &bytes).await.is_err() || tokio::fs::rename(&tmp, &self.path).await.is_err() {
            let _ = tokio::fs::remove_file(&tmp).await;
        }
        self.write_http_meta(&meta).await;
        DownloadOutcome::Updated { index: Arc::new(index), meta }
    }
}

struct ResetBool<'a>(&'a AtomicBool);
impl Drop for ResetBool<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

fn meta_path(path: &std::path::Path) -> PathBuf {
    path.with_extension(META_EXT)
}

fn epoch_secs(t: SystemTime) -> Option<u64> {
    t.duration_since(UNIX_EPOCH).ok().map(|d| d.as_secs())
}

fn age(now: SystemTime, then: SystemTime) -> Duration {
    now.duration_since(then).unwrap_or_default()
}

const MAX_ANIME_LIST_BYTES: usize = 32 << 20;
const MAX_HTTP_META_BYTES: usize = 64 << 10;

/// Parses `bytes` directly without copying into a `Vec<u8>` and returns the buffer for disk persistence.
async fn parse_keep<B: AsRef<[u8]> + Send + 'static>(bytes: B) -> Option<(Index, B)> {
    tokio::task::spawn_blocking(move || Index::parse(bytes.as_ref()).map(|i| (i, bytes))).await.ok()?
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    use super::*;
    use crate::test_support::{serve, temp_dir};

    const LIST: &str = r#"[
        {"type":"TV","anidb_id":69,"anilist_id":21,"imdb_id":["tt0000102"],"kitsu_id":12,"mal_id":21,"themoviedb_id":{"tv":37854},"tvdb_id":81797},
        {"type":"TV","anilist_id":21087,"mal_id":31240,"imdb_id":["tt0000109"],"themoviedb_id":{"tv":65844},"tvdb_id":305089,"season":{"tvdb":2,"tmdb":2},"episode_offset":{"tvdb":12}},
        {"type":"TV","anilist_id":20623,"mal_id":28171,"imdb_id":["tt0000109"],"themoviedb_id":{"tv":65844},"tvdb_id":305089,"season":{"tvdb":1,"tmdb":1}},
        {"type":"MOVIE","anilist_id":1,"imdb_id":["tt0000109"],"themoviedb_id":{"movie":9}},
        {"type":"TV","anilist_id":"not a number"},
        {"type":"ONA","kitsu_id":46000,"mal_id":50000}
    ]"#;

    async fn serve_list(body: &'static str) -> (String, std::sync::Arc<std::sync::atomic::AtomicUsize>) {
        let (base, hits) = serve(move |_| (if body.is_empty() { 500 } else { 200 }, body.to_owned())).await;
        (format!("{base}/list.json"), hits)
    }

    #[test]
    fn lookups_by_every_id() {
        let index = Index::parse(LIST.as_bytes()).unwrap();
        assert_eq!(index.entries.len(), 5, "the malformed entry is skipped");
        let one_piece = index.find(&AnimeKey::Anilist(21)).unwrap();
        assert_eq!(
            (one_piece.imdb_id.as_deref(), one_piece.themoviedb_id, one_piece.thetvdb_id, one_piece.kitsu_id),
            (Some("tt0000102"), Some(37854), Some(81797), Some(12))
        );
        assert_eq!(index.find(&AnimeKey::Mal(21)), Some(one_piece.clone()));
        assert_eq!(index.find(&AnimeKey::Kitsu(12)), Some(one_piece));
        assert_eq!(index.find(&AnimeKey::Kitsu(46000)).unwrap().mal_id, Some(50000));
        assert_eq!(index.find(&AnimeKey::Anilist(999)), None);
        assert_eq!(index.find(&AnimeKey::Imdb("tt0000109".into())).unwrap().anilist_id, Some(20623));
        assert_eq!(index.find(&AnimeKey::Anilist(1)).unwrap().themoviedb_id, Some(9));
        assert!(Index::parse(b"{}").is_none() && Index::parse(b"[]").is_none());

        // 1-to-many franchise lookups return all seasons in rank order (TV seasons first).
        let group = index.find_all_for_imdb("tt0000109");
        assert_eq!(group.iter().map(|m| m.anilist_id).collect::<Vec<_>>(), vec![Some(20623), Some(21087), Some(1)]);
        assert!(index.is_anime_imdb("tt0000109") && !index.is_anime_imdb("tt9999999"));
        assert_eq!(index.find_all_for_tmdb("series", 65844).len(), 2);
        assert_eq!(index.find_all_for_tmdb("movie", 9).len(), 1);
        assert_eq!(index.find_for_season("tt0000109", 2).unwrap().anilist_id, Some(21087));
        assert_eq!(index.find_for_season("tt0000109", 99), None);
    }

    #[test]
    fn c4_tvdb_season_preference_split_cour_episode_offset_and_ona_rank() {
        let json = r#"[
            {"type":"TV","anilist_id":1001,"mal_id":101,"imdb_id":["tt0000900"],"season":{"tvdb":1,"tmdb":1}},
            {"type":"TV","anilist_id":1015,"mal_id":115,"imdb_id":["tt0000900"],"season":{"tvdb":15,"tmdb":1}},
            {"type":"TV","anilist_id":2001,"mal_id":201,"imdb_id":["tt0000901"],"season":{"tvdb":3,"tmdb":3},"episode_offset":{"tvdb":0}},
            {"type":"TV","anilist_id":2002,"mal_id":202,"imdb_id":["tt0000901"],"season":{"tvdb":3,"tmdb":3},"episode_offset":{"tvdb":12}},
            {"type":"ONA","anilist_id":3001,"mal_id":301,"imdb_id":["tt0000902"],"season":{"tvdb":1,"tmdb":1}},
            {"type":"OVA","anilist_id":3002,"mal_id":302,"imdb_id":["tt0000902"],"season":{"tvdb":1,"tmdb":1}}
        ]"#;
        let idx = Index::parse(json.as_bytes()).unwrap();
        // TVDB season 15 matches even when TMDB season is 1.
        assert_eq!(idx.find_for_season("tt0000900", 15).unwrap().anilist_id, Some(1015));
        // Missing season > 1 returns None instead of silently returning Season 1.
        assert_eq!(idx.find_for_season("tt0000900", 9), None);
        // Split-cour disambiguation via episode_offset.
        assert_eq!(idx.find_for_episode("tt0000901", 3, 5).unwrap().anilist_id, Some(2001));
        assert_eq!(idx.find_for_episode("tt0000901", 3, 12).unwrap().anilist_id, Some(2001));
        assert_eq!(idx.find_for_episode("tt0000901", 3, 13).unwrap().anilist_id, Some(2002));
        assert_eq!(idx.find_for_episode("tt0000901", 3, 17).unwrap().anilist_id, Some(2002));
        // ONA main series is not demoted behind OVA.
        assert_eq!(idx.find(&AnimeKey::Imdb("tt0000902".into())).unwrap().anilist_id, Some(3001));
        // Equal episode_offset ties in find_for_episode must pick the highest-ranked (earliest) entry, not OVA/Special.
        assert_eq!(idx.find_for_episode("tt0000902", 1, 5).unwrap().anilist_id, Some(3001));
    }

    const LIVE: &str = r#"[
        {"type":"MOVIE","anidb_id":9001,"anilist_id":90001,"imdb_id":["tt0000201"],"kitsu_id":9101,"mal_id":90101,"themoviedb_id":{"movie":[900201]}},
        {"type":"MOVIE","anilist_id":90002,"imdb_id":["tt0000202","tt0000203"],"themoviedb_id":{"movie":[900202,900203]}},
        {"type":"TV","anidb_id":9003,"anilist_id":90003,"imdb_id":["tt0000204"],"themoviedb_id":{"tv":900204},"tvdb_id":900304,"season":{"tvdb":1,"tmdb":1},"episode_offset":{"tvdb":0,"tmdb":0}},
        {"type":"SPECIAL","anilist_id":90004,"themoviedb_id":{"movie":[]}}
    ]"#;

    #[test]
    fn films_with_a_list_of_tmdb_ids() {
        let index = Index::parse(LIVE.as_bytes()).unwrap();
        assert_eq!(index.skipped, 0);
        let film = index.find(&AnimeKey::Anilist(90001)).unwrap();
        assert_eq!((film.imdb_id.as_deref(), film.themoviedb_id), (Some("tt0000201"), Some(900201)));
        assert_eq!(index.find(&AnimeKey::Imdb("tt0000201".into())), Some(film));
        assert_eq!(index.find(&AnimeKey::Anilist(90002)).unwrap().themoviedb_id, Some(900202));
        assert_eq!(index.find(&AnimeKey::Anilist(90003)).unwrap().themoviedb_id, Some(900204));
        assert_eq!(index.find(&AnimeKey::Anilist(90004)).unwrap().themoviedb_id, None);
        assert_eq!(Index::parse(LIST.as_bytes()).unwrap().skipped, 1);
    }

    #[test]
    fn named_like_anizip() {
        let index = Index::parse(LIST.as_bytes()).unwrap();
        assert_eq!(
            serde_json::to_string(&index.find(&AnimeKey::Anilist(21087)).unwrap()).unwrap(),
            r#"{"type":"TV","anilist_id":21087,"mal_id":31240,"imdb_id":"tt0000109","themoviedb_id":65844,"thetvdb_id":305089,"season":{"tvdb":2,"tmdb":2},"episode_offset":{"tvdb":12}}"#
        );
    }

    #[tokio::test]
    async fn downloaded_once_then_weekly() {
        let (url, hits) = serve_list(LIST).await;
        let d = temp_dir("lists-weekly");
        let lists = AnimeLists::with_url(d.clone(), &url);
        let t0 = SystemTime::now();
        assert!(lists.find_at(&AnimeKey::Anilist(21), t0).await.is_some());
        assert!(lists.find_at(&AnimeKey::Mal(28171), t0 + Duration::from_secs(60)).await.is_some());
        assert_eq!(hits.load(Ordering::SeqCst), 1);
        assert!(lists.size().await > 0);

        let again = AnimeLists::with_url(d.clone(), &url);
        assert!(again.find_at(&AnimeKey::Anilist(21), t0 + Duration::from_secs(60)).await.is_some());
        assert_eq!(hits.load(Ordering::SeqCst), 1);
        again.find_at(&AnimeKey::Anilist(21), t0 + TTL + Duration::from_secs(60)).await;
        assert_eq!(hits.load(Ordering::SeqCst), 2);
        again.clear().await;
        assert_eq!(again.size().await, 0);
        let _ = std::fs::remove_dir_all(d);
    }

    #[tokio::test]
    async fn old_file_kept_when_download_fails() {
        let (good, _) = serve_list(LIST).await;
        let d = temp_dir("lists-stale");
        let t0 = SystemTime::now();
        AnimeLists::with_url(d.clone(), &good).find_at(&AnimeKey::Anilist(21), t0).await;

        let (bad, hits) = serve_list("").await;
        let lists = AnimeLists::with_url(d.clone(), &bad);
        let later = t0 + TTL + Duration::from_secs(60);
        assert!(lists.find_at(&AnimeKey::Anilist(21), later).await.is_some());
        assert!(lists.find_at(&AnimeKey::Anilist(21), later + Duration::from_secs(60)).await.is_some());
        assert_eq!(hits.load(Ordering::SeqCst), 1);
        lists.find_at(&AnimeKey::Anilist(21), later + RETRY).await;
        assert_eq!(hits.load(Ordering::SeqCst), 2);
        assert!(AnimeLists::with_url(d.clone(), &bad).find_at(&AnimeKey::Mal(21), t0).await.is_some());
        let _ = std::fs::remove_dir_all(d);
    }

    #[tokio::test]
    async fn stale_while_revalidate_does_not_block_readers_and_uses_etag() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/list.json", listener.local_addr().unwrap());
        let hits = Arc::new(AtomicUsize::new(0));
        let got_if_none_match = Arc::new(AtomicUsize::new(0));
        let c_hits = hits.clone();
        let c_etag = got_if_none_match.clone();
        tokio::spawn(async move {
            while let Ok((mut sock, _)) = listener.accept().await {
                let n = c_hits.fetch_add(1, Ordering::SeqCst);
                let mut buf = vec![0; 4096];
                let r = sock.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..r]).to_ascii_lowercase();
                if n > 0 {
                    // Simulate slow upstream on refresh to prove SWR returns immediately.
                    tokio::time::sleep(Duration::from_millis(250)).await;
                }
                let res = if req.contains("if-none-match: \"v1\"") {
                    c_etag.fetch_add(1, Ordering::SeqCst);
                    "HTTP/1.1 304 Not Modified\r\ncontent-length: 0\r\nconnection: close\r\n\r\n".to_string()
                } else {
                    format!(
                        "HTTP/1.1 200 OK\r\netag: \"v1\"\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{LIST}",
                        LIST.len()
                    )
                };
                let _ = sock.write_all(res.as_bytes()).await;
            }
        });

        let d = temp_dir("lists-swr");
        let lists = AnimeLists::with_url(d.clone(), &url);
        let t0 = SystemTime::now();
        assert!(lists.find_at(&AnimeKey::Anilist(21), t0).await.is_some());
        assert_eq!(hits.load(Ordering::SeqCst), 1);

        // Stale-while-revalidate must return immediately (< 100ms despite 250ms server delay).
        let start = std::time::Instant::now();
        let stale_hit = lists.get_index_swr(t0 + TTL + Duration::from_secs(60)).await;
        assert!(stale_hit.is_some());
        assert!(start.elapsed() < Duration::from_millis(120), "SWR blocked reader: {:?}", start.elapsed());

        // Wait for background refresh (including sidecar meta persistence) to complete and verify ETag 304.
        let deadline = std::time::Instant::now() + Duration::from_secs(3);
        while lists.inner.refreshing.load(Ordering::Acquire) && std::time::Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert!(!lists.inner.refreshing.load(Ordering::Acquire), "background SWR refresh did not finish in time");
        assert_eq!(hits.load(Ordering::SeqCst), 2);
        assert_eq!(got_if_none_match.load(Ordering::SeqCst), 1);

        // Fresh AnimeLists instance after a 304 restart must NOT re-hit the network because
        // fetched_epoch_secs was persisted to the sidecar meta file on 304.
        let restarted = AnimeLists::with_url(d.clone(), &url);
        let t_after = t0 + TTL + Duration::from_secs(120);
        assert!(restarted.find_at(&AnimeKey::Anilist(21), t_after).await.is_some());
        assert_eq!(hits.load(Ordering::SeqCst), 2, "304 timestamp must persist across restarts");
        let _ = std::fs::remove_dir_all(d);
    }

    #[tokio::test]
    async fn nothing_without_file_or_network() {
        let (bad, hits) = serve_list("").await;
        let dir_path = temp_dir("lists-none");
        let lists = Arc::new(AnimeLists::with_url(dir_path.clone(), &bad));
        // Concurrent cold-start callers while offline must coalesce into ONE attempt (no thundering herd).
        let (a, b, c, d) = tokio::join!(
            lists.find(&AnimeKey::Anilist(21)),
            lists.find(&AnimeKey::Anilist(22)),
            lists.find(&AnimeKey::Anilist(23)),
            lists.find(&AnimeKey::Anilist(24)),
        );
        assert!(a.is_none() && b.is_none() && c.is_none() && d.is_none());
        assert_eq!(hits.load(Ordering::SeqCst), 1);
        let _ = std::fs::remove_dir_all(dir_path);
    }

    #[tokio::test]
    #[ignore]
    async fn bench_20k_cold_parse_and_warm_lookups() {
        use std::hint::black_box;
        use std::time::Instant;

        let mut s = String::with_capacity(4 * 1024 * 1024);
        s.push('[');
        for i in 0..20_000u32 {
            if i > 0 {
                s.push(',');
            }
            let ty = match i % 5 {
                0 => "MOVIE",
                1 => "OVA",
                _ => "TV",
            };
            let anilist = 10_000 + i;
            let mal = 20_000 + i;
            let kitsu = 30_000 + i;
            let imdb_group = i / 3;
            let season = (i % 3) + 1;
            if ty == "MOVIE" {
                s.push_str(&format!(
                    r#"{{"type":"MOVIE","anidb_id":{},"anilist_id":{anilist},"imdb_id":["tt{:07}"],"kitsu_id":{kitsu},"mal_id":{mal},"themoviedb_id":{{"movie":[{}]}}}}"#,
                    5000 + i,
                    500_000 + imdb_group,
                    800_000 + i
                ));
            } else {
                s.push_str(&format!(
                    r#"{{"type":"{ty}","anidb_id":{},"anilist_id":{anilist},"imdb_id":["tt{:07}"],"kitsu_id":{kitsu},"mal_id":{mal},"themoviedb_id":{{"tv":{}}},"tvdb_id":{},"season":{{"tvdb":{season},"tmdb":{season}}},"episode_offset":{{"tvdb":{}}}}}"#,
                    5000 + i,
                    500_000 + imdb_group,
                    700_000 + imdb_group,
                    900_000 + imdb_group,
                    (season - 1) * 12
                ));
            }
        }
        s.push(']');
        let bytes = s.into_bytes();
        let d = temp_dir("bench20k");
        std::fs::create_dir_all(&d).unwrap();
        let probe = AnimeLists::new(d.clone());
        std::fs::write(probe.path(), &bytes).unwrap();

        let mut cold_us = Vec::new();
        for iter in 0..14 {
            let lists = AnimeLists::new(d.clone());
            let t0 = Instant::now();
            let hit = lists.find(&AnimeKey::Anilist(15_000)).await;
            let dt = t0.elapsed().as_secs_f64() * 1e6;
            assert!(hit.is_some());
            if iter >= 2 {
                cold_us.push(dt);
            }
        }
        cold_us.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let cold_p50 = cold_us[cold_us.len() / 2];

        let warm = AnimeLists::new(d.clone());
        assert!(warm.find(&AnimeKey::Anilist(10_000)).await.is_some());
        let mut warm_us = Vec::new();
        for iter in 0..45 {
            let t0 = Instant::now();
            let mut found = 0usize;
            for j in 0..250usize {
                if warm.find(&AnimeKey::Anilist((10_000 + j * 17) as u32)).await.is_some() {
                    found += 1;
                }
                let imdb = format!("tt{:07}", 500_000 + (j * 13) % 6000);
                found += warm.find_all_for_imdb(&imdb).await.len();
                if warm.find_for_season(&imdb, ((j % 3) + 1) as u32).await.is_some() {
                    found += 1;
                }
                if warm.is_anime_imdb(&imdb).await {
                    found += 1;
                }
            }
            let dt = t0.elapsed().as_secs_f64() * 1e6;
            black_box(found);
            if iter >= 5 {
                warm_us.push(dt);
            }
        }
        warm_us.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let warm_p50 = warm_us[warm_us.len() / 2];

        let titles: Vec<Vec<Option<String>>> = (1..=20)
            .map(|s| {
                vec![
                    Some(format!("Chronicle of the Harbor Season {s}: Arc {s}")),
                    Some(format!("Harbor Chronicle Part {s}")),
                ]
            })
            .collect();
        let fallbacks: Vec<String> = (1..=20).map(|s| format!("Season {s}")).collect();
        let mut lbl_us = Vec::new();
        for iter in 0..520 {
            let t0 = Instant::now();
            let labels = crate::season_labels::distinct_labels(&titles, &fallbacks);
            let mut acc = 0usize;
            for l in &labels {
                acc += crate::season_labels::filler_slug(l).len();
            }
            black_box(acc);
            let dt = t0.elapsed().as_secs_f64() * 1e6;
            if iter >= 20 {
                lbl_us.push(dt);
            }
        }
        lbl_us.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let lbl_p50 = lbl_us[lbl_us.len() / 2];

        eprintln!(
            "BENCH RESULTS ({:.2} MiB): cold_load_parse_20k p50 = {:.2} ms (min {:.2} ms) | 1000_warm_lookups p50 = {:.1} us | season_labels_20 p50 = {:.1} us",
            bytes.len() as f64 / (1024.0 * 1024.0),
            cold_p50 / 1000.0,
            cold_us[0] / 1000.0,
            warm_p50,
            lbl_p50
        );
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn movie_prefers_movie_tmdb_id_and_indexes_both_namespaces_in_fast_and_serde_paths() {
        // Both FastParser (first entry) and serde fallback (second entry, triggered by unicode escape in type).
        let json = br#"[
            {"type":"MOVIE","anilist_id":1001,"mal_id":2001,"themoviedb_id":{"tv":85937,"movie":[635302]}},
            {"type":"M\u004fVIE","anilist_id":1002,"mal_id":2002,"themoviedb_id":{"tv":85938,"movie":[635303]}},
            {"type":"MOVIE","anilist_id":1003,"mal_id":2003,"themoviedb_id":{"tv":99001}},
            {"type":"TV","anilist_id":1004,"mal_id":2004,"themoviedb_id":{"tv":77001,"movie":[77002]}}
        ]"#;
        let idx = Index::parse(json).expect("valid index");

        // Entry 1 (FastParser MOVIE with both tv and movie): prefers movie ID 635302, indexes both namespaces properly.
        assert_eq!(idx.find(&AnimeKey::Anilist(1001)).unwrap().themoviedb_id, Some(635302));
        assert_eq!(idx.find_all_for_tmdb("movie", 635302).len(), 1);
        assert_eq!(idx.find_all_for_tmdb("movie", 635302)[0].anilist_id, Some(1001));
        assert!(idx.find_all_for_tmdb("movie", 85937).is_empty(), "tv id must never be indexed in tmdb_movie_all");
        assert_eq!(idx.find_all_for_tmdb("tv", 85937).len(), 1);
        assert_eq!(idx.find_all_for_tmdb("tv", 85937)[0].anilist_id, Some(1001));

        // Entry 2 (serde fallback MOVIE with both tv and movie): identical behavior.
        assert_eq!(idx.find(&AnimeKey::Anilist(1002)).unwrap().themoviedb_id, Some(635303));
        assert_eq!(idx.find_all_for_tmdb("movie", 635303).len(), 1);
        assert!(idx.find_all_for_tmdb("movie", 85938).is_empty());
        assert_eq!(idx.find_all_for_tmdb("tv", 85938).len(), 1);

        // Entry 3 (MOVIE with only tv): indexed under tv namespace, NOT movie.
        assert_eq!(idx.find(&AnimeKey::Anilist(1003)).unwrap().themoviedb_id, Some(99001));
        assert!(idx.find_all_for_tmdb("movie", 99001).is_empty());
        assert_eq!(idx.find_all_for_tmdb("tv", 99001).len(), 1);

        // Entry 4 (TV with both): prefers tv ID 77001, indexes both namespaces.
        assert_eq!(idx.find(&AnimeKey::Anilist(1004)).unwrap().themoviedb_id, Some(77001));
        assert_eq!(idx.find_all_for_tmdb("tv", 77001).len(), 1);
        assert_eq!(idx.find_all_for_tmdb("movie", 77002).len(), 1);
    }

    #[tokio::test]
    async fn capped_readers_reject_oversized_http_and_disk_payloads() {
        let d = crate::test_support::temp_dir("capped-readers");
        std::fs::create_dir_all(&d).unwrap();
        let file = d.join("big.bin");
        std::fs::write(&file, vec![b'x'; 1025]).unwrap();
        assert!(crate::read_file_capped(&file, 1024).is_none());
        assert_eq!(crate::read_file_capped(&file, 1025).unwrap().len(), 1025);
        assert!(crate::read_file_capped_async(&file, 1024).await.is_none());
        assert_eq!(crate::read_file_capped_async(&file, 1025).await.unwrap().len(), 1025);

        let (base, _) = crate::test_support::serve(|_| (200, "a".repeat(2048))).await;
        let client = reqwest::Client::new();
        let res = client.get(format!("{base}/oversized")).send().await.unwrap();
        assert!(crate::read_response_capped(res, 1024).await.is_err());
        let res_ok = client.get(format!("{base}/ok")).send().await.unwrap();
        assert_eq!(crate::read_response_capped(res_ok, 2048).await.unwrap().len(), 2048);

        let _ = std::fs::remove_dir_all(&d);
    }
}
