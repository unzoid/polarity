//! `PSRC v2` Zero-JSON Smart Search Engine (`SPEC_V2.md`).
//!
//! Keeps 3-view × 128d FWHT-int4 vectors packed in RAM (~7.7 MB @ 40k), 64-axis 4-bit tones
//! packed in RAM (1.28 MB @ 40k), flat binary CSR BM25F, Entity CSR, and Top-20 Teacher Graph.

use std::collections::{HashMap, HashSet};
use std::io::Read;

use flate2::read::ZlibDecoder;

use polar_addon::{Meta, MetaDetails, MetaPreview};

use super::parser::{parse_query, MediaConstraint, ParsedQuery};
use super::qenc::{BinReader, QueryEncoder};
use super::simd::{
    dequant_packed_i4_128, dot_i8_packed_i4_128, l2_normalize, quantize_i8_128, score_views_packed_i4_128,
};
use super::text::{
    ascii_letter_mask, bm25_tokenize_v2, compact_title, damerau_levenshtein, fnv1a_64, norm_title_v2, raw_alnum_tokens,
    stem_v2, STOPWORDS_V2,
};
use super::{
    cert_bucket_label, genres_from_mask, SmartHit, SmartIntent, SmartRelaxation, SmartSearchOutput, SmartSearchRequest,
    SmartSignal, TONE_AXES,
};

const FLAG_FWHT_VECS: u32 = 1 << 3;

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
        let doc_lens = r.read_u16_vec(n_docs * 3)?;

        let n_phrases = r.read_u32()? as usize;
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
        let term_pool_len = r.read_u32()? as usize;
        let term_pool = r.read_bytes(term_pool_len)?.to_vec();
        let term_offsets = r.read_u32_vec(n_terms + 1)?;
        let idf = r.read_f32_vec(n_terms)?;
        let posting_offsets = r.read_u32_vec(n_terms + 1)?;
        let stream_len = posting_offsets.last().copied().unwrap_or(0) as usize;
        let postings_stream = r.read_bytes(stream_len)?.to_vec();

        // Verify offsets and check sortedness in a single pass (zero String allocations!)
        let mut sorted = true;
        let mut prev: &[u8] = &[];
        for tid in 0..n_terms {
            let s = term_offsets[tid] as usize;
            let e = term_offsets[tid + 1] as usize;
            if e > term_pool.len() || s > e {
                return Err("corrupt BM25 term_offsets".into());
            }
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
        let pool_len = r.read_u32()? as usize;
        let name_pool = r.read_bytes(pool_len)?.to_vec();
        let name_offsets = r.read_u32_vec(n_entities + 1)?;
        let kinds = r.read_bytes(n_entities)?.to_vec();
        let doc_offsets = r.read_u32_vec(n_entities + 1)?;
        let stream_len = doc_offsets.last().copied().unwrap_or(0) as usize;
        let doc_stream = r.read_bytes(stream_len)?.to_vec();

        let mut name_hash = HashMap::with_capacity(n_entities);
        let mut max_words = 0usize;
        for eid in 0..n_entities {
            let s = name_offsets[eid] as usize;
            let e = name_offsets[eid + 1] as usize;
            if e > name_pool.len() || s > e {
                return Err("corrupt ENTS name_offsets".into());
            }
            let raw_name = std::str::from_utf8(&name_pool[s..e]).map_err(|err| format!("ent utf8: {err}"))?;
            let norm = norm_title_v2(raw_name);
            let wc = norm.split_whitespace().count();
            if wc > max_words {
                max_words = wc;
            }
            if !norm.is_empty() {
                name_hash.entry(fnv1a_64(norm.as_bytes())).or_insert(eid as u32);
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
    fn match_query(&self, norm_q: &str, bm25: &Bm25Csr, n_docs: usize) -> Vec<(u32, u8, String, usize)> {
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
                    if norm_title_v2(raw_name) != buf {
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
        let row_offsets = r.read_u32_vec(n_docs + 1)?;
        let total_edges = row_offsets.last().copied().unwrap_or(0) as usize;
        let neighbor_ids = r.read_bytes(total_edges * id_width as usize)?.to_vec();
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
    n_docs: usize,
    n_views: usize,
    n_tones: usize,
    fwht_enabled: bool,
    why_tags_dict: Vec<String>,
    string_pool: Vec<u8>,
    meta: Vec<MetaRecord>,
    /// `n_views` blocks of packed `int4 (+8)` vectors (`n_docs * 64` bytes each).
    view_packed: Vec<Vec<u8>>,
    /// `n_views` blocks of effective cosine scales (`n_docs` floats each).
    view_scales: Vec<Vec<f32>>,
    /// Packed 4-bit tone nibbles (`n_docs * 32` bytes).
    tone_bytes: Vec<u8>,
    bm25: Bm25Csr,
    entities: EntityCsr,
    graph: NeighborGraph,
    qenc: QueryEncoder,
    /// Compact FNV-1a hash of normalized primary/alt/spaceless titles -> `doc_id` (unique)
    /// or `COLLISION_BIT | bucket_idx` into `title_collisions` (sorted by notability desc).
    title_lookup: HashMap<u64, u32>,
    title_collisions: Vec<Vec<u32>>,
    /// Flat UTF-8 pool of normalized primary titles (1 per doc) + offsets + ASCII letter bitmasks.
    norm_pool: Vec<u8>,
    norm_offsets: Vec<u32>,
    title_masks: Vec<u32>,
    /// Compact FNV-1a hash of canonical ID -> `doc_id` (verified against `string_pool`).
    id_lookup: HashMap<u64, u32>,
    /// O(1) `(is_series, tmdb_id) -> doc_id` crosswalk built at load time for local ID resolution.
    tmdb_lookup: HashMap<(u8, u32), u32>,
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

        if view_dim != 128 {
            return Err(format!("PSRC v2 unsupported view_dim={view_dim} (expected 128)"));
        }
        if n_views == 0 || n_views > 4 {
            return Err(format!("PSRC v2 invalid n_views={n_views}"));
        }
        if n_tones != 64 {
            return Err(format!("PSRC v2 unsupported n_tones={n_tones} (expected 64)"));
        }

        let dir_end = dir_offset + n_sections * 32;
        if dir_end > raw.len() {
            return Err("PSRC v2 truncated section directory".into());
        }
        let mut dir_reader = BinReader::new(&raw[dir_offset..dir_end]);
        let mut sections: HashMap<[u8; 4], (u32, usize, usize)> = HashMap::with_capacity(n_sections);
        for _ in 0..n_sections {
            let tag: [u8; 4] = dir_reader.read_bytes(4)?.try_into().unwrap();
            let codec = dir_reader.read_u32()?;
            let offset = dir_reader.read_u64()? as usize;
            let stored_len = dir_reader.read_u64()? as usize;
            let _raw_len = dir_reader.read_u64()?;
            if offset + stored_len > raw.len() {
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
                0 => Ok(Some(slice.to_vec())),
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
        let mut why_tags_dict = Vec::with_capacity(n_why_tags);
        for _ in 0..n_why_tags {
            let slen = mr.read_u8()? as usize;
            let sb = mr.read_bytes(slen)?;
            why_tags_dict.push(std::str::from_utf8(sb).map_err(|e| format!("why_tag utf8: {e}"))?.to_string());
        }
        let pool_len = mr.read_u32()? as usize;
        let string_pool = mr.read_bytes(pool_len)?.to_vec();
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
        let mut view_packed = Vec::with_capacity(n_views);
        let mut view_scales = Vec::with_capacity(n_views);
        for _ in 0..n_views {
            let packed = vr.read_bytes(n_docs * half)?.to_vec();
            let scales = vr.read_f32_vec(n_docs)?;
            view_packed.push(packed);
            view_scales.push(scales);
        }

        // 3. TONE, 4. BM25, 5. ENTS, 6. GRPH, 7. QENC
        let tone_bytes = tone_res??.ok_or("PSRC v2 missing TONE section")?;
        if tone_bytes.len() < n_docs * (n_tones / 2) {
            return Err("PSRC v2 truncated TONE section".into());
        }
        let bm25 = bm25_res??;
        let entities = ents_res??;
        let graph = grph_res??;
        let qenc = qenc_res??;

        // Build compact zero-String lookup tables: title_lookup (u64->u32), norm_pool, title_masks, id_lookup (u64->u32)
        let mut title_lookup: HashMap<u64, u32> = HashMap::with_capacity(n_docs * 2);
        let mut title_collisions: Vec<Vec<u32>> = Vec::new();
        let mut norm_pool = Vec::with_capacity(n_docs * 18);
        let mut norm_offsets = Vec::with_capacity(n_docs + 1);
        norm_offsets.push(0u32);
        let mut title_masks = Vec::with_capacity(n_docs);
        let mut id_lookup: HashMap<u64, u32> = HashMap::with_capacity(n_docs);
        let mut tmdb_lookup: HashMap<(u8, u32), u32> = HashMap::with_capacity(n_docs);

        for (i, rec) in meta.iter().enumerate() {
            let id_str = pool_str(&string_pool, rec.id_off, rec.id_len);
            id_lookup.insert(fnv1a_64(id_str.as_bytes()), i as u32);
            if rec.tmdb_id > 0 && id_str.starts_with("tt") {
                if rec.is_movie() {
                    tmdb_lookup.entry((0, rec.tmdb_id)).or_insert(i as u32);
                }
                if rec.is_series() {
                    tmdb_lookup.entry((1, rec.tmdb_id)).or_insert(i as u32);
                }
            }

            let title_str = pool_str(&string_pool, rec.title_off, rec.title_len);
            let nt = norm_title_v2(title_str);
            title_masks.push(ascii_letter_mask(&nt));
            if !nt.is_empty() {
                insert_title_hash(&mut title_lookup, &mut title_collisions, fnv1a_64(nt.as_bytes()), i as u32);
                let comp = compact_title(&nt);
                if comp.len() >= 4 && comp != nt {
                    insert_title_hash(&mut title_lookup, &mut title_collisions, fnv1a_64(comp.as_bytes()), i as u32);
                }
            }
            norm_pool.extend_from_slice(nt.as_bytes());
            norm_offsets.push(norm_pool.len() as u32);

            if rec.alt_len > 0 {
                let alt_str = pool_str(&string_pool, rec.alt_off, rec.alt_len);
                for alt in alt_str.split('\x1f') {
                    let na = norm_title_v2(alt);
                    if na.len() >= 2 {
                        insert_title_hash(&mut title_lookup, &mut title_collisions, fnv1a_64(na.as_bytes()), i as u32);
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
        title_lookup.shrink_to_fit();
        id_lookup.shrink_to_fit();
        tmdb_lookup.shrink_to_fit();

        Ok(Self {
            n_docs,
            n_views,
            n_tones,
            fwht_enabled: (flags & FLAG_FWHT_VECS) != 0,
            why_tags_dict,
            string_pool,
            meta,
            view_packed,
            view_scales,
            tone_bytes,
            bm25,
            entities,
            graph,
            qenc,
            title_lookup,
            title_collisions,
            norm_pool,
            norm_offsets,
            title_masks,
            id_lookup,
            tmdb_lookup,
        })
    }

    pub fn len(&self) -> usize {
        self.n_docs
    }

    pub fn encoder_kind(&self) -> u16 {
        self.qenc.encoder_kind()
    }

    pub fn encode_query_vec(&self, query: &str) -> Vec<f32> {
        self.qenc.encode(query, self.fwht_enabled).to_vec()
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

    /// O(1) local Top-K semantic+franchise recommendations from the precomputed `GRPH` section.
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
        out
    }

    fn lookup_title(&self, norm: &str) -> Option<Vec<u32>> {
        let val = *self.title_lookup.get(&fnv1a_64(norm.as_bytes()))?;
        let cands: &[u32] = if (val & COLLISION_BIT) != 0 {
            &self.title_collisions[(val & !COLLISION_BIT) as usize]
        } else {
            return Some(vec![val]);
        };
        Some(cands.to_vec())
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

    fn passes_constraints(
        &self,
        doc_id: usize,
        req: &SmartSearchRequest,
        pq: &ParsedQuery,
        ignore_sig: Option<&str>,
    ) -> bool {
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

        let force_literal = raw.len() >= 3 && raw.starts_with('"') && raw.ends_with('"');
        let norm_q = norm_title_v2(raw);
        let q_words_count = norm_q.split_whitespace().count();

        // 0. Exact-title guard FIRST (before `parse_query`!) so titles containing English filter words
        // like "No Country for Old Men", "Scary Movie", "Good Will Hunting", "Oldboy" are NEVER
        // hijacked into semantic negation/era filters (#70-2)!
        if let Some(exact_list) = self.lookup_title(&norm_q) {
            let primary_idx = exact_list[0] as usize;
            let primary_not = self.meta[primary_idx].notability();
            let is_ambiguous_concept = !force_literal
                && q_words_count <= 2
                && self.is_common_concept(&norm_q)
                && (q_words_count == 1 || primary_not < 0.82);

            if force_literal || (!is_ambiguous_concept && (q_words_count <= 2 || primary_not >= 0.45)) {
                return self.build_title_output(req, &exact_list, primary_idx, false, None, t0);
            }
        }

        let mut pq = parse_query(raw, &req.exclude_signals);

        // 1. Check detected relational `"like <Title> [but <Modifier>]"` pivot.
        // If anchor fails to resolve to a title (e.g. "like studio ghibli but darker" where
        // "studio ghibli" is a studio entity, not a title), re-parse full query without pivot
        // stripping so entity CSR & semantic search retain all anchor words!
        if let Some(anchor_phrase) = pq.pivot_anchor_phrase.clone() {
            if let Some(anchor_idx) = self.resolve_anchor_title(&anchor_phrase) {
                return self.run_pivot_from_parsed(req, anchor_idx, pq, t0);
            } else {
                let mut no_pivot = req.exclude_signals.clone();
                no_pivot.push("pivot:*".into());
                pq = parse_query(raw, &no_pivot);
            }
        }

        // 2. Entity span detection (`ENTS` CSR: cast, director/creator, studio/network, franchise, award)
        let matched_entities = self.entities.match_query(&norm_q, &self.bm25, self.n_docs);
        let ent_words_covered: usize = matched_entities.iter().map(|m| m.3).sum();
        let mut entity_doc_boost: HashMap<usize, (f32, String)> = HashMap::new();
        let mut pure_person: Option<String> = None;

        for (eid, kind, disp_name, span) in &matched_entities {
            let sig_id = format!("entity:{}", norm_title_v2(disp_name));
            if req.exclude_signals.iter().any(|s| s == &sig_id) {
                continue;
            }
            let docs = self.entities.docs_for(*eid, self.n_docs);
            let boost = match *kind {
                1..=3 => 0.42, // director/creator, studio, franchise
                0 => 0.36,     // cast
                4 => 0.32,     // award
                _ => 0.30,
            };
            for di in docs {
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
        }

        // 3. Confidence-Gated Title Routing (ambiguous exact disambiguation + prefix + typo fuzzy)
        if pure_person.is_none() && !pq.has_explicit_filter {
            // Ambiguous exact title ("dark", "feel good", "heist", "romance", "murder mystery"):
            // Run semantic search instead of hijacking, and offer 1-click literal disambiguation!
            if let Some(exact_list) = self.lookup_title(&norm_q) {
                let primary_idx = exact_list[0] as usize;
                let primary_not = self.meta[primary_idx].notability();
                let mut out = self.run_semantic(req, &pq, &entity_doc_boost, ent_words_covered, None, t0);
                let title = self.doc_title(primary_idx).to_string();
                out.disambiguation_query = Some(format!("\"{title}\""));
                out.disambiguation_label = Some(format!("Looking for the title \"{title}\"?"));
                if primary_not >= 0.72 && out.hits.first().is_none_or(|h| h.id != self.doc_id_str(primary_idx)) {
                    let mut exact_hit = self.make_hit(primary_idx, 1.5, true, vec!["Exact title".into()]);
                    exact_hit.exact_title = true;
                    out.hits.insert(0, exact_hit);
                    out.hits.truncate(top_k);
                }
                return out;
            }

            // Gate 2b: Word-boundary title prefix guard
            if !pq.has_descriptor && entity_doc_boost.is_empty() {
                if let Some(prefix_idx) = self.find_title_prefix(&norm_q) {
                    return self.build_title_output(req, &[prefix_idx as u32], prefix_idx, false, None, t0);
                }
            }

            // Gate 2c: Typo-tolerant fuzzy title match (runs even if a partial single-word entity matched, e.g. "blade runer"!)
            if ent_words_covered < q_words_count {
                if let Some(fuzzy_idx) = self.find_fuzzy_title(&norm_q, pq.has_descriptor) {
                    let corrected = self.doc_title(fuzzy_idx).to_string();
                    return self.build_title_output(req, &[fuzzy_idx as u32], fuzzy_idx, true, Some(corrected), t0);
                }
            }
        }

        // 4. Semantic / FilterBrowse / Person search
        self.run_semantic(req, &pq, &entity_doc_boost, ent_words_covered, pure_person, t0)
    }

    fn is_common_concept(&self, norm_q: &str) -> bool {
        let toks = raw_alnum_tokens(norm_q);
        if toks.is_empty() {
            return false;
        }
        // Check phrase lexicon first (e.g. "feel good", "murder mystery", "road trip", "true story", "time travel")
        if self.bm25.phrase_lexicon.contains_key(norm_q) {
            return true;
        }
        if toks.len() == 1 {
            // Topical single-word archetype/category nouns should stay semantic, never prefix/fuzzy-hijack!
            if matches!(
                toks[0].as_str(),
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
                    | "magic"
            ) {
                return true;
            }
            let min_df = (self.n_docs / 1000).clamp(2, 8);
            let st = stem_v2(&toks[0]);
            return self.bm25.term_df(&st) >= min_df;
        }
        // Multi-word common semantic phrases where every word is a high-DF concept word
        let multi_df = (self.n_docs / 500).clamp(4, 15);
        toks.iter().all(|w| self.bm25.term_df(&stem_v2(w)) >= multi_df)
    }

    fn resolve_anchor_title(&self, phrase: &str) -> Option<usize> {
        let norm = norm_title_v2(phrase);
        if norm.len() < 2 {
            return None;
        }
        if let Some(list) = self.lookup_title(&norm) {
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
        // Do NOT prefix-hijack common multi-word concepts like "time travel", "world war", "high school"
        if self.is_common_concept(norm_q) {
            return None;
        }

        let mut best: Option<(usize, f32)> = None;
        for i in 0..self.n_docs {
            let nt = self.norm_title_at(i);
            if nt.len() < q_len {
                continue;
            }
            let matched = starts_with_prefix_boundary(nt, norm_q)
                || nt.strip_prefix("the ").is_some_and(|rest| starts_with_prefix_boundary(rest, norm_q));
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
        // FIXED v1 bug: check STEMMED df so "cooking" ("cook"), "heists" ("heist"), "westerns" ("western") stay semantic!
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

    fn build_title_output(
        &self,
        req: &SmartSearchRequest,
        exact_list: &[u32],
        anchor_idx: usize,
        is_fuzzy: bool,
        corrected_title: Option<String>,
        t0: std::time::Instant,
    ) -> SmartSearchOutput {
        let top_k = req.limit.clamp(1, 60);
        let empty_pq = ParsedQuery::default();

        // Collect all exact-title collisions (e.g. Dune 2021 + Dune 1984) + franchise/graph neighbors
        let mut seen = HashSet::new();
        let mut hits = Vec::with_capacity(top_k);
        for &di in exact_list {
            let idx = di as usize;
            if self.passes_constraints(idx, req, &empty_pq, None) && seen.insert(idx) {
                let reason = if is_fuzzy { "Typo match" } else { "Exact title" };
                hits.push(self.make_hit(idx, 2.0 + 0.1 * self.meta[idx].notability(), true, vec![reason.into()]));
            }
        }

        // Gather neighbors: prefer precomputed offline Teacher GRPH, backfill with vector cosine
        let mut neighbor_hits = Vec::with_capacity(12);
        let graph_nb = self.graph.neighbors(anchor_idx);
        if !graph_nb.is_empty() {
            for (nid, sim, same_franchise) in graph_nb {
                if !self.passes_constraints(nid, req, &empty_pq, None) || !seen.insert(nid) {
                    continue;
                }
                let score = sim + if same_franchise { 0.45 } else { 0.0 };
                let reason = if same_franchise { "Same franchise" } else { "Similar vibe" };
                let h = self.make_hit(nid, score, false, vec![reason.into()]);
                if neighbor_hits.len() < 12 {
                    neighbor_hits.push(h.clone());
                }
                if hits.len() < top_k {
                    hits.push(h);
                }
            }
        }

        // Backfill remaining slots via packed int4 cosine scan of view 0+1
        if hits.len() < top_k || neighbor_hits.len() < 12 {
            let anchor_v0 = self.dequant_doc_view(0, anchor_idx);
            let (q_i8, q_s) = quantize_i8_128(&anchor_v0);
            let anchor_norm = self.norm_title_at(anchor_idx);
            let mut cands: Vec<(usize, f32)> = Vec::with_capacity(self.n_docs);
            for i in 0..self.n_docs {
                if seen.contains(&i) || !self.passes_constraints(i, req, &empty_pq, None) {
                    continue;
                }
                let mut s = self.dot_view(0, i, &q_i8, q_s);
                if self.n_views >= 2 {
                    s = 0.55 * s + 0.45 * self.dot_view(1, i, &q_i8, q_s);
                }
                if anchor_norm.len() >= 3 && starts_with_prefix_boundary(self.norm_title_at(i), anchor_norm) {
                    s += 0.40;
                }
                cands.push((i, s));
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
                let h = self.make_hit(nid, sc, false, vec!["Similar".into()]);
                if neighbor_hits.len() < 12 {
                    neighbor_hits.push(h.clone());
                }
                if hits.len() < top_k {
                    hits.push(h);
                }
            }
        }

        let anchor_id = self.doc_id_str(anchor_idx).to_string();
        let anchor_title = self.doc_title(anchor_idx).to_string();
        let intent = if is_fuzzy {
            SmartIntent::FuzzyTitle { anchor_id, corrected_title: corrected_title.clone().unwrap_or(anchor_title) }
        } else {
            SmartIntent::ExactTitle { anchor_id, anchor_title }
        };

        SmartSearchOutput {
            query: req.query.clone(),
            intent,
            confidence: if is_fuzzy { 0.88 } else { 0.96 },
            should_fetch_live_text: !is_fuzzy,
            mode: if is_fuzzy { "fuzzy".into() } else { "exact".into() },
            corrected_title,
            signals: Vec::new(),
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

        // Build pivot query vector in the shared 128d FWHT space:
        // Blend anchor's plot+vibe vector with positive modifier vector, subtract negative modifier vector!
        let av_plot = self.dequant_doc_view(0, anchor_idx);
        let av_vibe = if self.n_views >= 2 { self.dequant_doc_view(1, anchor_idx) } else { av_plot };
        let mut anchor_vec = [0.0f32; 128];
        for k in 0..128 {
            anchor_vec[k] = 0.50 * av_plot[k] + 0.50 * av_vibe[k];
        }
        l2_normalize(&mut anchor_vec);
        let (anchor_i8, anchor_scale) = quantize_i8_128(&anchor_vec);

        let mut qv = anchor_vec;
        let has_mod = !pq.positive_text.trim().is_empty() && !pq.is_filter_browse;
        if has_mod {
            let mod_v = self.qenc.encode(&pq.positive_text, self.fwht_enabled);
            for k in 0..128 {
                qv[k] = 0.72 * qv[k] + 0.28 * mod_v[k];
            }
        }
        if !pq.negative_text.trim().is_empty() {
            let neg_v = self.qenc.encode(&pq.negative_text, self.fwht_enabled);
            for k in 0..128 {
                qv[k] -= 0.35 * neg_v[k];
            }
        }
        l2_normalize(&mut qv);
        let (q_i8, q_scale) = quantize_i8_128(&qv);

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
            cand = (0..self.n_docs).filter(|&i| i != anchor_idx).collect();
        }

        // Compute direct anchor similarity across candidates so "like X but Y" stays anchored to X's DNA!
        let mut anchor_sims = Vec::with_capacity(cand.len());
        let _ = score_views_packed_i4_128(
            &cand,
            &anchor_i8,
            anchor_scale,
            &self.view_packed,
            &self.view_scales,
            &mut anchor_sims,
        );

        let mut scored = self.score_candidates(&cand, &q_i8, q_scale, &bm25_pos, &bm25_neg, &HashMap::new(), &pq);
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

        // Encode positive query + open-vocab negative subtraction in shared 128d FWHT space
        let mut qv = self.qenc.encode(&pq.positive_text, self.fwht_enabled);
        if !pq.negative_text.trim().is_empty() {
            let neg_v = self.qenc.encode(&pq.negative_text, self.fwht_enabled);
            for k in 0..128 {
                qv[k] -= 0.45 * neg_v[k];
            }
            l2_normalize(&mut qv);
        }
        let (q_i8, q_scale) = quantize_i8_128(&qv);

        let bm25_pos = self.bm25.score_sparse(&pq.positive_text, self.n_docs);
        let bm25_neg = if !pq.negative_text.trim().is_empty() {
            self.bm25.score_sparse(&pq.negative_text, self.n_docs)
        } else {
            HashMap::new()
        };

        let cand: Vec<usize> = (0..self.n_docs).filter(|&i| self.passes_constraints(i, req, pq, None)).collect();
        let relaxations = if cand.len() < 5 { self.compute_relaxations(req, pq) } else { Vec::new() };

        let mut scored = self.score_candidates(&cand, &q_i8, q_scale, &bm25_pos, &bm25_neg, entity_doc_boost, pq);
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
            let word_count = req.query.split_whitespace().count();
            let high_conf = pq.has_descriptor || ent_words_covered > 0 || word_count >= 3;
            (SmartIntent::SemanticVibe, if high_conf { 0.86 } else { 0.55 }, !high_conf)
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

    /// Multi-view packed int4 SIMD scan + corpus-calibrated z-score/sigmoid fusion + 64-axis tones.
    #[allow(clippy::too_many_arguments)]
    fn score_candidates(
        &self,
        cand: &[usize],
        q_i8: &[i8; 128],
        q_scale: f32,
        bm25_pos: &HashMap<usize, f32>,
        bm25_neg: &HashMap<usize, f32>,
        entity_doc_boost: &HashMap<usize, (f32, String)>,
        pq: &ParsedQuery,
    ) -> Vec<(usize, f32)> {
        let m_len = cand.len();
        if m_len == 0 {
            return Vec::new();
        }

        // 1. Multi-view packed int4 SIMD scan (`plot`, `vibe`, `queries` MaxSim + weighted blend;
        //    hoists AVX2 check ONCE and keeps q_i8 resident in YMM registers across all 40k docs!)
        let mut d_raw = Vec::with_capacity(m_len);
        let (d_sum, d_sq, d_max) =
            score_views_packed_i4_128(cand, q_i8, q_scale, &self.view_packed, &self.view_scales, &mut d_raw);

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

            // 64-axis nibble-packed tones (zero f32 expansion in RAM!)
            let mut tone_score = 0.0f32;
            if !pq.boost_axes.is_empty() {
                let avg =
                    pq.boost_axes.iter().map(|&a| self.tone_prob(idx, a)).sum::<f32>() / pq.boost_axes.len() as f32;
                tone_score += 0.32 * avg;
            }
            if !pq.anti_axes.is_empty() {
                let mx = pq.anti_axes.iter().map(|&a| self.tone_prob(idx, a)).fold(0.0f32, f32::max);
                tone_score -= 0.22 * mx;
            }
            for grp in &pq.neg_axis_groups {
                let mx = grp.iter().map(|&a| self.tone_prob(idx, a)).fold(0.0f32, f32::max);
                tone_score -= 0.75 * mx;
                if mx >= 0.70 {
                    tone_score -= 0.45;
                }
            }

            let total = 0.50 * d_cal + 0.26 * b_cal + 0.18 * rrf_norm + soft + tone_score - neg_bm25_pen;
            scored.push((idx, total));
        }
        scored
    }

    #[inline]
    fn dot_view(&self, view: usize, doc_id: usize, q_i8: &[i8; 128], q_scale: f32) -> f32 {
        let eff_scale = self.view_scales[view][doc_id];
        if eff_scale == 0.0 || q_scale == 0.0 {
            return 0.0;
        }
        let packed = &self.view_packed[view][doc_id * 64..(doc_id + 1) * 64];
        let acc = dot_i8_packed_i4_128(q_i8, packed);
        (acc as f32) * (q_scale * eff_scale)
    }

    fn dequant_doc_view(&self, view: usize, doc_id: usize) -> [f32; 128] {
        let packed = &self.view_packed[view][doc_id * 64..(doc_id + 1) * 64];
        dequant_packed_i4_128(packed, self.view_scales[view][doc_id])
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
    let e = s + len as usize;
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
    let mut dec = ZlibDecoder::new(bytes);
    let mut out = Vec::new();
    dec.read_to_end(&mut out).map_err(|e| format!("zlib: {e}"))?;
    Ok(out)
}
