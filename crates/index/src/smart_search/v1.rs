//! Legacy `PSRC v1` reader & scorer preserved for apples-to-apples v1 vs v2 benchmarking
//! in `polar-search-eval` and graceful fallback when only `polar-search-v1.bin` is cached.

use std::collections::{HashMap, HashSet};
use std::io::Read;

use flate2::read::ZlibDecoder;
use serde::Deserialize;

use super::simd::dot_f32;
use super::text::{ascii_letter_mask, damerau_levenshtein, WordPiece};
use super::{
    genres_from_mask, SmartHit, SmartIntent, SmartSearchOutput, SmartSearchRequest, SmartSignal, CANONICAL_GENRES,
    TONE_AXES,
};

const HEADER_LEN: usize = 36;
const STOPWORDS_V1: &[&str] = &[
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

#[derive(Debug, Clone, Deserialize)]
struct MetaEntryV1 {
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
struct RawBm25V1 {
    avgdl: f32,
    doc_lens: Vec<u16>,
    postings: HashMap<String, Vec<u32>>,
}

pub struct IndexV1 {
    n: usize,
    dim: usize,
    n_tones: usize,
    meta: Vec<MetaEntryV1>,
    doc_vecs: Vec<f32>,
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
    id_lookup: HashMap<String, usize>,
}

impl IndexV1 {
    pub fn from_bytes(raw: &[u8]) -> Result<Self, String> {
        if raw.len() < HEADER_LEN {
            return Err("index too short".into());
        }
        if &raw[0..4] != b"PSRC" {
            return Err("invalid PSRC magic".into());
        }
        let u32_at = |o: usize| u32::from_le_bytes(raw[o..o + 4].try_into().unwrap());
        let u16_at = |o: usize| u16::from_le_bytes(raw[o..o + 2].try_into().unwrap());

        if u32_at(4) != 1 {
            return Err("not PSRC v1".into());
        }
        let n = u32_at(8) as usize;
        let dim = u16_at(12) as usize;
        let n_tones = u16_at(14) as usize;
        let m_len = u32_at(16) as usize;
        let v_len = u32_at(20) as usize;
        let t_len = u32_at(24) as usize;
        let b_len = u32_at(28) as usize;
        let voc_len = u32_at(32) as usize;

        if raw.len() < HEADER_LEN + m_len + v_len + t_len + b_len + voc_len {
            return Err("truncated PSRC v1 file".into());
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
        let meta: Vec<MetaEntryV1> = serde_json::from_slice(&meta_json).map_err(|e| format!("meta json: {e}"))?;
        if meta.len() != n {
            return Err(format!("meta len mismatch: {} != {n}", meta.len()));
        }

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

        let bm25_json = zlib_decompress(bm25_blob)?;
        let bm25: RawBm25V1 = serde_json::from_slice(&bm25_json).map_err(|e| format!("bm25 json: {e}"))?;
        let nf = n as f32;
        let idf: HashMap<String, f32> = bm25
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
            q_scales.push(f32::from_le_bytes(vraw[s_start + i * 4..s_start + i * 4 + 4].try_into().unwrap()));
        }

        let mut title_lookup = HashMap::with_capacity(n);
        let mut norm_titles = Vec::with_capacity(n);
        let mut title_masks = Vec::with_capacity(n);
        let mut id_lookup = HashMap::with_capacity(n);
        for (i, m) in meta.iter().enumerate() {
            let nt = norm_title_v1(&m.title);
            title_masks.push(ascii_letter_mask(&nt));
            title_lookup.entry(nt.clone()).or_insert(i);
            norm_titles.push(nt);
            id_lookup.insert(m.id.clone(), i);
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
            id_lookup,
        })
    }

    pub fn len(&self) -> usize {
        self.n
    }

    pub fn encode_query_vec(&self, text: &str) -> Vec<f32> {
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

    pub fn hit_tones(&self, id: &str) -> HashMap<String, f32> {
        let Some(&idx) = self.id_lookup.get(id) else { return HashMap::new() };
        let mut out = HashMap::new();
        if self.has_tones && self.n_tones > 0 {
            let row = &self.tones[idx * self.n_tones..(idx + 1) * self.n_tones];
            for (i, &v) in row.iter().enumerate() {
                if v > 0.0 && i < TONE_AXES.len() {
                    out.insert(TONE_AXES[i].to_string(), (v * 1000.0).round() / 1000.0);
                }
            }
        }
        out
    }

    fn bm25_scores(&self, query: &str) -> Vec<f32> {
        let mut scores = vec![0f32; self.n];
        let k1 = 1.2f32;
        let b = 0.75f32;
        let unique: HashSet<String> = bm25_tokenize_v1(query).into_iter().collect();
        for term in unique {
            let (Some(pl), Some(&idf)) = (self.postings.get(&term), self.idf.get(&term)) else { continue };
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

    pub fn search_request(&self, req: &SmartSearchRequest) -> SmartSearchOutput {
        let t0 = std::time::Instant::now();
        let raw = req.query.trim();
        let top_k = req.limit.clamp(1, 60);
        if raw.is_empty() || self.n == 0 {
            return SmartSearchOutput {
                query: req.query.clone(),
                intent: SmartIntent::SemanticVibe,
                confidence: 0.0,
                should_fetch_live_text: false,
                mode: "semantic".into(),
                corrected_title: None,
                signals: Vec::new(),
                relaxations: Vec::new(),
                disambiguation_query: None,
                disambiguation_label: None,
                hits: Vec::new(),
                neighbors: Vec::new(),
                elapsed_ms: 0.0,
            };
        }
        let norm_q = norm_title_v1(raw);

        // Gate 1: Exact title guard (exact v1 behavior preserved for baseline eval!)
        if let Some(&exact_idx) = self.title_lookup.get(&norm_q) {
            let hits = self.neighbors_of(exact_idx, top_k);
            let neighbors = hits.iter().skip(1).take(12).cloned().collect();
            return SmartSearchOutput {
                query: req.query.clone(),
                intent: SmartIntent::ExactTitle {
                    anchor_id: self.meta[exact_idx].id.clone(),
                    anchor_title: self.meta[exact_idx].title.clone(),
                },
                confidence: 0.95,
                should_fetch_live_text: true,
                mode: "exact".into(),
                corrected_title: None,
                signals: Vec::new(),
                relaxations: Vec::new(),
                disambiguation_query: None,
                disambiguation_label: None,
                hits,
                neighbors,
                elapsed_ms: t0.elapsed().as_secs_f32() * 1000.0,
            };
        }

        let low = raw.to_lowercase();
        let tokens: Vec<&str> = low.split_whitespace().collect();
        let mut year_range: Option<(u16, u16)> = None;
        let mut year_label: Option<String> = None;
        for &t in &tokens {
            if let Some(dec) = parse_decade_v1(t) {
                year_range = Some(dec);
                year_label = Some(format!("{}s", dec.0));
                break;
            }
            if let Some(y) = parse_year_v1(t) {
                year_range = Some((y, y));
                year_label = Some(y.to_string());
                break;
            }
        }
        let max_runtime = parse_max_runtime_v1(&tokens);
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

        let has_explicit_filter = year_range.is_some()
            || max_runtime.is_some()
            || media_filter.is_some()
            || tokens.iter().any(|&t| matches!(t, "without" | "not" | "no" | "avoid" | "avoiding"))
            || low.contains("top rated")
            || low.contains("hidden gem");
        let has_descriptor = has_explicit_filter
            || tokens.iter().any(|&t| {
                let c = t.trim_matches(|ch: char| !ch.is_ascii_alphanumeric() && ch != '-');
                tone_cues_v1(c).is_some()
                    || country_cue_v1(c).is_some()
                    || matches!(c, "best" | "top" | "old" | "vintage" | "classic")
            });

        if !has_explicit_filter {
            if let Some(prefix_idx) = self.find_title_prefix_v1(&norm_q, has_descriptor) {
                let hits = self.neighbors_of(prefix_idx, top_k);
                let neighbors = hits.iter().skip(1).take(12).cloned().collect();
                return SmartSearchOutput {
                    query: req.query.clone(),
                    intent: SmartIntent::ExactTitle {
                        anchor_id: self.meta[prefix_idx].id.clone(),
                        anchor_title: self.meta[prefix_idx].title.clone(),
                    },
                    confidence: 0.90,
                    should_fetch_live_text: true,
                    mode: "exact".into(),
                    corrected_title: None,
                    signals: Vec::new(),
                    relaxations: Vec::new(),
                    disambiguation_query: None,
                    disambiguation_label: None,
                    hits,
                    neighbors,
                    elapsed_ms: t0.elapsed().as_secs_f32() * 1000.0,
                };
            }
        }

        if let Some(fuzzy_idx) = self.find_fuzzy_title_v1(&norm_q, has_descriptor) {
            let corrected = self.meta[fuzzy_idx].title.clone();
            let hits = self.neighbors_of(fuzzy_idx, top_k);
            let neighbors = hits.iter().skip(1).take(12).cloned().collect();
            return SmartSearchOutput {
                query: req.query.clone(),
                intent: SmartIntent::FuzzyTitle {
                    anchor_id: self.meta[fuzzy_idx].id.clone(),
                    corrected_title: corrected.clone(),
                },
                confidence: 0.85,
                should_fetch_live_text: false,
                mode: "fuzzy".into(),
                corrected_title: Some(corrected),
                signals: Vec::new(),
                relaxations: Vec::new(),
                disambiguation_query: None,
                disambiguation_label: None,
                hits,
                neighbors,
                elapsed_ms: t0.elapsed().as_secs_f32() * 1000.0,
            };
        }

        let mut cand: Vec<usize> = (0..self.n)
            .filter(|&i| {
                let m = &self.meta[i];
                if !req.allow_anime && m.ty == "anime" {
                    return false;
                }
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

        let mut neg_words: Vec<&str> = Vec::new();
        let mut skip_token = vec![false; tokens.len()];
        for i in 0..tokens.len().saturating_sub(1) {
            if matches!(tokens[i], "without" | "not" | "no" | "avoid" | "avoiding") {
                let nxt = tokens[i + 1].trim_matches(|c: char| !c.is_ascii_alphabetic());
                if neg_axes_v1(nxt).is_some() {
                    neg_words.push(nxt);
                    skip_token[i] = true;
                    skip_token[i + 1] = true;
                }
            }
        }
        let pos_query: String =
            tokens.iter().enumerate().filter(|(i, _)| !skip_token[*i]).map(|(_, t)| *t).collect::<Vec<_>>().join(" ");

        let qv = self.encode_query_vec(&pos_query);
        let mut d_sub = Vec::with_capacity(cand.len());
        let mut d_min = f32::INFINITY;
        let mut d_max = f32::NEG_INFINITY;
        for &idx in &cand {
            let s = dot_f32(&self.doc_vecs[idx * self.dim..(idx + 1) * self.dim], &qv);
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
        let mut push_sig = |id: String, kind: &str, label: String, hard: bool| {
            if !signals.iter().any(|s| s.id == id) {
                signals.push(SmartSignal { id, kind: kind.into(), label, removable: true, hard_filter: hard });
            }
        };

        for (i, &t) in tokens.iter().enumerate() {
            if skip_token[i] {
                continue;
            }
            let clean = t.trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != '-');
            if let Some(c) = country_cue_v1(clean) {
                if !want_countries.contains(&c) {
                    want_countries.push(c);
                    push_sig(format!("country:{c}"), "country", c.into(), false);
                }
            }
            want_gmask |= genre_cue_mask_v1(clean);
            if let Some((b_ax, a_ax)) = tone_cues_v1(clean) {
                push_sig(format!("tone:{clean}"), "tone", clean.into(), false);
                for &ax in b_ax {
                    if let Some(ai) = TONE_AXES[..32].iter().position(|&a| a == ax) {
                        if !boost_axes.contains(&ai) {
                            boost_axes.push(ai);
                        }
                    }
                }
                for &ax in a_ax {
                    if let Some(ai) = TONE_AXES[..32].iter().position(|&a| a == ax) {
                        if !anti_axes.contains(&ai) {
                            anti_axes.push(ai);
                        }
                    }
                }
            }
        }
        if let Some(yl) = year_label {
            push_sig(format!("era:{yl}"), "era", yl, true);
        }
        if let Some(mr) = max_runtime {
            push_sig(format!("runtime:u{mr}"), "runtime", format!("Under {mr}m"), true);
        }
        if let Some(mf) = media_filter {
            push_sig(format!("media:{mf}"), "media", mf.into(), true);
        }
        for &w in &neg_words {
            push_sig(format!("exclude:{w}"), "exclude", format!("No {w}"), false);
        }

        let neg_axis_groups: Vec<Vec<usize>> = neg_words
            .iter()
            .filter_map(|w| neg_axes_v1(w))
            .map(|arr| arr.iter().filter_map(|a| TONE_AXES[..32].iter().position(|&x| x == *a)).collect())
            .collect();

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

            scored.push((idx, 0.46 * d_norm + 0.26 * b_norm + 0.20 * rrf_norm + soft + tone_score));
        }
        scored.sort_by(|a, b| b.1.total_cmp(&a.1));
        let hits = scored.into_iter().take(top_k).map(|(i, s)| self.make_hit(i, s, false)).collect();
        SmartSearchOutput {
            query: req.query.clone(),
            intent: SmartIntent::SemanticVibe,
            confidence: 0.70,
            should_fetch_live_text: !has_descriptor && tokens.len() < 3,
            mode: "semantic".into(),
            corrected_title: None,
            signals,
            relaxations: Vec::new(),
            disambiguation_query: None,
            disambiguation_label: None,
            hits,
            neighbors: Vec::new(),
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
                    let mut s = dot_f32(&self.doc_vecs[i * self.dim..(i + 1) * self.dim], anchor_vec);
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

    fn find_title_prefix_v1(&self, norm_q: &str, has_descriptor: bool) -> Option<usize> {
        let q_len = norm_q.len();
        let q_words = norm_q.split_whitespace().count();
        if q_len < 4 || q_words == 0 || q_words > 6 {
            return None;
        }
        if q_words == 1 && (q_len < 5 || has_descriptor) {
            return None;
        }
        if has_descriptor && q_len < 7 {
            return None;
        }
        let min_notability = if has_descriptor { 0.35 } else { 0.0 };
        let mut best: Option<(usize, f32)> = None;
        for (i, nt) in self.norm_titles.iter().enumerate() {
            if nt.len() < q_len {
                continue;
            }
            let matched = nt.starts_with(norm_q) || nt.strip_prefix("the ").is_some_and(|r| r.starts_with(norm_q));
            if !matched {
                continue;
            }
            let m = &self.meta[i];
            if m.notability < min_notability {
                continue;
            }
            let closeness = q_len as f32 / nt.len().max(1) as f32;
            let rank = 0.55 * m.notability + 0.35 * closeness + 0.10 * m.acclaim;
            if best.is_none_or(|(_, bs)| rank > bs) {
                best = Some((i, rank));
            }
        }
        best.map(|(i, _)| i)
    }

    fn find_fuzzy_title_v1(&self, norm_q: &str, has_descriptor: bool) -> Option<usize> {
        let q_bytes = norm_q.as_bytes();
        let q_len = q_bytes.len();
        if !(4..=48).contains(&q_len) {
            return None;
        }
        let q_words = norm_q.split_whitespace().count();
        if q_words == 0 || q_words > 6 {
            return None;
        }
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
        let min_shared = q_mask.count_ones().saturating_sub((max_dist as u32) * 2);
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
            let sim = 1.0 - (dist as f32 / q_len.max(t_len) as f32);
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
            is_movie: m.ty == "movie",
            year: m.year,
            runtime: m.runtime,
            country: m.country.clone(),
            genres: genres_from_mask(m.gmask),
            acclaim: m.acclaim,
            notability: m.notability,
            cert_bucket: 0,
            score,
            exact_title,
            match_reasons: Vec::new(),
            why_tags: Vec::new(),
        }
    }
}

fn norm_title_v1(s: &str) -> String {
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

fn bm25_tokenize_v1(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    for ch in text.chars() {
        if ch.is_ascii_alphanumeric() {
            cur.push(ch.to_ascii_lowercase());
        } else if !cur.is_empty() {
            push_stemmed_v1(&mut out, std::mem::take(&mut cur));
        }
    }
    if !cur.is_empty() {
        push_stemmed_v1(&mut out, cur);
    }
    out
}

fn push_stemmed_v1(out: &mut Vec<String>, mut t: String) {
    if t.len() <= 1 || STOPWORDS_V1.contains(&t.as_str()) {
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

fn tone_cues_v1(word: &str) -> Option<(&'static [&'static str], &'static [&'static str])> {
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

fn neg_axes_v1(word: &str) -> Option<&'static [&'static str]> {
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

fn country_cue_v1(word: &str) -> Option<&'static str> {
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

fn genre_cue_mask_v1(word: &str) -> u32 {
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

fn parse_decade_v1(tok: &str) -> Option<(u16, u16)> {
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

fn parse_year_v1(tok: &str) -> Option<u16> {
    if tok.len() == 4 {
        let y: u16 = tok.parse().ok()?;
        if (1920..=2029).contains(&y) {
            return Some(y);
        }
    }
    None
}

fn parse_max_runtime_v1(tokens: &[&str]) -> Option<u16> {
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

fn zlib_decompress(bytes: &[u8]) -> Result<Vec<u8>, String> {
    let mut dec = ZlibDecoder::new(bytes);
    let mut out = Vec::new();
    dec.read_to_end(&mut out).map_err(|e| format!("zlib: {e}"))?;
    Ok(out)
}
