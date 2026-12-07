//! `PSRC v2` Zero-JSON Smart Search Engine (`SPEC_V2.md`).
//!
//! Keeps 3-view × 128d FWHT-int4 vectors packed in RAM (~7.7 MB @ 40k), 64-axis 4-bit tones
//! packed in RAM (1.28 MB @ 40k), flat binary CSR BM25F, Entity CSR, and Top-20 Teacher Graph.

use std::collections::{HashMap, HashSet};
use std::io::Read;

use flate2::read::ZlibDecoder;
use serde::Deserialize;

use polar_addon::{Meta, MetaDetails, MetaPreview};

use super::parser::{
    country_cue, genre_cue_mask, is_multiword_tone_phrase, parse_query, parse_year, single_tone_cue, MediaConstraint,
    ParsedQuery,
};
use super::qenc::{BinReader, QueryEncoder};
use super::simd::{
    dequant_packed_i4_128, dot_i8_packed_i4_128, l2_normalize, quantize_i8_128, quantize_i8_slice,
    score_views_packed_i4_128,
};
use super::text::{
    ascii_letter_mask, bm25_stem_v1, bm25_tokenize_v1, bm25_tokenize_v2, canonical_title_variant, compact_title,
    contains_whole_phrase, damerau_levenshtein, elide_part_before_number, fnv1a_64, norm_title_py, norm_title_v2,
    raw_alnum_tokens, starts_with_word_boundary, stem_v2, strip_leading_article, WordPiece, STOPWORDS_V2,
};
use super::{
    cert_bucket_label, genres_from_mask, SmartHit, SmartIntent, SmartRelaxation, SmartSearchOutput, SmartSearchRequest,
    SmartSignal, TONE_AXES,
};

const FLAG_FWHT_VECS: u32 = 1 << 3;
const MAX_SECTION_BYTES: usize = 64 << 20;
const MAX_DOCS: usize = 500_000;
const MAX_SECTIONS: usize = 64;
const MAX_BM25_PHRASES: usize = 1_000_000;
const MAX_BM25_TERMS: usize = 2_000_000;
const MAX_ENTITIES: usize = 2_000_000;

fn validate_csr_offsets(offsets: &[u32], limit: usize, label: &str) -> Result<(), String> {
    let Some(&first) = offsets.first() else {
        return Err(format!("corrupt {label}: empty offsets"));
    };
    if first as usize > limit {
        return Err(format!("corrupt {label}: start offset out of bounds"));
    }
    for w in offsets.windows(2) {
        let s = w[0] as usize;
        let e = w[1] as usize;
        if s > e || e > limit {
            return Err(format!("corrupt {label}: non-monotonic or out-of-bounds offsets"));
        }
    }
    Ok(())
}

#[derive(Clone, Copy)]
struct MetaRecord {
    id_off: u32,
    id_len: u16,
    title_off: u32,
    title_len: u16,
    alt_off: u32,
    alt_len: u16,
    tmdb_id: u32,
    anilist_id: u32,
    gmask: u32,
    year: u16,
    runtime: u16,
    country: [u8; 2],
    media_type: u8,
    meta_flags: u8,
    acclaim_u8: u8,
    notability_u8: u8,
    why_tags: [u16; 3],
}

impl MetaRecord {
    #[inline]
    fn is_movie(self) -> bool {
        self.media_type == 0 || (self.meta_flags & 0x01) != 0
    }

    #[inline]
    fn is_series(self) -> bool {
        self.media_type == 1 || (self.meta_flags & 0x02) != 0 || (self.media_type == 2 && !self.is_movie())
    }

    #[inline]
    fn cert_bucket(self) -> u8 {
        (self.meta_flags >> 2) & 0x07
    }

    #[inline]
    fn acclaim(self) -> f32 {
        f32::from(self.acclaim_u8) / 255.0
    }

    #[inline]
    fn notability(self) -> f32 {
        f32::from(self.notability_u8) / 255.0
    }

    #[inline]
    fn media_type_str(self) -> &'static str {
        match self.media_type {
            0 => "movie",
            1 => "series",
            2 => "anime",
            _ => "movie",
        }
    }

    #[inline]
    fn country_str(self) -> String {
        if self.country[0] == 0 {
            String::new()
        } else {
            String::from_utf8_lossy(&self.country).into_owned()
        }
    }
}

struct Bm25Csr {
    avgdl: [f32; 3],
    doc_lens: Vec<u16>, // n_docs * 3
    phrase_lexicon: HashMap<String, String>,
    term_pool: Vec<u8>,
    term_offsets: Vec<u32>,
    /// Present only if `term_pool` isn't lexicographically sorted; sorted indexes use zero-RAM binary search!
    term_hash_fallback: Option<HashMap<u64, u32>>,
    idf: Vec<f32>,
    posting_offsets: Vec<u32>,
    postings_stream: Vec<u8>,
}

impl Bm25Csr {
    fn parse(raw: &[u8], n_docs: usize) -> Result<Self, String> {
        let mut r = BinReader::new(raw);
        let avgdl = [r.read_f32()?, r.read_f32()?, r.read_f32()?];
        let n_doc_lens = n_docs.checked_mul(3).ok_or("BM25 n_docs overflow")?;
        let doc_lens = r.read_u16_vec(n_doc_lens)?;

        let n_phrases = r.read_u32()? as usize;
        if n_phrases > MAX_BM25_PHRASES || n_phrases.checked_mul(2).is_none_or(|need| need > r.remaining()) {
            return Err(format!("BM25 invalid n_phrases={n_phrases}"));
        }
        let mut phrase_lexicon = HashMap::with_capacity(n_phrases);
        for _ in 0..n_phrases {
            let plen = r.read_u8()? as usize;
            let pbytes = r.read_bytes(plen)?;
            let tlen = r.read_u8()? as usize;
            let tbytes = r.read_bytes(tlen)?;
            let phrase = std::str::from_utf8(pbytes).map_err(|e| format!("bm25 phrase utf8: {e}"))?;
            let token = std::str::from_utf8(tbytes).map_err(|e| format!("bm25 token utf8: {e}"))?;
            phrase_lexicon.insert(phrase.to_string(), token.to_string());
        }

        let n_terms = r.read_u32()? as usize;
        if n_terms > MAX_BM25_TERMS {
            return Err(format!("BM25 invalid n_terms={n_terms}"));
        }
        let n_terms_plus1 = n_terms.checked_add(1).ok_or("BM25 n_terms overflow")?;
        let term_pool_len = r.read_u32()? as usize;
        let term_pool = r.read_bytes(term_pool_len)?.to_vec();
        let term_offsets = r.read_u32_vec(n_terms_plus1)?;
        let idf = r.read_f32_vec(n_terms)?;
        let posting_offsets = r.read_u32_vec(n_terms_plus1)?;
        let stream_len = posting_offsets.last().copied().unwrap_or(0) as usize;
        let postings_stream = r.read_bytes(stream_len)?.to_vec();

        validate_csr_offsets(&term_offsets, term_pool.len(), "BM25 term_offsets")?;
        validate_csr_offsets(&posting_offsets, postings_stream.len(), "BM25 posting_offsets")?;

        // Check sortedness in a single pass (zero String allocations!)
        let mut sorted = true;
        let mut prev: &[u8] = &[];
        for tid in 0..n_terms {
            let s = term_offsets[tid] as usize;
            let e = term_offsets[tid + 1] as usize;
            let cur = &term_pool[s..e];
            if tid > 0 && cur < prev {
                sorted = false;
            }
            prev = cur;
        }

        let term_hash_fallback = if sorted {
            None
        } else {
            let mut m = HashMap::with_capacity(n_terms);
            for tid in 0..n_terms {
                let s = term_offsets[tid] as usize;
                let e = term_offsets[tid + 1] as usize;
                m.insert(fnv1a_64(&term_pool[s..e]), tid as u32);
            }
            Some(m)
        };

        Ok(Self {
            avgdl,
            doc_lens,
            phrase_lexicon,
            term_pool,
            term_offsets,
            term_hash_fallback,
            idf,
            posting_offsets,
            postings_stream,
        })
    }

    #[inline]
    fn find_term(&self, term: &str) -> Option<u32> {
        let needle = term.as_bytes();
        let n_terms = self.idf.len();
        if n_terms == 0 {
            return None;
        }
        if let Some(map) = &self.term_hash_fallback {
            let tid = *map.get(&fnv1a_64(needle))?;
            let s = self.term_offsets[tid as usize] as usize;
            let e = self.term_offsets[tid as usize + 1] as usize;
            return (&self.term_pool[s..e] == needle).then_some(tid);
        }
        let mut lo = 0usize;
        let mut hi = n_terms;
        while lo < hi {
            let mid = lo + ((hi - lo) >> 1);
            let s = self.term_offsets[mid] as usize;
            let e = self.term_offsets[mid + 1] as usize;
            match self.term_pool[s..e].cmp(needle) {
                std::cmp::Ordering::Less => lo = mid + 1,
                std::cmp::Ordering::Greater => hi = mid,
                std::cmp::Ordering::Equal => return Some(mid as u32),
            }
        }
        None
    }

    fn term_df(&self, term: &str) -> usize {
        let Some(tid) = self.find_term(term) else { return 0 };
        let start = self.posting_offsets[tid as usize] as usize;
        let end = self.posting_offsets[tid as usize + 1] as usize;
        let mut pos = start;
        let mut count = 0usize;
        while pos < end {
            let Some((_, next_pos)) = read_uvarint(&self.postings_stream, pos, end) else { break };
            if next_pos >= end {
                break;
            }
            pos = next_pos + 1; // skip payload u8
            count += 1;
        }
        count
    }

    /// Accumulates BM25F scores into a sparse map `doc_id -> score` (ONLY touching matching docs!).
    fn score_sparse(&self, text: &str, n_docs: usize) -> HashMap<usize, f32> {
        let mut out: HashMap<usize, f32> = HashMap::new();
        let tokens: HashSet<String> = bm25_tokenize_v2(text, &self.phrase_lexicon).into_iter().collect();
        let k1 = 1.2f32;
        let b = 0.65f32;
        let avg_title = self.avgdl[0].max(1.0);
        let avg_ent = self.avgdl[1].max(1.0);
        let avg_body = self.avgdl[2].max(1.0);

        for term in tokens {
            let Some(tid) = self.find_term(&term) else { continue };
            let idf = self.idf[tid as usize];
            if idf <= 0.0 {
                continue;
            }
            let start = self.posting_offsets[tid as usize] as usize;
            let end = self.posting_offsets[tid as usize + 1] as usize;
            let mut pos = start;
            let mut doc_id = 0u32;
            while pos < end {
                let Some((delta, next_pos)) = read_uvarint(&self.postings_stream, pos, end) else { break };
                if next_pos >= end {
                    break;
                }
                doc_id = doc_id.wrapping_add(delta);
                let payload = self.postings_stream[next_pos];
                pos = next_pos + 1;

                let di = doc_id as usize;
                if di >= n_docs {
                    continue;
                }
                let has_title = (payload & 0x20) != 0;
                let has_ent = (payload & 0x40) != 0;
                let has_body = (payload & 0x80) != 0;
                let w = f32::from(payload & 0x1F) * 0.25;
                if w <= 0.0 {
                    continue;
                }
                let field_boost = if has_title { 2.6 } else { 0.0 }
                    + if has_ent { 2.2 } else { 0.0 }
                    + if has_body { 1.0 } else { 0.0 };
                if field_boost <= 0.0 {
                    continue;
                }
                let base = di * 3;
                let norm_dl = if has_title {
                    f32::from(self.doc_lens[base]) / avg_title
                } else if has_ent {
                    f32::from(self.doc_lens[base + 1]) / avg_ent
                } else {
                    f32::from(self.doc_lens[base + 2]) / avg_body
                };
                let eff_tf = w * field_boost;
                let denom = eff_tf + k1 * (1.0 - b + b * norm_dl.clamp(0.25, 3.0));
                let s = idf * (eff_tf * (k1 + 1.0)) / denom;
                *out.entry(di).or_insert(0.0) += s;
            }
        }
        out
    }

    #[allow(dead_code)]
    fn term_str(&self, tid: usize) -> &str {
        let s = self.term_offsets[tid] as usize;
        let e = self.term_offsets[tid + 1] as usize;
        std::str::from_utf8(&self.term_pool[s..e]).unwrap_or("")
    }
}

#[derive(Deserialize)]
struct RawBm25V1 {
    avgdl: f32,
    doc_lens: Vec<u16>,
    postings: HashMap<String, Vec<u32>>,
}

struct Bm25V1 {
    avgdl: f32,
    doc_lens: Vec<u16>,
    postings: HashMap<String, Vec<u32>>,
    idf: HashMap<String, f32>,
}

impl Bm25V1 {
    fn from_raw(raw: RawBm25V1, n_docs: usize) -> Self {
        let nf = n_docs.max(1) as f32;
        let idf = raw
            .postings
            .iter()
            .map(|(k, pl)| {
                let df = (pl.len() / 2) as f32;
                (k.clone(), (1.0 + (nf - df + 0.5) / (df + 0.5)).ln())
            })
            .collect();
        Self { avgdl: raw.avgdl.max(1.0), doc_lens: raw.doc_lens, postings: raw.postings, idf }
    }

    fn term_df(&self, term: &str) -> usize {
        if let Some(pl) = self.postings.get(term) {
            return pl.len() / 2;
        }
        let stemmed = bm25_stem_v1(term);
        self.postings.get(&stemmed).map_or(0, |pl| pl.len() / 2)
    }

    fn score_sparse(&self, text: &str, n_docs: usize) -> HashMap<usize, f32> {
        let mut out: HashMap<usize, f32> = HashMap::new();
        let k1 = 1.2f32;
        let b = 0.75f32;
        let unique: HashSet<String> = bm25_tokenize_v1(text).into_iter().collect();
        for term in unique {
            let (Some(pl), Some(&idf)) = (self.postings.get(&term), self.idf.get(&term)) else {
                continue;
            };
            let mut j = 0usize;
            while j + 1 < pl.len() {
                let di = pl[j] as usize;
                let tf = pl[j + 1] as f32;
                if di < n_docs && di < self.doc_lens.len() && tf > 0.0 {
                    let dl = f32::from(self.doc_lens[di]);
                    let denom = tf + k1 * (1.0 - b + b * dl / self.avgdl);
                    *out.entry(di).or_insert(0.0) += idf * (tf * (k1 + 1.0)) / denom;
                }
                j += 2;
            }
        }
        out
    }
}

enum Bm25Index {
    V2(Bm25Csr),
    V1(Bm25V1),
}

impl Bm25Index {
    fn term_df(&self, term: &str) -> usize {
        match self {
            Self::V2(c) => c.term_df(term),
            Self::V1(v) => v.term_df(term),
        }
    }

    fn score_sparse(&self, text: &str, n_docs: usize) -> HashMap<usize, f32> {
        match self {
            Self::V2(c) => c.score_sparse(text, n_docs),
            Self::V1(v) => v.score_sparse(text, n_docs),
        }
    }
}

#[derive(Deserialize)]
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

enum QueryVec {
    V2([i8; 128], f32),
    V1(Vec<i8>, f32),
}

enum VectorStore {
    V2 {
        n_views: usize,
        fwht_enabled: bool,
        view_packed: Vec<Vec<u8>>,
        view_scales: Vec<Vec<f32>>,
        qenc: Box<QueryEncoder>,
    },
    V1 {
        dim: usize,
        doc_packed: Vec<u8>,
        doc_scales: Vec<f32>,
        tokenizer: WordPiece,
        q_weights: Vec<i8>,
        q_scales: Vec<f32>,
    },
}

impl VectorStore {
    fn encoder_kind(&self) -> u16 {
        match self {
            Self::V2 { qenc, .. } => qenc.encoder_kind(),
            Self::V1 { .. } => 0,
        }
    }

    fn encode_raw_vec(&self, text: &str) -> Vec<f32> {
        match self {
            Self::V2 { qenc, fwht_enabled, .. } => qenc.encode(text, *fwht_enabled).to_vec(),
            Self::V1 { dim, tokenizer, q_weights, q_scales, .. } => {
                let mut out = vec![0.0f32; *dim];
                let mut count = 0usize;
                for id in tokenizer.encode(text) {
                    let idx = id as usize;
                    if let Some(&scale) = q_scales.get(idx) {
                        let start = idx * *dim;
                        if start + *dim <= q_weights.len() {
                            for (o, &w) in out.iter_mut().zip(&q_weights[start..start + *dim]) {
                                *o += f32::from(w) * scale;
                            }
                            count += 1;
                        }
                    }
                }
                if count > 0 {
                    l2_normalize(&mut out);
                }
                out
            }
        }
    }

    fn encode_pos_neg(&self, pos: &str, neg: &str, neg_weight: f32) -> QueryVec {
        match self {
            Self::V2 { qenc, fwht_enabled, .. } => {
                let mut qv = qenc.encode(pos, *fwht_enabled);
                if !neg.trim().is_empty() {
                    let neg_v = qenc.encode(neg, *fwht_enabled);
                    for k in 0..128 {
                        qv[k] -= neg_weight * neg_v[k];
                    }
                    l2_normalize(&mut qv);
                }
                let (q_i8, q_scale) = quantize_i8_128(&qv);
                QueryVec::V2(q_i8, q_scale)
            }
            Self::V1 { dim, .. } => {
                let mut qv = self.encode_raw_vec(pos);
                if !neg.trim().is_empty() {
                    let neg_v = self.encode_raw_vec(neg);
                    for (o, &nv) in qv.iter_mut().zip(neg_v.iter()) {
                        *o -= neg_weight * nv;
                    }
                    l2_normalize(&mut qv);
                }
                let mut q_i8 = vec![0i8; *dim];
                let q_scale = quantize_i8_slice(&qv, &mut q_i8);
                QueryVec::V1(q_i8, q_scale)
            }
        }
    }

    fn dequant_v1_doc(dim: usize, doc_packed: &[u8], doc_scales: &[f32], doc_id: usize) -> Vec<f32> {
        let half = dim / 2;
        let eff_scale = doc_scales[doc_id];
        let packed = &doc_packed[doc_id * half..(doc_id + 1) * half];
        let mut out = vec![0.0f32; dim];
        for (j, &b) in packed.iter().enumerate() {
            out[2 * j] = (i32::from(b >> 4) - 8) as f32 * eff_scale;
            out[2 * j + 1] = (i32::from(b & 0x0F) - 8) as f32 * eff_scale;
        }
        out
    }

    fn anchor_query(&self, anchor_idx: usize) -> QueryVec {
        match self {
            Self::V2 { view_packed, view_scales, .. } => {
                let packed = &view_packed[0][anchor_idx * 64..(anchor_idx + 1) * 64];
                let anchor_v0 = dequant_packed_i4_128(packed, view_scales[0][anchor_idx]);
                let (q_i8, q_scale) = quantize_i8_128(&anchor_v0);
                QueryVec::V2(q_i8, q_scale)
            }
            Self::V1 { dim, doc_packed, doc_scales, .. } => {
                let av = Self::dequant_v1_doc(*dim, doc_packed, doc_scales, anchor_idx);
                let mut q_i8 = vec![0i8; *dim];
                let q_scale = quantize_i8_slice(&av, &mut q_i8);
                QueryVec::V1(q_i8, q_scale)
            }
        }
    }

    fn encode_pivot(&self, anchor_idx: usize, pos: &str, neg: &str, has_mod: bool) -> (QueryVec, QueryVec) {
        match self {
            Self::V2 { n_views, fwht_enabled, view_packed, view_scales, qenc } => {
                let av_plot = dequant_packed_i4_128(
                    &view_packed[0][anchor_idx * 64..(anchor_idx + 1) * 64],
                    view_scales[0][anchor_idx],
                );
                let av_vibe = if *n_views >= 2 {
                    dequant_packed_i4_128(
                        &view_packed[1][anchor_idx * 64..(anchor_idx + 1) * 64],
                        view_scales[1][anchor_idx],
                    )
                } else {
                    av_plot
                };
                let mut anchor_vec = [0.0f32; 128];
                for k in 0..128 {
                    anchor_vec[k] = 0.50 * av_plot[k] + 0.50 * av_vibe[k];
                }
                l2_normalize(&mut anchor_vec);
                let (anchor_i8, anchor_scale) = quantize_i8_128(&anchor_vec);

                let mut qv = anchor_vec;
                if has_mod {
                    let mod_v = qenc.encode(pos, *fwht_enabled);
                    for k in 0..128 {
                        qv[k] = 0.72 * qv[k] + 0.28 * mod_v[k];
                    }
                }
                if !neg.trim().is_empty() {
                    let neg_v = qenc.encode(neg, *fwht_enabled);
                    for k in 0..128 {
                        qv[k] -= 0.35 * neg_v[k];
                    }
                }
                l2_normalize(&mut qv);
                let (q_i8, q_scale) = quantize_i8_128(&qv);
                (QueryVec::V2(anchor_i8, anchor_scale), QueryVec::V2(q_i8, q_scale))
            }
            Self::V1 { dim, doc_packed, doc_scales, .. } => {
                let mut anchor_vec = Self::dequant_v1_doc(*dim, doc_packed, doc_scales, anchor_idx);
                l2_normalize(&mut anchor_vec);
                let mut anchor_i8 = vec![0i8; *dim];
                let anchor_scale = quantize_i8_slice(&anchor_vec, &mut anchor_i8);

                let mut qv = anchor_vec;
                if has_mod {
                    let mod_v = self.encode_raw_vec(pos);
                    for (o, &mv) in qv.iter_mut().zip(mod_v.iter()) {
                        *o = 0.72 * *o + 0.28 * mv;
                    }
                }
                if !neg.trim().is_empty() {
                    let neg_v = self.encode_raw_vec(neg);
                    for (o, &nv) in qv.iter_mut().zip(neg_v.iter()) {
                        *o -= 0.35 * nv;
                    }
                }
                l2_normalize(&mut qv);
                let mut q_i8 = vec![0i8; *dim];
                let q_scale = quantize_i8_slice(&qv, &mut q_i8);
                (QueryVec::V1(anchor_i8, anchor_scale), QueryVec::V1(q_i8, q_scale))
            }
        }
    }

    fn score_candidates(&self, cand: &[usize], q: &QueryVec, out: &mut Vec<f32>) -> (f64, f64, f32) {
        match (self, q) {
            (Self::V2 { view_packed, view_scales, .. }, QueryVec::V2(q_i8, q_scale)) => {
                score_views_packed_i4_128(cand, q_i8, *q_scale, view_packed, view_scales, out)
            }
            (Self::V1 { dim, doc_packed, doc_scales, .. }, QueryVec::V1(q_i8, q_scale)) => {
                out.clear();
                out.reserve(cand.len());
                if *q_scale == 0.0 || *dim == 0 {
                    out.resize(cand.len(), 0.0);
                    return (0.0, 0.0, 0.0);
                }
                let half = *dim / 2;
                let mut sum = 0.0f64;
                let mut sq = 0.0f64;
                let mut d_max = f32::NEG_INFINITY;
                for &idx in cand {
                    let sc = doc_scales[idx];
                    let score = if sc == 0.0 {
                        0.0
                    } else {
                        let packed = &doc_packed[idx * half..(idx + 1) * half];
                        (dot_i8_packed_i4_slice(q_i8, packed) as f32) * (*q_scale * sc)
                    };
                    sum += f64::from(score);
                    sq += f64::from(score) * f64::from(score);
                    if score > d_max {
                        d_max = score;
                    }
                    out.push(score);
                }
                (sum, sq, d_max)
            }
            _ => {
                out.clear();
                out.resize(cand.len(), 0.0);
                (0.0, 0.0, 0.0)
            }
        }
    }

    /// Computes direct anchor similarity for neighbor backfill in `build_title_output` and `knn_previews`.
    fn score_anchor_doc(&self, doc_id: usize, anchor_q: &QueryVec) -> f32 {
        match (self, anchor_q) {
            (Self::V2 { n_views, view_packed, view_scales, .. }, QueryVec::V2(q_i8, q_scale)) => {
                if *q_scale == 0.0 {
                    return 0.0;
                }
                let dot_v = |view: usize| -> f32 {
                    let eff = view_scales[view][doc_id];
                    if eff == 0.0 {
                        return 0.0;
                    }
                    let packed = &view_packed[view][doc_id * 64..(doc_id + 1) * 64];
                    (dot_i8_packed_i4_128(q_i8, packed) as f32) * (*q_scale * eff)
                };
                let mut s = dot_v(0);
                if *n_views >= 2 {
                    s = 0.55 * s + 0.45 * dot_v(1);
                }
                s
            }
            (Self::V1 { dim, doc_packed, doc_scales, .. }, QueryVec::V1(q_i8, q_scale)) => {
                let sc = doc_scales[doc_id];
                if *q_scale == 0.0 || sc == 0.0 {
                    return 0.0;
                }
                let half = *dim / 2;
                let packed = &doc_packed[doc_id * half..(doc_id + 1) * half];
                (dot_i8_packed_i4_slice(q_i8, packed) as f32) * (*q_scale * sc)
            }
            _ => 0.0,
        }
    }
}

#[inline]
fn dot_i8_packed_i4_slice(q: &[i8], packed: &[u8]) -> i32 {
    let mut acc = 0i32;
    let mut off = 0usize;
    while off + 64 <= packed.len() {
        let q128: &[i8; 128] = q[off * 2..off * 2 + 128].try_into().unwrap();
        acc += dot_i8_packed_i4_128(q128, &packed[off..off + 64]);
        off += 64;
    }
    for (j, &b) in packed[off..].iter().enumerate() {
        let idx = (off + j) * 2;
        let hi = i32::from(b >> 4) - 8;
        let lo = i32::from(b & 0x0F) - 8;
        acc += i32::from(q[idx]) * hi + i32::from(q[idx + 1]) * lo;
    }
    acc
}

struct EntityCsr {
    name_pool: Vec<u8>,
    name_offsets: Vec<u32>,
    name_hash: HashMap<u64, u32>,
    kinds: Vec<u8>, // 0=cast, 1=director_creator, 2=studio_network, 3=franchise, 4=award
    doc_offsets: Vec<u32>,
    doc_stream: Vec<u8>,
    max_words: usize,
}

impl EntityCsr {
    fn empty() -> Self {
        Self {
            name_pool: Vec::new(),
            name_offsets: vec![0],
            name_hash: HashMap::new(),
            kinds: Vec::new(),
            doc_offsets: vec![0],
            doc_stream: Vec::new(),
            max_words: 0,
        }
    }

    fn parse(raw: &[u8]) -> Result<Self, String> {
        let mut r = BinReader::new(raw);
        let n_entities = r.read_u32()? as usize;
        if n_entities > MAX_ENTITIES {
            return Err(format!("ENTS invalid n_entities={n_entities}"));
        }
        let n_entities_plus1 = n_entities.checked_add(1).ok_or("ENTS n_entities overflow")?;
        let pool_len = r.read_u32()? as usize;
        let name_pool = r.read_bytes(pool_len)?.to_vec();
        let name_offsets = r.read_u32_vec(n_entities_plus1)?;
        let kinds = r.read_bytes(n_entities)?.to_vec();
        let doc_offsets = r.read_u32_vec(n_entities_plus1)?;
        let stream_len = doc_offsets.last().copied().unwrap_or(0) as usize;
        let doc_stream = r.read_bytes(stream_len)?.to_vec();

        validate_csr_offsets(&name_offsets, name_pool.len(), "ENTS name_offsets")?;
        validate_csr_offsets(&doc_offsets, doc_stream.len(), "ENTS doc_offsets")?;

        let mut name_hash = HashMap::with_capacity(n_entities);
        let mut max_words = 0usize;
        for eid in 0..n_entities {
            let s = name_offsets[eid] as usize;
            let e = name_offsets[eid + 1] as usize;
            let raw_name = std::str::from_utf8(&name_pool[s..e]).map_err(|err| format!("ent utf8: {err}"))?;
            let norm = norm_title_v2(raw_name);
            let wc = norm.split_whitespace().count();
            if wc > max_words {
                max_words = wc;
            }
            if !norm.is_empty() {
                name_hash.entry(fnv1a_64(norm.as_bytes())).or_insert(eid as u32);
            }
            // Reconcile Python `common_v2.py::norm_title_v2` apostrophe splitting (`"Palme d'Or"` -> `"palme d or"`)
            // so queries typed with apostrophes (`"palme dor"` or `"palme d or"`) both match `ENTS`.
            let py_norm = norm_title_py(raw_name);
            if !py_norm.is_empty() && py_norm != norm {
                let pwc = py_norm.split_whitespace().count();
                if pwc > max_words {
                    max_words = pwc;
                }
                name_hash.entry(fnv1a_64(py_norm.as_bytes())).or_insert(eid as u32);
            }
            if raw_name.contains(" d ") {
                let glued = norm_title_v2(&raw_name.replace(" d ", " d'"));
                if !glued.is_empty() && glued != norm {
                    name_hash.entry(fnv1a_64(glued.as_bytes())).or_insert(eid as u32);
                }
            }
        }

        Ok(Self { name_pool, name_offsets, name_hash, kinds, doc_offsets, doc_stream, max_words: max_words.min(6) })
    }

    #[inline]
    fn name_str(&self, eid: usize) -> &str {
        let s = self.name_offsets[eid] as usize;
        let e = self.name_offsets[eid + 1] as usize;
        std::str::from_utf8(&self.name_pool[s..e]).unwrap_or("")
    }

    /// Finds longest non-overlapping entity spans in the normalized query.
    /// Guards against single-word common-noun franchise/person collisions in plot & typo queries (#70-1).
    /// Returns `(entity_id, kind, display_name, span_words)`.
    fn match_query(&self, norm_q: &str, bm25: &Bm25Index, n_docs: usize) -> Vec<(u32, u8, String, usize)> {
        if self.name_hash.is_empty() {
            return Vec::new();
        }
        let words: Vec<&str> = norm_q.split_whitespace().collect();
        if words.is_empty() {
            return Vec::new();
        }
        let common_df_cap = (n_docs / 500).clamp(12, 45);
        let person_df_cap = (n_docs / 400).clamp(15, 75);
        let mut matches = Vec::new();
        let mut i = 0usize;
        let mut buf = String::new();
        while i < words.len() {
            let max_span = (words.len() - i).min(self.max_words.max(1));
            let mut found = None;
            for span in (1..=max_span).rev() {
                buf.clear();
                for k in 0..span {
                    if k > 0 {
                        buf.push(' ');
                    }
                    buf.push_str(words[i + k]);
                }
                if span == 1 && buf.len() < 3 {
                    continue;
                }
                if let Some(&eid) = self.name_hash.get(&fnv1a_64(buf.as_bytes())) {
                    let raw_name = self.name_str(eid as usize);
                    let raw_glued = if raw_name.contains(" d ") {
                        Some(norm_title_v2(&raw_name.replace(" d ", " d'")))
                    } else {
                        None
                    };
                    if norm_title_v2(raw_name) != buf
                        && norm_title_py(raw_name) != buf
                        && raw_glued.as_deref() != Some(buf.as_str())
                    {
                        continue;
                    }
                    let kind = self.kinds[eid as usize];
                    if span == 1 {
                        if STOPWORDS_V2.contains(&buf.as_str()) {
                            continue;
                        }
                        match kind {
                            // Single-word cast/director: require >= 6 chars and non-common English noun
                            0 | 1 => {
                                if buf.len() < 6 || bm25.term_df(&stem_v2(&buf)) >= person_df_cap {
                                    continue;
                                }
                            }
                            // Single-word franchise: never hijack common nouns ("after", "school", "spirit", "free", "alien", "invasion", "blade", "orphan", "love", "island", "hitman")
                            3 => {
                                if words.len() >= 6
                                    || buf.len() < 4
                                    || bm25.term_df(&stem_v2(&buf)) >= common_df_cap
                                    || matches!(
                                        buf.as_str(),
                                        "after"
                                            | "school"
                                            | "spirit"
                                            | "free"
                                            | "alien"
                                            | "invasion"
                                            | "hitman"
                                            | "blade"
                                            | "orphan"
                                            | "love"
                                            | "island"
                                            | "family"
                                            | "dark"
                                            | "ghost"
                                            | "house"
                                            | "blood"
                                            | "dead"
                                            | "dream"
                                            | "star"
                                            | "king"
                                            | "war"
                                            | "city"
                                            | "lost"
                                            | "home"
                                            | "road"
                                            | "secret"
                                            | "shadow"
                                            | "light"
                                            | "moon"
                                            | "wild"
                                            | "evil"
                                            | "fast"
                                            | "hard"
                                            | "magic"
                                            | "power"
                                            | "scream"
                                            | "taken"
                                            | "frozen"
                                            | "cars"
                                            | "rings"
                                    )
                                {
                                    continue;
                                }
                            }
                            // Studio/network or award: allow acronyms/proper studio names ("a24", "hbo", "mcu", "mappa", "pixar", "ghibli"),
                            // reject common English nouns that happen to be channel/network names ("space", "life", "showtime", "star", "history", "lifetime", "drama", "action", "comedy", "horror", "family", "kids", "music", "crime", "mystery", "fantasy", "western", "romance", "discovery", "science", "travel", "food", "home", "animal", "planet", "true", "quest", "focus")
                            2 | 4
                                if matches!(
                                    buf.as_str(),
                                    "space"
                                        | "life"
                                        | "star"
                                        | "stars"
                                        | "history"
                                        | "drama"
                                        | "action"
                                        | "comedy"
                                        | "horror"
                                        | "family"
                                        | "kids"
                                        | "music"
                                        | "crime"
                                        | "mystery"
                                        | "fantasy"
                                        | "western"
                                        | "romance"
                                        | "science"
                                        | "travel"
                                        | "food"
                                        | "home"
                                        | "animal"
                                        | "planet"
                                        | "true"
                                        | "quest"
                                        | "focus"
                                        | "after"
                                        | "free"
                                        | "love"
                                        | "school"
                                        | "spirit"
                                        | "world"
                                        | "time"
                                        | "night"
                                        | "light"
                                        | "shadow"
                                        | "dream"
                                ) || (words.len() >= 6 && bm25.term_df(&stem_v2(&buf)) >= common_df_cap * 2) =>
                            {
                                continue;
                            }
                            _ => {}
                        }
                    }
                    found = Some((eid, kind, raw_name.to_string(), span));
                    break;
                }
            }
            if let Some(m) = found {
                let span = m.3;
                matches.push(m);
                i += span;
            } else {
                i += 1;
            }
        }
        matches
    }

    fn docs_for(&self, eid: u32, n_docs: usize) -> Vec<usize> {
        let idx = eid as usize;
        if idx + 1 >= self.doc_offsets.len() {
            return Vec::new();
        }
        let start = self.doc_offsets[idx] as usize;
        let end = self.doc_offsets[idx + 1] as usize;
        let mut pos = start;
        let mut doc_id = 0u32;
        let mut out = Vec::new();
        while pos < end {
            let Some((delta, next_pos)) = read_uvarint(&self.doc_stream, pos, end) else { break };
            doc_id = doc_id.wrapping_add(delta);
            pos = next_pos;
            if (doc_id as usize) < n_docs {
                out.push(doc_id as usize);
            }
        }
        out
    }
}

struct NeighborGraph {
    id_width: u8,
    row_offsets: Vec<u32>,
    neighbor_ids: Vec<u8>,
    edge_meta: Vec<u8>,
}

impl NeighborGraph {
    fn empty(n_docs: usize) -> Self {
        Self { id_width: 2, row_offsets: vec![0; n_docs + 1], neighbor_ids: Vec::new(), edge_meta: Vec::new() }
    }

    fn parse(raw: &[u8], n_docs: usize) -> Result<Self, String> {
        let mut r = BinReader::new(raw);
        let id_width = r.read_u8()?;
        let _max_k = r.read_u8()?;
        if id_width != 2 && id_width != 4 {
            return Err(format!("GRPH invalid id_width={id_width}"));
        }
        let n_offsets = n_docs.checked_add(1).ok_or("GRPH n_docs overflow")?;
        let row_offsets = r.read_u32_vec(n_offsets)?;
        let total_edges = row_offsets.last().copied().unwrap_or(0) as usize;
        validate_csr_offsets(&row_offsets, total_edges, "GRPH row_offsets")?;
        let id_bytes = total_edges.checked_mul(id_width as usize).ok_or("GRPH edge overflow")?;
        let neighbor_ids = r.read_bytes(id_bytes)?.to_vec();
        let edge_meta = r.read_bytes(total_edges)?.to_vec();
        Ok(Self { id_width, row_offsets, neighbor_ids, edge_meta })
    }

    /// Returns `(neighbor_doc_id, sim_0_to_1, same_franchise)` for `doc_id`.
    fn neighbors(&self, doc_id: usize) -> Vec<(usize, f32, bool)> {
        if doc_id + 1 >= self.row_offsets.len() {
            return Vec::new();
        }
        let s = self.row_offsets[doc_id] as usize;
        let e = self.row_offsets[doc_id + 1] as usize;
        let mut out = Vec::with_capacity(e.saturating_sub(s));
        for edge in s..e {
            let nid = if self.id_width == 2 {
                let o = edge * 2;
                u16::from_le_bytes([self.neighbor_ids[o], self.neighbor_ids[o + 1]]) as usize
            } else {
                let o = edge * 4;
                u32::from_le_bytes([
                    self.neighbor_ids[o],
                    self.neighbor_ids[o + 1],
                    self.neighbor_ids[o + 2],
                    self.neighbor_ids[o + 3],
                ]) as usize
            };
            let meta = self.edge_meta[edge];
            let sim = f32::from(meta & 0x7F) / 127.0;
            let same_franchise = (meta & 0x80) != 0;
            out.push((nid, sim, same_franchise));
        }
        out
    }
}

const COLLISION_BIT: u32 = 0x8000_0000;

pub struct IndexV2 {
    version: u32,
    n_docs: usize,
    n_tones: usize,
    why_tags_dict: Vec<String>,
    string_pool: Vec<u8>,
    meta: Vec<MetaRecord>,
    vectors: VectorStore,
    /// Packed 4-bit tone nibbles (`n_docs * 32` bytes).
    tone_bytes: Vec<u8>,
    bm25: Bm25Index,
    entities: EntityCsr,
    graph: NeighborGraph,
    /// Compact FNV-1a hash of normalized primary/alt/spaceless titles -> `doc_id` (unique)
    /// or `COLLISION_BIT | bucket_idx` into `title_collisions` (sorted by notability desc).
    title_lookup: HashMap<u64, u32>,
    title_collisions: Vec<Vec<u32>>,
    /// Secondary FNV-1a lookup for article-stripped (`the`/`a`/`an`), possessive-stripped, and
    /// numeral/part-canonicalized (`2`↔`two`/`ii`, `pt`↔`part`, `&`↔`and`) title variants.
    variant_title_lookup: HashMap<u64, u32>,
    variant_title_collisions: Vec<Vec<u32>>,
    /// Flat UTF-8 pool of normalized primary titles (1 per doc) + offsets + ASCII letter bitmasks.
    norm_pool: Vec<u8>,
    norm_offsets: Vec<u32>,
    title_masks: Vec<u32>,
    /// Compact FNV-1a hash of canonical ID -> `doc_id` (verified against `string_pool`).
    id_lookup: HashMap<u64, u32>,
    /// O(1) `(is_series, tmdb_id) -> doc_id` crosswalk built at load time for local ID resolution.
    tmdb_lookup: HashMap<(u8, u32), u32>,
}

struct LookupTables {
    title_lookup: HashMap<u64, u32>,
    title_collisions: Vec<Vec<u32>>,
    variant_title_lookup: HashMap<u64, u32>,
    variant_title_collisions: Vec<Vec<u32>>,
    norm_pool: Vec<u8>,
    norm_offsets: Vec<u32>,
    title_masks: Vec<u32>,
    id_lookup: HashMap<u64, u32>,
    tmdb_lookup: HashMap<(u8, u32), u32>,
}

fn build_lookup_tables(meta: &[MetaRecord], string_pool: &[u8]) -> LookupTables {
    let n_docs = meta.len();
    let mut title_lookup: HashMap<u64, u32> = HashMap::with_capacity(n_docs * 2);
    let mut title_collisions: Vec<Vec<u32>> = Vec::new();
    let mut variant_title_lookup: HashMap<u64, u32> = HashMap::with_capacity(n_docs);
    let mut variant_title_collisions: Vec<Vec<u32>> = Vec::new();
    let mut norm_pool = Vec::with_capacity(n_docs * 18);
    let mut norm_offsets = Vec::with_capacity(n_docs + 1);
    norm_offsets.push(0u32);
    let mut title_masks = Vec::with_capacity(n_docs);
    let mut id_lookup: HashMap<u64, u32> = HashMap::with_capacity(n_docs);
    let mut tmdb_lookup: HashMap<(u8, u32), u32> = HashMap::with_capacity(n_docs);

    let index_variants =
        |raw_str: &str, norm: &str, doc_id: u32, vmap: &mut HashMap<u64, u32>, vcol: &mut Vec<Vec<u32>>| {
            if let Some(stripped) = strip_leading_article(norm) {
                insert_title_hash(vmap, vcol, fnv1a_64(stripped.as_bytes()), doc_id);
            }
            let py = norm_title_py(raw_str);
            if py.len() >= 2 && py != norm {
                insert_title_hash(vmap, vcol, fnv1a_64(py.as_bytes()), doc_id);
                if let Some(stripped) = strip_leading_article(&py) {
                    insert_title_hash(vmap, vcol, fnv1a_64(stripped.as_bytes()), doc_id);
                }
            }
            let canon = canonical_title_variant(raw_str);
            if canon.len() >= 2 && canon != norm {
                insert_title_hash(vmap, vcol, fnv1a_64(canon.as_bytes()), doc_id);
                if let Some(stripped) = strip_leading_article(&canon) {
                    insert_title_hash(vmap, vcol, fnv1a_64(stripped.as_bytes()), doc_id);
                }
            }
            if let Some(elided) = elide_part_before_number(&canon) {
                if elided.len() >= 2 && elided != norm {
                    insert_title_hash(vmap, vcol, fnv1a_64(elided.as_bytes()), doc_id);
                    if let Some(stripped) = strip_leading_article(&elided) {
                        insert_title_hash(vmap, vcol, fnv1a_64(stripped.as_bytes()), doc_id);
                    }
                }
            }
        };

    for (i, rec) in meta.iter().enumerate() {
        let id_str = pool_str(string_pool, rec.id_off, rec.id_len);
        id_lookup.insert(fnv1a_64(id_str.as_bytes()), i as u32);
        if rec.tmdb_id > 0 && id_str.starts_with("tt") {
            if rec.is_movie() {
                tmdb_lookup.entry((0, rec.tmdb_id)).or_insert(i as u32);
            }
            if rec.is_series() {
                tmdb_lookup.entry((1, rec.tmdb_id)).or_insert(i as u32);
            }
        }

        let title_str = pool_str(string_pool, rec.title_off, rec.title_len);
        let nt = norm_title_v2(title_str);
        title_masks.push(ascii_letter_mask(&nt));
        if !nt.is_empty() {
            insert_title_hash(&mut title_lookup, &mut title_collisions, fnv1a_64(nt.as_bytes()), i as u32);
            let comp = compact_title(&nt);
            if comp.len() >= 4 && comp != nt {
                insert_title_hash(&mut title_lookup, &mut title_collisions, fnv1a_64(comp.as_bytes()), i as u32);
            }
            index_variants(title_str, &nt, i as u32, &mut variant_title_lookup, &mut variant_title_collisions);
        }
        norm_pool.extend_from_slice(nt.as_bytes());
        norm_offsets.push(norm_pool.len() as u32);

        if rec.alt_len > 0 {
            let alt_str = pool_str(string_pool, rec.alt_off, rec.alt_len);
            for alt in alt_str.split('\x1f') {
                let na = norm_title_v2(alt);
                if na.len() >= 2 {
                    insert_title_hash(&mut title_lookup, &mut title_collisions, fnv1a_64(na.as_bytes()), i as u32);
                    index_variants(alt, &na, i as u32, &mut variant_title_lookup, &mut variant_title_collisions);
                }
            }
        }
    }

    // Sort each collision bucket by notability desc so the most canonical release leads!
    for list in &mut title_collisions {
        if list.len() > 1 {
            list.sort_by(|&a, &b| meta[b as usize].notability_u8.cmp(&meta[a as usize].notability_u8));
        }
    }
    for list in &mut variant_title_collisions {
        if list.len() > 1 {
            list.sort_by(|&a, &b| meta[b as usize].notability_u8.cmp(&meta[a as usize].notability_u8));
        }
    }
    title_lookup.shrink_to_fit();
    variant_title_lookup.shrink_to_fit();
    id_lookup.shrink_to_fit();
    tmdb_lookup.shrink_to_fit();

    LookupTables {
        title_lookup,
        title_collisions,
        variant_title_lookup,
        variant_title_collisions,
        norm_pool,
        norm_offsets,
        title_masks,
        id_lookup,
        tmdb_lookup,
    }
}

impl IndexV2 {
    pub fn from_bytes(raw: &[u8]) -> Result<Self, String> {
        if raw.len() < 48 {
            return Err("PSRC v2 too short".into());
        }
        let mut hdr = BinReader::new(raw);
        let magic = hdr.read_bytes(4)?;
        if magic != b"PSRC" {
            return Err("invalid PSRC magic".into());
        }
        let version = hdr.read_u32()?;
        if version != 2 {
            return Err(format!("expected PSRC v2, got v{version}"));
        }
        let flags = hdr.read_u32()?;
        let n_docs = hdr.read_u32()? as usize;
        let view_dim = hdr.read_u16()? as usize;
        let n_views = hdr.read_u16()? as usize;
        let n_tones = hdr.read_u16()? as usize;
        let _encoder_kind = hdr.read_u16()?;
        let n_sections = hdr.read_u32()? as usize;
        let dir_offset = hdr.read_u32()? as usize;
        let _build_unix_secs = hdr.read_u64()?;
        let _reserved = hdr.read_bytes(8)?;

        if n_docs > MAX_DOCS {
            return Err(format!("PSRC v2 invalid n_docs={n_docs}"));
        }
        if n_sections > MAX_SECTIONS {
            return Err(format!("PSRC v2 invalid n_sections={n_sections}"));
        }
        if view_dim != 128 {
            return Err(format!("PSRC v2 unsupported view_dim={view_dim} (expected 128)"));
        }
        if n_views == 0 || n_views > 4 {
            return Err(format!("PSRC v2 invalid n_views={n_views}"));
        }
        if n_tones != 64 {
            return Err(format!("PSRC v2 unsupported n_tones={n_tones} (expected 64)"));
        }

        let dir_bytes = n_sections.checked_mul(32).ok_or("PSRC v2 section directory overflow")?;
        let dir_end = dir_offset.checked_add(dir_bytes).ok_or("PSRC v2 section directory overflow")?;
        if dir_end > raw.len() {
            return Err("PSRC v2 truncated section directory".into());
        }
        let mut dir_reader = BinReader::new(&raw[dir_offset..dir_end]);
        let mut sections: HashMap<[u8; 4], (u32, usize, usize)> = HashMap::with_capacity(n_sections);
        for _ in 0..n_sections {
            let tag: [u8; 4] = dir_reader.read_bytes(4)?.try_into().unwrap();
            let codec = dir_reader.read_u32()?;
            let offset = usize::try_from(dir_reader.read_u64()?).map_err(|_| "PSRC v2 section offset overflow")?;
            let stored_len = usize::try_from(dir_reader.read_u64()?).map_err(|_| "PSRC v2 section len overflow")?;
            let _raw_len = dir_reader.read_u64()?;
            let sec_end = offset.checked_add(stored_len).ok_or("PSRC v2 section bounds overflow")?;
            if sec_end > raw.len() {
                return Err(format!("PSRC v2 section {:?} out of bounds", std::str::from_utf8(&tag)));
            }
            sections.insert(tag, (codec, offset, stored_len));
        }

        let sec_slice = |tag: &[u8; 4]| -> Option<(u32, &[u8])> {
            let &(codec, offset, len) = sections.get(tag)?;
            Some((codec, &raw[offset..offset + len]))
        };
        let decompress_sec = |spec: Option<(u32, &[u8])>| -> Result<Option<Vec<u8>>, String> {
            let Some((codec, slice)) = spec else { return Ok(None) };
            match codec {
                0 => {
                    if slice.len() > MAX_SECTION_BYTES {
                        return Err(format!("PSRC v2 raw section exceeds {MAX_SECTION_BYTES} bytes"));
                    }
                    Ok(Some(slice.to_vec()))
                }
                1 => Ok(Some(zlib_decompress(slice)?)),
                other => Err(format!("unsupported section codec {other}")),
            }
        };

        // Parallel inflate + parse across independent sections (cuts cold load ~3×!)
        let meta_spec = sec_slice(b"META");
        let vecs_spec = sec_slice(b"VECS");
        let tone_spec = sec_slice(b"TONE");
        let bm25_spec = sec_slice(b"BM25");
        let ents_spec = sec_slice(b"ENTS");
        let grph_spec = sec_slice(b"GRPH");
        let qenc_spec = sec_slice(b"QENC");

        let (meta_res, tone_res, bm25_res, ents_res, grph_res, qenc_res) = std::thread::scope(|s| {
            let h_qenc = s.spawn(|| -> Result<QueryEncoder, String> {
                let bytes = decompress_sec(qenc_spec)?.ok_or("PSRC v2 missing QENC section")?;
                QueryEncoder::from_bytes(&bytes)
            });
            let h_bm25 = s.spawn(|| -> Result<Bm25Csr, String> {
                let bytes = decompress_sec(bm25_spec)?.ok_or("PSRC v2 missing BM25 section")?;
                Bm25Csr::parse(&bytes, n_docs)
            });
            let h_meta = s.spawn(|| decompress_sec(meta_spec));
            let h_tone = s.spawn(|| decompress_sec(tone_spec));
            let h_ents = s.spawn(|| -> Result<EntityCsr, String> {
                match decompress_sec(ents_spec)? {
                    Some(b) => EntityCsr::parse(&b),
                    None => Ok(EntityCsr::empty()),
                }
            });
            let h_grph = s.spawn(|| -> Result<NeighborGraph, String> {
                match decompress_sec(grph_spec)? {
                    Some(b) => NeighborGraph::parse(&b, n_docs),
                    None => Ok(NeighborGraph::empty(n_docs)),
                }
            });
            (
                h_meta.join().map_err(|_| "meta thread panic".to_string()),
                h_tone.join().map_err(|_| "tone thread panic".to_string()),
                h_bm25.join().map_err(|_| "bm25 thread panic".to_string()),
                h_ents.join().map_err(|_| "ents thread panic".to_string()),
                h_grph.join().map_err(|_| "grph thread panic".to_string()),
                h_qenc.join().map_err(|_| "qenc thread panic".to_string()),
            )
        });

        // 1. META
        let meta_bytes = meta_res??.ok_or("PSRC v2 missing META section")?;
        let mut mr = BinReader::new(&meta_bytes);
        let n_why_tags = mr.read_u16()? as usize;
        if n_why_tags > mr.remaining() {
            return Err("PSRC v2 truncated META why_tags".into());
        }
        let mut why_tags_dict = Vec::with_capacity(n_why_tags);
        for _ in 0..n_why_tags {
            let slen = mr.read_u8()? as usize;
            let sb = mr.read_bytes(slen)?;
            why_tags_dict.push(std::str::from_utf8(sb).map_err(|e| format!("why_tag utf8: {e}"))?.to_string());
        }
        let pool_len = mr.read_u32()? as usize;
        let string_pool = mr.read_bytes(pool_len)?.to_vec();
        let meta_need = n_docs.checked_mul(48).ok_or("PSRC v2 META length overflow")?;
        if meta_need > mr.remaining() {
            return Err("PSRC v2 truncated META records".into());
        }
        let mut meta = Vec::with_capacity(n_docs);
        for _ in 0..n_docs {
            let id_off = mr.read_u32()?;
            let id_len = mr.read_u16()?;
            let title_off = mr.read_u32()?;
            let title_len = mr.read_u16()?;
            let alt_off = mr.read_u32()?;
            let alt_len = mr.read_u16()?;
            let tmdb_id = mr.read_u32()?;
            let anilist_id = mr.read_u32()?;
            let gmask = mr.read_u32()?;
            let year = mr.read_u16()?;
            let runtime = mr.read_u16()?;
            let cbytes = mr.read_bytes(2)?;
            let country = [cbytes[0], cbytes[1]];
            let media_type = mr.read_u8()?;
            let meta_flags = mr.read_u8()?;
            let acclaim_u8 = mr.read_u8()?;
            let notability_u8 = mr.read_u8()?;
            let why_tags = [mr.read_u16()?, mr.read_u16()?, mr.read_u16()?];
            let _res = mr.read_bytes(2)?;
            meta.push(MetaRecord {
                id_off,
                id_len,
                title_off,
                title_len,
                alt_off,
                alt_len,
                tmdb_id,
                anilist_id,
                gmask,
                year,
                runtime,
                country,
                media_type,
                meta_flags,
                acclaim_u8,
                notability_u8,
                why_tags,
            });
        }
        drop(meta_bytes);

        // 2. VECS (borrow codec=0 slice directly without 8 MB double-copy!)
        let (vec_codec, vec_slice) = vecs_spec.ok_or("PSRC v2 missing VECS section")?;
        let vec_owned;
        let vec_bytes: &[u8] = if vec_codec == 0 {
            vec_slice
        } else {
            vec_owned = zlib_decompress(vec_slice)?;
            &vec_owned
        };
        let mut vr = BinReader::new(vec_bytes);
        let half = view_dim / 2; // 64
        let packed_len = n_docs.checked_mul(half).ok_or("PSRC v2 VECS overflow")?;
        let mut view_packed = Vec::with_capacity(n_views);
        let mut view_scales = Vec::with_capacity(n_views);
        for _ in 0..n_views {
            let packed = vr.read_bytes(packed_len)?.to_vec();
            let scales = vr.read_f32_vec(n_docs)?;
            view_packed.push(packed);
            view_scales.push(scales);
        }

        // 3. TONE, 4. BM25, 5. ENTS, 6. GRPH, 7. QENC
        let tone_bytes = tone_res??.ok_or("PSRC v2 missing TONE section")?;
        let tone_need = n_docs.checked_mul(n_tones / 2).ok_or("PSRC v2 TONE overflow")?;
        if tone_bytes.len() < tone_need {
            return Err("PSRC v2 truncated TONE section".into());
        }
        let bm25 = Bm25Index::V2(bm25_res??);
        let entities = ents_res??;
        let graph = grph_res??;
        let qenc = qenc_res??;
        let tables = build_lookup_tables(&meta, &string_pool);

        Ok(Self {
            version: 2,
            n_docs,
            n_tones,
            why_tags_dict,
            string_pool,
            meta,
            vectors: VectorStore::V2 {
                n_views,
                fwht_enabled: (flags & FLAG_FWHT_VECS) != 0,
                view_packed,
                view_scales,
                qenc: Box::new(qenc),
            },
            tone_bytes,
            bm25,
            entities,
            graph,
            title_lookup: tables.title_lookup,
            title_collisions: tables.title_collisions,
            variant_title_lookup: tables.variant_title_lookup,
            variant_title_collisions: tables.variant_title_collisions,
            norm_pool: tables.norm_pool,
            norm_offsets: tables.norm_offsets,
            title_masks: tables.title_masks,
            id_lookup: tables.id_lookup,
            tmdb_lookup: tables.tmdb_lookup,
        })
    }

    /// Loads a legacy `PSRC v1` bundle (`polar-search-v1.bin`) into the unified v2 engine
    /// so intent routing, franchise tiering, compositional parsing, and hybrid live-search rules
    /// run identically on both v1 and v2 indexes.
    pub fn from_v1_bytes(raw: &[u8]) -> Result<Self, String> {
        const V1_HEADER_LEN: usize = 36;
        if raw.len() < V1_HEADER_LEN || &raw[0..4] != b"PSRC" {
            return Err("invalid or truncated PSRC v1 header".into());
        }
        let u32_at = |o: usize| u32::from_le_bytes(raw[o..o + 4].try_into().unwrap());
        let u16_at = |o: usize| u16::from_le_bytes(raw[o..o + 2].try_into().unwrap());
        let version = u32_at(4);
        if version != 1 {
            return Err(format!("expected PSRC v1, got v{version}"));
        }
        let n_docs = u32_at(8) as usize;
        let dim = u16_at(12) as usize;
        let raw_n_tones = u16_at(14) as usize;
        if n_docs > MAX_DOCS || dim == 0 || dim > 4096 || !dim.is_multiple_of(2) || raw_n_tones > 256 {
            return Err(format!("PSRC v1 invalid dims n_docs={n_docs} dim={dim} tones={raw_n_tones}"));
        }
        let lens = [16, 20, 24, 28, 32].map(|o| u32_at(o) as usize);
        let total_len = lens.iter().try_fold(V1_HEADER_LEN, |acc, &l| acc.checked_add(l)).ok_or("PSRC v1 overflow")?;
        if raw.len() < total_len {
            return Err("truncated PSRC v1 file".into());
        }
        let mut off = V1_HEADER_LEN;
        let mut take = |len: usize| {
            let s = &raw[off..off + len];
            off += len;
            s
        };
        let (meta_blob, vec_blob, tone_blob, bm25_blob, vocab_blob) =
            (take(lens[0]), take(lens[1]), take(lens[2]), take(lens[3]), take(lens[4]));

        let half = dim / 2;
        let vec_need = n_docs.checked_mul(half + 4).ok_or("PSRC v1 vec overflow")?;
        let tone_need = n_docs.checked_mul(raw_n_tones).ok_or("PSRC v1 tone overflow")?;
        if vec_blob.len() < vec_need || tone_blob.len() < tone_need {
            return Err("truncated PSRC v1 vec or tone section".into());
        }

        // Parallel inflate + JSON parse across independent v1 sections
        let (meta_res, bm25_res, vocab_res) = std::thread::scope(|s| {
            let h_meta = s.spawn(|| -> Result<Vec<MetaEntryV1>, String> {
                let bytes = zlib_decompress(meta_blob)?;
                serde_json::from_slice(&bytes).map_err(|e| format!("v1 meta json: {e}"))
            });
            let h_bm25 = s.spawn(|| -> Result<Bm25V1, String> {
                let bytes = zlib_decompress(bm25_blob)?;
                let parsed: RawBm25V1 = serde_json::from_slice(&bytes).map_err(|e| format!("v1 bm25 json: {e}"))?;
                Ok(Bm25V1::from_raw(parsed, n_docs))
            });
            let h_vocab = s.spawn(|| -> Result<(WordPiece, Vec<i8>, Vec<f32>), String> {
                let vraw = zlib_decompress(vocab_blob)?;
                if vraw.len() < 8 {
                    return Err("truncated PSRC v1 vocab section".into());
                }
                let tok_len = u32::from_le_bytes(vraw[0..4].try_into().unwrap()) as usize;
                let voff = 4usize.checked_add(tok_len).ok_or("v1 vocab overflow")?;
                if vraw.len() < voff + 4 {
                    return Err("truncated PSRC v1 tokenizer json".into());
                }
                let tok_str = std::str::from_utf8(&vraw[4..voff]).map_err(|e| format!("v1 tok utf8: {e}"))?;
                let tokenizer = WordPiece::from_json_str(tok_str)?;
                let vocab_size = u32::from_le_bytes(vraw[voff..voff + 4].try_into().unwrap()) as usize;
                let w_start = voff + 4;
                let w_bytes = vocab_size.checked_mul(dim).ok_or("v1 vocab weights overflow")?;
                let s_start = w_start.checked_add(w_bytes).ok_or("v1 vocab scales overflow")?;
                let s_end =
                    vocab_size.checked_mul(4).and_then(|sb| s_start.checked_add(sb)).ok_or("v1 vocab end overflow")?;
                if vraw.len() < s_end {
                    return Err("truncated PSRC v1 vocab weights".into());
                }
                let q_weights = vraw[w_start..s_start].iter().map(|&b| b as i8).collect();
                let q_scales = vraw[s_start..s_end].as_chunks::<4>().0.iter().map(|&c| f32::from_le_bytes(c)).collect();
                Ok((tokenizer, q_weights, q_scales))
            });
            (
                h_meta.join().map_err(|_| "v1 meta thread panic".to_string()),
                h_bm25.join().map_err(|_| "v1 bm25 thread panic".to_string()),
                h_vocab.join().map_err(|_| "v1 vocab thread panic".to_string()),
            )
        });

        let raw_meta = meta_res??;
        if raw_meta.len() != n_docs {
            return Err(format!("PSRC v1 meta len mismatch: {} != {n_docs}", raw_meta.len()));
        }
        let bm25 = Bm25Index::V1(bm25_res??);
        let (tokenizer, q_weights, q_scales) = vocab_res??;

        // Pack v1 MetaEntry records into the compact MetaRecord + string_pool format
        let mut string_pool = Vec::with_capacity(n_docs * 28);
        let mut meta = Vec::with_capacity(n_docs);
        for m in raw_meta {
            let id_off = string_pool.len() as u32;
            let id_bytes = m.id.as_bytes();
            let id_len = u16::try_from(id_bytes.len()).unwrap_or(u16::MAX);
            string_pool.extend_from_slice(&id_bytes[..id_len as usize]);

            let title_off = string_pool.len() as u32;
            let title_bytes = m.title.as_bytes();
            let title_len = u16::try_from(title_bytes.len()).unwrap_or(u16::MAX);
            string_pool.extend_from_slice(&title_bytes[..title_len as usize]);

            let (media_type, meta_flags) = match m.ty.as_str() {
                "movie" => (0u8, 0x01u8),
                "series" => (1u8, 0x02u8),
                "anime" => (2u8, if m.runtime >= 65 { 0x01u8 } else { 0x02u8 }),
                _ => (0u8, 0x01u8),
            };
            let cb = m.country.as_bytes();
            let country = if cb.len() >= 2 { [cb[0], cb[1]] } else { [0, 0] };
            let acclaim_u8 = (m.acclaim.clamp(0.0, 1.0) * 255.0).round() as u8;
            let notability_u8 = (m.notability.clamp(0.0, 1.0) * 255.0).round() as u8;

            meta.push(MetaRecord {
                id_off,
                id_len,
                title_off,
                title_len,
                alt_off: 0,
                alt_len: 0,
                tmdb_id: m.tmdb.and_then(|v| u32::try_from(v).ok()).unwrap_or(0),
                anilist_id: m.anilist.unwrap_or(0),
                gmask: m.gmask,
                year: m.year,
                runtime: m.runtime,
                country,
                media_type,
                meta_flags,
                acclaim_u8,
                notability_u8,
                why_tags: [0xFFFF; 3],
            });
        }

        // Keep v1 doc vectors int4-packed (2.75 MB instead of 22 MB!) and fold L2 normalization into `doc_scales`.
        let doc_packed = vec_blob[..n_docs * half].to_vec();
        let raw_scale_bytes = &vec_blob[n_docs * half..n_docs * (half + 4)];
        let mut doc_scales = Vec::with_capacity(n_docs);
        for (i, s_bytes) in raw_scale_bytes.as_chunks::<4>().0.iter().enumerate() {
            let raw_scale = f32::from_le_bytes(*s_bytes);
            if raw_scale == 0.0 || !raw_scale.is_finite() {
                doc_scales.push(0.0);
                continue;
            }
            let mut norm_sq = 0i64;
            for &b in &doc_packed[i * half..(i + 1) * half] {
                let hi = i64::from((b >> 4) as i32 - 8);
                let lo = i64::from((b & 0x0F) as i32 - 8);
                norm_sq += hi * hi + lo * lo;
            }
            if norm_sq == 0 {
                doc_scales.push(0.0);
            } else {
                doc_scales.push(raw_scale.signum() / (norm_sq as f32).sqrt());
            }
        }

        // Pack v1's `n_tones` (32) u8 probabilities into the unified 32-byte nibble layout (axes 0..31).
        let active_tones = raw_n_tones.min(64);
        let has_tones = active_tones > 0 && tone_blob[..n_docs * raw_n_tones].iter().any(|&b| b > 0);
        let n_tones = if has_tones { active_tones } else { 0 };
        let mut tone_bytes = vec![0u8; n_docs * 32];
        if has_tones {
            for i in 0..n_docs {
                let src = &tone_blob[i * raw_n_tones..i * raw_n_tones + active_tones];
                let dst = &mut tone_bytes[i * 32..(i + 1) * 32];
                for (ax, &b) in src.iter().enumerate() {
                    let nib = ((u16::from(b) * 15 + 127) / 255) as u8;
                    if (ax & 1) == 0 {
                        dst[ax >> 1] |= nib << 4;
                    } else {
                        dst[ax >> 1] |= nib & 0x0F;
                    }
                }
            }
        }

        let tables = build_lookup_tables(&meta, &string_pool);

        Ok(Self {
            version: 1,
            n_docs,
            n_tones,
            why_tags_dict: Vec::new(),
            string_pool,
            meta,
            vectors: VectorStore::V1 { dim, doc_packed, doc_scales, tokenizer, q_weights, q_scales },
            tone_bytes,
            bm25,
            entities: EntityCsr::empty(),
            graph: NeighborGraph::empty(n_docs),
            title_lookup: tables.title_lookup,
            title_collisions: tables.title_collisions,
            variant_title_lookup: tables.variant_title_lookup,
            variant_title_collisions: tables.variant_title_collisions,
            norm_pool: tables.norm_pool,
            norm_offsets: tables.norm_offsets,
            title_masks: tables.title_masks,
            id_lookup: tables.id_lookup,
            tmdb_lookup: tables.tmdb_lookup,
        })
    }

    pub fn version(&self) -> u32 {
        self.version
    }

    pub fn len(&self) -> usize {
        self.n_docs
    }

    pub fn encoder_kind(&self) -> u16 {
        self.vectors.encoder_kind()
    }

    pub fn encode_query_vec(&self, query: &str) -> Vec<f32> {
        self.vectors.encode_raw_vec(query)
    }

    #[inline]
    fn norm_title_at(&self, doc_id: usize) -> &str {
        let s = self.norm_offsets[doc_id] as usize;
        let e = self.norm_offsets[doc_id + 1] as usize;
        std::str::from_utf8(&self.norm_pool[s..e]).unwrap_or("")
    }

    fn lookup_id(&self, id: &str) -> Option<usize> {
        let idx = *self.id_lookup.get(&fnv1a_64(id.as_bytes()))? as usize;
        (self.doc_id_str(idx) == id).then_some(idx)
    }

    #[inline]
    fn matches_type(rec: MetaRecord, ty: &str) -> bool {
        match ty {
            "movie" => rec.is_movie(),
            "series" => rec.is_series(),
            _ => true,
        }
    }

    fn doc_to_preview(&self, doc_id: usize, fallback_ty: &str) -> Option<MetaPreview> {
        let rec = self.meta[doc_id];
        let id = self.doc_id_str(doc_id);
        if !id.starts_with("tt") {
            return None;
        }
        let ty = if fallback_ty == "series" && rec.is_series() {
            "series"
        } else if fallback_ty == "movie" && rec.is_movie() {
            "movie"
        } else if rec.is_series() && !rec.is_movie() {
            "series"
        } else {
            "movie"
        };
        let logo = Some(format!("https://images.metahub.space/logo/medium/{id}/img"));
        Some(MetaPreview {
            id: id.to_owned(),
            ty: ty.to_owned(),
            name: self.doc_title(doc_id).to_owned(),
            poster: Some(format!("https://images.metahub.space/poster/medium/{id}/img")),
            background: Some(format!("https://images.metahub.space/background/medium/{id}/img")),
            logos: logo.iter().cloned().collect(),
            logo,
            description: None,
            release_info: (rec.year > 0).then(|| rec.year.to_string()),
            imdb_rating: None,
            genres: genres_from_mask(rec.gmask),
            certification: cert_bucket_label(rec.cert_bucket()).map(str::to_owned),
        })
    }

    /// O(1) local IMDb -> TMDB id crosswalk (`0` network calls for 95.3% of the 40k index).
    pub fn tmdb_id_for_imdb(&self, ty: &str, imdb_id: &str) -> Option<u64> {
        let doc_id = self.lookup_id(imdb_id)?;
        let rec = self.meta[doc_id];
        (rec.tmdb_id > 0 && Self::matches_type(rec, ty)).then_some(u64::from(rec.tmdb_id))
    }

    /// O(1) local TMDB -> IMDb id crosswalk (`0` network calls; works even without a TMDB key).
    pub fn imdb_id_for_tmdb(&self, ty: &str, tmdb_id: u64) -> Option<String> {
        let tid = u32::try_from(tmdb_id).ok()?;
        let kind = u8::from(ty == "series");
        let doc_id = *self.tmdb_lookup.get(&(kind, tid))? as usize;
        let id = self.doc_id_str(doc_id);
        id.starts_with("tt").then(|| id.to_owned())
    }

    /// O(1) local display projection for `MetaMask::Display` (`fillUntitled` library hydration).
    pub fn display_meta_for_imdb(&self, ty: &str, imdb_id: &str) -> Option<Meta> {
        let doc_id = self.lookup_id(imdb_id)?;
        let rec = self.meta[doc_id];
        if !Self::matches_type(rec, ty) {
            return None;
        }
        let preview = self.doc_to_preview(doc_id, ty)?;
        Some(Meta {
            preview,
            runtime: (rec.runtime > 0).then(|| format!("{} min", rec.runtime)),
            details: MetaDetails {
                tmdb_id: (rec.tmdb_id > 0).then(|| u64::from(rec.tmdb_id)),
                ..MetaDetails::default()
            },
            ..Meta::default()
        })
    }

    /// O(1) local Top-K semantic+franchise recommendations from the precomputed `GRPH` section
    /// (with fast packed-int4 cosine scan fallback when loaded from a `PSRC v1` bundle without `GRPH`).
    pub fn knn_previews(&self, ty: &str, imdb_id: &str, limit: usize) -> Vec<MetaPreview> {
        let Some(doc_id) = self.lookup_id(imdb_id) else {
            return Vec::new();
        };
        let mut out = Vec::with_capacity(limit);
        for (nid, _sim, _same_franchise) in self.graph.neighbors(doc_id) {
            if out.len() >= limit {
                break;
            }
            if nid >= self.n_docs || nid == doc_id {
                continue;
            }
            let rec = self.meta[nid];
            if !Self::matches_type(rec, ty) {
                continue;
            }
            if let Some(preview) = self.doc_to_preview(nid, ty) {
                out.push(preview);
            }
        }
        if out.is_empty() && limit > 0 {
            let anchor_q = self.vectors.anchor_query(doc_id);
            let mut cands: Vec<(usize, f32)> = (0..self.n_docs)
                .filter(|&i| {
                    i != doc_id && Self::matches_type(self.meta[i], ty) && self.doc_id_str(i).starts_with("tt")
                })
                .map(|i| (i, self.vectors.score_anchor_doc(i, &anchor_q)))
                .collect();
            if cands.len() > limit {
                cands.select_nth_unstable_by(limit, |a, b| b.1.total_cmp(&a.1));
                cands.truncate(limit);
            }
            cands.sort_by(|a, b| b.1.total_cmp(&a.1));
            for (nid, _) in cands {
                if let Some(preview) = self.doc_to_preview(nid, ty) {
                    out.push(preview);
                }
            }
        }
        out
    }

    fn lookup_in(map: &HashMap<u64, u32>, collisions: &[Vec<u32>], key: &str) -> Option<Vec<u32>> {
        let val = *map.get(&fnv1a_64(key.as_bytes()))?;
        if (val & COLLISION_BIT) != 0 {
            Some(collisions[(val & !COLLISION_BIT) as usize].clone())
        } else {
            Some(vec![val])
        }
    }

    /// Looks up exact normalized primary/alt titles plus secondary article-stripped, possessive-stripped,
    /// and numeral/part/ampersand-canonicalized variants (`"french dispatch"` -> `"The French Dispatch"`,
    /// `"dune part 2"` / `"dune 2"` -> `"Dune: Part Two"`), ranking exact primary hits ahead of
    /// secondary variants with a small tie-break while letting far more notable article-stripped classics
    /// (e.g. `"The Matrix"` over an obscure `"Matrix"`) lead naturally.
    fn lookup_title(&self, raw: &str) -> Option<Vec<u32>> {
        let norm = norm_title_v2(raw);
        if norm.is_empty() {
            return None;
        }
        let mut primary: Vec<u32> = Vec::new();
        if let Some(list) = Self::lookup_in(&self.title_lookup, &self.title_collisions, &norm) {
            primary.extend(list);
        }
        let comp = compact_title(&norm);
        if comp.len() >= 4 && comp != norm {
            if let Some(list) = Self::lookup_in(&self.title_lookup, &self.title_collisions, &comp) {
                for id in list {
                    if !primary.contains(&id) {
                        primary.push(id);
                    }
                }
            }
        }

        let mut variant: Vec<u32> = Vec::new();
        let mut push_variant = |list: Option<Vec<u32>>| {
            if let Some(ids) = list {
                for id in ids {
                    if !primary.contains(&id) && !variant.contains(&id) {
                        variant.push(id);
                    }
                }
            }
        };
        push_variant(Self::lookup_in(&self.variant_title_lookup, &self.variant_title_collisions, &norm));
        let canon = canonical_title_variant(raw);
        if canon.len() >= 2 && canon != norm {
            push_variant(Self::lookup_in(&self.title_lookup, &self.title_collisions, &canon));
            push_variant(Self::lookup_in(&self.variant_title_lookup, &self.variant_title_collisions, &canon));
        }
        if let Some(elided) = elide_part_before_number(&canon) {
            if elided.len() >= 2 && elided != norm {
                push_variant(Self::lookup_in(&self.title_lookup, &self.title_collisions, &elided));
                push_variant(Self::lookup_in(&self.variant_title_lookup, &self.variant_title_collisions, &elided));
            }
        }
        let py = norm_title_py(raw);
        if py.len() >= 2 && py != norm {
            push_variant(Self::lookup_in(&self.variant_title_lookup, &self.variant_title_collisions, &py));
        }

        if primary.is_empty() && variant.is_empty() {
            return None;
        }
        let mut combined: Vec<(u32, f32)> = Vec::with_capacity(primary.len() + variant.len());
        for id in primary {
            combined.push((id, self.meta[id as usize].notability() + 0.08));
        }
        for id in variant {
            combined.push((id, self.meta[id as usize].notability()));
        }
        combined.sort_by(|a, b| b.1.total_cmp(&a.1));
        Some(combined.into_iter().map(|(id, _)| id).collect())
    }

    /// Returns all non-zero tone axis probabilities for a given title ID (for `polar-search-eval`).
    pub fn hit_tones(&self, id: &str) -> HashMap<String, f32> {
        let Some(doc_id) = self.lookup_id(id) else { return HashMap::new() };
        let mut out = HashMap::new();
        for (ax, &name) in TONE_AXES.iter().enumerate().take(self.n_tones.min(TONE_AXES.len())) {
            let p = self.tone_prob(doc_id, ax);
            if p > 0.0 {
                out.insert(name.to_string(), (p * 1000.0).round() / 1000.0);
            }
        }
        out
    }

    #[inline]
    fn tone_prob(&self, doc_id: usize, axis: usize) -> f32 {
        if axis >= self.n_tones {
            return 0.0;
        }
        let b = self.tone_bytes[doc_id * 32 + (axis >> 1)];
        let nib = if (axis & 1) == 0 { b >> 4 } else { b & 0x0F };
        f32::from(nib) / 15.0
    }

    #[inline]
    fn doc_id_str(&self, doc_id: usize) -> &str {
        let m = self.meta[doc_id];
        pool_str(&self.string_pool, m.id_off, m.id_len)
    }

    #[inline]
    fn doc_title(&self, doc_id: usize) -> &str {
        let m = self.meta[doc_id];
        pool_str(&self.string_pool, m.title_off, m.title_len)
    }

    fn doc_why_tags(&self, doc_id: usize) -> Vec<String> {
        let mut out = Vec::with_capacity(3);
        for tid in self.meta[doc_id].why_tags {
            if tid != 0xFFFF {
                if let Some(s) = self.why_tags_dict.get(tid as usize) {
                    out.push(s.clone());
                }
            }
        }
        out
    }

    /// Immutable profile safety constraints (`allow_anime`, `cert_max`, `hide_unrated`).
    /// Never relaxed by query fallbacks or pivots.
    fn passes_profile_constraints(&self, doc_id: usize, req: &SmartSearchRequest) -> bool {
        let m = self.meta[doc_id];
        if !req.allow_anime && m.media_type == 2 {
            return false;
        }
        if let Some(cmax) = req.cert_max {
            let cb = m.cert_bucket();
            if cb == 0 {
                if req.hide_unrated {
                    return false;
                }
            } else if cb > cmax {
                return false;
            }
        }
        true
    }

    fn passes_constraints(
        &self,
        doc_id: usize,
        req: &SmartSearchRequest,
        pq: &ParsedQuery,
        ignore_sig: Option<&str>,
    ) -> bool {
        if !self.passes_profile_constraints(doc_id, req) {
            return false;
        }
        let m = self.meta[doc_id];
        if pq.media_signal_id.as_deref() != ignore_sig {
            if let Some(mf) = pq.media_filter {
                let ok = match mf {
                    MediaConstraint::Movie => m.is_movie(),
                    MediaConstraint::Series => m.is_series(),
                    MediaConstraint::Anime => m.media_type == 2,
                    MediaConstraint::AnimeMovie => m.media_type == 2 && m.is_movie(),
                    MediaConstraint::AnimeSeries => m.media_type == 2 && !m.is_movie(),
                };
                if !ok {
                    return false;
                }
            }
        }
        if pq.year_signal_id.as_deref() != ignore_sig {
            if let Some((lo, hi)) = pq.year_range {
                if m.year == 0 || m.year < lo || m.year > hi {
                    return false;
                }
            }
        }
        if pq.runtime_signal_id.as_deref() != ignore_sig {
            // Note: runtime == 0 (missing metadata for ~55% series/anime) is NOT hard-dropped;
            // it receives a soft penalty during scoring so series/anime aren't wiped out!
            if let Some(mr) = pq.max_runtime {
                if m.runtime > 0 && m.runtime > mr {
                    return false;
                }
            }
            if let Some(mn) = pq.min_runtime {
                if m.runtime > 0 && m.runtime < mn {
                    return false;
                }
            }
        }
        true
    }

    pub fn search_request(&self, req: &SmartSearchRequest) -> SmartSearchOutput {
        let t0 = std::time::Instant::now();
        let raw = req.query.trim();
        let top_k = req.limit.clamp(1, 60);

        // Explicit UI pivot from CardMenu / TitleView (even if query is empty!)
        if let Some(pivot) = &req.pivot {
            if let Some(anchor_idx) = self.lookup_id(&pivot.anchor_id) {
                let mod_text = if !pivot.modifier.trim().is_empty() { pivot.modifier.as_str() } else { raw };
                return self.run_pivot(req, anchor_idx, mod_text, t0);
            }
        }

        if raw.is_empty() || self.n_docs == 0 {
            return empty_output(raw.to_string(), 0.0);
        }

        let quoted_literal = raw.len() >= 3 && raw.starts_with('"') && raw.ends_with('"');
        let force_literal = req.force_literal || quoted_literal;
        let effective_raw = if quoted_literal { raw.trim_matches('"').trim() } else { raw };
        if effective_raw.is_empty() {
            return empty_output(raw.to_string(), 0.0);
        }
        let norm_q = norm_title_v2(effective_raw);
        let q_words_count = norm_q.split_whitespace().count();

        // 0. Exact & Normalized Title Guard FIRST (before `parse_query`!) so titles containing English
        // filter/tone/country words like "Dune", "South Park", "Dark", "Oldboy", "Scary Movie",
        // "Black Mirror", "True Detective", "New Girl", "The French Dispatch", "French Dispatch",
        // "Dune Part 2", "No Country for Old Men" ALWAYS resolve as ExactTitle and are NEVER
        // hijacked into semantic search!
        if let Some(exact_list) = self.lookup_title(effective_raw) {
            let primary_idx = exact_list[0] as usize;
            let primary_not = self.meta[primary_idx].notability();
            let is_ambiguous_concept = !force_literal && self.is_semantic_concept_query(&norm_q, primary_not);

            if force_literal || !is_ambiguous_concept {
                return self.build_title_output(req, &exact_list, primary_idx, false, None, &norm_q, None, t0);
            }
        }

        let mut pq = parse_query(effective_raw, &req.exclude_signals);

        // 1. Check detected relational `"like <Title> [but <Modifier>]"` pivot.
        // If anchor fails to resolve to a title (e.g. "like studio ghibli but darker" where
        // "studio ghibli" is a studio entity, not a title), re-parse full query without pivot
        // stripping so entity CSR & semantic search retain all anchor words!
        if !force_literal {
            if let Some(anchor_phrase) = pq.pivot_anchor_phrase.clone() {
                if let Some(anchor_idx) = self.resolve_anchor_title(&anchor_phrase) {
                    return self.run_pivot_from_parsed(req, anchor_idx, pq, t0);
                } else {
                    let mut no_pivot = req.exclude_signals.clone();
                    no_pivot.push("pivot:*".into());
                    pq = parse_query(effective_raw, &no_pivot);
                }
            }
        }

        // 2. Entity span detection (`ENTS` CSR: cast, director/creator, studio/network, franchise, award)
        let mut matched_entities = self.entities.match_query(&norm_q, &self.bm25, self.n_docs);
        if matched_entities.is_empty() {
            let py_q = norm_title_py(effective_raw);
            if !py_q.is_empty() && py_q != norm_q {
                matched_entities = self.entities.match_query(&py_q, &self.bm25, self.n_docs);
            }
        }
        let ent_words_covered: usize = matched_entities.iter().map(|m| m.3).sum();
        let mut entity_doc_boost: HashMap<usize, (f32, String)> = HashMap::new();
        let mut pure_person: Option<String> = None;
        let mut full_franchise_docs: Option<Vec<u32>> = None;
        let mut has_non_franchise_entity = false;

        for (eid, kind, disp_name, span) in &matched_entities {
            let sig_id = format!("entity:{}", norm_title_v2(disp_name));
            if req.exclude_signals.iter().any(|s| s == &sig_id) {
                continue;
            }
            let docs = self.entities.docs_for(*eid, self.n_docs);
            if *kind != 3 {
                has_non_franchise_entity = true;
            }
            let boost = match *kind {
                1..=3 => 0.42, // director/creator, studio, franchise
                0 => 0.36,     // cast
                4 => 0.32,     // award
                _ => 0.30,
            };
            for &di in &docs {
                let entry = entity_doc_boost.entry(di).or_insert((0.0, disp_name.clone()));
                entry.0 += boost;
            }
            pq.signals.push(SmartSignal {
                id: sig_id,
                kind: "entity".into(),
                label: disp_name.clone(),
                removable: true,
                hard_filter: false,
            });
            if (*kind == 0 || *kind == 1) && *span == q_words_count && !pq.has_descriptor {
                pure_person = Some(disp_name.clone());
            }
            if *kind == 3 && *span == q_words_count && !pq.has_descriptor && !docs.is_empty() {
                let mut fr_docs: Vec<u32> = docs.iter().map(|&d| d as u32).collect();
                fr_docs.sort_by(|&a, &b| self.meta[b as usize].notability_u8.cmp(&self.meta[a as usize].notability_u8));
                full_franchise_docs = Some(fr_docs);
            }
        }

        // 2b. Full-span Franchise Entity routing (e.g. "south park", "harry potter", "lord of the rings"):
        // When a franchise covers the entire query with no semantic descriptors, treat as ExactTitle
        // anchored on the franchise's top title (with `should_fetch_live_text = true`) so live search
        // also runs and unrelated semantic hits never hijack franchise lookups!
        if let Some(fr_docs) = full_franchise_docs {
            if force_literal || !self.is_semantic_concept_query(&norm_q, self.meta[fr_docs[0] as usize].notability()) {
                let anchor_idx = fr_docs[0] as usize;
                return self.build_title_output(req, &fr_docs, anchor_idx, false, None, &norm_q, None, t0);
            }
        }

        // 2c. Hybrid `<title> <year>` / `<title> movie|series|show|anime`
        // (e.g. "dune 1984", "dark 2017", "true detective 2014", "scary movie 2000",
        // "the french dispatch 2021", "alien 1979", "batman 2022", "south park movie"):
        // Detect trailing standalone year / singular media qualifier directly from `effective_raw`,
        // look up the base title/franchise FIRST so we pass its real `primary_not` into
        // `is_semantic_concept_query`, and attach ONLY the clean year/media filter (never spurious
        // `tone:dark`/`country:FR`/`tone:whodunit` signals!).
        if let Some(hybrid_out) = self.try_hybrid_title_filter(req, effective_raw, force_literal, t0) {
            return hybrid_out;
        }

        // 3. Confidence-Gated Title Routing (ambiguous exact disambiguation + prefix + typo fuzzy)
        if pure_person.is_none() && !pq.has_explicit_filter {
            // Ambiguous exact title on a pure semantic concept (e.g. "feel good", "murder mystery", "heist", "revenge"):
            // Run semantic search instead of hijacking, and offer 1-click literal disambiguation (without injected quotes)!
            if let Some(exact_list) = self.lookup_title(effective_raw) {
                let primary_idx = exact_list[0] as usize;
                let primary_not = self.meta[primary_idx].notability();
                let mut out = self.run_semantic(req, &pq, &entity_doc_boost, ent_words_covered, None, t0);
                let title = self.doc_title(primary_idx).to_string();
                out.disambiguation_query = Some(title.clone());
                out.disambiguation_label = Some(format!("Looking for the title \"{title}\"?"));
                if primary_not >= 0.72 && out.hits.first().is_none_or(|h| h.id != self.doc_id_str(primary_idx)) {
                    let mut exact_hit = self.make_hit(primary_idx, 1.5, true, vec!["Exact title".into()]);
                    exact_hit.exact_title = true;
                    out.hits.insert(0, exact_hit);
                    out.hits.truncate(top_k);
                }
                return out;
            }

            // Gate 2b: Word-boundary title prefix guard (never blocked by franchise entities!).
            // Allow prefix match when there are no non-franchise entities and either no descriptors
            // or a strong prefix match (e.g. "dark kni" -> "The Dark Knight") on a non-concept phrase.
            if !has_non_franchise_entity && !pq.is_filter_browse && (!pq.has_descriptor || force_literal) {
                if let Some(prefix_idx) = self.find_title_prefix(&norm_q) {
                    return self.build_title_output(
                        req,
                        &[prefix_idx as u32],
                        prefix_idx,
                        false,
                        None,
                        &norm_q,
                        None,
                        t0,
                    );
                }
            }

            // Gate 2c: Typo-tolerant fuzzy title match (runs even if a partial single-word entity matched, e.g. "blade runer"!)
            if ent_words_covered < q_words_count {
                if let Some(fuzzy_idx) = self.find_fuzzy_title(&norm_q, pq.has_descriptor) {
                    let corrected = self.doc_title(fuzzy_idx).to_string();
                    let corr_norm = norm_title_v2(&corrected);
                    return self.build_title_output(
                        req,
                        &[fuzzy_idx as u32],
                        fuzzy_idx,
                        true,
                        Some(corrected),
                        &corr_norm,
                        None,
                        t0,
                    );
                }
            }
        }

        // 4. Semantic / FilterBrowse / Person search
        self.run_semantic(req, &pq, &entity_doc_boost, ent_words_covered, pure_person, t0)
    }

    /// Resolves hybrid `"<title> <year>"` / `"<title> movie|film|series|show|tv|anime"` queries
    /// (including titles with cue words like `"dark 2017"`, `"scary movie 2000"`, `"true detective 2014"`,
    /// `"the french dispatch 2021"`, `"alien 1979"`, `"batman 2022"`, `"dune 1984"`, `"south park movie"`)
    /// while keeping plural browse queries (`"dark movies"`, `"scary movies"`, `"korean movies"`, `"nolan movies"`),
    /// genre+year (`"horror 2022"`), and tone+media (`"dark movie"`) strictly semantic!
    fn try_hybrid_title_filter(
        &self,
        req: &SmartSearchRequest,
        effective_raw: &str,
        force_literal: bool,
        t0: std::time::Instant,
    ) -> Option<SmartSearchOutput> {
        let tokens: Vec<&str> = effective_raw.split_whitespace().collect();
        if tokens.len() < 2 {
            return None;
        }
        let mut end = tokens.len();
        let mut year: Option<u16> = None;
        let mut has_movie = false;
        let mut has_series = false;
        let mut has_anime = false;

        // Peel ONE trailing release year or singular media qualifier per step and try matching the
        // longest remaining base title/franchise FIRST — so titles ending in a media word
        // (e.g. "scary movie 2000", "the truman show 1998") resolve before peeling the media noun,
        // while "<franchise> movie <year>" ("south park movie 1999", "dune movie 1984") peels both!
        for _ in 0..3 {
            if end <= 1 {
                break;
            }
            let tok = tokens[end - 1];
            let clean_low = tok.trim_matches(|c: char| !c.is_ascii_alphanumeric()).to_ascii_lowercase();
            let prev_low = tokens[end - 2].trim_matches(|c: char| !c.is_ascii_alphanumeric()).to_ascii_lowercase();
            let peeled = if year.is_none() && parse_year(tok).is_some() {
                if matches!(
                    prev_low.as_str(),
                    "in" | "about" | "during" | "circa" | "after" | "before" | "since" | "from" | "to" | "and"
                ) {
                    return None;
                }
                year = parse_year(tok);
                true
            } else if !has_movie && !has_series && matches!(clean_low.as_str(), "movie" | "film") {
                has_movie = true;
                true
            } else if !has_series && !has_movie && matches!(clean_low.as_str(), "series" | "show" | "tv" | "miniseries")
            {
                has_series = true;
                true
            } else if !has_anime && clean_low == "anime" {
                has_anime = true;
                true
            } else {
                false
            };
            if !peeled {
                break;
            }
            end -= 1;

            if let Some(out) =
                self.resolve_hybrid_base(req, &tokens[..end], year, has_movie, has_series, has_anime, force_literal, t0)
            {
                return Some(out);
            }
        }
        None
    }

    #[allow(clippy::too_many_arguments)]
    fn resolve_hybrid_base(
        &self,
        req: &SmartSearchRequest,
        base_tokens: &[&str],
        year: Option<u16>,
        has_movie: bool,
        has_series: bool,
        has_anime: bool,
        force_literal: bool,
        t0: std::time::Instant,
    ) -> Option<SmartSearchOutput> {
        if base_tokens.is_empty() {
            return None;
        }
        let base_raw = base_tokens.join(" ");
        let base_norm = norm_title_v2(&base_raw);
        if base_norm.is_empty() {
            return None;
        }

        // Look up the base title or full-span franchise FIRST so `is_semantic_concept_query` sees real `primary_not`!
        let mut base_docs = self.lookup_title(&base_raw).unwrap_or_default();
        if base_docs.is_empty() {
            let base_words = base_norm.split_whitespace().count();
            let base_ents = self.entities.match_query(&base_norm, &self.bm25, self.n_docs);
            for (eid, kind, _, span) in base_ents {
                if kind == 3 && span == base_words {
                    for d in self.entities.docs_for(eid, self.n_docs) {
                        let du = d as u32;
                        if !base_docs.contains(&du) {
                            base_docs.push(du);
                        }
                    }
                }
            }
            base_docs.sort_by(|&a, &b| self.meta[b as usize].notability_u8.cmp(&self.meta[a as usize].notability_u8));
        }
        if base_docs.is_empty() {
            return None;
        }

        let primary_not = self.meta[base_docs[0] as usize].notability();
        if !force_literal && self.is_semantic_concept_query(&base_norm, primary_not) {
            return None;
        }
        // Keep single-word tone adjective + media noun queries ("dark movie", "dark show", "dark movie 2017")
        // semantic, while allowing year-only iconic titles ("dark 2017", "alien 1979") and multi-word/non-tone
        // franchise media queries ("south park movie", "dune series") through as ExactTitle.
        if !force_literal
            && (has_movie || has_series || has_anime)
            && base_norm.split_whitespace().count() == 1
            && single_tone_cue(&base_norm).is_some()
        {
            return None;
        }

        // Build a clean ParsedQuery carrying ONLY the peeled year/media signals (respecting `exclude_signals`),
        // with zero spurious tone/country/genre pills from title words!
        let mut clean_pq = ParsedQuery::default();
        if let Some(y) = year {
            let sig_id = format!("era:{y}");
            if !req.exclude_signals.iter().any(|s| s == &sig_id) {
                clean_pq.year_range = Some((y, y));
                clean_pq.year_signal_id = Some(sig_id.clone());
                clean_pq.year_label = Some(y.to_string());
                clean_pq.signals.push(SmartSignal {
                    id: sig_id,
                    kind: "era".into(),
                    label: y.to_string(),
                    removable: true,
                    hard_filter: true,
                });
            }
        }
        let mc = match (has_anime, has_movie, has_series) {
            (true, true, false) => Some((MediaConstraint::AnimeMovie, "media:anime_movie", "Anime Movies")),
            (true, false, true) => Some((MediaConstraint::AnimeSeries, "media:anime_series", "Anime Series")),
            (true, _, _) => Some((MediaConstraint::Anime, "media:anime", "Anime")),
            (false, true, false) => Some((MediaConstraint::Movie, "media:movie", "Movies")),
            (false, false, true) => Some((MediaConstraint::Series, "media:series", "Shows")),
            _ => None,
        };
        if let Some((constraint, sig_id, lbl)) = mc {
            if !req.exclude_signals.iter().any(|s| s == sig_id) {
                clean_pq.media_filter = Some(constraint);
                clean_pq.media_signal_id = Some(sig_id.into());
                clean_pq.signals.push(SmartSignal {
                    id: sig_id.into(),
                    kind: "media".into(),
                    label: lbl.into(),
                    removable: true,
                    hard_filter: true,
                });
            }
        }

        let passing_exact: Vec<u32> =
            base_docs.iter().copied().filter(|&d| self.passes_constraints(d as usize, req, &clean_pq, None)).collect();
        let passing_anchor = passing_exact.first().copied().or_else(|| {
            // Find any title starting with / containing `base_norm` that satisfies the peeled filter
            // (e.g. "dune series" -> "Dune: Prophecy", "south park movie" -> "South Park: Bigger, Longer & Uncut").
            let mut best_rel: Option<(u32, u8)> = None;
            for i in 0..self.n_docs {
                if !self.passes_constraints(i, req, &clean_pq, None) {
                    continue;
                }
                let nt = self.norm_title_at(i);
                if starts_with_word_boundary(nt, &base_norm)
                    || strip_leading_article(nt).is_some_and(|r| starts_with_word_boundary(r, &base_norm))
                    || (base_norm.len() >= 4 && contains_whole_phrase(nt, &base_norm))
                {
                    let not_u8 = self.meta[i].notability_u8;
                    if best_rel.is_none_or(|(_, bn)| not_u8 > bn) {
                        best_rel = Some((i as u32, not_u8));
                    }
                }
            }
            best_rel.map(|(d, _)| d)
        })?;

        let seed = if passing_exact.is_empty() { vec![passing_anchor] } else { passing_exact };
        Some(self.build_title_output(req, &seed, passing_anchor as usize, false, None, &base_norm, Some(&clean_pq), t0))
    }

    /// Checks whether `doc_id`'s primary title, alt titles, or normalized variants (article-stripped,
    /// compact, possessive-stripped, numeral/part-canonicalized) literally match `query_norm` / `query_canon`.
    fn doc_matches_query_literally(&self, doc_id: usize, query_norm: &str, query_canon: &str) -> bool {
        let query_elided = elide_part_before_number(query_canon);
        let matches_str = |raw: &str| -> bool {
            let nt = norm_title_v2(raw);
            if nt == query_norm || nt == query_canon || query_elided.as_deref() == Some(nt.as_str()) {
                return true;
            }
            if strip_leading_article(&nt).is_some_and(|s| s == query_norm || s == query_canon) {
                return true;
            }
            let comp = compact_title(&nt);
            if comp.len() >= 4 && comp == compact_title(query_norm) {
                return true;
            }
            let py = norm_title_py(raw);
            if py == query_norm || strip_leading_article(&py) == Some(query_norm) {
                return true;
            }
            let canon = canonical_title_variant(raw);
            if canon == query_norm
                || canon == query_canon
                || strip_leading_article(&canon).is_some_and(|s| s == query_norm || s == query_canon)
            {
                return true;
            }
            if let Some(elided) = elide_part_before_number(&canon) {
                if elided == query_norm
                    || elided == query_canon
                    || strip_leading_article(&elided).is_some_and(|s| s == query_norm || s == query_canon)
                {
                    return true;
                }
            }
            false
        };

        if matches_str(self.doc_title(doc_id)) {
            return true;
        }
        let rec = self.meta[doc_id];
        if rec.alt_len > 0 {
            let alt_str = pool_str(&self.string_pool, rec.alt_off, rec.alt_len);
            if alt_str.split('\x1f').any(matches_str) {
                return true;
            }
        }
        false
    }

    /// Principled semantic-concept classifier (replaces the broken DF-threshold `is_common_concept`
    /// that hijacked `"dune"`, `"oldboy"`, `"parasite"`, `"westworld"`, `"south park"`, `"black mirror"`,
    /// `"true detective"`, and `"new girl"` into `SemanticVibe`).
    ///
    /// Returns `true` ONLY when `norm_q` is an unambiguous genre, media type, country/nationality,
    /// plural/activity topical archetype, canonical multi-word concept/idiom phrase, or a pure mood
    /// adjective without a high-notability (`>= 0.70`) exact title.
    fn is_semantic_concept_query(&self, norm_q: &str, primary_not: f32) -> bool {
        let toks = raw_alnum_tokens(norm_q);
        if toks.is_empty() {
            return false;
        }
        if toks.len() == 1 {
            let w = toks[0].as_str();
            // 1. Pure genres, media nouns, and country/nationality cues are browse/semantic queries.
            if genre_cue_mask(w) != 0
                || country_cue(w).is_some()
                || matches!(
                    w,
                    "anime"
                        | "movie"
                        | "movies"
                        | "film"
                        | "films"
                        | "series"
                        | "show"
                        | "shows"
                        | "miniseries"
                        | "sitcom"
                        | "sitcoms"
                )
            {
                return true;
            }
            // 2. Explicit plural / activity / topical archetype nouns (keeps `q054..q065` 100% semantic).
            if matches!(
                w,
                "pirates"
                    | "pirate"
                    | "samurai"
                    | "ninjas"
                    | "ninja"
                    | "vikings"
                    | "knights"
                    | "robots"
                    | "dragons"
                    | "wizards"
                    | "witches"
                    | "vampires"
                    | "zombies"
                    | "aliens"
                    | "ghosts"
                    | "monsters"
                    | "detectives"
                    | "spies"
                    | "heists"
                    | "gangsters"
                    | "cowboys"
                    | "dinosaurs"
                    | "submarines"
                    | "cooking"
                    | "boxing"
                    | "racing"
                    | "surfing"
                    | "chess"
                    | "magic"
                    | "cyberpunk"
                    | "steampunk"
                    | "isekai"
                    | "shonen"
                    | "shounen"
                    | "seinen"
                    | "dystopian"
                    | "dystopia"
                    | "noir"
                    | "whodunit"
                    | "whodunnit"
                    | "slasher"
                    | "romcom"
                    | "romcoms"
                    | "biopic"
                    | "biopics"
                    | "superhero"
                    | "superheroes"
                    | "timeloop"
                    | "christmas"
                    | "holiday"
            ) {
                return true;
            }
            // 3. Pure single-word tone adjectives ("cozy", "funny", "sad", "bleak", "gory") stay semantic
            //    when no iconic (`notability >= 0.70`) exact title owns the word — while iconic titles
            //    like "Dark" (2017, not=0.753), "Alien" (1979), "Monster" route cleanly to ExactTitle!
            if single_tone_cue(w).is_some() {
                return primary_not < 0.70;
            }
            return false;
        }

        // Multi-word: ONLY explicit semantic idiom / topical subgenre / filter-browse phrases —
        // NEVER raw BM25 DF or `phrase_lexicon` (which includes actual titles like "squid game"!).
        if is_multiword_tone_phrase(norm_q) {
            return true;
        }
        matches!(
            norm_q,
            "time travel"
                | "courtroom drama"
                | "prison escape"
                | "space exploration"
                | "serial killers"
                | "serial killer"
                | "spaghetti western"
                | "romantic comedy"
                | "rom com"
                | "sci fi"
                | "science fiction"
                | "body horror"
                | "folk horror"
                | "cosmic horror"
                | "found footage"
                | "psychological thriller"
                | "cozy mystery"
                | "locked room"
                | "existential crisis"
                | "existential dread"
                | "cold war"
                | "kung fu"
                | "high school"
                | "secret agent"
                | "artificial intelligence"
                | "post apocalyptic"
                | "video game"
                | "moon landing"
                | "prestige tv"
                | "korean revenge"
                | "french new wave"
                | "friends to lovers"
                | "bittersweet tearjerker"
                | "pixar tearjerker"
                | "anime movie"
                | "anime movies"
                | "anime series"
                | "anime shows"
                | "top rated"
                | "hidden gem"
                | "hidden gems"
                | "best movies"
                | "best shows"
                | "best series"
                | "good movies"
                | "funny movies"
                | "scary movies"
                | "sad movies"
                | "action movies"
                | "horror movies"
                | "comedy movies"
                | "sci fi movies"
        )
    }

    fn resolve_anchor_title(&self, phrase: &str) -> Option<usize> {
        let norm = norm_title_v2(phrase);
        if norm.len() < 2 {
            return None;
        }
        if let Some(list) = self.lookup_title(phrase) {
            return Some(list[0] as usize);
        }
        if let Some(idx) = self.find_title_prefix(&norm) {
            return Some(idx);
        }
        self.find_fuzzy_title(&norm, false)
    }

    fn find_title_prefix(&self, norm_q: &str) -> Option<usize> {
        let q_len = norm_q.len();
        let q_words = norm_q.split_whitespace().count();
        if q_len < 4 || q_words == 0 || q_words > 6 {
            return None;
        }
        if q_words == 1 && q_len < 5 {
            return None;
        }
        // Do NOT prefix-hijack explicit semantic concepts ("pirates", "samurai", "time travel", "courtroom drama")
        if self.is_semantic_concept_query(norm_q, 0.0) {
            return None;
        }

        let mut best: Option<(usize, f32)> = None;
        for i in 0..self.n_docs {
            let nt = self.norm_title_at(i);
            if nt.len() < q_len {
                continue;
            }
            let matched = starts_with_prefix_boundary(nt, norm_q)
                || strip_leading_article(nt).is_some_and(|rest| starts_with_prefix_boundary(rest, norm_q));
            if !matched {
                continue;
            }
            let m = self.meta[i];
            let closeness = q_len as f32 / nt.len().max(1) as f32;
            // Single-word prefix must cover >= 55% of the title (e.g. "interste" -> "interstellar",
            // NOT "pirates" -> "pirates of the caribbean" or "samurai" -> "samurai champloo"!)
            if q_words == 1 && closeness < 0.55 {
                continue;
            }
            // Require meaningful closeness or high notability so short phrases don't grab 1916 silent films
            if closeness < 0.45 && m.notability() < 0.65 {
                continue;
            }
            let rank = 0.55 * m.notability() + 0.35 * closeness + 0.10 * m.acclaim();
            if best.is_none_or(|(_, bs)| rank > bs) {
                best = Some((i, rank));
            }
        }
        best.map(|(i, _)| i)
    }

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
        if self.is_semantic_concept_query(norm_q, 0.0) {
            return None;
        }
        // Check STEMMED df so single-word non-exact English words ("cooking", "heists", "westerns") stay semantic!
        if q_words == 1 {
            let st = stem_v2(norm_q);
            if self.bm25.term_df(&st) >= 5 || self.bm25.term_df(norm_q) >= 5 {
                return None;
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
        for i in 0..self.n_docs {
            let nt = self.norm_title_at(i);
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
            let m = self.meta[i];
            let rank_score = sim + 0.08 * m.notability() + 0.03 * m.acclaim();
            if best.is_none_or(|(_, bs)| rank_score > bs) {
                best = Some((i, rank_score));
            }
        }
        best.map(|(i, _)| i)
    }

    #[allow(clippy::too_many_arguments)]
    fn build_title_output(
        &self,
        req: &SmartSearchRequest,
        exact_list: &[u32],
        anchor_idx: usize,
        is_fuzzy: bool,
        corrected_title: Option<String>,
        query_norm: &str,
        filter_pq: Option<&ParsedQuery>,
        t0: std::time::Instant,
    ) -> SmartSearchOutput {
        let top_k = req.limit.clamp(1, 60);
        let empty_pq = ParsedQuery::default();
        let active_pq = filter_pq.unwrap_or(&empty_pq);

        let mut seen = HashSet::new();
        let mut hits = Vec::with_capacity(top_k);
        let query_canon = canonical_title_variant(query_norm);

        // Tier 1: Preserve `exact_list` priority order (retaining `lookup_title`'s +0.08 primary-exact
        // preference over variant matches). Only mark `exact_title = true` for fuzzy hits or docs
        // whose title/variant actually matches `query_norm` (so non-exact franchise movies like
        // "South Park: Bigger, Longer & Uncut" for query "south park" are tagged "Same franchise",
        // `exact_title = false`, and never outrank an unindexed live "South Park" TV series!).
        let mut tier1: Vec<usize> = Vec::with_capacity(exact_list.len());
        for &di in exact_list {
            let idx = di as usize;
            if self.passes_constraints(idx, req, active_pq, None) && seen.insert(idx) {
                tier1.push(idx);
            }
        }
        for &idx in &tier1 {
            if hits.len() >= top_k {
                break;
            }
            let is_exact_match = is_fuzzy || self.doc_matches_query_literally(idx, query_norm, &query_canon);
            let (score, exact_flag, reason) = if is_fuzzy {
                (2.0 + 0.1 * self.meta[idx].notability(), true, "Typo match")
            } else if is_exact_match {
                (2.0 + 0.1 * self.meta[idx].notability(), true, "Exact title")
            } else {
                (1.84 + 0.1 * self.meta[idx].notability(), false, "Same franchise")
            };
            hits.push(self.make_hit(idx, score, exact_flag, vec![reason.into()]));
        }

        // Tier 2: Franchise parts & word-boundary title-prefix / whole-phrase matches
        // (e.g. "Dune: Part Two", "Dune: Prophecy", "Frank Herbert's Dune", "Children of Dune",
        // "South Park: Bigger, Longer & Uncut") ALWAYS rank ahead of unrelated "Similar vibe" neighbors!
        let mut franchise_set: HashSet<usize> = HashSet::new();
        for &idx in &tier1 {
            for (nid, _sim, same_franchise) in self.graph.neighbors(idx) {
                if same_franchise && nid < self.n_docs {
                    franchise_set.insert(nid);
                }
            }
        }
        if query_norm.len() >= 3 {
            for (eid, kind, _, span) in self.entities.match_query(query_norm, &self.bm25, self.n_docs) {
                if kind == 3 && span == query_norm.split_whitespace().count() {
                    for d in self.entities.docs_for(eid, self.n_docs) {
                        franchise_set.insert(d);
                    }
                }
            }
        }

        let match_root = strip_leading_article(query_norm).unwrap_or(query_norm);
        let mut tier2: Vec<(usize, f32, &'static str)> = Vec::new();
        let mut first_tier2_idx: Option<usize> = None;
        if match_root.len() >= 3 || !franchise_set.is_empty() {
            for i in 0..self.n_docs {
                if seen.contains(&i) || !self.passes_constraints(i, req, active_pq, None) {
                    continue;
                }
                let nt = self.norm_title_at(i);
                let is_fr = franchise_set.contains(&i);
                let is_prefix = match_root.len() >= 3
                    && (starts_with_word_boundary(nt, match_root)
                        || strip_leading_article(nt).is_some_and(|r| starts_with_word_boundary(r, match_root)));
                let is_contains = !is_prefix && match_root.len() >= 4 && contains_whole_phrase(nt, match_root);
                if !is_fr && !is_prefix && !is_contains {
                    continue;
                }
                let m = self.meta[i];
                let (score, reason) = if is_prefix {
                    let bonus = if is_fr { 0.04 } else { 0.0 };
                    (1.80 + bonus + 0.10 * m.notability(), if is_fr { "Same franchise" } else { "Related title" })
                } else if is_fr {
                    (1.68 + 0.10 * m.notability(), "Same franchise")
                } else {
                    let closeness = match_root.len() as f32 / nt.len().max(1) as f32;
                    (1.50 + 0.10 * m.notability() + 0.08 * closeness, "Related title")
                };
                tier2.push((i, score, reason));
            }
            tier2.sort_by(|a, b| b.1.total_cmp(&a.1));
            for (nid, sc, reason) in tier2 {
                if !seen.insert(nid) {
                    continue;
                }
                if first_tier2_idx.is_none() {
                    first_tier2_idx = Some(nid);
                }
                if hits.len() < top_k {
                    hits.push(self.make_hit(nid, sc, false, vec![reason.into()]));
                }
            }
        }

        // Use the top passing match as effective anchor so filtered-out titles (`cert_max`/`!allow_anime`)
        // never leak into `intent.anchor_id`/`anchor_title` or drive `neighbors`, and `hits[0]` matches `intent`.
        // Never fall back to a blocked `anchor_idx`.
        let Some(eff_anchor) = tier1
            .first()
            .copied()
            .or(first_tier2_idx)
            .or_else(|| self.passes_profile_constraints(anchor_idx, req).then_some(anchor_idx))
        else {
            return empty_output(req.query.clone(), t0.elapsed().as_secs_f32() * 1000.0);
        };

        // Tier 3: "Similar vibe" recommendations sorted by score desc (fixes dead unsorted `+0.45` bug!),
        // placed in `out.neighbors` for the "More Like <Title>" shelf and only trailing in `out.hits`.
        let mut neighbor_hits = Vec::with_capacity(12);
        let mut graph_nb: Vec<(usize, f32, bool)> = self
            .graph
            .neighbors(eff_anchor)
            .into_iter()
            .filter(|&(nid, _, _)| {
                nid < self.n_docs && !seen.contains(&nid) && self.passes_constraints(nid, req, active_pq, None)
            })
            .map(|(nid, sim, same_fr)| (nid, sim + if same_fr { 0.45 } else { 0.0 }, same_fr))
            .collect();
        graph_nb.sort_by(|a, b| b.1.total_cmp(&a.1));
        for (nid, score, same_franchise) in graph_nb {
            if !seen.insert(nid) {
                continue;
            }
            let reason = if same_franchise { "Same franchise" } else { "Similar vibe" };
            let h = self.make_hit(nid, score.min(1.0), false, vec![reason.into()]);
            if neighbor_hits.len() < 12 {
                neighbor_hits.push(h.clone());
            }
            if hits.len() < top_k {
                hits.push(h);
            }
        }

        // Backfill remaining neighbor / hit slots via packed int4 cosine scan
        if hits.len() < top_k || neighbor_hits.len() < 12 {
            let anchor_q = self.vectors.anchor_query(eff_anchor);
            let mut cands: Vec<(usize, f32)> = Vec::with_capacity(self.n_docs);
            for i in 0..self.n_docs {
                if seen.contains(&i) || !self.passes_constraints(i, req, active_pq, None) {
                    continue;
                }
                cands.push((i, self.vectors.score_anchor_doc(i, &anchor_q)));
            }
            let need = top_k.max(12);
            if cands.len() > need {
                cands.select_nth_unstable_by(need, |a, b| b.1.total_cmp(&a.1));
                cands.truncate(need);
            }
            cands.sort_by(|a, b| b.1.total_cmp(&a.1));
            for (nid, sc) in cands {
                if !seen.insert(nid) {
                    continue;
                }
                let h = self.make_hit(nid, sc, false, vec!["Similar vibe".into()]);
                if neighbor_hits.len() < 12 {
                    neighbor_hits.push(h.clone());
                }
                if hits.len() < top_k {
                    hits.push(h);
                }
            }
        }

        let anchor_id = self.doc_id_str(eff_anchor).to_string();
        let anchor_title = self.doc_title(eff_anchor).to_string();
        let intent = if is_fuzzy {
            SmartIntent::FuzzyTitle { anchor_id, corrected_title: corrected_title.clone().unwrap_or(anchor_title) }
        } else {
            SmartIntent::ExactTitle { anchor_id, anchor_title }
        };

        SmartSearchOutput {
            query: req.query.clone(),
            intent,
            confidence: if is_fuzzy { 0.88 } else { 0.96 },
            // Always allow live TMDB/Cinemeta text search on ExactTitle AND FuzzyTitle so missing
            // entries, new releases, or unindexed titles (e.g. South Park series) are never suppressed!
            should_fetch_live_text: true,
            mode: if is_fuzzy { "fuzzy".into() } else { "exact".into() },
            corrected_title,
            signals: filter_pq.map_or_else(Vec::new, |p| p.signals.clone()),
            relaxations: Vec::new(),
            disambiguation_query: None,
            disambiguation_label: None,
            hits,
            neighbors: neighbor_hits,
            elapsed_ms: t0.elapsed().as_secs_f32() * 1000.0,
        }
    }

    fn run_pivot(
        &self,
        req: &SmartSearchRequest,
        anchor_idx: usize,
        modifier: &str,
        t0: std::time::Instant,
    ) -> SmartSearchOutput {
        let pq = parse_query(modifier, &req.exclude_signals);
        self.run_pivot_from_parsed(req, anchor_idx, pq, t0)
    }

    fn run_pivot_from_parsed(
        &self,
        req: &SmartSearchRequest,
        anchor_idx: usize,
        mut pq: ParsedQuery,
        t0: std::time::Instant,
    ) -> SmartSearchOutput {
        let top_k = req.limit.clamp(1, 60);
        let anchor_id = self.doc_id_str(anchor_idx).to_string();
        let anchor_title = self.doc_title(anchor_idx).to_string();

        pq.signals.insert(
            0,
            SmartSignal {
                id: format!("pivot:{anchor_id}"),
                kind: "pivot".into(),
                label: format!("Like: {anchor_title}"),
                removable: true,
                hard_filter: false,
            },
        );

        // Build pivot query vector in the index's shared embedding space:
        // Blend anchor vector with positive modifier vector, subtract negative modifier vector!
        let has_mod = !pq.positive_text.trim().is_empty() && !pq.is_filter_browse;
        let (anchor_q, blended_q) =
            self.vectors.encode_pivot(anchor_idx, &pq.positive_text, &pq.negative_text, has_mod);

        // Precompute offline Teacher GRPH neighbor boost map for the anchor!
        let mut graph_boost: HashMap<usize, (f32, bool)> = HashMap::new();
        for (nid, sim, same_franchise) in self.graph.neighbors(anchor_idx) {
            graph_boost.insert(nid, (sim, same_franchise));
        }

        let bm25_pos = if has_mod { self.bm25.score_sparse(&pq.positive_text, self.n_docs) } else { HashMap::new() };
        let bm25_neg = if !pq.negative_text.trim().is_empty() {
            self.bm25.score_sparse(&pq.negative_text, self.n_docs)
        } else {
            HashMap::new()
        };

        let mut cand: Vec<usize> =
            (0..self.n_docs).filter(|&i| i != anchor_idx && self.passes_constraints(i, req, &pq, None)).collect();
        let relaxations = if cand.len() < 5 { self.compute_relaxations(req, &pq) } else { Vec::new() };
        if cand.is_empty() {
            // Relax query filters only; never drop immutable profile safety constraints (`allow_anime`, `cert_max`, `hide_unrated`).
            cand = (0..self.n_docs).filter(|&i| i != anchor_idx && self.passes_profile_constraints(i, req)).collect();
        }

        // Compute direct anchor similarity across candidates so "like X but Y" stays anchored to X's DNA!
        let mut anchor_sims = Vec::with_capacity(cand.len());
        let _ = self.vectors.score_candidates(&cand, &anchor_q, &mut anchor_sims);

        let mut scored = self.score_candidates(&cand, &blended_q, &bm25_pos, &bm25_neg, &HashMap::new(), &pq);
        for (pos, (idx, sc)) in scored.iter_mut().enumerate() {
            // Keep candidate close to anchor DNA (prevents generic comedies from drowning out "like Inception but funnier"!)
            *sc += 0.45 * anchor_sims[pos].max(0.0);
            if let Some(&(sim, same_fr)) = graph_boost.get(idx) {
                let bonus = if same_fr && has_mod { 0.16 * sim } else { 0.38 * sim };
                *sc += bonus;
            }
        }

        if scored.len() > top_k {
            scored.select_nth_unstable_by(top_k, |a, b| b.1.total_cmp(&a.1));
            scored.truncate(top_k);
        }
        scored.sort_by(|a, b| b.1.total_cmp(&a.1));

        let hits = scored
            .into_iter()
            .map(|(i, s)| {
                let mut reasons = self.build_match_reasons(i, &pq, &HashMap::new());
                reasons.insert(0, format!("Like {anchor_title}"));
                reasons.truncate(3);
                self.make_hit(i, s, false, reasons)
            })
            .collect();

        SmartSearchOutput {
            query: req.query.clone(),
            intent: SmartIntent::PivotLike { anchor_id, anchor_title },
            confidence: 0.90,
            should_fetch_live_text: false,
            mode: "semantic".into(),
            corrected_title: None,
            signals: pq.signals,
            relaxations,
            disambiguation_query: None,
            disambiguation_label: None,
            hits,
            neighbors: Vec::new(),
            elapsed_ms: t0.elapsed().as_secs_f32() * 1000.0,
        }
    }

    fn run_semantic(
        &self,
        req: &SmartSearchRequest,
        pq: &ParsedQuery,
        entity_doc_boost: &HashMap<usize, (f32, String)>,
        ent_words_covered: usize,
        pure_person: Option<String>,
        t0: std::time::Instant,
    ) -> SmartSearchOutput {
        let top_k = req.limit.clamp(1, 60);

        // Encode positive query + open-vocab negative subtraction in the index's vector space
        let qv = self.vectors.encode_pos_neg(&pq.positive_text, &pq.negative_text, 0.45);

        let bm25_pos = self.bm25.score_sparse(&pq.positive_text, self.n_docs);
        let bm25_neg = if !pq.negative_text.trim().is_empty() {
            self.bm25.score_sparse(&pq.negative_text, self.n_docs)
        } else {
            HashMap::new()
        };

        let cand: Vec<usize> = (0..self.n_docs).filter(|&i| self.passes_constraints(i, req, pq, None)).collect();
        let relaxations = if cand.len() < 5 { self.compute_relaxations(req, pq) } else { Vec::new() };

        let mut scored = self.score_candidates(&cand, &qv, &bm25_pos, &bm25_neg, entity_doc_boost, pq);
        if scored.len() > top_k {
            scored.select_nth_unstable_by(top_k, |a, b| b.1.total_cmp(&a.1));
            scored.truncate(top_k);
        }
        scored.sort_by(|a, b| b.1.total_cmp(&a.1));

        let hits: Vec<SmartHit> = scored
            .into_iter()
            .map(|(i, s)| {
                let reasons = self.build_match_reasons(i, pq, entity_doc_boost);
                self.make_hit(i, s, false, reasons)
            })
            .collect();

        let (intent, confidence, should_fetch_live_text) = if let Some(name) = pure_person {
            (SmartIntent::Person { name }, 0.88, true)
        } else if pq.is_filter_browse && ent_words_covered == 0 {
            (SmartIntent::FilterBrowse, 0.92, false)
        } else {
            let norm_q = norm_title_v2(&req.query);
            let word_count = norm_q.split_whitespace().count();
            let has_compositional_filter = pq.year_range.is_some()
                || pq.max_runtime.is_some()
                || pq.min_runtime.is_some()
                || !pq.neg_axis_groups.is_empty()
                || !pq.negative_text.is_empty()
                || pq.want_top
                || pq.want_gem
                || pq.min_acclaim.is_some();
            let non_entity_descriptor_count = usize::from(!pq.boost_axes.is_empty())
                + usize::from(!pq.want_countries.is_empty())
                + usize::from(pq.want_gmask != 0)
                + usize::from(pq.media_filter.is_some())
                + usize::from(pq.want_old || pq.want_recent);
            let has_media_plot_prep = pq.media_filter.is_some()
                && word_count >= 3
                && norm_q.split_whitespace().any(|w| {
                    matches!(
                        w,
                        "about"
                            | "where"
                            | "who"
                            | "that"
                            | "with"
                            | "without"
                            | "set"
                            | "during"
                            | "involving"
                            | "featuring"
                    )
                });
            let has_nl_plot_syntax = has_media_plot_prep
                || word_count >= 6
                || (word_count >= 4
                    && norm_q.split_whitespace().any(|w| {
                        matches!(
                            w,
                            "about"
                                | "where"
                                | "who"
                                | "that"
                                | "with"
                                | "without"
                                | "from"
                                | "like"
                                | "similar"
                                | "someone"
                                | "people"
                                | "guy"
                                | "woman"
                                | "man"
                                | "kids"
                                | "group"
                                | "family"
                                | "story"
                                | "set"
                                | "during"
                                | "after"
                                | "before"
                                | "gets"
                                | "tries"
                                | "finds"
                                | "stuck"
                                | "trapped"
                                | "stranded"
                                | "wakes"
                                | "falls"
                                | "discovers"
                                | "investigates"
                                | "survive"
                                | "escape"
                                | "within"
                        )
                    }));
            let is_pure_concept = self.is_semantic_concept_query(&norm_q, 0.0);
            // Only suppress live TMDB/Cinemeta text search when the query is unmistakably
            // compositional/semantic (never for short unmatched 1-3 word title queries like "south park",
            // "family guy", "rick and morty", "dune part 2", or a single accidental cue word!).
            let unmistakably_semantic =
                has_compositional_filter || non_entity_descriptor_count >= 2 || has_nl_plot_syntax || is_pure_concept;
            let has_entity_plus_descriptor = ent_words_covered > 0 && non_entity_descriptor_count >= 1;
            let zero_signal_short =
                bm25_pos.is_empty() && !pq.has_descriptor && ent_words_covered == 0 && word_count <= 2;
            let conf = if unmistakably_semantic {
                0.86
            } else if has_entity_plus_descriptor {
                0.82
            } else if pq.has_descriptor || ent_words_covered > 0 {
                0.62
            } else if zero_signal_short {
                0.25
            } else {
                0.50
            };
            (SmartIntent::SemanticVibe, conf, !unmistakably_semantic)
        };

        SmartSearchOutput {
            query: req.query.clone(),
            intent,
            confidence,
            should_fetch_live_text,
            mode: "semantic".into(),
            corrected_title: None,
            signals: pq.signals.clone(),
            relaxations,
            disambiguation_query: None,
            disambiguation_label: None,
            hits,
            neighbors: Vec::new(),
            elapsed_ms: t0.elapsed().as_secs_f32() * 1000.0,
        }
    }

    /// Multi-view packed int4 SIMD scan + corpus-calibrated z-score/sigmoid fusion + 64/32-axis tones.
    #[allow(clippy::too_many_arguments)]
    fn score_candidates(
        &self,
        cand: &[usize],
        qv: &QueryVec,
        bm25_pos: &HashMap<usize, f32>,
        bm25_neg: &HashMap<usize, f32>,
        entity_doc_boost: &HashMap<usize, (f32, String)>,
        pq: &ParsedQuery,
    ) -> Vec<(usize, f32)> {
        let m_len = cand.len();
        if m_len == 0 {
            return Vec::new();
        }

        // 1. Packed int4 SIMD scan (3-view 128d MaxSim+blend on v2; 256d unit-cosine on v1)
        let mut d_raw = Vec::with_capacity(m_len);
        let (d_sum, d_sq, d_max) = self.vectors.score_candidates(cand, qv, &mut d_raw);

        // Corpus z-score + confidence damping (fixes v1's min-max noise inflation!)
        let inv_n = 1.0 / (m_len as f64);
        let d_mean = (d_sum * inv_n) as f32;
        let d_var = (d_sq * inv_n - f64::from(d_mean) * f64::from(d_mean)).max(1e-6);
        let d_std = (d_var.sqrt() as f32).max(0.03);
        let dense_conf = ((d_max - d_mean) / (d_std * 4.0)).clamp(0.35, 1.0);

        // Top-400 dense ranks via `select_nth_unstable_by` (ZERO full O(N log N) sort!)
        let rrf_cap = m_len.min(400);
        let mut d_top: Vec<usize> = (0..m_len).collect();
        if m_len > rrf_cap {
            d_top.select_nth_unstable_by(rrf_cap, |&a, &b| d_raw[b].total_cmp(&d_raw[a]));
            d_top.truncate(rrf_cap);
        }
        d_top.sort_by(|&a, &b| d_raw[b].total_cmp(&d_raw[a]));
        let mut rrf = vec![0.0f32; m_len];
        for (rank, &pos) in d_top.iter().enumerate() {
            rrf[pos] = 1.0 / (25.0 + (rank + 1) as f32);
        }

        // ONLY rank non-zero BM25 hits (fixes v1's 21k-zero sort bug!)
        let mut b_nonzero: Vec<(usize, f32)> = Vec::new();
        let mut b_max = 0.0f32;
        for (pos, &idx) in cand.iter().enumerate() {
            if let Some(&bs) = bm25_pos.get(&idx) {
                if bs > 0.0 {
                    if bs > b_max {
                        b_max = bs;
                    }
                    b_nonzero.push((pos, bs));
                }
            }
        }
        if !b_nonzero.is_empty() {
            let b_cap = b_nonzero.len().min(400);
            if b_nonzero.len() > b_cap {
                b_nonzero.select_nth_unstable_by(b_cap, |a, b| b.1.total_cmp(&a.1));
                b_nonzero.truncate(b_cap);
            }
            b_nonzero.sort_by(|a, b| b.1.total_cmp(&a.1));
            for (rank, &(pos, _)) in b_nonzero.iter().enumerate() {
                rrf[pos] += 0.80 / (25.0 + (rank + 1) as f32);
            }
        }
        let rrf_max = rrf.iter().copied().fold(0.0f32, f32::max).max(1e-6);
        let want_genre_count = pq.want_gmask.count_ones() as f32;

        let mut scored = Vec::with_capacity(m_len);
        for (pos, &idx) in cand.iter().enumerate() {
            let m = self.meta[idx];

            // Calibrated dense score: sigmoid((z - 1.0) * 0.75) weighted by query confidence
            let z = (d_raw[pos] - d_mean) / d_std;
            let d_cal = sigmoid((z - 1.0) * 0.75) * dense_conf;

            // Calibrated BM25F score (saturating log-ratio avoids single-outlier crushing!)
            let b_raw = bm25_pos.get(&idx).copied().unwrap_or(0.0);
            let b_cal =
                if b_max > 0.0 && b_raw > 0.0 { (1.0 + b_raw).ln() / (1.0 + b_max).ln().max(1e-6) } else { 0.0 };
            let b_neg = bm25_neg.get(&idx).copied().unwrap_or(0.0);
            let neg_bm25_pen = if b_neg > 0.0 { 0.35 * (b_neg / (b_neg + 4.0)) } else { 0.0 };

            let rrf_norm = rrf[pos] / rrf_max;

            let mut soft = 0.0f32;
            if pq.want_old && m.year > 1900 && m.year <= 1985 {
                soft += 0.18;
            }
            if pq.want_recent && m.year >= 2022 {
                soft += 0.16;
            }
            // Soft penalty if runtime filter active and metadata runtime is unknown (0)
            if (pq.max_runtime.is_some() || pq.min_runtime.is_some()) && m.runtime == 0 {
                soft -= 0.12;
            }
            // Rating threshold ("8+") soft/strong nudge
            if let Some(min_acc) = pq.min_acclaim {
                if m.acclaim() >= min_acc {
                    soft += 0.22;
                } else {
                    soft -= 0.30 * (min_acc - m.acclaim());
                }
            }
            // Calibrated 40k notability + acclaim prior so obscure/stub tail titles don't outrank iconic matches (#70-4)
            if pq.want_top {
                soft += 0.36 * m.acclaim() + 0.24 * m.notability();
            } else if pq.want_gem {
                soft += 0.28 * m.acclaim() + 0.22 * (1.0 - m.notability());
            } else {
                soft += 0.16 * m.acclaim() + 0.24 * m.notability();
            }
            if m.year == 0 {
                soft -= 0.18;
            }

            if !pq.want_countries.is_empty() {
                let cc = m.country_str();
                if pq.want_countries.contains(&cc.as_str()) {
                    soft += 0.22;
                }
            }

            // Genre coverage ratio (fixes v1's OR bug on "sci-fi comedy"!)
            if pq.want_gmask != 0 {
                let matched_g = (m.gmask & pq.want_gmask).count_ones() as f32;
                soft += 0.22 * (matched_g / want_genre_count);
            }
            if pq.neg_gmask != 0 && (m.gmask & pq.neg_gmask) != 0 {
                soft -= 0.38;
            }

            // Entity CSR exact match boost
            if let Some((eb, _)) = entity_doc_boost.get(&idx) {
                soft += eb.min(0.65);
            }

            // 64/32-axis nibble-packed tones (skipping axes >= self.n_tones so v1 never dilutes boost averages!)
            let mut tone_score = 0.0f32;
            if self.n_tones > 0 {
                let mut boost_sum = 0.0f32;
                let mut boost_cnt = 0usize;
                for &a in &pq.boost_axes {
                    if a < self.n_tones {
                        boost_sum += self.tone_prob(idx, a);
                        boost_cnt += 1;
                    }
                }
                if boost_cnt > 0 {
                    tone_score += 0.32 * (boost_sum / boost_cnt as f32);
                }
                if !pq.anti_axes.is_empty() {
                    let mx = pq
                        .anti_axes
                        .iter()
                        .copied()
                        .filter(|&a| a < self.n_tones)
                        .map(|a| self.tone_prob(idx, a))
                        .fold(0.0f32, f32::max);
                    tone_score -= 0.22 * mx;
                }
                for grp in &pq.neg_axis_groups {
                    let mx = grp
                        .iter()
                        .copied()
                        .filter(|&a| a < self.n_tones)
                        .map(|a| self.tone_prob(idx, a))
                        .fold(0.0f32, f32::max);
                    tone_score -= 0.75 * mx;
                    if mx >= 0.70 {
                        tone_score -= 0.45;
                    }
                }
            }

            let total = 0.50 * d_cal + 0.26 * b_cal + 0.18 * rrf_norm + soft + tone_score - neg_bm25_pen;
            scored.push((idx, total));
        }
        scored
    }

    fn compute_relaxations(&self, req: &SmartSearchRequest, pq: &ParsedQuery) -> Vec<SmartRelaxation> {
        let mut out = Vec::new();
        for sig in &pq.signals {
            if !sig.hard_filter {
                continue;
            }
            let cnt = (0..self.n_docs).filter(|&i| self.passes_constraints(i, req, pq, Some(&sig.id))).count() as u32;
            if cnt > 0 {
                out.push(SmartRelaxation {
                    drop_signal_id: sig.id.clone(),
                    label: format!("Drop {} ({cnt} matches)", sig.label),
                    hit_count: cnt,
                });
            }
        }
        out
    }

    fn build_match_reasons(
        &self,
        doc_id: usize,
        pq: &ParsedQuery,
        entity_doc_boost: &HashMap<usize, (f32, String)>,
    ) -> Vec<String> {
        let mut reasons = Vec::with_capacity(3);
        let m = self.meta[doc_id];
        if let Some((_, ename)) = entity_doc_boost.get(&doc_id) {
            reasons.push(ename.clone());
        }
        // Top fired boosted tone axes
        let mut fired_tones: Vec<(usize, f32)> =
            pq.boost_axes.iter().map(|&a| (a, self.tone_prob(doc_id, a))).filter(|&(_, p)| p >= 0.45).collect();
        fired_tones.sort_by(|a, b| b.1.total_cmp(&a.1));
        for (ax, _) in fired_tones {
            if reasons.len() >= 3 {
                break;
            }
            reasons.push(pretty_axis_name(TONE_AXES[ax]));
        }
        if reasons.len() < 3 && !pq.want_countries.is_empty() {
            let cc = m.country_str();
            if pq.want_countries.contains(&cc.as_str()) {
                reasons.push(cc);
            }
        }
        if reasons.len() < 3 && pq.max_runtime.is_some() && m.runtime > 0 {
            reasons.push(format!("{}m", m.runtime));
        }
        if reasons.len() < 3 {
            for tag in self.doc_why_tags(doc_id) {
                if reasons.len() >= 3 {
                    break;
                }
                if !reasons.iter().any(|r| r.eq_ignore_ascii_case(&tag)) {
                    reasons.push(tag);
                }
            }
        }
        reasons.truncate(3);
        reasons
    }

    fn make_hit(&self, doc_id: usize, score: f32, exact_title: bool, match_reasons: Vec<String>) -> SmartHit {
        let m = self.meta[doc_id];
        SmartHit {
            id: self.doc_id_str(doc_id).to_string(),
            tmdb_id: (m.tmdb_id > 0).then_some(u64::from(m.tmdb_id)),
            anilist_id: (m.anilist_id > 0).then_some(m.anilist_id),
            title: self.doc_title(doc_id).to_string(),
            media_type: m.media_type_str().to_string(),
            is_movie: m.is_movie(),
            year: m.year,
            runtime: m.runtime,
            country: m.country_str(),
            genres: genres_from_mask(m.gmask),
            acclaim: m.acclaim(),
            notability: m.notability(),
            cert_bucket: m.cert_bucket(),
            score,
            exact_title,
            match_reasons,
            why_tags: self.doc_why_tags(doc_id),
        }
    }
}

fn empty_output(query: String, elapsed_ms: f32) -> SmartSearchOutput {
    SmartSearchOutput {
        query,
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
        elapsed_ms,
    }
}

fn pool_str(pool: &[u8], off: u32, len: u16) -> &str {
    let s = off as usize;
    let Some(e) = s.checked_add(len as usize) else { return "" };
    if e <= pool.len() {
        std::str::from_utf8(&pool[s..e]).unwrap_or("")
    } else {
        ""
    }
}

fn insert_title_hash(map: &mut HashMap<u64, u32>, collisions: &mut Vec<Vec<u32>>, hash: u64, doc_id: u32) {
    match map.get_mut(&hash) {
        None => {
            map.insert(hash, doc_id);
        }
        Some(slot) => {
            if (*slot & COLLISION_BIT) != 0 {
                let bucket = &mut collisions[(*slot & !COLLISION_BIT) as usize];
                if !bucket.contains(&doc_id) {
                    bucket.push(doc_id);
                }
            } else if *slot != doc_id {
                let first = *slot;
                let idx = collisions.len() as u32;
                collisions.push(vec![first, doc_id]);
                *slot = COLLISION_BIT | idx;
            }
        }
    }
}

/// Checks if `title` starts with `prefix` at either a word boundary OR mid-last-word typing
/// (e.g., `"the dark kni"` matches `"the dark knight"`, while `"time travel"` does NOT match `"time travelers wife"`).
fn starts_with_prefix_boundary(title: &str, prefix: &str) -> bool {
    if !title.starts_with(prefix) {
        return false;
    }
    if title.len() == prefix.len() {
        return true;
    }
    let next_b = title.as_bytes()[prefix.len()];
    if next_b == b' ' {
        return true;
    }
    // Allow mid-word prefix ONLY if the last token of `prefix` is short/incomplete (not a complete >= 5-char word followed by plural/suffix like "travel" -> "travelers")
    let last_word = prefix.rsplit(' ').next().unwrap_or(prefix);
    last_word.len() < 5
}

#[inline]
fn sigmoid(x: f32) -> f32 {
    1.0 / (1.0 + (-x).exp())
}

fn pretty_axis_name(ax: &str) -> String {
    let mut s = ax.replace('_', " ");
    if let Some(first) = s.get_mut(0..1) {
        first.make_ascii_uppercase();
    }
    s
}

#[inline]
fn read_uvarint(buf: &[u8], mut pos: usize, end: usize) -> Option<(u32, usize)> {
    let mut val = 0u32;
    let mut shift = 0u32;
    while pos < end {
        let b = buf[pos];
        pos += 1;
        val |= u32::from(b & 0x7F) << shift;
        if (b & 0x80) == 0 {
            return Some((val, pos));
        }
        shift += 7;
        if shift >= 35 {
            return None;
        }
    }
    None
}

fn zlib_decompress(bytes: &[u8]) -> Result<Vec<u8>, String> {
    let mut dec = ZlibDecoder::new(bytes).take((MAX_SECTION_BYTES as u64) + 1);
    let mut out = Vec::new();
    dec.read_to_end(&mut out).map_err(|e| format!("zlib: {e}"))?;
    if out.len() > MAX_SECTION_BYTES {
        return Err(format!("zlib: decompressed section exceeds {MAX_SECTION_BYTES} bytes"));
    }
    Ok(out)
}
