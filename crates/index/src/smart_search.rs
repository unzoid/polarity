//! Local < 2 ms zero-destructive-regex hybrid smart search (`polar-search-v1.bin`).
//!
//! Reads the compact `PSRC` v1 binary built offline from Wikidata (CC0), Fribb/anime-lists,
//! Gemini-generated Premise & Positive-Only Vibe Cards, 32-axis Tone Vectors, and int4
//! 256-dim `static-retrieval-mrl-en-v1` vectors with BM25 postings.
//!
//! Pure Rust with zero platform or ONNX dependencies: runs identically across desktop,
//! mobile, 32-bit Android TV, and native SwiftUI Apple TV (`crates/ffi`).

use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use flate2::read::ZlibDecoder;
use polar_addon::MetaPreview;
use serde::{Deserialize, Serialize};
use tokio::sync::{Mutex, RwLock};

const MAGIC: &[u8; 4] = b"PSRC";
const VERSION: u32 = 1;
const HEADER_LEN: usize = 36;
const FILE: &str = "polar-search-v1.bin";
/// Default hosted index bundle on GitHub Releases (`smart-search-v1` data release).
/// Override with `POLAR_SMART_SEARCH_URL` or disable remote fetches with `POLAR_SMART_SEARCH_URL=off`.
pub const DEFAULT_URL: &str =
    "https://github.com/unzoid/polarity/releases/download/smart-search-v1/polar-search-v1.bin";
/// How long a downloaded bundle is kept before checking for a newer one.
pub const TTL: Duration = Duration::from_secs(7 * 24 * 60 * 60);
const RETRY: Duration = Duration::from_secs(60 * 60);

/// Canonical genre list; bit `1 << i` matches `build_index.py::CANONICAL_GENRES`.
pub const CANONICAL_GENRES: [&str; 18] = [
    "Action",
    "Adventure",
    "Animation",
    "Comedy",
    "Crime",
    "Documentary",
    "Drama",
    "Family",
    "Fantasy",
    "History",
    "Horror",
    "Music",
    "Mystery",
    "Romance",
    "Sci-Fi",
    "Thriller",
    "War",
    "Western",
];

/// Exact 32-axis Tone & Trope vector order matching `score_tones.py::TONE_AXES`.
pub const TONE_AXES: [&str; 32] = [
    "comforting",
    "cozy",
    "heartwarming",
    "funny",
    "dark",
    "bleak",
    "scary",
    "gory",
    "violent",
    "intense_action",
    "slow_burn",
    "fast_paced",
    "mind_bending",
    "psychological",
    "romantic",
    "family_friendly",
    "tearjerker",
    "satirical",
    "whodunit",
    "time_loop",
    "single_location",
    "heist",
    "revenge",
    "underdog",
    "political_intrigue",
    "cyberpunk_steampunk",
    "found_family",
    "coming_of_age",
    "christmas_holiday",
    "historical_war",
    "survival",
    "crowd_pleaser",
];

const STOPWORDS: &[&str] = &[
    "a",
    "an",
    "the",
    "and",
    "or",
    "but",
    "of",
    "in",
    "on",
    "at",
    "to",
    "for",
    "with",
    "about",
    "by",
    "from",
    "as",
    "is",
    "are",
    "was",
    "were",
    "be",
    "been",
    "it",
    "its",
    "this",
    "that",
    "these",
    "those",
    "i",
    "me",
    "my",
    "you",
    "your",
    "we",
    "they",
    "them",
    "something",
    "some",
    "any",
    "really",
    "very",
    "just",
    "want",
    "watch",
    "looking",
    "find",
    "give",
];

/// One ranked hit returned by the local smart-search engine.
#[derive(Debug, Clone)]
pub struct SmartHit {
    pub id: String,
    pub tmdb_id: Option<u64>,
    pub anilist_id: Option<u32>,
    pub title: String,
    /// `"movie"`, `"series"`, or `"anime"`.
    pub media_type: String,
    pub year: u16,
    pub runtime: u16,
    pub genres: Vec<String>,
    pub score: f32,
    pub exact_title: bool,
}

/// One human-readable intent signal extracted from the query (shown in the UI as subtle pills).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SmartSignal {
    /// `"tone"`, `"exclude"`, `"era"`, `"country"`, `"quality"`, `"media"`, `"runtime"`, or `"genre"`.
    pub kind: String,
    pub label: String,
}

/// Full local smart-search response including hits, matching mode, typo correction, and signals.
#[derive(Debug, Clone)]
pub struct SmartSearchOutput {
    pub hits: Vec<SmartHit>,
    /// `"exact"`, `"fuzzy"`, or `"semantic"`.
    pub mode: String,
    pub corrected_title: Option<String>,
    pub signals: Vec<SmartSignal>,
    pub elapsed_ms: f32,
}

impl SmartHit {
    /// Converts a local smart-search hit into a [`MetaPreview`] with Metahub artwork,
    /// identical to Cinemeta previews so cards render immediately with zero extra TMDB calls.
    pub fn to_meta_preview(&self) -> MetaPreview {
        let ty = if self.media_type == "movie" { "movie" } else { "series" };
        MetaPreview {
            id: self.id.clone(),
            ty: ty.to_string(),
            name: self.title.clone(),
            poster: Some(format!("https://images.metahub.space/poster/medium/{}/img", self.id)),
            background: Some(format!("https://images.metahub.space/background/large/{}/img", self.id)),
            logo: None,
            logos: Vec::new(),
            description: None,
            release_info: (self.year > 0).then(|| self.year.to_string()),
            imdb_rating: None,
            genres: self.genres.clone(),
            certification: None,
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
struct MetaEntry {
    id: String,
    #[serde(default)]
    tmdb: Option<u64>,
    #[serde(default)]
    anilist: Option<u32>,
    title: String,
    #[serde(rename = "type")]
    ty: String,
    #[serde(default)]
    year: u16,
    #[serde(default)]
    runtime: u16,
    #[serde(default)]
    country: String,
    #[serde(default)]
    gmask: u32,
    #[serde(default)]
    acclaim: f32,
    #[serde(default)]
    notability: f32,
}

#[derive(Deserialize)]
struct RawBm25 {
    avgdl: f32,
    doc_lens: Vec<u16>,
    postings: HashMap<String, Vec<u32>>,
}

#[derive(Deserialize)]
struct RawTokenizer {
    model: RawWordPieceModel,
}

#[derive(Deserialize)]
struct RawWordPieceModel {
    vocab: HashMap<String, u32>,
    #[serde(default)]
    unk_token: Option<String>,
    #[serde(default)]
    continuing_subword_prefix: Option<String>,
}

/// Pure-Rust BERT WordPiece tokenizer matching HuggingFace's `BertNormalizer` + `BertPreTokenizer`.
struct WordPiece {
    vocab: HashMap<String, u32>,
    unk_id: Option<u32>,
    prefix: String,
}

impl WordPiece {
    fn from_json_str(s: &str) -> Result<Self, String> {
        let raw: RawTokenizer = serde_json::from_str(s).map_err(|e| format!("tokenizer json: {e}"))?;
        let unk_id = raw.model.unk_token.as_deref().and_then(|u| raw.model.vocab.get(u).copied());
        let prefix = raw.model.continuing_subword_prefix.unwrap_or_else(|| "##".to_string());
        Ok(Self { vocab: raw.model.vocab, unk_id, prefix })
    }

    fn encode(&self, text: &str) -> Vec<u32> {
        let mut ids = Vec::new();
        for token in bert_pre_tokenize(text) {
            self.encode_word(&token, &mut ids);
        }
        ids
    }

    fn encode_word(&self, word: &str, out: &mut Vec<u32>) {
        if word.len() > 200 {
            if let Some(u) = self.unk_id {
                out.push(u);
            }
            return;
        }
        if let Some(&id) = self.vocab.get(word) {
            out.push(id);
            return;
        }
        let chars: Vec<(usize, char)> = word.char_indices().collect();
        let mut start_idx = 0usize;
        let mut sub_ids = Vec::new();
        let mut buf = String::new();

        while start_idx < chars.len() {
            let start_byte = chars[start_idx].0;
            let mut end_idx = chars.len();
            let mut found = None;
            while start_idx < end_idx {
                let end_byte = if end_idx == chars.len() { word.len() } else { chars[end_idx].0 };
                let slice = &word[start_byte..end_byte];
                let candidate = if start_idx == 0 {
                    slice
                } else {
                    buf.clear();
                    buf.push_str(&self.prefix);
                    buf.push_str(slice);
                    buf.as_str()
                };
                if let Some(&id) = self.vocab.get(candidate) {
                    found = Some((id, end_idx));
                    break;
                }
                end_idx -= 1;
            }
            if let Some((id, next_idx)) = found {
                sub_ids.push(id);
                start_idx = next_idx;
            } else {
                if let Some(u) = self.unk_id {
                    out.push(u);
                }
                return;
            }
        }
        out.extend(sub_ids);
    }
}

fn is_bert_punct(c: char) -> bool {
    let cp = c as u32;
    (33..=47).contains(&cp)
        || (58..=64).contains(&cp)
        || (91..=96).contains(&cp)
        || (123..=126).contains(&cp)
        || c.is_ascii_punctuation()
}

fn is_cjk(c: char) -> bool {
    let cp = c as u32;
    (0x4E00..=0x9FFF).contains(&cp)
        || (0x3400..=0x4DBF).contains(&cp)
        || (0x3040..=0x30FF).contains(&cp)
        || (0xAC00..=0xD7AF).contains(&cp)
}

fn bert_pre_tokenize(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    for ch in text.chars() {
        if ch.is_control() && ch != '\t' && ch != '\n' && ch != '\r' {
            continue;
        }
        if ch.is_whitespace() {
            if !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
        } else if is_bert_punct(ch) || is_cjk(ch) {
            if !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
            for lc in ch.to_lowercase() {
                cur.push(lc);
            }
            if !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
        } else {
            for lc in ch.to_lowercase() {
                cur.push(lc);
            }
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

fn bm25_tokenize(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    for ch in text.chars() {
        if ch.is_ascii_alphanumeric() {
            cur.push(ch.to_ascii_lowercase());
        } else if !cur.is_empty() {
            push_stemmed(&mut out, std::mem::take(&mut cur));
        }
    }
    if !cur.is_empty() {
        push_stemmed(&mut out, cur);
    }
    out
}

fn push_stemmed(out: &mut Vec<String>, mut t: String) {
    if t.len() <= 1 || STOPWORDS.contains(&t.as_str()) {
        return;
    }
    if t.len() > 5 && t.ends_with("ies") {
        t.truncate(t.len() - 3);
        t.push('y');
    } else if t.len() > 5 && t.ends_with("ing") {
        t.truncate(t.len() - 3);
    } else if t.len() > 4 && t.ends_with('s') && !t.ends_with("ss") {
        t.truncate(t.len() - 1);
    }
    out.push(t);
}

fn norm_title(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut prev_space = true;
    for ch in s.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            prev_space = false;
        } else if ch.is_whitespace() && !prev_space {
            out.push(' ');
            prev_space = true;
        }
    }
    if out.ends_with(' ') {
        out.pop();
    }
    out
}

fn genres_from_mask(mask: u32) -> Vec<String> {
    CANONICAL_GENRES
        .iter()
        .enumerate()
        .filter(|(i, _)| (mask & (1u32 << i)) != 0)
        .map(|(_, g)| (*g).to_string())
        .collect()
}

fn axis_index(name: &str) -> Option<usize> {
    TONE_AXES.iter().position(|&a| a == name)
}

fn tone_cues(word: &str) -> Option<(&'static [&'static str], &'static [&'static str])> {
    match word {
        "comforting" | "comfort" => Some((&["comforting", "cozy", "heartwarming"], &["scary", "gory", "bleak"])),
        "cozy" => Some((&["cozy", "comforting", "heartwarming"], &["scary", "gory", "violent"])),
        "heartwarming" => Some((&["heartwarming", "comforting"], &["bleak", "gory"])),
        "wholesome" => Some((&["comforting", "family_friendly", "heartwarming"], &["gory", "dark", "scary"])),
        "feel-good" | "feelgood" => Some((&["comforting", "heartwarming", "crowd_pleaser"], &["bleak", "scary"])),
        "funny" | "hilarious" => Some((&["funny"], &["bleak"])),
        "fun" => Some((&["funny", "crowd_pleaser", "fast_paced"], &["bleak", "gory"])),
        "lighthearted" => Some((&["comforting", "funny", "cozy"], &["dark", "bleak", "scary"])),
        "dark" | "darker" => Some((&["dark", "psychological"], &["cozy", "family_friendly"])),
        "bleak" => Some((&["bleak", "dark"], &["comforting", "cozy"])),
        "depressing" => Some((&["bleak", "tearjerker"], &["comforting", "funny"])),
        "scary" | "terrifying" => Some((&["scary"], &["comforting", "cozy"])),
        "gory" => Some((&["gory", "violent"], &["family_friendly", "cozy"])),
        "violent" | "fighting" => Some((&["violent", "intense_action"], &["cozy", "family_friendly"])),
        "slow" => Some((&["slow_burn"], &["fast_paced"])),
        "mind-bending" | "twisty" => Some((&["mind_bending", "psychological"], &[])),
        "psychological" => Some((&["psychological"], &[])),
        "romantic" => Some((&["romantic"], &[])),
        "christmas" | "holiday" => Some((&["christmas_holiday"], &[])),
        "whodunit" => Some((&["whodunit"], &[])),
        "heist" => Some((&["heist"], &[])),
        "revenge" => Some((&["revenge"], &[])),
        "underdog" => Some((&["underdog"], &[])),
        "steampunk" | "cyberpunk" => Some((&["cyberpunk_steampunk"], &[])),
        "politics" | "political" => Some((&["political_intrigue"], &[])),
        "survival" => Some((&["survival"], &[])),
        "trapped" => Some((&["single_location", "survival"], &[])),
        "sad" => Some((&["tearjerker", "bleak"], &["funny"])),
        "emotional" => Some((&["tearjerker", "heartwarming"], &[])),
        _ => None,
    }
}

fn neg_axes(word: &str) -> Option<&'static [&'static str]> {
    match word {
        "scary" | "horror" => Some(&["scary", "gory"]),
        "gore" | "gory" => Some(&["gory"]),
        "violent" | "violence" => Some(&["violent", "gory", "intense_action"]),
        "fighting" | "fights" | "combat" => Some(&["violent", "intense_action"]),
        "action" => Some(&["intense_action", "violent"]),
        "depressing" => Some(&["bleak", "dark", "tearjerker"]),
        "sad" => Some(&["bleak", "tearjerker"]),
        "bleak" => Some(&["bleak", "dark"]),
        "dark" => Some(&["dark", "bleak", "scary"]),
        "romance" | "romantic" => Some(&["romantic"]),
        "slow" => Some(&["slow_burn"]),
        _ => None,
    }
}

fn country_cue(word: &str) -> Option<&'static str> {
    match word {
        "korean" => Some("KR"),
        "japanese" => Some("JP"),
        "french" => Some("FR"),
        "british" | "uk" => Some("GB"),
        "german" => Some("DE"),
        "spanish" => Some("ES"),
        "italian" => Some("IT"),
        "brazilian" => Some("BR"),
        "indian" | "bollywood" => Some("IN"),
        _ => None,
    }
}

fn genre_cue_mask(word: &str) -> u32 {
    let bit = |name: &str| -> u32 { CANONICAL_GENRES.iter().position(|&g| g == name).map_or(0, |i| 1u32 << i) };
    match word {
        "action" => bit("Action"),
        "adventure" => bit("Adventure"),
        "animation" | "animated" => bit("Animation"),
        "comedy" | "comedies" | "sitcom" => bit("Comedy"),
        "crime" | "noir" => bit("Crime"),
        "documentary" | "documentaries" | "doc" | "docs" => bit("Documentary"),
        "drama" | "dramas" => bit("Drama"),
        "family" => bit("Family"),
        "fantasy" => bit("Fantasy"),
        "history" | "historical" => bit("History"),
        "horror" | "slasher" => bit("Horror"),
        "music" | "musical" => bit("Music"),
        "mystery" | "mysteries" | "whodunit" => bit("Mystery"),
        "romance" | "romantic" => bit("Romance"),
        "romcom" | "romcoms" | "rom-com" | "rom-coms" => bit("Romance") | bit("Comedy"),
        "sci-fi" | "scifi" => bit("Sci-Fi"),
        "thriller" | "thrillers" | "suspense" => bit("Thriller"),
        "war" => bit("War"),
        "western" | "westerns" => bit("Western"),
        _ => 0,
    }
}

fn parse_decade(tok: &str) -> Option<(u16, u16)> {
    let clean = tok.trim_matches(|c| c == '\'' || c == '’');
    let body = clean.strip_suffix('s').or_else(|| clean.strip_suffix("'s")).or_else(|| clean.strip_suffix("’s"))?;
    if body.len() == 4 {
        let y: u16 = body.parse().ok()?;
        if (1940..=2020).contains(&y) && y.is_multiple_of(10) {
            return Some((y, y + 9));
        }
    } else if body.len() == 2 {
        let d: u16 = body.parse().ok()?;
        if (50..=90).contains(&d) && d.is_multiple_of(10) {
            return Some((1900 + d, 1900 + d + 9));
        }
    }
    None
}

fn parse_year(tok: &str) -> Option<u16> {
    if tok.len() == 4 {
        let y: u16 = tok.parse().ok()?;
        if (1920..=2029).contains(&y) {
            return Some(y);
        }
    }
    None
}

fn parse_max_runtime(tokens: &[&str]) -> Option<u16> {
    for i in 0..tokens.len() {
        let t = tokens[i];
        let is_lt = matches!(t, "under" | "<" | "<=" | "max") || (t == "less" && tokens.get(i + 1) == Some(&"than"));
        if !is_lt {
            continue;
        }
        let num_idx = if t == "less" { i + 2 } else { i + 1 };
        let Some(&tok) = tokens.get(num_idx) else { continue };
        if let Some(m) = tok.strip_suffix("mins").or_else(|| tok.strip_suffix("min")).or_else(|| tok.strip_suffix('m'))
        {
            if let Ok(mins) = m.parse::<u16>() {
                if (20..=300).contains(&mins) {
                    return Some(mins);
                }
            }
        } else if let Some(h) =
            tok.strip_suffix("hrs").or_else(|| tok.strip_suffix("hr")).or_else(|| tok.strip_suffix('h'))
        {
            if let Ok(hrs) = h.parse::<u16>() {
                if (1..=5).contains(&hrs) {
                    return Some(hrs * 60);
                }
            }
        } else if let Ok(val) = tok.parse::<u16>() {
            let unit = tokens.get(num_idx + 1).copied().unwrap_or("");
            if matches!(unit, "m" | "min" | "mins" | "minute" | "minutes") && (20..=300).contains(&val) {
                return Some(val);
            }
            if matches!(unit, "h" | "hr" | "hrs" | "hour" | "hours") && (1..=5).contains(&val) {
                return Some(val * 60);
            }
        }
    }
    None
}

/// Loaded in-memory `polar-search-v1.bin` index.
pub struct SmartSearchIndex {
    n: usize,
    dim: usize,
    n_tones: usize,
    meta: Vec<MetaEntry>,
    /// Flat row-major L2-normalized document vectors (`n * dim`).
    doc_vecs: Vec<f32>,
    /// Flat row-major tone probabilities in `[0.0, 1.0]` (`n * n_tones`).
    tones: Vec<f32>,
    has_tones: bool,
    avgdl: f32,
    doc_lens: Vec<u16>,
    postings: HashMap<String, Vec<u32>>,
    idf: HashMap<String, f32>,
    tokenizer: WordPiece,
    q_weights: Vec<i8>,
    q_scales: Vec<f32>,
    title_lookup: HashMap<String, usize>,
    norm_titles: Vec<String>,
    title_masks: Vec<u32>,
}

impl SmartSearchIndex {
    pub fn from_bytes(raw: &[u8]) -> Result<Self, String> {
        if raw.len() < HEADER_LEN {
            return Err("index too short".into());
        }
        if &raw[0..4] != MAGIC {
            return Err("invalid PSRC magic".into());
        }
        let u32_at = |o: usize| u32::from_le_bytes(raw[o..o + 4].try_into().unwrap());
        let u16_at = |o: usize| u16::from_le_bytes(raw[o..o + 2].try_into().unwrap());

        let version = u32_at(4);
        if version != VERSION {
            return Err(format!("unsupported PSRC version {version}"));
        }
        let n = u32_at(8) as usize;
        let dim = u16_at(12) as usize;
        let n_tones = u16_at(14) as usize;
        let m_len = u32_at(16) as usize;
        let v_len = u32_at(20) as usize;
        let t_len = u32_at(24) as usize;
        let b_len = u32_at(28) as usize;
        let voc_len = u32_at(32) as usize;

        let total = HEADER_LEN + m_len + v_len + t_len + b_len + voc_len;
        if raw.len() < total {
            return Err("truncated PSRC file".into());
        }

        let mut off = HEADER_LEN;
        let meta_blob = &raw[off..off + m_len];
        off += m_len;
        let vec_blob = &raw[off..off + v_len];
        off += v_len;
        let tone_blob = &raw[off..off + t_len];
        off += t_len;
        let bm25_blob = &raw[off..off + b_len];
        off += b_len;
        let vocab_blob = &raw[off..off + voc_len];

        let meta_json = zlib_decompress(meta_blob)?;
        let meta: Vec<MetaEntry> = serde_json::from_slice(&meta_json).map_err(|e| format!("meta json: {e}"))?;
        if meta.len() != n {
            return Err(format!("meta len mismatch: {} != {n}", meta.len()));
        }

        // Unpack int4 document vectors into L2-normalized flat f32 buffer
        let half = dim / 2;
        if vec_blob.len() < n * half + n * 4 {
            return Err("truncated vec section".into());
        }
        let packed = &vec_blob[..n * half];
        let scale_bytes = &vec_blob[n * half..n * half + n * 4];
        let mut doc_vecs = vec![0f32; n * dim];
        for i in 0..n {
            let scale = f32::from_le_bytes(scale_bytes[i * 4..i * 4 + 4].try_into().unwrap());
            let row = &mut doc_vecs[i * dim..(i + 1) * dim];
            let prow = &packed[i * half..(i + 1) * half];
            let mut norm_sq = 0f32;
            for j in 0..half {
                let b = prow[j];
                let hi = (((b >> 4) as i16) - 8) as f32 * scale;
                let lo = (((b & 0x0F) as i16) - 8) as f32 * scale;
                row[2 * j] = hi;
                row[2 * j + 1] = lo;
                norm_sq += hi * hi + lo * lo;
            }
            let norm = norm_sq.sqrt();
            if norm > 1e-12 {
                let inv = 1.0 / norm;
                for v in row.iter_mut() {
                    *v *= inv;
                }
            }
        }

        // Unpack tone probabilities [0..1]
        if tone_blob.len() < n * n_tones {
            return Err("truncated tone section".into());
        }
        let mut tones = Vec::with_capacity(n * n_tones);
        let mut has_tones = false;
        for &b in &tone_blob[..n * n_tones] {
            if b > 0 {
                has_tones = true;
            }
            tones.push(f32::from(b) / 255.0);
        }

        // Unpack BM25
        let bm25_json = zlib_decompress(bm25_blob)?;
        let bm25: RawBm25 = serde_json::from_slice(&bm25_json).map_err(|e| format!("bm25 json: {e}"))?;
        let nf = n as f32;
        let idf: HashMap<String, f32> = bm25
            .postings
            .iter()
            .map(|(k, pl)| {
                let df = (pl.len() / 2) as f32;
                let val = (1.0 + (nf - df + 0.5) / (df + 0.5)).ln();
                (k.clone(), val)
            })
            .collect();

        // Unpack vocab + tokenizer
        let vraw = zlib_decompress(vocab_blob)?;
        if vraw.len() < 8 {
            return Err("truncated vocab section".into());
        }
        let tok_len = u32::from_le_bytes(vraw[0..4].try_into().unwrap()) as usize;
        let tok_str = std::str::from_utf8(&vraw[4..4 + tok_len]).map_err(|e| format!("tok utf8: {e}"))?;
        let tokenizer = WordPiece::from_json_str(tok_str)?;
        let voff = 4 + tok_len;
        let vocab_size = u32::from_le_bytes(vraw[voff..voff + 4].try_into().unwrap()) as usize;
        let w_start = voff + 4;
        let w_bytes = vocab_size * dim;
        if vraw.len() < w_start + w_bytes + vocab_size * 4 {
            return Err("truncated vocab weights".into());
        }
        let q_weights: Vec<i8> = vraw[w_start..w_start + w_bytes].iter().map(|&b| b as i8).collect();
        let s_start = w_start + w_bytes;
        let mut q_scales = Vec::with_capacity(vocab_size);
        for i in 0..vocab_size {
            let s = f32::from_le_bytes(vraw[s_start + i * 4..s_start + i * 4 + 4].try_into().unwrap());
            q_scales.push(s);
        }

        let mut title_lookup = HashMap::with_capacity(n);
        let mut norm_titles = Vec::with_capacity(n);
        let mut title_masks = Vec::with_capacity(n);
        for (i, m) in meta.iter().enumerate() {
            let nt = norm_title(&m.title);
            title_masks.push(ascii_letter_mask(&nt));
            title_lookup.entry(nt.clone()).or_insert(i);
            norm_titles.push(nt);
        }

        Ok(Self {
            n,
            dim,
            n_tones,
            meta,
            doc_vecs,
            tones,
            has_tones,
            avgdl: bm25.avgdl,
            doc_lens: bm25.doc_lens,
            postings: bm25.postings,
            idf,
            tokenizer,
            q_weights,
            q_scales,
            title_lookup,
            norm_titles,
            title_masks,
        })
    }

    pub fn len(&self) -> usize {
        self.n
    }

    pub fn is_empty(&self) -> bool {
        self.n == 0
    }

    fn encode_query(&self, text: &str) -> Vec<f32> {
        let ids = self.tokenizer.encode(text);
        let mut out = vec![0f32; self.dim];
        if ids.is_empty() {
            return out;
        }
        let vocab_size = self.q_scales.len();
        let mut count = 0usize;
        for id in ids {
            let idx = id as usize;
            if idx >= vocab_size {
                continue;
            }
            let scale = self.q_scales[idx];
            let row = &self.q_weights[idx * self.dim..(idx + 1) * self.dim];
            for (o, &w) in out.iter_mut().zip(row.iter()) {
                *o += f32::from(w) * scale;
            }
            count += 1;
        }
        if count > 0 {
            let norm: f32 = out.iter().map(|v| v * v).sum::<f32>().sqrt();
            if norm > 1e-12 {
                let inv = 1.0 / norm;
                for v in out.iter_mut() {
                    *v *= inv;
                }
            }
        }
        out
    }

    fn bm25_scores(&self, query: &str) -> Vec<f32> {
        let mut scores = vec![0f32; self.n];
        let k1 = 1.2f32;
        let b = 0.75f32;
        let unique: HashSet<String> = bm25_tokenize(query).into_iter().collect();
        for term in unique {
            let (Some(pl), Some(&idf)) = (self.postings.get(&term), self.idf.get(&term)) else {
                continue;
            };
            let mut j = 0usize;
            while j + 1 < pl.len() {
                let doc_id = pl[j] as usize;
                let tf = pl[j + 1] as f32;
                if doc_id < self.n {
                    let dl = f32::from(self.doc_lens[doc_id]);
                    let denom = tf + k1 * (1.0 - b + b * dl / self.avgdl);
                    scores[doc_id] += idf * (tf * (k1 + 1.0)) / denom;
                }
                j += 2;
            }
        }
        scores
    }

    /// Searches the local binary index in < 2 ms without destructive word-stealing regexes.
    pub fn search(&self, query: &str, top_k: usize) -> Vec<SmartHit> {
        self.search_detailed(query, top_k).hits
    }

    /// Searches the local binary index and returns structured match metadata (mode,
    /// typo correction, extracted vibe/negation signals, and latency) for the UI.
    pub fn search_detailed(&self, query: &str, top_k: usize) -> SmartSearchOutput {
        let t0 = std::time::Instant::now();
        let raw = query.trim();
        if raw.is_empty() || self.n == 0 || top_k == 0 {
            return SmartSearchOutput {
                hits: Vec::new(),
                mode: "semantic".into(),
                corrected_title: None,
                signals: Vec::new(),
                elapsed_ms: 0.0,
            };
        }
        let norm_q = norm_title(raw);

        // 1. Exact title guard ("No Country for Old Men", "Oldboy", "The Godfather")
        if let Some(&exact_idx) = self.title_lookup.get(&norm_q) {
            let hits = self.neighbors_of(exact_idx, top_k);
            return SmartSearchOutput {
                hits,
                mode: "exact".into(),
                corrected_title: None,
                signals: Vec::new(),
                elapsed_ms: t0.elapsed().as_secs_f32() * 1000.0,
            };
        }

        // 2. Hard filters ONLY on 100% unambiguous syntax
        let low = raw.to_lowercase();
        let tokens: Vec<&str> = low.split_whitespace().collect();

        let mut year_range: Option<(u16, u16)> = None;
        let mut year_label: Option<String> = None;
        for &t in &tokens {
            if let Some(dec) = parse_decade(t) {
                year_range = Some(dec);
                year_label = Some(format!("{}s", dec.0));
                break;
            }
            if let Some(y) = parse_year(t) {
                year_range = Some((y, y));
                year_label = Some(y.to_string());
                break;
            }
        }
        let max_runtime = parse_max_runtime(&tokens);
        let media_filter: Option<&str> = if tokens.len() >= 2 {
            if tokens.contains(&"anime") {
                Some("anime")
            } else if tokens.iter().any(|&t| matches!(t, "movie" | "movies" | "film" | "films")) {
                Some("movie")
            } else if tokens.iter().any(|&t| matches!(t, "series" | "show" | "shows" | "miniseries")) {
                Some("series")
            } else {
                None
            }
        } else {
            None
        };

        // 2b. Fast title-prefix guard (< 0.15 ms): catches in-progress titles and franchise prefixes
        // ("the dark kni", "lord of the rings", "harry potter and", "attack on ti") so literal
        // title typing never triggers semantic search chrome.
        let has_explicit_filter = year_range.is_some()
            || max_runtime.is_some()
            || media_filter.is_some()
            || tokens.iter().any(|&t| matches!(t, "without" | "not" | "no" | "avoid" | "avoiding"))
            || low.contains("top rated")
            || low.contains("hidden gem");
        let has_descriptor = has_explicit_filter
            || tokens.iter().any(|&t| {
                let c = t.trim_matches(|ch: char| !ch.is_ascii_alphanumeric() && ch != '-');
                tone_cues(c).is_some()
                    || country_cue(c).is_some()
                    || matches!(c, "best" | "top" | "old" | "vintage" | "classic")
            });
        if !has_explicit_filter {
            if let Some(prefix_idx) = self.find_title_prefix(&norm_q, has_descriptor) {
                let hits = self.neighbors_of(prefix_idx, top_k);
                return SmartSearchOutput {
                    hits,
                    mode: "exact".into(),
                    corrected_title: None,
                    signals: Vec::new(),
                    elapsed_ms: t0.elapsed().as_secs_f32() * 1000.0,
                };
            }
        }

        // 2c. Typo-tolerant fuzzy title match ("atark on titan" -> "Attack on Titan",
        // "spriited away" -> "Spirited Away", "breking bad" -> "Breaking Bad").
        if let Some(fuzzy_idx) = self.find_fuzzy_title(&norm_q, has_descriptor) {
            let corrected = self.meta[fuzzy_idx].title.clone();
            let hits = self.neighbors_of(fuzzy_idx, top_k);
            return SmartSearchOutput {
                hits,
                mode: "fuzzy".into(),
                corrected_title: Some(corrected),
                signals: Vec::new(),
                elapsed_ms: t0.elapsed().as_secs_f32() * 1000.0,
            };
        }

        let mut cand: Vec<usize> = (0..self.n)
            .filter(|&i| {
                let m = &self.meta[i];
                if let Some(mf) = media_filter {
                    if m.ty != mf {
                        return false;
                    }
                }
                if let Some((lo, hi)) = year_range {
                    if m.year < lo || m.year > hi {
                        return false;
                    }
                }
                if let Some(mr) = max_runtime {
                    if m.runtime == 0 || m.runtime > mr {
                        return false;
                    }
                }
                true
            })
            .collect();
        if cand.is_empty() {
            cand = (0..self.n).collect();
        }

        // 3. Explicit negation extraction (strips only the negated tone word from positive text)
        let mut neg_words: Vec<&str> = Vec::new();
        let mut skip_token = vec![false; tokens.len()];
        for i in 0..tokens.len().saturating_sub(1) {
            if matches!(tokens[i], "without" | "not" | "no" | "avoid" | "avoiding") {
                let nxt = tokens[i + 1].trim_matches(|c: char| !c.is_ascii_alphabetic());
                if neg_axes(nxt).is_some() {
                    neg_words.push(nxt);
                    skip_token[i] = true;
                    skip_token[i + 1] = true;
                }
            }
        }
        let pos_query: String =
            tokens.iter().enumerate().filter(|(i, _)| !skip_token[*i]).map(|(_, t)| *t).collect::<Vec<_>>().join(" ");

        // 4. Dense + BM25 on full positive raw query
        let qv = self.encode_query(&pos_query);
        let mut d_sub = Vec::with_capacity(cand.len());
        let mut d_min = f32::INFINITY;
        let mut d_max = f32::NEG_INFINITY;
        for &idx in &cand {
            let row = &self.doc_vecs[idx * self.dim..(idx + 1) * self.dim];
            let s = dot(row, &qv);
            if s < d_min {
                d_min = s;
            }
            if s > d_max {
                d_max = s;
            }
            d_sub.push(s);
        }
        let d_span = (d_max - d_min) + 1e-6;

        let b_all = self.bm25_scores(&pos_query);
        let mut b_sub = Vec::with_capacity(cand.len());
        let mut b_max = 0f32;
        for &idx in &cand {
            let s = b_all[idx];
            if s > b_max {
                b_max = s;
            }
            b_sub.push(s);
        }

        // Reciprocal Rank Fusion ranks
        let mut d_order: Vec<usize> = (0..cand.len()).collect();
        d_order.sort_by(|&a, &b| d_sub[b].total_cmp(&d_sub[a]));
        let mut rrf = vec![0f32; cand.len()];
        for (rank, &pos) in d_order.iter().enumerate() {
            rrf[pos] = 1.0 / (25.0 + (rank + 1) as f32);
        }
        if b_max > 0.0 {
            let mut b_order: Vec<usize> = (0..cand.len()).collect();
            b_order.sort_by(|&a, &b| b_sub[b].total_cmp(&b_sub[a]));
            for (rank, &pos) in b_order.iter().enumerate() {
                rrf[pos] += 0.80 / (25.0 + (rank + 1) as f32);
            }
        }
        let rrf_max = rrf.iter().copied().fold(0f32, f32::max) + 1e-6;

        // 5. Soft boosts (never hard deletes!) + collect human-readable intent signals for UI
        let want_old = tokens.iter().any(|&t| matches!(t, "old" | "older" | "vintage" | "classic" | "classics"));
        let want_recent = tokens.iter().any(|&t| matches!(t, "recent" | "newest" | "modern" | "latest"));
        let want_top = low.contains("top rated")
            || low.contains("top-rated")
            || low.contains("highest rated")
            || low.contains("highest-rated")
            || tokens.iter().any(|&t| matches!(t, "best" | "greatest" | "acclaimed" | "masterpiece" | "masterpieces"));
        let want_gem = low.contains("hidden gem")
            || low.contains("hidden gems")
            || tokens.iter().any(|&t| matches!(t, "underrated" | "overlooked"));

        let mut want_countries: Vec<&'static str> = Vec::new();
        let mut want_gmask = 0u32;
        let mut boost_axes: Vec<usize> = Vec::new();
        let mut anti_axes: Vec<usize> = Vec::new();
        let mut signals: Vec<SmartSignal> = Vec::new();
        let mut push_sig = |kind: &str, label: String| {
            if !signals.iter().any(|s| s.kind == kind && s.label == label) {
                signals.push(SmartSignal { kind: kind.into(), label });
            }
        };

        for (i, &t) in tokens.iter().enumerate() {
            if skip_token[i] {
                continue;
            }
            let clean = t.trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != '-');
            if let Some(c) = country_cue(clean) {
                if !want_countries.contains(&c) {
                    want_countries.push(c);
                    push_sig("country", country_label(c).into());
                }
            }
            want_gmask |= genre_cue_mask(clean);
            if let Some((b_ax, a_ax)) = tone_cues(clean) {
                if let Some(lbl) = tone_word_label(clean) {
                    push_sig("tone", lbl.into());
                }
                for &ax in b_ax {
                    if let Some(ai) = axis_index(ax) {
                        if !boost_axes.contains(&ai) {
                            boost_axes.push(ai);
                        }
                    }
                }
                for &ax in a_ax {
                    if let Some(ai) = axis_index(ax) {
                        if !anti_axes.contains(&ai) {
                            anti_axes.push(ai);
                        }
                    }
                }
            }
        }
        if want_old {
            push_sig("era", "Classic era".into());
        }
        if want_recent {
            push_sig("era", "Recent".into());
        }
        if let Some(yl) = year_label {
            push_sig("era", yl);
        }
        if let Some(mr) = max_runtime {
            push_sig("runtime", format!("Under {mr}m"));
        }
        if want_top {
            push_sig("quality", "Top rated".into());
        } else if want_gem {
            push_sig("quality", "Hidden gems".into());
        }
        if let Some(mf) = media_filter {
            let lbl = match mf {
                "anime" => "Anime",
                "movie" => "Movies",
                _ => "Shows",
            };
            push_sig("media", lbl.into());
        }
        for &w in &neg_words {
            push_sig("exclude", neg_word_label(w));
        }

        let neg_axis_groups: Vec<Vec<usize>> = neg_words
            .iter()
            .filter_map(|w| neg_axes(w))
            .map(|arr| arr.iter().filter_map(|a| axis_index(a)).collect())
            .collect();

        // 6. Final blended score
        let mut scored: Vec<(usize, f32)> = Vec::with_capacity(cand.len());
        for (pos, &idx) in cand.iter().enumerate() {
            let m = &self.meta[idx];
            let d_norm = (d_sub[pos] - d_min) / d_span;
            let b_norm = if b_max > 0.0 { b_sub[pos] / (b_max + 1e-6) } else { 0.0 };
            let rrf_norm = rrf[pos] / rrf_max;

            let mut soft = 0f32;
            if want_old && m.year > 1900 && m.year <= 1985 {
                soft += 0.22;
            }
            if want_recent && m.year >= 2022 {
                soft += 0.18;
            }
            if want_top {
                soft += 0.55 * m.acclaim + 0.28 * m.notability;
            } else if want_gem {
                soft += 0.28 * m.acclaim + 0.18 * (1.0 - m.notability);
            } else {
                soft += 0.14 * m.acclaim + 0.14 * m.notability;
            }
            if !want_countries.is_empty() && want_countries.contains(&m.country.as_str()) {
                soft += 0.20;
            }
            if want_gmask != 0 && (m.gmask & want_gmask) != 0 {
                soft += 0.18;
            }

            let mut tone_score = 0f32;
            if self.has_tones && self.n_tones > 0 {
                let trow = &self.tones[idx * self.n_tones..(idx + 1) * self.n_tones];
                if !boost_axes.is_empty() {
                    let avg = boost_axes.iter().map(|&a| trow[a]).sum::<f32>() / boost_axes.len() as f32;
                    tone_score += 0.30 * avg;
                }
                if !anti_axes.is_empty() {
                    let mx = anti_axes.iter().map(|&a| trow[a]).fold(0f32, f32::max);
                    tone_score -= 0.22 * mx;
                }
                for group in &neg_axis_groups {
                    let mx = group.iter().map(|&a| trow[a]).fold(0f32, f32::max);
                    tone_score -= 0.55 * mx;
                }
            }

            let total = 0.46 * d_norm + 0.26 * b_norm + 0.20 * rrf_norm + soft + tone_score;
            scored.push((idx, total));
        }

        scored.sort_by(|a, b| b.1.total_cmp(&a.1));
        let hits = scored.into_iter().take(top_k).map(|(i, s)| self.make_hit(i, s, false)).collect();
        SmartSearchOutput {
            hits,
            mode: "semantic".into(),
            corrected_title: None,
            signals,
            elapsed_ms: t0.elapsed().as_secs_f32() * 1000.0,
        }
    }

    fn neighbors_of(&self, anchor_idx: usize, top_k: usize) -> Vec<SmartHit> {
        let anchor_vec = &self.doc_vecs[anchor_idx * self.dim..(anchor_idx + 1) * self.dim];
        let anchor_norm = &self.norm_titles[anchor_idx];
        let mut scored: Vec<(usize, f32)> = (0..self.n)
            .map(|i| {
                if i == anchor_idx {
                    (i, 2.0)
                } else {
                    let row = &self.doc_vecs[i * self.dim..(i + 1) * self.dim];
                    let mut s = dot(row, anchor_vec);
                    // Keep direct franchise entries (e.g. "Attack on Titan: Chronicle") close behind the main title.
                    if anchor_norm.len() >= 5 && self.norm_titles[i].starts_with(anchor_norm.as_str()) {
                        s += 0.45;
                    }
                    (i, s)
                }
            })
            .collect();
        scored.sort_by(|a, b| b.1.total_cmp(&a.1));
        scored.into_iter().take(top_k).map(|(i, s)| self.make_hit(i, s, i == anchor_idx)).collect()
    }

    /// Fast (< 0.15 ms) title-prefix guard for mid-typing titles ("the dark kni", "lord of the rings").
    fn find_title_prefix(&self, norm_q: &str, has_descriptor: bool) -> Option<usize> {
        let q_len = norm_q.len();
        let q_words = norm_q.split_whitespace().count();
        if q_len < 4 || q_words == 0 || q_words > 6 {
            return None;
        }
        // Single-word vibe/country queries ("cozy", "dark", "korean") stay semantic;
        // single-word title prefixes need at least 5 chars and no vibe/descriptor match.
        if q_words == 1 && (q_len < 5 || has_descriptor) {
            return None;
        }
        // Multi-word queries containing a vibe word ("the dark kni") must be at least 7 chars
        // and match a notable title so "dark comedy" or "korean revenge" stays semantic.
        if has_descriptor && q_len < 7 {
            return None;
        }
        let min_notability = if has_descriptor { 0.35 } else { 0.0 };
        let mut best: Option<(usize, f32)> = None;
        for (i, nt) in self.norm_titles.iter().enumerate() {
            if nt.len() < q_len {
                continue;
            }
            let matched =
                nt.starts_with(norm_q) || nt.strip_prefix("the ").is_some_and(|rest| rest.starts_with(norm_q));
            if !matched {
                continue;
            }
            let m = &self.meta[i];
            if m.notability < min_notability {
                continue;
            }
            // Prefer closer length match + higher notability so "lord of the rings" picks Fellowship first.
            let closeness = q_len as f32 / nt.len().max(1) as f32;
            let rank = 0.55 * m.notability + 0.35 * closeness + 0.10 * m.acclaim;
            if best.is_none_or(|(_, bs)| rank > bs) {
                best = Some((i, rank));
            }
        }
        best.map(|(i, _)| i)
    }

    /// Fast typo-tolerant title lookup using ASCII letter-bitmask prefilter + Damerau-Levenshtein.
    fn find_fuzzy_title(&self, norm_q: &str, has_descriptor: bool) -> Option<usize> {
        let q_bytes = norm_q.as_bytes();
        let q_len = q_bytes.len();
        if !(4..=48).contains(&q_len) {
            return None;
        }
        let q_words = norm_q.split_whitespace().count();
        if q_words == 0 || q_words > 6 {
            return None;
        }
        // Never fuzzy-correct a single real concept/dictionary word ("cooking", "boxing", "horror")
        // into an unrelated 1-letter-away title like "Looking".
        if q_words == 1 {
            if let Some(pl) = self.postings.get(norm_q) {
                if pl.len() / 2 >= 5 {
                    return None;
                }
            }
        }
        let max_dist = if has_descriptor {
            if q_len >= 8 {
                1
            } else {
                return None;
            }
        } else {
            (q_len / 4).clamp(1, 3)
        };
        let q_mask = ascii_letter_mask(norm_q);
        let q_uniq = q_mask.count_ones();
        let min_shared = q_uniq.saturating_sub((max_dist as u32) * 2);

        let mut best: Option<(usize, f32)> = None;
        for (i, nt) in self.norm_titles.iter().enumerate() {
            let t_len = nt.len();
            if t_len < 4 || t_len.abs_diff(q_len) > max_dist {
                continue;
            }
            if (self.title_masks[i] & q_mask).count_ones() < min_shared {
                continue;
            }
            let dist = damerau_levenshtein(q_bytes, nt.as_bytes(), max_dist);
            if dist > max_dist {
                continue;
            }
            let denom = q_len.max(t_len) as f32;
            let sim = 1.0 - (dist as f32 / denom);
            if sim < 0.78 {
                continue;
            }
            let rank_score = sim + 0.06 * self.meta[i].notability + 0.03 * self.meta[i].acclaim;
            if best.is_none_or(|(_, bs)| rank_score > bs) {
                best = Some((i, rank_score));
            }
        }
        best.map(|(i, _)| i)
    }

    fn make_hit(&self, idx: usize, score: f32, exact_title: bool) -> SmartHit {
        let m = &self.meta[idx];
        SmartHit {
            id: m.id.clone(),
            tmdb_id: m.tmdb,
            anilist_id: m.anilist,
            title: m.title.clone(),
            media_type: m.ty.clone(),
            year: m.year,
            runtime: m.runtime,
            genres: genres_from_mask(m.gmask),
            score,
            exact_title,
        }
    }
}

fn ascii_letter_mask(s: &str) -> u32 {
    let mut mask = 0u32;
    for b in s.bytes() {
        if b.is_ascii_lowercase() {
            mask |= 1u32 << (b - b'a');
        }
    }
    mask
}

/// Optimal String Alignment (Damerau-Levenshtein) distance with early exit when > `max_dist`.
fn damerau_levenshtein(a: &[u8], b: &[u8], max_dist: usize) -> usize {
    let la = a.len();
    let lb = b.len();
    if la.abs_diff(lb) > max_dist {
        return max_dist + 1;
    }
    let mut prev2 = vec![0usize; lb + 1];
    let mut prev1: Vec<usize> = (0..=lb).collect();
    let mut curr = vec![0usize; lb + 1];
    for i in 1..=la {
        curr[0] = i;
        let mut row_min = curr[0];
        for j in 1..=lb {
            let cost = usize::from(a[i - 1] != b[j - 1]);
            let mut val = (prev1[j] + 1).min(curr[j - 1] + 1).min(prev1[j - 1] + cost);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                val = val.min(prev2[j - 2] + 1);
            }
            curr[j] = val;
            if val < row_min {
                row_min = val;
            }
        }
        if row_min > max_dist {
            return max_dist + 1;
        }
        std::mem::swap(&mut prev2, &mut prev1);
        std::mem::swap(&mut prev1, &mut curr);
    }
    prev1[lb]
}

fn country_label(code: &str) -> &'static str {
    match code {
        "KR" => "Korean",
        "JP" => "Japanese",
        "FR" => "French",
        "GB" => "British",
        "DE" => "German",
        "ES" => "Spanish",
        "IT" => "Italian",
        "BR" => "Brazilian",
        "IN" => "Indian",
        _ => "International",
    }
}

fn tone_word_label(word: &str) -> Option<&'static str> {
    Some(match word {
        "comforting" | "comfort" => "Comforting",
        "cozy" => "Cozy",
        "heartwarming" => "Heartwarming",
        "wholesome" => "Wholesome",
        "feel-good" | "feelgood" => "Feel-good",
        "funny" | "hilarious" => "Funny",
        "fun" => "Fun",
        "lighthearted" => "Lighthearted",
        "dark" | "darker" => "Dark",
        "bleak" => "Bleak",
        "depressing" => "Depressing",
        "scary" | "terrifying" => "Scary",
        "gory" => "Gory",
        "violent" | "fighting" => "Action-heavy",
        "slow" => "Slow burn",
        "mind-bending" | "twisty" => "Mind-bending",
        "psychological" => "Psychological",
        "romantic" => "Romantic",
        "christmas" | "holiday" => "Holiday",
        "whodunit" => "Whodunit",
        "heist" => "Heist",
        "revenge" => "Revenge",
        "underdog" => "Underdog",
        "steampunk" | "cyberpunk" => "Cyberpunk",
        "politics" | "political" => "Political",
        "survival" => "Survival",
        "trapped" => "Claustrophobic",
        "sad" => "Emotional",
        "emotional" => "Emotional",
        _ => return None,
    })
}

fn neg_word_label(word: &str) -> String {
    match word {
        "scary" | "horror" => "Not scary".into(),
        "gore" | "gory" => "No gore".into(),
        "violent" | "violence" => "No violence".into(),
        "fighting" | "fights" | "combat" => "No fighting".into(),
        "action" => "No heavy action".into(),
        "depressing" => "Not depressing".into(),
        "sad" => "Not sad".into(),
        "bleak" => "Not bleak".into(),
        "dark" => "Not dark".into(),
        "romance" | "romantic" => "No romance".into(),
        "slow" => "Not slow".into(),
        other => format!("No {other}"),
    }
}

#[inline]
fn dot(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b.iter()).map(|(&x, &y)| x * y).sum()
}

fn zlib_decompress(bytes: &[u8]) -> Result<Vec<u8>, String> {
    let mut dec = ZlibDecoder::new(bytes);
    let mut out = Vec::new();
    dec.read_to_end(&mut out).map_err(|e| format!("zlib: {e}"))?;
    Ok(out)
}

/// Decides whether a user's query looks like a descriptive/natural-language search
/// where semantic smart search should lead ahead of literal title search.
pub fn should_lead_with_smart(query: &str, live_movies: &[MetaPreview], live_series: &[MetaPreview]) -> bool {
    let raw = query.trim();
    if raw.is_empty() {
        return false;
    }
    let norm_q = norm_title(raw);
    let words: Vec<&str> = norm_q.split_whitespace().filter(|w| w.len() > 1).collect();

    // If any of the top 3 live movie/series hits has an exact or full-word title match
    // (e.g. "The Godfather", "Scary Movie", "No Country for Old Men"), literal search leads!
    let live_has_strong_title = live_movies.iter().take(3).chain(live_series.iter().take(3)).any(|m| {
        let nt = norm_title(&m.name);
        nt == norm_q || (!words.is_empty() && words.iter().all(|w| nt.contains(w)))
    });

    if live_has_strong_title {
        return false;
    }

    // Live search found nothing matching the title -> smart search shines!
    if live_movies.is_empty() && live_series.is_empty() {
        return true;
    }

    // Multi-word natural-language queries with tone, negation, era, sort, or >= 3 words
    let low = raw.to_lowercase();
    let has_smart_signal = words.len() >= 3
        || low.split_whitespace().any(|w| {
            tone_cues(w).is_some()
                || country_cue(w).is_some()
                || parse_decade(w).is_some()
                || matches!(w, "old" | "older" | "vintage" | "classic" | "best" | "without" | "not")
        })
        || low.contains("top rated")
        || low.contains("hidden gem");

    has_smart_signal
}

// ---------------------------------------------------------------------------
// Async cached handle (`SmartSearch`), mirroring `polar_anime::AnimeLists`.
// ---------------------------------------------------------------------------

struct State {
    index: Option<Arc<SmartSearchIndex>>,
    loaded_from: Option<SystemTime>,
    failed_at: Option<SystemTime>,
}

fn resolve_remote_url(override_env: Option<&str>) -> Option<String> {
    match override_env.map(str::trim) {
        Some("") | None => Some(DEFAULT_URL.to_string()),
        Some(v) if matches!(v.to_ascii_lowercase().as_str(), "off" | "none" | "false" | "0") => None,
        Some(v) => Some(v.to_string()),
    }
}

/// Async handle to the cached local `polar-search-v1.bin` index.
#[derive(Clone)]
pub struct SmartSearch {
    cache_dir: PathBuf,
    http: reqwest::Client,
    remote_url: Option<String>,
    state: Arc<RwLock<State>>,
    download_lock: Arc<Mutex<()>>,
}

impl SmartSearch {
    pub fn with_client(cache_dir: PathBuf, http: reqwest::Client) -> Self {
        let env_url = std::env::var("POLAR_SMART_SEARCH_URL").ok();
        let remote_url = resolve_remote_url(env_url.as_deref());
        Self {
            cache_dir,
            http,
            remote_url,
            state: Arc::new(RwLock::new(State { index: None, loaded_from: None, failed_at: None })),
            download_lock: Arc::new(Mutex::new(())),
        }
    }

    pub fn path(&self) -> PathBuf {
        if let Ok(override_path) = std::env::var("POLAR_SMART_SEARCH_INDEX") {
            let p = PathBuf::from(override_path.trim());
            if !p.as_os_str().is_empty() {
                return p;
            }
        }
        self.cache_dir.join(FILE)
    }

    /// Loads the cached index into memory if present, downloads it if missing, and refreshes it
    /// once the cached copy is older than [`TTL`].
    pub async fn warm(&self) {
        let loaded = self.ensure_loaded(true).await;
        if loaded.is_some() {
            let stale =
                self.state.read().await.loaded_from.and_then(|t| t.elapsed().ok()).is_some_and(|age| age >= TTL);
            if stale && self.path().starts_with(&self.cache_dir) {
                self.refresh_from_remote().await;
            }
        }
    }

    /// Searches the local index if loaded, returning up to `top_k` hits in < 2 ms.
    /// Never blocks on a network download; triggers a background download if the bundle isn't cached yet.
    pub async fn search(&self, query: &str, top_k: usize) -> Vec<SmartHit> {
        let Some(idx) = self.ensure_loaded(false).await else {
            return Vec::new();
        };
        idx.search(query, top_k)
    }

    /// Searches the local index if loaded, returning hits + structured intent signals & typo correction.
    /// Never blocks on a network download; triggers a background download if the bundle isn't cached yet.
    pub async fn search_detailed(&self, query: &str, top_k: usize) -> SmartSearchOutput {
        let Some(idx) = self.ensure_loaded(false).await else {
            return SmartSearchOutput {
                hits: Vec::new(),
                mode: "semantic".into(),
                corrected_title: None,
                signals: Vec::new(),
                elapsed_ms: 0.0,
            };
        };
        idx.search_detailed(query, top_k)
    }

    /// Number of titles currently loaded (0 when no bundle is cached yet).
    pub async fn count(&self) -> usize {
        self.state.read().await.index.as_ref().map_or(0, |i| i.len())
    }

    /// Size of the cached index file in bytes (0 if absent), for Settings → About → Cache.
    pub async fn size(&self) -> u64 {
        tokio::fs::metadata(self.path()).await.map_or(0, |m| m.len())
    }

    /// Deletes the cached index file and drops the in-memory copy.
    pub async fn clear(&self) {
        let p = self.path();
        // Don't delete an explicit dev override file outside the cache dir.
        if p.starts_with(&self.cache_dir) {
            let _ = tokio::fs::remove_file(&p).await;
        }
        let mut st = self.state.write().await;
        st.index = None;
        st.loaded_from = None;
        st.failed_at = None;
    }

    async fn ensure_loaded(&self, await_download: bool) -> Option<Arc<SmartSearchIndex>> {
        let path = self.path();
        let disk_mtime = tokio::fs::metadata(&path).await.ok().and_then(|m| m.modified().ok());

        // Fast path: already loaded and file on disk hasn't changed
        {
            let st = self.state.read().await;
            if let Some(idx) = &st.index {
                let stale_on_disk = disk_mtime.is_some() && disk_mtime != st.loaded_from;
                if !stale_on_disk {
                    return Some(Arc::clone(idx));
                }
            } else if disk_mtime.is_none() {
                if let Some(failed) = st.failed_at {
                    if failed.elapsed().unwrap_or_default() < RETRY {
                        return None;
                    }
                }
            }
        }

        // Load from disk if present
        if let Some(mtime) = disk_mtime {
            match load_index_blocking(path.clone()).await {
                Ok(idx) => {
                    let arc = Arc::new(idx);
                    tracing::info!("smart search index loaded ({} titles) from {}", arc.len(), path.display());
                    let mut st = self.state.write().await;
                    st.index = Some(Arc::clone(&arc));
                    st.loaded_from = Some(mtime);
                    st.failed_at = None;
                    return Some(arc);
                }
                Err(e) => {
                    tracing::warn!("failed to parse smart search index {}: {e}", path.display());
                }
            }
        }

        if self.remote_url.is_none() {
            let mut st = self.state.write().await;
            st.failed_at = Some(SystemTime::now());
            return None;
        }

        if await_download {
            self.refresh_from_remote().await
        } else {
            // Spawn a single background download so interactive queries never stall on HTTP.
            if self.download_lock.try_lock().is_ok() {
                let me = self.clone();
                tokio::spawn(async move {
                    let _ = me.refresh_from_remote().await;
                });
            }
            None
        }
    }

    async fn refresh_from_remote(&self) -> Option<Arc<SmartSearchIndex>> {
        let url = self.remote_url.as_deref()?;
        let _guard = self.download_lock.lock().await;
        let path = self.path();

        // Re-check retry window under the lock so concurrent callers don't hammer the endpoint.
        {
            let st = self.state.read().await;
            if let Some(failed) = st.failed_at {
                if failed.elapsed().unwrap_or_default() < RETRY {
                    return st.index.as_ref().map(Arc::clone);
                }
            }
        }

        match self.download_bundle(url, &path).await {
            Ok(idx) => {
                let arc = Arc::new(idx);
                tracing::info!("smart search index downloaded ({} titles) to {}", arc.len(), path.display());
                let mtime = tokio::fs::metadata(&path).await.ok().and_then(|m| m.modified().ok());
                let mut st = self.state.write().await;
                st.index = Some(Arc::clone(&arc));
                st.loaded_from = mtime;
                st.failed_at = None;
                Some(arc)
            }
            Err(e) => {
                tracing::warn!("smart search bundle download failed: {e}");
                let mut st = self.state.write().await;
                st.failed_at = Some(SystemTime::now());
                st.index.as_ref().map(Arc::clone)
            }
        }
    }

    async fn download_bundle(&self, url: &str, dest: &Path) -> Result<SmartSearchIndex, String> {
        let resp = self.http.get(url).send().await.map_err(|e| e.without_url().to_string())?;
        if !resp.status().is_success() {
            return Err(format!("HTTP {}", resp.status()));
        }
        let bytes = resp.bytes().await.map_err(|e| e.without_url().to_string())?;
        let parsed = tokio::task::spawn_blocking(move || SmartSearchIndex::from_bytes(&bytes).map(|i| (i, bytes)))
            .await
            .map_err(|e| format!("join: {e}"))??;
        let (index, raw_bytes) = parsed;
        if let Some(parent) = dest.parent() {
            let _ = tokio::fs::create_dir_all(parent).await;
        }
        let tmp = dest.with_extension("bin.tmp");
        if tokio::fs::write(&tmp, &raw_bytes).await.is_ok() {
            let _ = tokio::fs::rename(&tmp, dest).await;
        }
        Ok(index)
    }
}

async fn load_index_blocking(path: PathBuf) -> Result<SmartSearchIndex, String> {
    tokio::task::spawn_blocking(move || {
        let bytes = std::fs::read(&path).map_err(|e| format!("read: {e}"))?;
        SmartSearchIndex::from_bytes(&bytes)
    })
    .await
    .map_err(|e| format!("join: {e}"))?
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::write::ZlibEncoder;
    use flate2::Compression;
    use std::io::Write;

    fn z(data: &[u8]) -> Vec<u8> {
        let mut e = ZlibEncoder::new(Vec::new(), Compression::fast());
        e.write_all(data).unwrap();
        e.finish().unwrap()
    }

    fn build_fixture_index() -> SmartSearchIndex {
        // Minimal synthetic PSRC v1 binary with 5 distinct titles (no real copyrighted assets).
        let dim = 4usize;
        let n_tones = 32usize;

        let meta_json = serde_json::json!([
            {
                "id": "tt0000001", "title": "The Jersey Boss", "type": "series",
                "year": 1999, "runtime": 55, "country": "US", "gmask": (1 << 4) | (1 << 6),
                "acclaim": 0.96, "notability": 0.95
            },
            {
                "id": "tt0000002", "title": "Holiday Hearth", "type": "movie",
                "year": 1990, "runtime": 98, "country": "US", "gmask": (1 << 3) | (1 << 7),
                "acclaim": 0.85, "notability": 0.90
            },
            {
                "id": "tt0000003", "title": "Midnight Holiday Slasher", "type": "movie",
                "year": 2024, "runtime": 95, "country": "US", "gmask": (1 << 10),
                "acclaim": 0.60, "notability": 0.70
            },
            {
                "id": "tt0000004", "title": "Walls of Humanity", "type": "anime",
                "year": 2013, "runtime": 24, "country": "JP", "gmask": (1 << 0) | (1 << 2),
                "acclaim": 0.93, "notability": 0.92
            },
            {
                "id": "tt0000005", "title": "Archive of 1945", "type": "movie",
                "year": 1973, "runtime": 90, "country": "GB", "gmask": (1 << 5) | (1 << 16),
                "acclaim": 0.92, "notability": 0.75
            },
            {
                "id": "tt0000006", "title": "No Country for Old Men", "type": "movie",
                "year": 2007, "runtime": 122, "country": "US", "gmask": (1 << 4) | (1 << 15),
                "acclaim": 0.94, "notability": 0.90
            }
        ]);
        let meta_blob = z(meta_json.to_string().as_bytes());

        // 4-dim orthogonal int4 doc vectors
        let raw_vecs: [[f32; 4]; 6] = [
            [1.0, 0.0, 0.0, 0.0], // Jersey Boss (crime/mob)
            [0.0, 1.0, 0.0, 0.0], // Holiday Hearth (cozy christmas)
            [0.0, 0.9, 0.4, 0.0], // Holiday Slasher (christmas + horror)
            [0.0, 0.0, 1.0, 0.0], // Walls of Humanity (anime)
            [0.0, 0.0, 0.0, 1.0], // Archive of 1945 (war doc)
            [0.9, 0.0, 0.0, 0.2], // No Country for Old Men
        ];
        let mut vec_blob = Vec::new();
        let mut scales = Vec::new();
        for v in &raw_vecs {
            let mx = v.iter().map(|x| x.abs()).fold(0f32, f32::max).max(1e-6);
            let s = mx / 7.0;
            scales.push(s);
            let q: Vec<u8> = v.iter().map(|&x| ((x / s).round().clamp(-7.0, 7.0) as i8 + 8) as u8).collect();
            vec_blob.push((q[0] << 4) | q[1]);
            vec_blob.push((q[2] << 4) | q[3]);
        }
        for s in scales {
            vec_blob.extend_from_slice(&s.to_le_bytes());
        }

        // 32-axis tone table
        let mut tone_blob = vec![0u8; 6 * n_tones];
        // Holiday Hearth: comforting=250, cozy=245, christmas_holiday=250
        tone_blob[n_tones + axis_index("comforting").unwrap()] = 250;
        tone_blob[n_tones + axis_index("cozy").unwrap()] = 245;
        tone_blob[n_tones + axis_index("christmas_holiday").unwrap()] = 250;
        // Holiday Slasher: scary=250, gory=245, christmas_holiday=250
        tone_blob[2 * n_tones + axis_index("scary").unwrap()] = 250;
        tone_blob[2 * n_tones + axis_index("gory").unwrap()] = 245;
        tone_blob[2 * n_tones + axis_index("christmas_holiday").unwrap()] = 250;

        let bm25_json = serde_json::json!({
            "avgdl": 5.0,
            "doc_lens": [5, 5, 5, 5, 5, 5],
            "postings": {
                "new": [0, 1],
                "jersey": [0, 1],
                "mob": [0, 1],
                "boss": [0, 1],
                "christmas": [1, 1, 2, 1],
                "comfort": [1, 1],
                "humanity": [3, 1],
                "wall": [3, 1],
                "war": [4, 1],
                "documentary": [4, 1]
            }
        });
        let bm25_blob = z(bm25_json.to_string().as_bytes());

        let tok_json = serde_json::json!({
            "model": {
                "type": "WordPiece",
                "unk_token": "[UNK]",
                "continuing_subword_prefix": "##",
                "vocab": {
                    "[UNK]": 0, "new": 1, "jersey": 2, "mob": 3, "boss": 4,
                    "comforting": 5, "christmas": 6, "movie": 7, "scary": 8,
                    "anime": 9, "humanity": 10, "behind": 11, "walls": 12,
                    "old": 13, "documentary": 14, "war": 15
                }
            }
        })
        .to_string();
        let tok_bytes = tok_json.as_bytes();
        let vocab_size = 16usize;
        let mut vocab_raw = Vec::new();
        vocab_raw.extend_from_slice(&(tok_bytes.len() as u32).to_le_bytes());
        vocab_raw.extend_from_slice(tok_bytes);
        vocab_raw.extend_from_slice(&(vocab_size as u32).to_le_bytes());
        let mut weights = vec![0i8; vocab_size * dim];
        for id in [1, 2, 3, 4] {
            weights[id * dim] = 127;
        }
        for id in [5, 6] {
            weights[id * dim + 1] = 127;
        }
        for id in [9, 10, 11, 12] {
            weights[id * dim + 2] = 127;
        }
        for id in [13, 14, 15] {
            weights[id * dim + 3] = 127;
        }
        vocab_raw.extend(weights.iter().map(|&w| w as u8));
        for _ in 0..vocab_size {
            vocab_raw.extend_from_slice(&(1.0f32 / 127.0).to_le_bytes());
        }
        let vocab_blob = z(&vocab_raw);

        let mut file = Vec::new();
        file.extend_from_slice(MAGIC);
        file.extend_from_slice(&VERSION.to_le_bytes());
        file.extend_from_slice(&(6u32).to_le_bytes());
        file.extend_from_slice(&(dim as u16).to_le_bytes());
        file.extend_from_slice(&(n_tones as u16).to_le_bytes());
        file.extend_from_slice(&(meta_blob.len() as u32).to_le_bytes());
        file.extend_from_slice(&(vec_blob.len() as u32).to_le_bytes());
        file.extend_from_slice(&(tone_blob.len() as u32).to_le_bytes());
        file.extend_from_slice(&(bm25_blob.len() as u32).to_le_bytes());
        file.extend_from_slice(&(vocab_blob.len() as u32).to_le_bytes());
        file.extend_from_slice(&meta_blob);
        file.extend_from_slice(&vec_blob);
        file.extend_from_slice(&tone_blob);
        file.extend_from_slice(&bm25_blob);
        file.extend_from_slice(&vocab_blob);

        SmartSearchIndex::from_bytes(&file).expect("valid PSRC binary")
    }

    #[test]
    fn new_jersey_mob_boss_never_filtered_by_word_new() {
        let idx = build_fixture_index();
        let hits = idx.search("new jersey mob boss", 3);
        assert_eq!(hits[0].id, "tt0000001");
        assert_eq!(hits[0].year, 1999);
    }

    #[test]
    fn tone_and_negation_separate_cozy_from_scary_christmas() {
        let idx = build_fixture_index();
        let cozy = idx.search("comforting christmas movie", 2);
        assert_eq!(cozy[0].id, "tt0000002");

        let not_scary = idx.search("christmas movie not scary", 2);
        assert_eq!(not_scary[0].id, "tt0000002");
        assert!(not_scary[0].score > not_scary[1].score + 0.3);
    }

    #[test]
    fn anime_premise_and_exact_title_guard() {
        let idx = build_fixture_index();
        let anime = idx.search("anime humanity behind walls", 2);
        assert_eq!(anime[0].id, "tt0000004");
        assert_eq!(anime[0].media_type, "anime");

        let exact = idx.search("No Country for Old Men", 2);
        assert_eq!(exact[0].id, "tt0000006");
        assert!(exact[0].exact_title);
    }

    #[test]
    fn old_war_doc_soft_boost_works() {
        let idx = build_fixture_index();
        let hits = idx.search("old documentary with war", 2);
        assert_eq!(hits[0].id, "tt0000005");
    }

    #[test]
    fn intent_router_protects_literal_titles_and_routes_vibes_to_smart() {
        let godfather = MetaPreview {
            id: "tt0068646".into(),
            ty: "movie".into(),
            name: "The Godfather".into(),
            poster: None,
            background: None,
            logo: None,
            logos: Vec::new(),
            description: None,
            release_info: Some("1972".into()),
            imdb_rating: None,
            genres: Vec::new(),
            certification: None,
        };
        assert!(!should_lead_with_smart("The Godfather", std::slice::from_ref(&godfather), &[]));
        assert!(should_lead_with_smart("comforting christmas movie", std::slice::from_ref(&godfather), &[]));
        assert!(should_lead_with_smart("new jersey mob boss", &[], &[]));
    }

    #[test]
    fn fuzzy_title_catches_typos_and_signals_extract_cleanly() {
        let idx = build_fixture_index();
        let typo = idx.search_detailed("wals of humanty", 3);
        assert_eq!(typo.mode, "fuzzy");
        assert_eq!(typo.corrected_title.as_deref(), Some("Walls of Humanity"));
        assert_eq!(typo.hits[0].id, "tt0000004");
        assert_eq!(typo.hits[0].media_type, "anime");

        let detailed = idx.search_detailed("christmas movie not scary", 2);
        assert_eq!(detailed.mode, "semantic");
        assert!(detailed.signals.iter().any(|s| s.kind == "tone" && s.label == "Holiday"));
        assert!(detailed.signals.iter().any(|s| s.kind == "exclude" && s.label == "Not scary"));

        // In-progress title prefix stays in exact/title mode so literal typing never triggers semantic chrome.
        let prefix = idx.search_detailed("walls of hum", 2);
        assert_eq!(prefix.mode, "exact");
        assert!(prefix.signals.is_empty());
        assert_eq!(prefix.hits[0].id, "tt0000004");
    }

    #[test]
    fn resolve_remote_url_defaults_overrides_and_disables() {
        assert_eq!(resolve_remote_url(None).as_deref(), Some(DEFAULT_URL));
        assert_eq!(resolve_remote_url(Some("   ")).as_deref(), Some(DEFAULT_URL));
        assert_eq!(
            resolve_remote_url(Some("https://cdn.example.com/polar-search-v1.bin")).as_deref(),
            Some("https://cdn.example.com/polar-search-v1.bin")
        );
        for off in ["off", "OFF", "none", "false", "0"] {
            assert_eq!(resolve_remote_url(Some(off)), None);
        }
    }

    #[test]
    #[ignore = "needs POLAR_SMART_SEARCH_INDEX pointing to a compiled polar-search-v1.bin"]
    fn live_binary_smoke() {
        let path = std::env::var("POLAR_SMART_SEARCH_INDEX").expect("POLAR_SMART_SEARCH_INDEX");
        let t_load = std::time::Instant::now();
        let bytes = std::fs::read(&path).expect("read index");
        let idx = SmartSearchIndex::from_bytes(&bytes).expect("parse PSRC");
        println!("Loaded {} titles in {:.1} ms", idx.len(), t_load.elapsed().as_secs_f64() * 1000.0);

        for q in [
            "atark on titan",
            "spriited away",
            "breking bad",
            "new jersey mob boss",
            "anime humanity behind walls",
            "comforting christmas movie",
            "christmas movie not scary",
            "fun sci-fi movie not depressing",
            "cozy anime without fighting",
            "old documentary with war",
            "top rated crime movie",
            "slow burn korean revenge thriller",
            "no country for old men",
        ] {
            let out = idx.search_detailed(q, 5);
            let list: Vec<String> =
                out.hits.iter().map(|h| format!("{} [{}] ({})", h.title, h.media_type, h.year)).collect();
            let sigs: Vec<String> = out.signals.iter().map(|s| format!("{}:{}", s.kind, s.label)).collect();
            let extra = match &out.corrected_title {
                Some(c) => format!(" [fuzzy->{c}]"),
                None if !sigs.is_empty() => format!(" [{}]", sigs.join(", ")),
                None => String::new(),
            };
            println!("  [{:5.2} ms] {:34} -> {}{}", out.elapsed_ms, q, list.join(" | "), extra);
        }
    }
}
