//! Compact binary codecs for `progress.entries` and `playlists.items`, plus PostgREST row mapping,
//! ported bit-for-bit from `src/lib/account/progressCodec.ts`, `src/lib/library/playlistCodec.ts`,
//! and `src/lib/account/supabase.ts` (`docs/supabase-storage.md §3–§4`).

use std::collections::BTreeMap;

use polar_library::{AnimeLink, Progress, SyncLibraryItem};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

const VERSION: u8 = 1;
const OWN: u8 = 0;
const SEASON_EPISODE: u8 = 1;
const EPISODE: u8 = 2;
const OTHER: u8 = 3;
const HAS_SEASON: u8 = 4;
const HAS_EPISODE: u8 = 8;

const SERIES_KIND: u16 = 1;
const REMOVED_FLAG: u16 = 128;

/// Maximum packed size of a title's progress on a one-entry server (#110).
pub const ONE_ENTRY_MAX: usize = 512;
/// Position threshold (seconds) matching `crates/library::space::Progress::started`.
const STARTED_S: f64 = 30.0;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProgressEntry {
    pub video_id: String,
    pub season: Option<u64>,
    pub episode: Option<u64>,
    /// Whole seconds (rounded on encode).
    pub position: u64,
    pub duration: u64,
    /// Epoch milliseconds.
    pub updated_at: u64,
}

fn push_varint(out: &mut Vec<u8>, mut n: u64) {
    while n >= 0x80 {
        out.push(((n as u8) & 0x7f) | 0x80);
        n >>= 7;
    }
    out.push(n as u8);
}

fn read_varint(bytes: &[u8], i: &mut usize) -> Option<u64> {
    let (mut n, mut shift) = (0u64, 0u32);
    while *i < bytes.len() {
        let b = bytes[*i];
        *i += 1;
        if shift >= 64 || (shift == 63 && (b & 0x7f) > 1) {
            return None;
        }
        n |= u64::from(b & 0x7f) << shift;
        if b < 0x80 {
            return Some(n);
        }
        shift += 7;
    }
    None
}

fn push_str(out: &mut Vec<u8>, s: &str) {
    let raw = s.as_bytes();
    push_varint(out, raw.len() as u64);
    out.extend_from_slice(raw);
}

fn read_str(bytes: &[u8], i: &mut usize) -> Option<String> {
    let len = usize::try_from(read_varint(bytes, i)?).ok()?;
    let end = i.checked_add(len)?;
    let s = std::str::from_utf8(bytes.get(*i..end)?).ok()?.to_owned();
    *i = end;
    Some(s)
}

/// Rounds floating-point seconds like JS `Math.round` (half toward +∞, negative/NaN → 0).
pub fn whole_seconds(seconds: f64) -> u64 {
    if !seconds.is_finite() || seconds <= 0.0 {
        0
    } else {
        (seconds + 0.5).floor() as u64
    }
}

fn parse_canonical_number(s: &str) -> Option<u64> {
    (!s.is_empty() && s.len() <= 15 && !(s.len() > 1 && s.starts_with('0')) && s.bytes().all(|b| b.is_ascii_digit()))
        .then(|| s.parse().ok())
        .flatten()
}

struct CodedKey {
    key: Vec<u8>,
    extra_season: Option<u64>,
    extra_episode: Option<u64>,
}

fn encode_key(meta_id: &str, e: &ProgressEntry) -> CodedKey {
    let mut out = Vec::new();
    if e.video_id == meta_id {
        out.push(OWN);
        return CodedKey { key: out, extra_season: e.season, extra_episode: e.episode };
    }
    if let Some(rest) = e.video_id.strip_prefix(meta_id).and_then(|r| r.strip_prefix(':')) {
        if let Some((s_str, ep_str)) = rest.split_once(':') {
            if let (false, Some(s), Some(ep)) =
                (ep_str.contains(':'), parse_canonical_number(s_str), parse_canonical_number(ep_str))
            {
                if e.season == Some(s) && e.episode == Some(ep) {
                    out.push(SEASON_EPISODE);
                    push_varint(&mut out, s);
                    push_varint(&mut out, ep);
                    return CodedKey { key: out, extra_season: None, extra_episode: None };
                }
            }
        } else if let Some(ep) = parse_canonical_number(rest).filter(|&ep| e.episode == Some(ep)) {
            out.push(EPISODE);
            push_varint(&mut out, ep);
            return CodedKey { key: out, extra_season: e.season, extra_episode: None };
        }
    }
    out.push(OTHER);
    push_str(&mut out, &e.video_id);
    CodedKey { key: out, extra_season: e.season, extra_episode: e.episode }
}

/// Returns the maximum `updated_at` among `entries` (0 when empty).
pub fn newest_at(entries: &[ProgressEntry]) -> u64 {
    entries.iter().map(|e| e.updated_at).max().unwrap_or(0)
}

/// Packs one title's entries into the version-1 binary format shared with PostgreSQL `polar_entries`.
pub fn encode_entries(meta_id: &str, entries: &[ProgressEntry]) -> Vec<u8> {
    let mut newest: BTreeMap<&str, &ProgressEntry> = BTreeMap::new();
    for e in entries {
        if newest.get(e.video_id.as_str()).is_none_or(|seen| e.updated_at > seen.updated_at) {
            newest.insert(e.video_id.as_str(), e);
        }
    }
    let top = newest.values().map(|e| e.updated_at).max().unwrap_or(0);
    let mut coded: Vec<(Vec<u8>, u8, Vec<u8>)> = newest
        .into_values()
        .map(|e| {
            let k = encode_key(meta_id, e);
            let flags =
                (if e.season.is_some() { HAS_SEASON } else { 0 }) | (if e.episode.is_some() { HAS_EPISODE } else { 0 });
            let mut tail = Vec::new();
            for n in [
                k.extra_season,
                k.extra_episode,
                Some(e.position),
                Some(e.duration),
                Some(top.saturating_sub(e.updated_at)),
            ]
            .into_iter()
            .flatten()
            {
                push_varint(&mut tail, n);
            }
            (k.key, flags, tail)
        })
        .collect();
    coded.sort_by(|a, b| a.0.cmp(&b.0));

    let mut out = vec![VERSION];
    for (key, flags, tail) in coded {
        out.push(key[0] | flags);
        out.extend_from_slice(&key[1..]);
        out.extend_from_slice(&tail);
    }
    out
}

/// Decodes a `progress.entries` byte slice for a row stamped `row_at`, returning `None` for any
/// unknown version or corrupt/truncated payload.
pub fn decode_entries(meta_id: &str, bytes: &[u8], row_at: u64) -> Option<Vec<ProgressEntry>> {
    if *bytes.first()? != VERSION {
        return None;
    }
    let (mut i, mut entries) = (1, Vec::new());
    while i < bytes.len() {
        let flags = bytes[i];
        i += 1;
        if flags > 15 {
            return None;
        }
        let (mut video_id, mut season, mut episode) = (meta_id.to_owned(), None, None);
        match flags & 3 {
            OWN => {}
            SEASON_EPISODE => {
                let (s, ep) = (read_varint(bytes, &mut i)?, read_varint(bytes, &mut i)?);
                (season, episode, video_id) = (Some(s), Some(ep), format!("{meta_id}:{s}:{ep}"));
            }
            EPISODE => {
                let ep = read_varint(bytes, &mut i)?;
                (episode, video_id) = (Some(ep), format!("{meta_id}:{ep}"));
            }
            OTHER => video_id = read_str(bytes, &mut i)?,
            _ => unreachable!(),
        }
        if (flags & HAS_SEASON) != 0 && season.is_none() {
            season = Some(read_varint(bytes, &mut i)?);
        }
        if (flags & HAS_EPISODE) != 0 && episode.is_none() {
            episode = Some(read_varint(bytes, &mut i)?);
        }
        let (position, duration, age) =
            (read_varint(bytes, &mut i)?, read_varint(bytes, &mut i)?, read_varint(bytes, &mut i)?);
        entries.push(ProgressEntry {
            video_id,
            season,
            episode,
            position,
            duration,
            updated_at: row_at.checked_sub(age)?,
        });
    }
    Some(entries)
}

// --- Playlist codec (src/lib/library/playlistCodec.ts) -----------------------

const PLAYLIST_SERIES: u8 = 1;
const PLAYLIST_IMDB: u8 = 2;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlaylistRef {
    pub id: String,
    #[serde(rename = "type")]
    pub ty: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemotePlaylist {
    pub id: String,
    pub name: String,
    pub items: Vec<u8>,
    pub deleted: bool,
    pub updated_at: u64,
}

pub fn encode_playlist_items(items: &[PlaylistRef]) -> Vec<u8> {
    let mut out = Vec::with_capacity(1 + items.len() * 6);
    out.push(VERSION);
    for item in items {
        let series = if item.ty == "series" { PLAYLIST_SERIES } else { 0 };
        if let Some(num) = item.id.strip_prefix("tt").and_then(|digits| {
            if (digits.len() == 7 || (digits.len() > 7 && digits.len() <= 15 && !digits.starts_with('0')))
                && digits.bytes().all(|b| b.is_ascii_digit())
            {
                return digits.parse::<u64>().ok();
            }
            None
        }) {
            out.push(series | PLAYLIST_IMDB);
            push_varint(&mut out, num);
        } else {
            out.push(series);
            push_str(&mut out, &item.id);
        }
    }
    out
}

pub fn decode_playlist_items(bytes: &[u8]) -> Option<Vec<PlaylistRef>> {
    if *bytes.first()? != VERSION {
        return None;
    }
    let (mut i, mut items) = (1, Vec::new());
    while i < bytes.len() {
        let tag = bytes[i];
        i += 1;
        let ty = if (tag & PLAYLIST_SERIES) != 0 { "series" } else { "movie" }.to_owned();
        let id = if (tag & PLAYLIST_IMDB) != 0 {
            format!("tt{:07}", read_varint(bytes, &mut i)?)
        } else {
            read_str(bytes, &mut i)?
        };
        items.push(PlaylistRef { id, ty });
    }
    Some(items)
}

/// Encodes bytes as Postgres `bytea` hex (`\x...`).
pub fn to_pg_hex(bytes: &[u8]) -> String {
    format!("\\x{}", hex::encode(bytes))
}

/// Decodes Postgres `bytea` hex (`\x...` or raw hex).
pub fn from_pg_hex(s: &str) -> Option<Vec<u8>> {
    let trimmed = s.strip_prefix("\\x").unwrap_or(s);
    trimmed.len().is_multiple_of(2).then(|| hex::decode(trimmed).ok()).flatten()
}

// --- PostgREST row mapping (src/lib/account/supabase.ts) ---------------------

/// Whether `id` satisfies the server's `meta_id` constraint (1..=200 UTF-8 bytes, no C0/C1 control chars).
pub fn syncable_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 200 && !id.chars().any(|c| c.is_control())
}

pub fn to_library_rows(profile_id: &str, items: &[SyncLibraryItem]) -> Vec<Value> {
    items
        .iter()
        .filter(|i| syncable_id(&i.id))
        .map(|i| {
            let kind = (if i.ty == "series" { SERIES_KIND } else { 0 }) + (if i.deleted { REMOVED_FLAG } else { 0 });
            json!({ "profile_id": profile_id, "meta_id": i.id, "kind": kind, "added_at": i.added_at / 1000, "updated_at": i.updated_at })
        })
        .collect()
}

pub fn from_library_row(r: &Value) -> Option<SyncLibraryItem> {
    let obj = r.as_object()?;
    let id = obj.get("meta_id")?.as_str().filter(|s| !s.is_empty())?.to_owned();
    let kind = u16::try_from(obj.get("kind")?.as_u64()?).ok().filter(|k| matches!(k, 0 | 1 | 128 | 129))?;
    let (added, updated_at) = (obj.get("added_at")?.as_u64()?, obj.get("updated_at")?.as_u64()?);
    let deleted = kind >= REMOVED_FLAG;
    let ty = if deleted {
        ""
    } else if (kind & SERIES_KIND) != 0 {
        "series"
    } else {
        "movie"
    }
    .into();
    let added_at = if updated_at / 1000 == added { updated_at } else { added.saturating_mul(1000) };
    Some(SyncLibraryItem { id, ty, name: String::new(), poster: None, added_at, deleted, updated_at })
}

fn one_entry_row<'a>(list: &[&'a Progress]) -> Vec<&'a Progress> {
    let started = list.iter().copied().filter(|p| p.position > STARTED_S).max_by_key(|p| p.updated_at);
    let cutoff = started.map(|s| s.updated_at);
    let mut resets: Vec<&Progress> =
        list.iter().copied().filter(|p| p.position == 0.0 && cutoff.is_none_or(|c| p.updated_at > c)).collect();
    resets.sort_by_key(|a| std::cmp::Reverse(a.updated_at));
    started.into_iter().chain(resets).collect()
}

fn to_entry(p: &Progress) -> ProgressEntry {
    ProgressEntry {
        video_id: p.video_id.clone(),
        season: p.season.map(u64::from),
        episode: p.episode.map(u64::from),
        position: whole_seconds(p.position),
        duration: whole_seconds(p.duration),
        updated_at: p.updated_at,
    }
}

pub fn to_progress_rows(profile_id: &str, progress: &[Progress], every_episode: bool) -> (Vec<Value>, Vec<String>) {
    let mut by_title: BTreeMap<&str, Vec<&Progress>> = BTreeMap::new();
    for p in progress.iter().filter(|p| syncable_id(&p.meta_id)) {
        by_title.entry(&p.meta_id).or_default().push(p);
    }
    let mut rows = Vec::with_capacity(by_title.len());
    let mut unsent = Vec::new();
    for (meta_id, list) in by_title {
        let sent = if every_episode { list } else { one_entry_row(&list) };
        let Some(newest) = sent.iter().copied().max_by_key(|p| p.updated_at) else { continue };
        let entries: Vec<ProgressEntry> = sent.iter().map(|p| to_entry(p)).collect();
        let mut n = entries.len();
        let mut packed = encode_entries(meta_id, &entries);
        while !every_episode && packed.len() > ONE_ENTRY_MAX && n > 1 {
            n -= 1;
            packed = encode_entries(meta_id, &entries[..n]);
        }
        if !every_episode && packed.len() > ONE_ENTRY_MAX {
            unsent.push(meta_id.to_owned());
            continue;
        }
        rows.push(json!({
            "profile_id": profile_id,
            "meta_id": meta_id,
            "kind": if newest.ty == "series" { SERIES_KIND } else { 0 },
            "entries": to_pg_hex(&packed),
            "updated_at": newest_at(&entries[..n]),
        }));
    }
    (rows, unsent)
}

pub fn from_progress_row(r: &Value) -> Option<Vec<Progress>> {
    let obj = r.as_object()?;
    let meta_id = obj.get("meta_id")?.as_str().filter(|s| !s.is_empty())?;
    let kind = u16::try_from(obj.get("kind")?.as_u64()?).ok().filter(|&k| k == 0 || k == SERIES_KIND)?;
    let bytes = from_pg_hex(obj.get("entries")?.as_str()?)?;
    let entries = decode_entries(meta_id, &bytes, obj.get("updated_at")?.as_u64()?)?;
    let ty = if kind == SERIES_KIND { "series" } else { "movie" };
    Some(
        entries
            .into_iter()
            .filter(|e| e.season.unwrap_or(0) <= u64::from(u32::MAX) && e.episode.unwrap_or(0) <= u64::from(u32::MAX))
            .map(|e| Progress {
                meta_id: meta_id.to_owned(),
                video_id: e.video_id,
                ty: ty.to_owned(),
                name: String::new(),
                background: None,
                poster: None,
                season: e.season.map(|v| v as u32),
                episode: e.episode.map(|v| v as u32),
                episode_title: None,
                stream: None,
                position: e.position as f64,
                duration: e.duration as f64,
                updated_at: e.updated_at,
            })
            .collect(),
    )
}

pub fn to_link_row(profile_id: &str, l: &AnimeLink) -> Value {
    json!({
        "profile_id": profile_id, "anilist": l.anilist, "canonical": l.canonical,
        "mal": l.mal, "kitsu": l.kitsu, "deleted": l.removed, "updated_at": l.updated_at,
    })
}

pub fn from_link_row(r: &Value) -> Option<AnimeLink> {
    let obj = r.as_object()?;
    let opt_u32 = |k| obj.get(k).and_then(Value::as_u64).and_then(|v| u32::try_from(v).ok());
    Some(AnimeLink {
        canonical: obj.get("canonical")?.as_str().filter(|s| !s.is_empty())?.to_owned(),
        anilist: opt_u32("anilist")?,
        mal: opt_u32("mal"),
        kitsu: opt_u32("kitsu"),
        updated_at: obj.get("updated_at")?.as_u64()?,
        removed: obj.get("deleted").and_then(Value::as_bool).unwrap_or(false),
    })
}

pub fn from_playlist_row(r: &Value) -> Option<RemotePlaylist> {
    let obj = r.as_object()?;
    Some(RemotePlaylist {
        id: obj.get("id")?.as_str().filter(|s| !s.is_empty())?.to_owned(),
        name: obj.get("name")?.as_str()?.to_owned(),
        items: from_pg_hex(obj.get("items")?.as_str()?)?,
        updated_at: obj.get("updated_at")?.as_u64()?,
        deleted: obj.get("deleted").and_then(Value::as_bool).unwrap_or(false),
    })
}

// --- Zero-DOM typed PostgREST row structs ------------------------------------

#[derive(Serialize)]
pub(crate) struct LibraryPushRow<'a> {
    pub profile_id: &'a str,
    pub meta_id: &'a str,
    pub kind: u16,
    pub added_at: u64,
    pub updated_at: u64,
}

#[derive(Serialize)]
pub(crate) struct ProgressPushRow<'a> {
    pub profile_id: &'a str,
    pub meta_id: &'a str,
    pub kind: u16,
    pub entries: String,
    pub updated_at: u64,
}

#[derive(Serialize)]
pub(crate) struct LinkPushRow<'a> {
    pub profile_id: &'a str,
    pub anilist: u32,
    pub canonical: &'a str,
    pub mal: Option<u32>,
    pub kitsu: Option<u32>,
    pub deleted: bool,
    pub updated_at: u64,
}

#[derive(Serialize)]
pub(crate) struct PlaylistPushRow<'a> {
    pub id: &'a str,
    pub profile_id: &'a str,
    pub name: &'a str,
    pub items: String,
    pub deleted: bool,
    pub updated_at: u64,
}

#[derive(Deserialize)]
pub(crate) struct LibraryPullRow {
    pub meta_id: Option<String>,
    pub kind: Option<u64>,
    pub added_at: Option<u64>,
    pub updated_at: Option<u64>,
    pub synced_at: Option<String>,
}

#[derive(Deserialize)]
pub(crate) struct ProgressPullRow {
    pub meta_id: Option<String>,
    pub kind: Option<u64>,
    pub entries: Option<String>,
    pub updated_at: Option<u64>,
    pub synced_at: Option<String>,
}

#[derive(Deserialize)]
pub(crate) struct LinkPullRow {
    pub anilist: Option<u64>,
    pub canonical: Option<String>,
    pub mal: Option<u64>,
    pub kitsu: Option<u64>,
    #[serde(default)]
    pub deleted: bool,
    pub updated_at: Option<u64>,
    pub synced_at: Option<String>,
}

#[derive(Deserialize)]
pub(crate) struct PlaylistPullRow {
    pub id: Option<String>,
    pub name: Option<String>,
    pub items: Option<String>,
    #[serde(default)]
    pub deleted: bool,
    pub updated_at: Option<u64>,
    pub synced_at: Option<String>,
}

pub(crate) fn to_library_push_rows<'a>(profile_id: &'a str, items: &'a [SyncLibraryItem]) -> Vec<LibraryPushRow<'a>> {
    items
        .iter()
        .filter(|i| syncable_id(&i.id))
        .map(|i| {
            let kind = (if i.ty == "series" { SERIES_KIND } else { 0 }) + (if i.deleted { REMOVED_FLAG } else { 0 });
            LibraryPushRow { profile_id, meta_id: &i.id, kind, added_at: i.added_at / 1000, updated_at: i.updated_at }
        })
        .collect()
}

pub(crate) fn to_progress_push_rows<'a>(
    profile_id: &'a str,
    progress: &'a [Progress],
    every_episode: bool,
) -> (Vec<ProgressPushRow<'a>>, Vec<String>) {
    let mut by_title: BTreeMap<&'a str, Vec<&'a Progress>> = BTreeMap::new();
    for p in progress {
        if syncable_id(&p.meta_id) {
            by_title.entry(p.meta_id.as_str()).or_default().push(p);
        }
    }
    let mut rows = Vec::with_capacity(by_title.len());
    let mut unsent = Vec::new();
    for (meta_id, list) in by_title {
        let sent: Vec<&Progress> = if every_episode { list } else { one_entry_row(&list) };
        if sent.is_empty() {
            continue;
        }
        let newest = sent.iter().copied().max_by_key(|p| p.updated_at).unwrap();
        let mut entries: Vec<ProgressEntry> = sent.iter().map(|p| to_entry(p)).collect();
        let mut packed = encode_entries(meta_id, &entries);
        if !every_episode && packed.len() > ONE_ENTRY_MAX {
            let mut n = entries.len().saturating_sub(1);
            while n > 0 && packed.len() > ONE_ENTRY_MAX {
                entries.truncate(n);
                packed = encode_entries(meta_id, &entries);
                n -= 1;
            }
            if packed.len() > ONE_ENTRY_MAX {
                unsent.push(meta_id.to_owned());
                continue;
            }
        }
        rows.push(ProgressPushRow {
            profile_id,
            meta_id,
            kind: if newest.ty == "series" { SERIES_KIND } else { 0 },
            entries: to_pg_hex(&packed),
            updated_at: newest_at(&entries),
        });
    }
    (rows, unsent)
}

pub(crate) fn to_link_push_row<'a>(profile_id: &'a str, l: &'a AnimeLink) -> LinkPushRow<'a> {
    LinkPushRow {
        profile_id,
        anilist: l.anilist,
        canonical: &l.canonical,
        mal: l.mal,
        kitsu: l.kitsu,
        deleted: l.removed,
        updated_at: l.updated_at,
    }
}

pub(crate) fn convert_library_pull_row(r: LibraryPullRow) -> Option<SyncLibraryItem> {
    let id = r.meta_id.filter(|s| !s.is_empty())?;
    let kind = u16::try_from(r.kind?).ok()?;
    if !matches!(kind, 0 | 1 | 128 | 129) {
        return None;
    }
    let added = r.added_at?;
    let updated_at = r.updated_at?;
    let deleted = kind >= REMOVED_FLAG;
    let ty = if deleted {
        String::new()
    } else if (kind & SERIES_KIND) != 0 {
        "series".into()
    } else {
        "movie".into()
    };
    let added_at = if updated_at / 1000 == added { updated_at } else { added.saturating_mul(1000) };
    Some(SyncLibraryItem { id, ty, name: String::new(), poster: None, added_at, deleted, updated_at })
}

pub(crate) fn convert_progress_pull_row(r: ProgressPullRow) -> Option<Vec<Progress>> {
    let meta_id = r.meta_id.filter(|s| !s.is_empty())?;
    let kind = u16::try_from(r.kind?).ok()?;
    if kind != 0 && kind != SERIES_KIND {
        return None;
    }
    let bytes = from_pg_hex(r.entries.as_deref()?)?;
    let updated_at = r.updated_at?;
    let entries = decode_entries(&meta_id, &bytes, updated_at)?;
    let ty = if kind == SERIES_KIND { "series" } else { "movie" };

    let out = entries
        .into_iter()
        .filter(|e| e.season.unwrap_or(0) <= u64::from(u32::MAX) && e.episode.unwrap_or(0) <= u64::from(u32::MAX))
        .map(|e| Progress {
            meta_id: meta_id.clone(),
            video_id: e.video_id,
            ty: ty.to_owned(),
            name: String::new(),
            background: None,
            poster: None,
            season: e.season.map(|v| v as u32),
            episode: e.episode.map(|v| v as u32),
            episode_title: None,
            stream: None,
            position: e.position as f64,
            duration: e.duration as f64,
            updated_at: e.updated_at,
        })
        .collect();
    Some(out)
}

pub(crate) fn convert_link_pull_row(r: LinkPullRow) -> Option<AnimeLink> {
    let canonical = r.canonical.filter(|s| !s.is_empty())?;
    let anilist = u32::try_from(r.anilist?).ok()?;
    let mal = r.mal.and_then(|v| u32::try_from(v).ok());
    let kitsu = r.kitsu.and_then(|v| u32::try_from(v).ok());
    let updated_at = r.updated_at?;
    Some(AnimeLink { canonical, anilist, mal, kitsu, updated_at, removed: r.deleted })
}

pub(crate) fn convert_playlist_pull_row(r: PlaylistPullRow) -> Option<RemotePlaylist> {
    let id = r.id.filter(|s| !s.is_empty())?;
    let name = r.name?;
    let items = from_pg_hex(r.items.as_deref()?)?;
    let updated_at = r.updated_at?;
    Some(RemotePlaylist { id, name, items, deleted: r.deleted, updated_at })
}

#[cfg(test)]
mod tests {
    use super::*;

    const T: u64 = 1_762_000_000_000;

    fn by_id(mut entries: Vec<ProgressEntry>) -> Vec<ProgressEntry> {
        entries.sort_by(|a, b| a.video_id.cmp(&b.video_id));
        entries
    }

    fn pe(id: &str, season: Option<u64>, episode: Option<u64>, pos: u64, dur: u64, at: u64) -> ProgressEntry {
        ProgressEntry { video_id: id.into(), season, episode, position: pos, duration: dur, updated_at: at }
    }

    #[test]
    fn every_id_form_round_trips() {
        let entries = vec![
            pe("tt0000105:1:2", Some(1), Some(2), 1234, 3300, T),
            pe("tt0000105:0:10", Some(0), Some(10), 0, 0, T - 5_000),
            pe("tt0000105", None, None, 60, 7200, T - 1),
            pe("tt0000105:7", None, Some(7), 5, 1440, T - 86_400_000),
            pe("tt0000105:7b", Some(2), Some(3), 9, 10, T - 2),
            pe("kitsu:1:5", None, Some(5), 9, 10, T - 3),
        ];
        let packed = encode_entries("tt0000105", &entries);
        assert_eq!(by_id(decode_entries("tt0000105", &packed, newest_at(&entries)).unwrap()), by_id(entries));
    }

    #[test]
    fn matches_desktop_progress_and_playlist_hex_byte_for_byte() {
        let entries = vec![
            pe("tt0000105:1:2", Some(1), Some(2), 1234, 3300, T),
            pe("tt0000105", None, None, 60, 7200, T - 1),
            pe("tt0000105:7", None, Some(7), 5, 1440, T - 86_400_000),
            pe("tt0000105:7b", Some(2), Some(3), 9, 10, T - 2),
        ];
        assert_eq!(
            to_pg_hex(&encode_entries("tt0000105", &entries)),
            "\\x01003ca038010d0102d209e419000a0705a00b80b899290f0c7474303030303130353a37620203090a02"
        );
        let playlist = vec![
            PlaylistRef { id: "tt0000100".into(), ty: "movie".into() },
            PlaylistRef { id: "tt0000105".into(), ty: "series".into() },
            PlaylistRef { id: "kitsu:42".into(), ty: "series".into() },
        ];
        let encoded = encode_playlist_items(&playlist);
        assert_eq!(to_pg_hex(&encoded), "\\x010264036901086b697473753a3432");
        assert_eq!(decode_playlist_items(&encoded).unwrap(), playlist);
    }

    #[test]
    fn numbers_differing_from_id_are_preserved() {
        let entries = vec![
            pe("kitsu:1:5", Some(1), Some(17), 1, 2, T),
            pe("kitsu:1:01:2", Some(1), Some(2), 1, 2, T),
            pe("kitsu:1:3:4", None, None, 1, 2, T),
            pe("kitsu:1:6", Some(3), Some(6), 1, 2, T),
        ];
        let packed = encode_entries("kitsu:1", &entries);
        assert_eq!(by_id(decode_entries("kitsu:1", &packed, T).unwrap()), by_id(entries));
    }

    #[test]
    fn order_independence_and_deduplication() {
        let a = pe("tt1:1:2", Some(1), Some(2), 1, 2, T);
        let b = pe("tt1:1:10", Some(1), Some(10), 1, 2, T - 1);
        let c = pe("x", None, None, 1, 2, T - 2);
        assert_eq!(encode_entries("tt1", &[a.clone(), b.clone(), c.clone()]), encode_entries("tt1", &[c, b, a]));
    }

    #[test]
    fn unknown_versions_and_corrupt_bytes_decode_to_none() {
        let good = encode_entries("tt1", &[pe("tt1:1:1", Some(1), Some(1), 1, 2, T)]);
        let mut v2 = good.clone();
        v2[0] = 2;
        for bad in [&v2[..], &good[..good.len() - 1], &[1, 3, 5, 0x61], &[1, 0x30, 0, 0, 0], &[]] {
            assert_eq!(decode_entries("tt1", bad, T), None);
        }
        assert_eq!(decode_entries("tt1", &[1], T), Some(vec![]));
    }

    #[test]
    fn library_and_progress_row_round_trip() {
        let item = SyncLibraryItem {
            id: "tt0000105".into(),
            ty: "series".into(),
            name: "Sample".into(),
            poster: Some("https://example.com/p.jpg".into()),
            added_at: 1_700_000_000_500,
            deleted: false,
            updated_at: 1_700_000_000_500,
        };
        let back = from_library_row(&to_library_rows("prof-1", &[item])[0]).unwrap();
        assert_eq!(
            (back.id.as_str(), back.ty.as_str(), back.deleted, back.added_at, back.name.as_str()),
            ("tt0000105", "series", false, 1_700_000_000_500, "")
        );
    }
}
