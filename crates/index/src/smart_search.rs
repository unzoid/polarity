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

const STOPWORDS: &str = "a an the and or but of in on at to for with about by from as is are was were be been it its \
this that these those i me my you your we they them something some any really very just want watch looking find give";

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

impl SmartSearchOutput {
    fn empty() -> Self {
        Self { hits: Vec::new(), mode: "semantic".into(), corrected_title: None, signals: Vec::new(), elapsed_ms: 0.0 }
    }

    fn finish(
        hits: Vec<SmartHit>,
        mode: &str,
        corrected_title: Option<String>,
        signals: Vec<SmartSignal>,
        t0: std::time::Instant,
    ) -> Self {
        Self { hits, mode: mode.into(), corrected_title, signals, elapsed_ms: t0.elapsed().as_secs_f32() * 1000.0 }
    }
}

impl SmartHit {
    /// Converts a local smart-search hit into a [`MetaPreview`] with Metahub artwork,
    /// identical to Cinemeta previews so cards render immediately with zero extra TMDB calls.
    pub fn to_meta_preview(&self) -> MetaPreview {
        MetaPreview {
            id: self.id.clone(),
            ty: if self.media_type == "movie" { "movie" } else { "series" }.to_string(),
            name: self.title.clone(),
            poster: Some(format!("https://images.metahub.space/poster/medium/{}/img", self.id)),
            background: Some(format!("https://images.metahub.space/background/large/{}/img", self.id)),
            release_info: (self.year > 0).then(|| self.year.to_string()),
            genres: self.genres.clone(),
            ..Default::default()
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
            out.extend(self.unk_id);
            return;
        }
        if let Some(&id) = self.vocab.get(word) {
            out.push(id);
            return;
        }
        let starts: Vec<usize> = word.char_indices().map(|(i, _)| i).chain([word.len()]).collect();
        let (mut s, mut sub_ids, mut buf) = (0usize, Vec::new(), String::new());
        while s + 1 < starts.len() {
            let found = ((s + 1)..starts.len()).rev().find_map(|e| {
                let slice = &word[starts[s]..starts[e]];
                let cand = if s == 0 {
                    slice
                } else {
                    buf.clear();
                    buf.push_str(&self.prefix);
                    buf.push_str(slice);
                    buf.as_str()
                };
                self.vocab.get(cand).map(|&id| (id, e))
            });
            match found {
                Some((id, next)) => {
                    sub_ids.push(id);
                    s = next;
                }
                None => {
                    out.extend(self.unk_id);
                    return;
                }
            }
        }
        out.extend(sub_ids);
    }
}

fn is_cjk(c: char) -> bool {
    matches!(c as u32, 0x4E00..=0x9FFF | 0x3400..=0x4DBF | 0x3040..=0x30FF | 0xAC00..=0xD7AF)
}

fn bert_pre_tokenize(text: &str) -> Vec<String> {
    let (mut out, mut cur) = (Vec::new(), String::new());
    let flush = |cur: &mut String, out: &mut Vec<String>| {
        if !cur.is_empty() {
            out.push(std::mem::take(cur));
        }
    };
    for ch in text.chars() {
        if ch.is_control() && !matches!(ch, '\t' | '\n' | '\r') {
            continue;
        }
        if ch.is_whitespace() {
            flush(&mut cur, &mut out);
        } else if ch.is_ascii_punctuation() || is_cjk(ch) {
            flush(&mut cur, &mut out);
            cur.extend(ch.to_lowercase());
            flush(&mut cur, &mut out);
        } else {
            cur.extend(ch.to_lowercase());
        }
    }
    flush(&mut cur, &mut out);
    out
}

fn bm25_tokenize(text: &str) -> Vec<String> {
    let (mut out, mut cur) = (Vec::new(), String::new());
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
    if t.len() <= 1 || STOPWORDS.split(' ').any(|w| w == t) {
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

fn tone_cue(word: &str) -> Option<(&'static str, &'static [&'static str], &'static [&'static str])> {
    Some(match word {
        "comforting" | "comfort" => {
            ("Comforting", &["comforting", "cozy", "heartwarming"], &["scary", "gory", "bleak"])
        }
        "cozy" => ("Cozy", &["cozy", "comforting", "heartwarming"], &["scary", "gory", "violent"]),
        "heartwarming" => ("Heartwarming", &["heartwarming", "comforting"], &["bleak", "gory"]),
        "wholesome" => ("Wholesome", &["comforting", "family_friendly", "heartwarming"], &["gory", "dark", "scary"]),
        "feel-good" | "feelgood" => {
            ("Feel-good", &["comforting", "heartwarming", "crowd_pleaser"], &["bleak", "scary"])
        }
        "funny" | "hilarious" => ("Funny", &["funny"], &["bleak"]),
        "fun" => ("Fun", &["funny", "crowd_pleaser", "fast_paced"], &["bleak", "gory"]),
        "lighthearted" => ("Lighthearted", &["comforting", "funny", "cozy"], &["dark", "bleak", "scary"]),
        "dark" | "darker" => ("Dark", &["dark", "psychological"], &["cozy", "family_friendly"]),
        "bleak" => ("Bleak", &["bleak", "dark"], &["comforting", "cozy"]),
        "depressing" => ("Depressing", &["bleak", "tearjerker"], &["comforting", "funny"]),
        "scary" | "terrifying" => ("Scary", &["scary"], &["comforting", "cozy"]),
        "gory" => ("Gory", &["gory", "violent"], &["family_friendly", "cozy"]),
        "violent" | "fighting" => ("Action-heavy", &["violent", "intense_action"], &["cozy", "family_friendly"]),
        "slow" => ("Slow burn", &["slow_burn"], &["fast_paced"]),
        "mind-bending" | "twisty" => ("Mind-bending", &["mind_bending", "psychological"], &[]),
        "psychological" => ("Psychological", &["psychological"], &[]),
        "romantic" => ("Romantic", &["romantic"], &[]),
        "christmas" | "holiday" => ("Holiday", &["christmas_holiday"], &[]),
        "whodunit" => ("Whodunit", &["whodunit"], &[]),
        "heist" => ("Heist", &["heist"], &[]),
        "revenge" => ("Revenge", &["revenge"], &[]),
        "underdog" => ("Underdog", &["underdog"], &[]),
        "steampunk" | "cyberpunk" => ("Cyberpunk", &["cyberpunk_steampunk"], &[]),
        "politics" | "political" => ("Political", &["political_intrigue"], &[]),
        "survival" => ("Survival", &["survival"], &[]),
        "trapped" => ("Claustrophobic", &["single_location", "survival"], &[]),
        "sad" => ("Emotional", &["tearjerker", "bleak"], &["funny"]),
        "emotional" => ("Emotional", &["tearjerker", "heartwarming"], &[]),
        _ => return None,
    })
}

fn neg_cue(word: &str) -> Option<(&'static str, &'static [&'static str])> {
    Some(match word {
        "scary" | "horror" => ("Not scary", &["scary", "gory"]),
        "gore" | "gory" => ("No gore", &["gory"]),
        "violent" | "violence" => ("No violence", &["violent", "gory", "intense_action"]),
        "fighting" | "fights" | "combat" => ("No fighting", &["violent", "intense_action"]),
        "action" => ("No heavy action", &["intense_action", "violent"]),
        "depressing" => ("Not depressing", &["bleak", "dark", "tearjerker"]),
        "sad" => ("Not sad", &["bleak", "tearjerker"]),
        "bleak" => ("Not bleak", &["bleak", "dark"]),
        "dark" => ("Not dark", &["dark", "bleak", "scary"]),
        "romance" | "romantic" => ("No romance", &["romantic"]),
        "slow" => ("Not slow", &["slow_burn"]),
        _ => return None,
    })
}

fn country_cue(word: &str) -> Option<(&'static str, &'static str)> {
    Some(match word {
        "korean" => ("KR", "Korean"),
        "japanese" => ("JP", "Japanese"),
        "french" => ("FR", "French"),
        "british" | "uk" => ("GB", "British"),
        "german" => ("DE", "German"),
        "spanish" => ("ES", "Spanish"),
        "italian" => ("IT", "Italian"),
        "brazilian" => ("BR", "Brazilian"),
        "indian" | "bollywood" => ("IN", "Indian"),
        _ => return None,
    })
}

fn genre_cue_mask(word: &str) -> u32 {
    let bit = |name: &str| CANONICAL_GENRES.iter().position(|&g| g == name).map_or(0, |i| 1u32 << i);
    match word {
        "romcom" | "romcoms" | "rom-com" | "rom-coms" => bit("Romance") | bit("Comedy"),
        _ => {
            const MAP: &[(&str, &str)] = &[
                ("action", "Action"),
                ("adventure", "Adventure"),
                ("animation animated", "Animation"),
                ("comedy comedies sitcom", "Comedy"),
                ("crime noir", "Crime"),
                ("documentary documentaries doc docs", "Documentary"),
                ("drama dramas", "Drama"),
                ("family", "Family"),
                ("fantasy", "Fantasy"),
                ("history historical", "History"),
                ("horror slasher", "Horror"),
                ("music musical", "Music"),
                ("mystery mysteries whodunit", "Mystery"),
                ("romance romantic", "Romance"),
                ("sci-fi scifi", "Sci-Fi"),
                ("thriller thrillers suspense", "Thriller"),
                ("war", "War"),
                ("western westerns", "Western"),
            ];
            MAP.iter().find_map(|&(ws, g)| ws.split(' ').any(|w| w == word).then(|| bit(g))).unwrap_or(0)
        }
    }
}

fn parse_decade(tok: &str) -> Option<(u16, u16)> {
    let clean = tok.trim_matches(['\'', '’']);
    let body = ["s", "'s", "’s"].iter().find_map(|s| clean.strip_suffix(s))?;
    let n: u16 = body.parse().ok()?;
    if body.len() == 4 && (1940..=2020).contains(&n) && n.is_multiple_of(10) {
        Some((n, n + 9))
    } else if body.len() == 2 && (50..=90).contains(&n) && n.is_multiple_of(10) {
        Some((1900 + n, 1909 + n))
    } else {
        None
    }
}

fn parse_year(tok: &str) -> Option<u16> {
    (tok.len() == 4).then(|| tok.parse().ok()).flatten().filter(|y| (1920..=2029).contains(y))
}

fn parse_max_runtime(tokens: &[&str]) -> Option<u16> {
    let parse_unit = |val: u16, unit: &str| match unit {
        "m" | "min" | "mins" | "minute" | "minutes" if (20..=300).contains(&val) => Some(val),
        "h" | "hr" | "hrs" | "hour" | "hours" if (1..=5).contains(&val) => Some(val * 60),
        _ => None,
    };
    for (i, &t) in tokens.iter().enumerate() {
        let num_idx = if matches!(t, "under" | "<" | "<=" | "max") {
            i + 1
        } else if t == "less" && tokens.get(i + 1) == Some(&"than") {
            i + 2
        } else {
            continue;
        };
        let Some(&tok) = tokens.get(num_idx) else { continue };
        let split = tok.find(|c: char| !c.is_ascii_digit()).unwrap_or(tok.len());
        let Ok(val) = tok[..split].parse::<u16>() else { continue };
        let unit = if split < tok.len() { &tok[split..] } else { tokens.get(num_idx + 1).copied().unwrap_or("") };
        if let Some(mins) = parse_unit(val, unit) {
            return Some(mins);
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
        if raw.len() < HEADER_LEN || &raw[0..4] != MAGIC {
            return Err("invalid or truncated PSRC header".into());
        }
        let u32_at = |o: usize| u32::from_le_bytes(raw[o..o + 4].try_into().unwrap());
        let u16_at = |o: usize| u16::from_le_bytes(raw[o..o + 2].try_into().unwrap());
        let version = u32_at(4);
        if version != VERSION {
            return Err(format!("unsupported PSRC version {version}"));
        }
        let (n, dim, n_tones) = (u32_at(8) as usize, u16_at(12) as usize, u16_at(14) as usize);
        let lens = [16, 20, 24, 28, 32].map(|o| u32_at(o) as usize);
        if raw.len() < HEADER_LEN + lens.iter().sum::<usize>() {
            return Err("truncated PSRC file".into());
        }
        let mut off = HEADER_LEN;
        let mut take = |len: usize| {
            let s = &raw[off..off + len];
            off += len;
            s
        };
        let (meta_blob, vec_blob, tone_blob, bm25_blob, vocab_blob) =
            (take(lens[0]), take(lens[1]), take(lens[2]), take(lens[3]), take(lens[4]));

        let meta: Vec<MetaEntry> =
            serde_json::from_slice(&zlib_decompress(meta_blob)?).map_err(|e| format!("meta json: {e}"))?;
        if meta.len() != n {
            return Err(format!("meta len mismatch: {} != {n}", meta.len()));
        }

        let half = dim / 2;
        if vec_blob.len() < n * (half + 4) || tone_blob.len() < n * n_tones {
            return Err("truncated vec or tone section".into());
        }
        let (packed, scale_bytes) = (&vec_blob[..n * half], &vec_blob[n * half..n * (half + 4)]);
        let mut doc_vecs = vec![0f32; n * dim];
        for (i, (row, s_bytes)) in doc_vecs.chunks_exact_mut(dim).zip(scale_bytes.as_chunks::<4>().0).enumerate() {
            let scale = f32::from_le_bytes(*s_bytes);
            for (j, &b) in packed[i * half..(i + 1) * half].iter().enumerate() {
                (row[2 * j], row[2 * j + 1]) =
                    ((i16::from(b >> 4) - 8) as f32 * scale, (i16::from(b & 0x0F) - 8) as f32 * scale);
            }
            normalize_l2(row);
        }

        let tone_bytes = &tone_blob[..n * n_tones];
        let has_tones = tone_bytes.iter().any(|&b| b > 0);
        let tones: Vec<f32> = tone_bytes.iter().map(|&b| f32::from(b) / 255.0).collect();

        let bm25: RawBm25 =
            serde_json::from_slice(&zlib_decompress(bm25_blob)?).map_err(|e| format!("bm25 json: {e}"))?;
        let nf = n as f32;
        let idf = bm25
            .postings
            .iter()
            .map(|(k, pl)| {
                let df = (pl.len() / 2) as f32;
                (k.clone(), (1.0 + (nf - df + 0.5) / (df + 0.5)).ln())
            })
            .collect();

        let vraw = zlib_decompress(vocab_blob)?;
        if vraw.len() < 8 {
            return Err("truncated vocab section".into());
        }
        let tok_len = u32::from_le_bytes(vraw[0..4].try_into().unwrap()) as usize;
        let tokenizer = WordPiece::from_json_str(
            std::str::from_utf8(&vraw[4..4 + tok_len]).map_err(|e| format!("tok utf8: {e}"))?,
        )?;
        let voff = 4 + tok_len;
        let vocab_size = u32::from_le_bytes(vraw[voff..voff + 4].try_into().unwrap()) as usize;
        let (w_start, w_bytes) = (voff + 4, vocab_size * dim);
        if vraw.len() < w_start + w_bytes + vocab_size * 4 {
            return Err("truncated vocab weights".into());
        }
        let q_weights = vraw[w_start..w_start + w_bytes].iter().map(|&b| b as i8).collect();
        let s_start = w_start + w_bytes;
        let q_scales =
            vraw[s_start..s_start + vocab_size * 4].as_chunks::<4>().0.iter().map(|&c| f32::from_le_bytes(c)).collect();

        let mut title_lookup = HashMap::with_capacity(n);
        let (mut norm_titles, mut title_masks) = (Vec::with_capacity(n), Vec::with_capacity(n));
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
        let mut out = vec![0f32; self.dim];
        let mut count = 0usize;
        for id in self.tokenizer.encode(text) {
            let idx = id as usize;
            if let Some(&scale) = self.q_scales.get(idx) {
                for (o, &w) in out.iter_mut().zip(&self.q_weights[idx * self.dim..(idx + 1) * self.dim]) {
                    *o += f32::from(w) * scale;
                }
                count += 1;
            }
        }
        if count > 0 {
            normalize_l2(&mut out);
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
            return SmartSearchOutput::empty();
        }
        let norm_q = norm_title(raw);

        // 1. Exact title guard ("No Country for Old Men", "Oldboy", "The Godfather")
        if let Some(&exact_idx) = self.title_lookup.get(&norm_q) {
            return SmartSearchOutput::finish(self.neighbors_of(exact_idx, top_k), "exact", None, Vec::new(), t0);
        }

        // 2. Hard filters ONLY on 100% unambiguous syntax
        let low = raw.to_lowercase();
        let tokens: Vec<&str> = low.split_whitespace().collect();

        let (year_range, year_label) = tokens
            .iter()
            .find_map(|&t| {
                parse_decade(t)
                    .map(|d| (d, format!("{}s", d.0)))
                    .or_else(|| parse_year(t).map(|y| ((y, y), y.to_string())))
            })
            .unzip();
        let max_runtime = parse_max_runtime(&tokens);
        let media_filter = (tokens.len() >= 2)
            .then(|| {
                if tokens.contains(&"anime") {
                    Some("anime")
                } else if tokens.iter().any(|&t| matches!(t, "movie" | "movies" | "film" | "films")) {
                    Some("movie")
                } else if tokens.iter().any(|&t| matches!(t, "series" | "show" | "shows" | "miniseries")) {
                    Some("series")
                } else {
                    None
                }
            })
            .flatten();

        let has_explicit_filter = year_range.is_some()
            || max_runtime.is_some()
            || media_filter.is_some()
            || tokens.iter().any(|&t| matches!(t, "without" | "not" | "no" | "avoid" | "avoiding"))
            || low.contains("top rated")
            || low.contains("hidden gem");
        let has_descriptor = has_explicit_filter
            || tokens.iter().any(|&t| {
                let c = t.trim_matches(|ch: char| !ch.is_ascii_alphanumeric() && ch != '-');
                tone_cue(c).is_some()
                    || country_cue(c).is_some()
                    || matches!(c, "best" | "top" | "old" | "vintage" | "classic")
            });
        if let Some(i) = (!has_explicit_filter).then(|| self.find_title_prefix(&norm_q, has_descriptor)).flatten() {
            return SmartSearchOutput::finish(self.neighbors_of(i, top_k), "exact", None, Vec::new(), t0);
        }
        if let Some(i) = self.find_fuzzy_title(&norm_q, has_descriptor) {
            return SmartSearchOutput::finish(
                self.neighbors_of(i, top_k),
                "fuzzy",
                Some(self.meta[i].title.clone()),
                Vec::new(),
                t0,
            );
        }

        let mut cand: Vec<usize> = (0..self.n)
            .filter(|&i| {
                let m = &self.meta[i];
                media_filter.is_none_or(|mf| m.ty == mf)
                    && year_range.is_none_or(|(lo, hi)| m.year >= lo && m.year <= hi)
                    && max_runtime.is_none_or(|mr| m.runtime > 0 && m.runtime <= mr)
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
                if neg_cue(nxt).is_some() {
                    neg_words.push(nxt);
                    (skip_token[i], skip_token[i + 1]) = (true, true);
                }
            }
        }
        let pos_query =
            tokens.iter().enumerate().filter(|(i, _)| !skip_token[*i]).map(|(_, t)| *t).collect::<Vec<_>>().join(" ");

        // 4. Dense + BM25 on full positive raw query + Reciprocal Rank Fusion
        let qv = self.encode_query(&pos_query);
        let d_sub: Vec<f32> =
            cand.iter().map(|&idx| dot(&self.doc_vecs[idx * self.dim..(idx + 1) * self.dim], &qv)).collect();
        let d_min = d_sub.iter().copied().fold(f32::INFINITY, f32::min);
        let d_span = (d_sub.iter().copied().fold(f32::NEG_INFINITY, f32::max) - d_min) + 1e-6;
        let b_all = self.bm25_scores(&pos_query);
        let b_sub: Vec<f32> = cand.iter().map(|&idx| b_all[idx]).collect();
        let b_max = b_sub.iter().copied().fold(0f32, f32::max);

        let mut rrf = vec![0f32; cand.len()];
        let add_rrf = |scores: &[f32], weight: f32, rrf: &mut [f32]| {
            let mut order: Vec<usize> = (0..scores.len()).collect();
            order.sort_by(|&a, &b| scores[b].total_cmp(&scores[a]));
            for (rank, pos) in order.into_iter().enumerate() {
                rrf[pos] += weight / (25.0 + (rank + 1) as f32);
            }
        };
        add_rrf(&d_sub, 1.0, &mut rrf);
        if b_max > 0.0 {
            add_rrf(&b_sub, 0.80, &mut rrf);
        }
        let rrf_max = rrf.iter().copied().fold(0f32, f32::max) + 1e-6;

        // 5. Soft boosts (never hard deletes!) + collect human-readable intent signals for UI
        let want_old = tokens.iter().any(|&t| matches!(t, "old" | "older" | "vintage" | "classic" | "classics"));
        let want_recent = tokens.iter().any(|&t| matches!(t, "recent" | "newest" | "modern" | "latest"));
        let want_top = ["top rated", "top-rated", "highest rated", "highest-rated"].iter().any(|p| low.contains(p))
            || tokens.iter().any(|&t| matches!(t, "best" | "greatest" | "acclaimed" | "masterpiece" | "masterpieces"));
        let want_gem = low.contains("hidden gem") || tokens.iter().any(|&t| matches!(t, "underrated" | "overlooked"));

        let (mut want_countries, mut want_gmask, mut boost_axes, mut anti_axes) =
            (Vec::new(), 0u32, Vec::new(), Vec::new());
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
            if let Some((code, label)) = country_cue(clean) {
                if !want_countries.contains(&code) {
                    want_countries.push(code);
                    push_sig("country", label.into());
                }
            }
            want_gmask |= genre_cue_mask(clean);
            if let Some((lbl, b_ax, a_ax)) = tone_cue(clean) {
                push_sig("tone", lbl.into());
                for (axes, dst) in [(b_ax, &mut boost_axes), (a_ax, &mut anti_axes)] {
                    for ai in axes.iter().filter_map(|ax| axis_index(ax)) {
                        if !dst.contains(&ai) {
                            dst.push(ai);
                        }
                    }
                }
            }
        }
        for (cond, kind, lbl) in [
            (want_old, "era", "Classic era"),
            (want_recent, "era", "Recent"),
            (want_top, "quality", "Top rated"),
            (!want_top && want_gem, "quality", "Hidden gems"),
        ] {
            if cond {
                push_sig(kind, lbl.into());
            }
        }
        if let Some(yl) = year_label {
            push_sig("era", yl);
        }
        if let Some(mr) = max_runtime {
            push_sig("runtime", format!("Under {mr}m"));
        }
        if let Some(mf) = media_filter {
            push_sig(
                "media",
                match mf {
                    "anime" => "Anime",
                    "movie" => "Movies",
                    _ => "Shows",
                }
                .into(),
            );
        }
        for &w in &neg_words {
            push_sig("exclude", neg_cue(w).map_or_else(|| format!("No {w}"), |(l, _)| l.into()));
        }
        let neg_axis_groups: Vec<Vec<usize>> = neg_words
            .iter()
            .filter_map(|w| neg_cue(w))
            .map(|(_, arr)| arr.iter().filter_map(|a| axis_index(a)).collect())
            .collect();

        let mut scored: Vec<(usize, f32)> = cand
            .iter()
            .enumerate()
            .map(|(pos, &idx)| {
                let m = &self.meta[idx];
                let d_norm = (d_sub[pos] - d_min) / d_span;
                let b_norm = if b_max > 0.0 { b_sub[pos] / (b_max + 1e-6) } else { 0.0 };
                let soft = match (want_top, want_gem) {
                    (true, _) => 0.55 * m.acclaim + 0.28 * m.notability,
                    (false, true) => 0.28 * m.acclaim + 0.18 * (1.0 - m.notability),
                    _ => 0.14 * (m.acclaim + m.notability),
                } + if want_old && (1901..=1985).contains(&m.year) { 0.22 } else { 0.0 }
                    + if want_recent && m.year >= 2022 { 0.18 } else { 0.0 }
                    + if want_countries.contains(&m.country.as_str()) { 0.20 } else { 0.0 }
                    + if (m.gmask & want_gmask) != 0 { 0.18 } else { 0.0 };
                let tone_score = if self.has_tones && self.n_tones > 0 {
                    let trow = &self.tones[idx * self.n_tones..(idx + 1) * self.n_tones];
                    let max_of = |ax: &[usize]| ax.iter().map(|&a| trow[a]).fold(0f32, f32::max);
                    let boost = if boost_axes.is_empty() {
                        0.0
                    } else {
                        0.30 * boost_axes.iter().map(|&a| trow[a]).sum::<f32>() / boost_axes.len() as f32
                    };
                    boost - 0.22 * max_of(&anti_axes) - 0.55 * neg_axis_groups.iter().map(|g| max_of(g)).sum::<f32>()
                } else {
                    0.0
                };
                (idx, 0.46 * d_norm + 0.26 * b_norm + 0.20 * (rrf[pos] / rrf_max) + soft + tone_score)
            })
            .collect();

        scored.sort_by(|a, b| b.1.total_cmp(&a.1));
        let hits = scored.into_iter().take(top_k).map(|(i, s)| self.make_hit(i, s, false)).collect();
        SmartSearchOutput::finish(hits, "semantic", None, signals, t0)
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

    fn find_title_prefix(&self, norm_q: &str, has_descriptor: bool) -> Option<usize> {
        let (q_len, q_words) = (norm_q.len(), norm_q.split_whitespace().count());
        if q_len < 4
            || !(1..=6).contains(&q_words)
            || (q_words == 1 && (q_len < 5 || has_descriptor))
            || (has_descriptor && q_len < 7)
        {
            return None;
        }
        let min_notability = if has_descriptor { 0.35 } else { 0.0 };
        self.norm_titles
            .iter()
            .enumerate()
            .filter(|(i, nt)| {
                nt.len() >= q_len
                    && self.meta[*i].notability >= min_notability
                    && (nt.starts_with(norm_q) || nt.strip_prefix("the ").is_some_and(|r| r.starts_with(norm_q)))
            })
            .max_by(|(ia, a), (ib, b)| {
                let rank = |i: usize, nt: &String| {
                    let m = &self.meta[i];
                    0.55 * m.notability + 0.35 * (q_len as f32 / nt.len().max(1) as f32) + 0.10 * m.acclaim
                };
                rank(*ia, a).total_cmp(&rank(*ib, b))
            })
            .map(|(i, _)| i)
    }

    fn find_fuzzy_title(&self, norm_q: &str, has_descriptor: bool) -> Option<usize> {
        let (q_bytes, q_words) = (norm_q.as_bytes(), norm_q.split_whitespace().count());
        let q_len = q_bytes.len();
        if !(4..=48).contains(&q_len) || !(1..=6).contains(&q_words) {
            return None;
        }
        if q_words == 1 && self.postings.get(norm_q).is_some_and(|pl| pl.len() / 2 >= 5) {
            return None;
        }
        let max_dist = if has_descriptor { (q_len >= 8).then_some(1)? } else { (q_len / 4).clamp(1, 3) };
        let q_mask = ascii_letter_mask(norm_q);
        let min_shared = q_mask.count_ones().saturating_sub((max_dist as u32) * 2);
        self.norm_titles
            .iter()
            .enumerate()
            .filter_map(|(i, nt)| {
                let t_len = nt.len();
                if t_len < 4
                    || t_len.abs_diff(q_len) > max_dist
                    || (self.title_masks[i] & q_mask).count_ones() < min_shared
                {
                    return None;
                }
                let dist = damerau_levenshtein(q_bytes, nt.as_bytes(), max_dist);
                let sim = 1.0 - (dist as f32 / q_len.max(t_len) as f32);
                (dist <= max_dist && sim >= 0.78)
                    .then(|| (i, sim + 0.06 * self.meta[i].notability + 0.03 * self.meta[i].acclaim))
            })
            .max_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(i, _)| i)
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
    s.bytes().filter(u8::is_ascii_lowercase).fold(0u32, |m, b| m | (1u32 << (b - b'a')))
}

fn damerau_levenshtein(a: &[u8], b: &[u8], max_dist: usize) -> usize {
    let (la, lb) = (a.len(), b.len());
    if la.abs_diff(lb) > max_dist {
        return max_dist + 1;
    }
    let (mut prev2, mut prev1, mut curr) = (vec![0usize; lb + 1], (0..=lb).collect::<Vec<_>>(), vec![0usize; lb + 1]);
    for i in 1..=la {
        curr[0] = i;
        let mut row_min = i;
        for j in 1..=lb {
            let mut val = (prev1[j] + 1).min(curr[j - 1] + 1).min(prev1[j - 1] + usize::from(a[i - 1] != b[j - 1]));
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                val = val.min(prev2[j - 2] + 1);
            }
            curr[j] = val;
            row_min = row_min.min(val);
        }
        if row_min > max_dist {
            return max_dist + 1;
        }
        std::mem::swap(&mut prev2, &mut prev1);
        std::mem::swap(&mut prev1, &mut curr);
    }
    prev1[lb]
}

#[inline]
fn dot(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(&x, &y)| x * y).sum()
}

fn normalize_l2(v: &mut [f32]) {
    let norm = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    if norm > 1e-12 {
        v.iter_mut().for_each(|x| *x /= norm);
    }
}

fn zlib_decompress(bytes: &[u8]) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    ZlibDecoder::new(bytes).read_to_end(&mut out).map_err(|e| format!("zlib: {e}"))?;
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
    let strong_title = live_movies.iter().take(3).chain(live_series.iter().take(3)).any(|m| {
        let nt = norm_title(&m.name);
        nt == norm_q || (!words.is_empty() && words.iter().all(|w| nt.contains(w)))
    });
    if strong_title {
        return false;
    }
    if live_movies.is_empty() && live_series.is_empty() {
        return true;
    }
    let low = raw.to_lowercase();
    words.len() >= 3
        || low.contains("top rated")
        || low.contains("hidden gem")
        || low.split_whitespace().any(|w| {
            tone_cue(w).is_some()
                || country_cue(w).is_some()
                || parse_decade(w).is_some()
                || matches!(w, "old" | "older" | "vintage" | "classic" | "best" | "without" | "not")
        })
}

#[derive(Default)]
struct State {
    index: Option<Arc<SmartSearchIndex>>,
    loaded_from: Option<SystemTime>,
    failed_at: Option<SystemTime>,
}

impl State {
    fn cooling_down(&self) -> bool {
        self.failed_at.is_some_and(|f| f.elapsed().unwrap_or_default() < RETRY)
    }
}

async fn mtime_of(path: &Path) -> Option<SystemTime> {
    tokio::fs::metadata(path).await.ok().and_then(|m| m.modified().ok())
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
        Self {
            cache_dir,
            http,
            remote_url: resolve_remote_url(std::env::var("POLAR_SMART_SEARCH_URL").ok().as_deref()),
            state: Arc::new(RwLock::new(State::default())),
            download_lock: Arc::new(Mutex::new(())),
        }
    }

    pub fn path(&self) -> PathBuf {
        std::env::var("POLAR_SMART_SEARCH_INDEX")
            .ok()
            .map(|s| PathBuf::from(s.trim()))
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| self.cache_dir.join(FILE))
    }

    pub async fn warm(&self) {
        if self.ensure_loaded(true).await.is_some()
            && self.state.read().await.loaded_from.and_then(|t| t.elapsed().ok()).is_some_and(|age| age >= TTL)
            && self.path().starts_with(&self.cache_dir)
        {
            self.refresh_from_remote().await;
        }
    }

    pub async fn search(&self, query: &str, top_k: usize) -> Vec<SmartHit> {
        self.ensure_loaded(false).await.map_or_else(Vec::new, |idx| idx.search(query, top_k))
    }

    pub async fn search_detailed(&self, query: &str, top_k: usize) -> SmartSearchOutput {
        self.ensure_loaded(false).await.map_or_else(SmartSearchOutput::empty, |idx| idx.search_detailed(query, top_k))
    }

    pub async fn count(&self) -> usize {
        self.state.read().await.index.as_ref().map_or(0, |i| i.len())
    }

    pub async fn size(&self) -> u64 {
        tokio::fs::metadata(self.path()).await.map_or(0, |m| m.len())
    }

    pub async fn clear(&self) {
        let p = self.path();
        if p.starts_with(&self.cache_dir) {
            let _ = tokio::fs::remove_file(&p).await;
        }
        *self.state.write().await = State::default();
    }

    async fn store_loaded(&self, idx: SmartSearchIndex, mtime: Option<SystemTime>) -> Arc<SmartSearchIndex> {
        let arc = Arc::new(idx);
        *self.state.write().await = State { index: Some(Arc::clone(&arc)), loaded_from: mtime, failed_at: None };
        arc
    }

    async fn ensure_loaded(&self, await_download: bool) -> Option<Arc<SmartSearchIndex>> {
        let path = self.path();
        let disk_mtime = mtime_of(&path).await;
        {
            let st = self.state.read().await;
            if let Some(idx) = &st.index {
                if disk_mtime.is_none() || disk_mtime == st.loaded_from {
                    return Some(Arc::clone(idx));
                }
            } else if disk_mtime.is_none() && st.cooling_down() {
                return None;
            }
        }
        if let Some(mtime) = disk_mtime {
            match load_index_blocking(path.clone()).await {
                Ok(idx) => {
                    tracing::info!("smart search index loaded ({} titles) from {}", idx.len(), path.display());
                    return Some(self.store_loaded(idx, Some(mtime)).await);
                }
                Err(e) => tracing::warn!("failed to parse smart search index {}: {e}", path.display()),
            }
        }
        if self.remote_url.is_none() {
            self.state.write().await.failed_at = Some(SystemTime::now());
            return None;
        }
        if await_download {
            return self.refresh_from_remote().await;
        }
        if self.download_lock.try_lock().is_ok() {
            let me = self.clone();
            tokio::spawn(async move {
                let _ = me.refresh_from_remote().await;
            });
        }
        None
    }

    async fn refresh_from_remote(&self) -> Option<Arc<SmartSearchIndex>> {
        let url = self.remote_url.as_deref()?;
        let _guard = self.download_lock.lock().await;
        if self.state.read().await.cooling_down() {
            return self.state.read().await.index.as_ref().map(Arc::clone);
        }
        let path = self.path();
        match self.download_bundle(url, &path).await {
            Ok(idx) => {
                tracing::info!("smart search index downloaded ({} titles) to {}", idx.len(), path.display());
                Some(self.store_loaded(idx, mtime_of(&path).await).await)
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
        let (index, raw_bytes) =
            tokio::task::spawn_blocking(move || SmartSearchIndex::from_bytes(&bytes).map(|i| (i, bytes)))
                .await
                .map_err(|e| format!("join: {e}"))??;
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
        SmartSearchIndex::from_bytes(&std::fs::read(&path).map_err(|e| format!("read: {e}"))?)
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
        let (dim, n_tones) = (4usize, 32usize);
        let row = |id: &str, title: &str, ty: &str, year: u16, rt: u16, cc: &str, gmask: u32, acc: f32, not: f32| serde_json::json!({ "id": id, "title": title, "type": ty, "year": year, "runtime": rt, "country": cc, "gmask": gmask, "acclaim": acc, "notability": not });
        let meta_blob = z(serde_json::json!([
            row("tt0000001", "The Jersey Boss", "series", 1999, 55, "US", (1 << 4) | (1 << 6), 0.96, 0.95),
            row("tt0000002", "Holiday Hearth", "movie", 1990, 98, "US", (1 << 3) | (1 << 7), 0.85, 0.90),
            row("tt0000003", "Midnight Holiday Slasher", "movie", 2024, 95, "US", 1 << 10, 0.60, 0.70),
            row("tt0000004", "Walls of Humanity", "anime", 2013, 24, "JP", (1 << 0) | (1 << 2), 0.93, 0.92),
            row("tt0000005", "Archive of 1945", "movie", 1973, 90, "GB", (1 << 5) | (1 << 16), 0.92, 0.75),
            row("tt0000006", "No Country for Old Men", "movie", 2007, 122, "US", (1 << 4) | (1 << 15), 0.94, 0.90),
        ])
        .to_string()
        .as_bytes());

        let raw_vecs: [[f32; 4]; 6] = [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.9, 0.4, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [0.0, 0.0, 0.0, 1.0],
            [0.9, 0.0, 0.0, 0.2],
        ];
        let (mut vec_blob, mut scales) = (Vec::new(), Vec::new());
        for v in &raw_vecs {
            let s = v.iter().map(|x| x.abs()).fold(0f32, f32::max).max(1e-6) / 7.0;
            scales.push(s);
            let q = v.map(|x| ((x / s).round().clamp(-7.0, 7.0) as i8 + 8) as u8);
            vec_blob.extend_from_slice(&[(q[0] << 4) | q[1], (q[2] << 4) | q[3]]);
        }
        scales.into_iter().for_each(|s| vec_blob.extend_from_slice(&s.to_le_bytes()));

        let mut tone_blob = vec![0u8; 6 * n_tones];
        for (doc, axis, val) in [
            (1, "comforting", 250),
            (1, "cozy", 245),
            (1, "christmas_holiday", 250),
            (2, "scary", 250),
            (2, "gory", 245),
            (2, "christmas_holiday", 250),
        ] {
            tone_blob[doc * n_tones + axis_index(axis).unwrap()] = val;
        }

        let bm25_blob = z(serde_json::json!({
            "avgdl": 5.0, "doc_lens": [5, 5, 5, 5, 5, 5],
            "postings": {
                "new": [0, 1], "jersey": [0, 1], "mob": [0, 1], "boss": [0, 1],
                "christmas": [1, 1, 2, 1], "comfort": [1, 1], "humanity": [3, 1],
                "wall": [3, 1], "war": [4, 1], "documentary": [4, 1]
            }
        })
        .to_string()
        .as_bytes());

        let tok_json = serde_json::json!({
            "model": {
                "type": "WordPiece", "unk_token": "[UNK]", "continuing_subword_prefix": "##",
                "vocab": {
                    "[UNK]": 0, "new": 1, "jersey": 2, "mob": 3, "boss": 4, "comforting": 5, "christmas": 6,
                    "movie": 7, "scary": 8, "anime": 9, "humanity": 10, "behind": 11, "walls": 12,
                    "old": 13, "documentary": 14, "war": 15
                }
            }
        })
        .to_string();
        let vocab_size = 16usize;
        let mut weights = vec![0i8; vocab_size * dim];
        for (col, ids) in [(0, &[1, 2, 3, 4][..]), (1, &[5, 6]), (2, &[9, 10, 11, 12]), (3, &[13, 14, 15])] {
            ids.iter().for_each(|&id| weights[id * dim + col] = 127);
        }
        let mut vocab_raw = (tok_json.len() as u32).to_le_bytes().to_vec();
        vocab_raw.extend_from_slice(tok_json.as_bytes());
        vocab_raw.extend_from_slice(&(vocab_size as u32).to_le_bytes());
        vocab_raw.extend(weights.iter().map(|&w| w as u8));
        (0..vocab_size).for_each(|_| vocab_raw.extend_from_slice(&(1.0f32 / 127.0).to_le_bytes()));
        let vocab_blob = z(&vocab_raw);

        let blobs = [&meta_blob, &vec_blob, &tone_blob, &bm25_blob, &vocab_blob];
        let mut file = MAGIC.to_vec();
        [VERSION, 6].into_iter().for_each(|v| file.extend_from_slice(&v.to_le_bytes()));
        [dim as u16, n_tones as u16].into_iter().for_each(|v| file.extend_from_slice(&v.to_le_bytes()));
        blobs.iter().for_each(|b| file.extend_from_slice(&(b.len() as u32).to_le_bytes()));
        blobs.iter().for_each(|b| file.extend_from_slice(b));
        SmartSearchIndex::from_bytes(&file).expect("valid PSRC binary")
    }

    #[test]
    fn hybrid_search_tones_negations_fuzzy_and_prefix() {
        let idx = build_fixture_index();

        let mob = idx.search("new jersey mob boss", 3);
        assert_eq!((mob[0].id.as_str(), mob[0].year), ("tt0000001", 1999));

        assert_eq!(idx.search("comforting christmas movie", 2)[0].id, "tt0000002");
        let not_scary = idx.search("christmas movie not scary", 2);
        assert_eq!(not_scary[0].id, "tt0000002");
        assert!(not_scary[0].score > not_scary[1].score + 0.3);

        let anime = idx.search("anime humanity behind walls", 2);
        assert_eq!((anime[0].id.as_str(), anime[0].media_type.as_str()), ("tt0000004", "anime"));
        let exact = idx.search("No Country for Old Men", 2);
        assert!(exact[0].id == "tt0000006" && exact[0].exact_title);
        assert_eq!(idx.search("old documentary with war", 2)[0].id, "tt0000005");

        let typo = idx.search_detailed("wals of humanty", 3);
        assert_eq!((typo.mode.as_str(), typo.corrected_title.as_deref()), ("fuzzy", Some("Walls of Humanity")));
        assert_eq!((typo.hits[0].id.as_str(), typo.hits[0].media_type.as_str()), ("tt0000004", "anime"));

        let detailed = idx.search_detailed("christmas movie not scary", 2);
        assert_eq!(detailed.mode, "semantic");
        assert!(detailed.signals.iter().any(|s| s.kind == "tone" && s.label == "Holiday"));
        assert!(detailed.signals.iter().any(|s| s.kind == "exclude" && s.label == "Not scary"));

        let prefix = idx.search_detailed("walls of hum", 2);
        assert!(prefix.mode == "exact" && prefix.signals.is_empty() && prefix.hits[0].id == "tt0000004");
    }

    #[test]
    fn intent_router_and_remote_url_overrides() {
        let godfather = MetaPreview {
            id: "tt0068646".into(),
            ty: "movie".into(),
            name: "The Godfather".into(),
            release_info: Some("1972".into()),
            ..Default::default()
        };
        assert!(!should_lead_with_smart("The Godfather", std::slice::from_ref(&godfather), &[]));
        assert!(should_lead_with_smart("comforting christmas movie", std::slice::from_ref(&godfather), &[]));
        assert!(should_lead_with_smart("new jersey mob boss", &[], &[]));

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
        let idx = SmartSearchIndex::from_bytes(&std::fs::read(&path).expect("read index")).expect("parse PSRC");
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
