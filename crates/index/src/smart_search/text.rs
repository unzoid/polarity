//! Text normalization, diacritic folding, shared BM25F v2 tokenizer/stemmer,
//! WordPiece tokenizer, and stack-allocated Damerau-Levenshtein.

use serde::Deserialize;
use std::collections::HashMap;

/// Exact `STOPWORDS_V2` from `SPEC_V2.md §2.6`.
pub const STOPWORDS_V2: &[&str] = &[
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
    "being",
    "have",
    "has",
    "had",
    "do",
    "does",
    "did",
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
    "our",
    "they",
    "them",
    "their",
    "he",
    "him",
    "his",
    "she",
    "her",
    "hers",
    "who",
    "whom",
    "which",
    "what",
    "where",
    "when",
    "while",
    "into",
    "onto",
    "than",
    "then",
    "there",
    "here",
    "very",
    "really",
    "just",
    "also",
    "only",
    "some",
    "any",
    "something",
    "want",
    "watch",
    "looking",
    "find",
    "give",
    "please",
    "recommend",
    "suggestion",
    "suggestions",
];

const ING_PROTECTED: &[&str] = &[
    "king", "ring", "sing", "wing", "thing", "bring", "spring", "string", "swing", "living", "loving", "coming",
    "moving", "making", "taking", "breaking", "shining",
];

/// Folds common Latin diacritics to lowercase ASCII (matching `SPEC_V2.md §2.6`).
pub fn fold_latin_to_ascii(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        for lc in ch.to_lowercase() {
            match lc {
                'á' | 'à' | 'â' | 'ä' | 'ã' | 'å' | 'ā' | 'ă' | 'ą' => out.push('a'),
                'é' | 'è' | 'ê' | 'ë' | 'ē' | 'ĕ' | 'ė' | 'ę' | 'ě' => out.push('e'),
                'í' | 'ì' | 'î' | 'ï' | 'ĩ' | 'ī' | 'ĭ' | 'į' | 'ı' => out.push('i'),
                'ó' | 'ò' | 'ô' | 'ö' | 'õ' | 'ø' | 'ō' | 'ŏ' | 'ő' => out.push('o'),
                'ú' | 'ù' | 'û' | 'ü' | 'ũ' | 'ū' | 'ŭ' | 'ů' | 'ű' | 'ų' => out.push('u'),
                'ñ' | 'ń' | 'ņ' | 'ň' => out.push('n'),
                'ç' | 'ć' | 'ĉ' | 'ċ' | 'č' => out.push('c'),
                'ý' | 'ÿ' | 'ŷ' => out.push('y'),
                'ß' => out.push_str("ss"),
                'æ' => out.push_str("ae"),
                'œ' => out.push_str("oe"),
                'ð' | 'đ' => out.push('d'),
                'ł' => out.push('l'),
                'ś' | 'ŝ' | 'ş' | 'š' => out.push('s'),
                'ź' | 'ż' | 'ž' => out.push('z'),
                'ř' => out.push('r'),
                'ť' => out.push('t'),
                'ğ' => out.push('g'),
                'þ' => out.push_str("th"),
                c => out.push(c),
            }
        }
    }
    out
}

/// Strips possessive `'s` / `’s` before tokenization (`"schindler's" -> "schindler"`, `"90's" -> "90s"`).
fn preprocess_possessives(folded: &str) -> String {
    let chars: Vec<char> = folded.chars().collect();
    let mut out = String::with_capacity(folded.len());
    let mut i = 0usize;
    while i < chars.len() {
        let c = chars[i];
        if (c == '\'' || c == '’') && i > 0 && i + 1 < chars.len() && chars[i + 1] == 's' {
            let after_ok = i + 2 == chars.len() || !chars[i + 2].is_ascii_alphanumeric();
            if after_ok {
                if chars[i - 1].is_ascii_digit() {
                    // "90's" -> "90s"
                    out.push('s');
                    i += 2;
                    continue;
                } else if chars[i - 1].is_ascii_alphabetic() {
                    // "schindler's" -> "schindler"
                    i += 2;
                    continue;
                }
            }
        }
        out.push(c);
        i += 1;
    }
    out
}

/// Normalizes a title or query for exact/prefix/fuzzy matching:
/// folds Latin diacritics, treats hyphens/punctuation as word separators,
/// preserves apostrophe contractions cleanly (`"don't" -> "dont"`), collapses spaces.
pub fn norm_title_v2(s: &str) -> String {
    let folded = fold_latin_to_ascii(s);
    let mut out = String::with_capacity(folded.len());
    let mut prev_space = true;
    for ch in folded.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch);
            prev_space = false;
        } else if ch == '\'' || ch == '’' {
            // Keep contractions/possessives glued ("schindler's" -> "schindlers", "don't" -> "dont")
            // without splitting into an isolated "s" token.
            continue;
        } else if !prev_space {
            out.push(' ');
            prev_space = true;
        }
    }
    if out.ends_with(' ') {
        out.pop();
    }
    out
}

/// Python-parity title/entity normalizer matching `scripts/smart-search/common_v2.py::norm_title_v2`:
/// strips possessive `'s`/`’s` and treats remaining apostrophes/punctuation as word separators
/// (`"Schindler's List" -> "schindler list"`, `"Palme d'Or" -> "palme d or"`).
pub fn norm_title_py(s: &str) -> String {
    let stripped = preprocess_possessives(&fold_latin_to_ascii(s));
    let mut out = String::with_capacity(stripped.len());
    let mut prev_space = true;
    for ch in stripped.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch);
            prev_space = false;
        } else if !prev_space {
            out.push(' ');
            prev_space = true;
        }
    }
    if out.ends_with(' ') {
        out.pop();
    }
    out
}

/// Strips a leading English article (`"the "`, `"a "`, `"an "`) from an already-normalized title
/// when the remaining body has at least 2 characters.
pub fn strip_leading_article(norm: &str) -> Option<&str> {
    for prefix in ["the ", "an ", "a "] {
        if let Some(rest) = norm.strip_prefix(prefix) {
            if rest.len() >= 2 {
                return Some(rest);
            }
        }
    }
    None
}

/// Canonicalizes common title punctuation/abbreviation/numeral variants (`&` -> `and`, `pt` -> `part`,
/// `vol` -> `volume`, trailing number words & Roman numerals `two`/`ii` -> `2`, `three`/`iii` -> `3`, etc.)
/// so queries like `"dune part 2"`, `"dune pt ii"`, `"fast and furious"`, or `"kill bill vol 1"` match
/// `"Dune: Part Two"`, `"Fast & Furious"`, and `"Kill Bill: Volume 1"`.
pub fn canonical_title_variant(raw: &str) -> String {
    let amp_expanded = if raw.contains('&') { raw.replace('&', " and ") } else { raw.to_string() };
    let norm = norm_title_v2(&amp_expanded);
    let toks: Vec<&str> = norm.split_whitespace().collect();
    if toks.len() < 2 {
        return norm;
    }
    let mut out = String::with_capacity(norm.len() + 4);
    for (idx, &tok) in toks.iter().enumerate() {
        if idx > 0 {
            out.push(' ');
        }
        let prev = if idx > 0 { toks[idx - 1] } else { "" };
        let mapped = match tok {
            "pt" => "part",
            "vol" => "volume",
            "one" | "i"
                if matches!(prev, "part" | "pt" | "volume" | "vol" | "chapter" | "episode" | "book" | "season") =>
            {
                "1"
            }
            "two" | "ii" if idx > 0 => "2",
            "three" | "iii" if idx > 0 => "3",
            "four" | "iv" if idx > 0 => "4",
            "five" | "v" if idx > 0 && !matches!(prev, "the" | "a" | "an" | "of") => "5",
            "six" | "vi" if idx > 0 => "6",
            "seven" | "vii" if idx > 0 => "7",
            "eight" | "viii" if idx > 0 => "8",
            "nine" | "ix" if idx > 0 => "9",
            "ten" if matches!(prev, "part" | "pt" | "volume" | "vol" | "chapter" | "episode" | "book" | "season") => {
                "10"
            }
            other => other,
        };
        out.push_str(mapped);
    }
    out
}

/// Drops `" part "` immediately preceding a trailing digit (`"dune part 2" -> "dune 2"`) so users
/// typing `"dune 2"` resolve directly to `"Dune: Part Two"` when no literal `"Dune 2"` exists.
pub fn elide_part_before_number(canon: &str) -> Option<String> {
    let toks: Vec<&str> = canon.split_whitespace().collect();
    if toks.len() < 3 {
        return None;
    }
    let n = toks.len();
    if toks[n - 2] == "part" && toks[n - 1].bytes().all(|b| b.is_ascii_digit()) {
        let mut out = String::with_capacity(canon.len());
        for (i, &t) in toks.iter().enumerate() {
            if i == n - 2 {
                continue;
            }
            if !out.is_empty() {
                out.push(' ');
            }
            out.push_str(t);
        }
        return Some(out);
    }
    None
}

/// Checks whether `title` starts with `prefix` at a clean word boundary (`title == prefix` or
/// followed by `' '`).
#[inline]
pub fn starts_with_word_boundary(title: &str, prefix: &str) -> bool {
    if !title.starts_with(prefix) {
        return false;
    }
    title.len() == prefix.len() || title.as_bytes()[prefix.len()] == b' '
}

/// Checks whether `title` contains `phrase` bounded by start/end-of-string or spaces on both sides
/// (e.g. `"frank herberts dune"` contains `"dune"`, whereas `"the woman in the dunes"` does NOT).
pub fn contains_whole_phrase(title: &str, phrase: &str) -> bool {
    if phrase.is_empty() || phrase.len() > title.len() {
        return false;
    }
    let bytes = title.as_bytes();
    let plen = phrase.len();
    let mut start = 0usize;
    while let Some(rel) = title[start..].find(phrase) {
        let pos = start + rel;
        let left_ok = pos == 0 || bytes[pos - 1] == b' ';
        let right_ok = pos + plen == bytes.len() || bytes[pos + plen] == b' ';
        if left_ok && right_ok {
            return true;
        }
        // Advance by a full UTF-8 char width so multi-byte inputs never slice mid-codepoint.
        let step = title[pos..].chars().next().map_or(1, char::len_utf8);
        start = pos + step;
    }
    false
}

/// Strips spaces from a normalized title (`"spider man" -> "spiderman"`) for alias lookup.
pub fn compact_title(norm: &str) -> String {
    norm.bytes().filter(|&b| b != b' ').map(|b| b as char).collect()
}

/// Extracts raw lowercased `[a-z0-9]+` tokens after diacritic folding & possessive stripping.
pub fn raw_alnum_tokens(text: &str) -> Vec<String> {
    let folded = preprocess_possessives(&fold_latin_to_ascii(text));
    let mut out = Vec::new();
    let mut cur = String::new();
    for ch in folded.chars() {
        if ch.is_ascii_alphanumeric() {
            cur.push(ch);
        } else if !cur.is_empty() {
            out.push(std::mem::take(&mut cur));
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// Safe v2 stemmer matching `SPEC_V2.md §2.6` verbatim.
pub fn stem_v2(t: &str) -> String {
    match t {
        "series" | "species" | "anime" | "movie" => return t.to_string(),
        "movies" => return "movie".to_string(),
        "stories" => return "story".to_string(),
        "zombies" => return "zombie".to_string(),
        "comedies" => return "comedy".to_string(),
        "tragedies" => return "tragedy".to_string(),
        "mysteries" => return "mystery".to_string(),
        "fantasies" => return "fantasy".to_string(),
        "documentaries" => return "documentary".to_string(),
        "biographies" => return "biography".to_string(),
        _ => {}
    }
    let mut s = t.to_string();
    if s.len() > 5 && s.ends_with("ies") {
        s.truncate(s.len() - 3);
        s.push('y');
    } else if s.len() > 5 && s.ends_with("ing") && !ING_PROTECTED.contains(&s.as_str()) {
        s.truncate(s.len() - 3);
    } else if s.len() > 4 && s.ends_with('s') && !s.ends_with("ss") && !s.ends_with("us") && !s.ends_with("is") {
        s.truncate(s.len() - 1);
    }
    s
}

/// Exact v1 stopword set matching `polar-search-v1.bin` postings construction.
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

/// Stemmer matching `polar-search-v1.bin` BM25 postings keys verbatim.
pub fn bm25_stem_v1(tok: &str) -> String {
    let mut t = tok.to_ascii_lowercase();
    if t.len() > 5 && t.ends_with("ies") {
        t.truncate(t.len() - 3);
        t.push('y');
    } else if t.len() > 5 && t.ends_with("ing") {
        t.truncate(t.len() - 3);
    } else if t.len() > 4 && t.ends_with('s') && !t.ends_with("ss") {
        t.truncate(t.len() - 1);
    }
    t
}

/// Tokenizes text for `polar-search-v1.bin` BM25 postings lookup.
pub fn bm25_tokenize_v1(text: &str) -> Vec<String> {
    let folded = fold_latin_to_ascii(text);
    let mut out = Vec::new();
    let mut cur = String::new();
    let push = |out: &mut Vec<String>, t: String| {
        if t.len() <= 1 || STOPWORDS_V1.contains(&t.as_str()) {
            return;
        }
        out.push(bm25_stem_v1(&t));
    };
    for ch in folded.chars() {
        if ch.is_ascii_alphanumeric() {
            cur.push(ch);
        } else if !cur.is_empty() {
            push(&mut out, std::mem::take(&mut cur));
        }
    }
    if !cur.is_empty() {
        push(&mut out, cur);
    }
    out
}

/// Tokenizes text for BM25F v2 (`SPEC_V2.md §2.6`), joining canonical bigrams/trigrams
/// from `phrase_lexicon` alongside stemmed unigrams.
pub fn bm25_tokenize_v2(text: &str, phrase_lexicon: &HashMap<String, String>) -> Vec<String> {
    let raw = raw_alnum_tokens(text);
    let mut out = Vec::with_capacity(raw.len() + 4);

    if !phrase_lexicon.is_empty() && raw.len() >= 2 {
        let mut buf = String::new();
        for i in 0..raw.len() {
            if i + 3 <= raw.len() {
                buf.clear();
                buf.push_str(&raw[i]);
                buf.push(' ');
                buf.push_str(&raw[i + 1]);
                buf.push(' ');
                buf.push_str(&raw[i + 2]);
                if let Some(canon) = phrase_lexicon.get(&buf) {
                    out.push(canon.clone());
                }
            }
            if i + 2 <= raw.len() {
                buf.clear();
                buf.push_str(&raw[i]);
                buf.push(' ');
                buf.push_str(&raw[i + 1]);
                if let Some(canon) = phrase_lexicon.get(&buf) {
                    out.push(canon.clone());
                }
            }
        }
    }

    for tok in raw {
        if tok.len() <= 1 || STOPWORDS_V2.contains(&tok.as_str()) {
            continue;
        }
        out.push(stem_v2(&tok));
    }
    out
}

pub fn ascii_letter_mask(s: &str) -> u32 {
    let mut mask = 0u32;
    for b in s.bytes() {
        if b.is_ascii_lowercase() {
            mask |= 1u32 << (b - b'a');
        }
    }
    mask
}

/// Zero-heap-allocation Optimal String Alignment (Damerau-Levenshtein) distance with early exit.
/// Inputs longer than 64 bytes return `max_dist + 1`.
pub fn damerau_levenshtein(a: &[u8], b: &[u8], max_dist: usize) -> usize {
    let la = a.len();
    let lb = b.len();
    if la.abs_diff(lb) > max_dist || la > 64 || lb > 64 {
        return max_dist + 1;
    }
    let mut prev2 = [0u8; 65];
    let mut prev1 = [0u8; 65];
    let mut curr = [0u8; 65];
    for (j, slot) in prev1.iter_mut().enumerate().take(lb + 1) {
        *slot = j as u8;
    }
    let max_u8 = max_dist as u8;
    for i in 1..=la {
        curr[0] = i as u8;
        let mut row_min = curr[0];
        for j in 1..=lb {
            let cost = u8::from(a[i - 1] != b[j - 1]);
            let mut val = (prev1[j] + 1).min(curr[j - 1] + 1).min(prev1[j - 1] + cost);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                val = val.min(prev2[j - 2] + 1);
            }
            curr[j] = val;
            if val < row_min {
                row_min = val;
            }
        }
        if row_min > max_u8 {
            return max_dist + 1;
        }
        prev2[..=lb].copy_from_slice(&prev1[..=lb]);
        prev1[..=lb].copy_from_slice(&curr[..=lb]);
    }
    prev1[lb] as usize
}

// ---------------------------------------------------------------------------
// WordPiece Tokenizer (compact binary vocab for PSRC v2)
// ---------------------------------------------------------------------------

/// Fast 64-bit FNV-1a hash for zero-allocation string-pool hash maps.
#[inline]
pub fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for &b in bytes {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

pub struct WordPiece {
    vocab_pool: Vec<u8>,
    vocab_offsets: Vec<u32>,
    vocab_hash: HashMap<u64, u32>,
    pub unk_id: u32,
    pub cls_id: u32,
    pub sep_id: u32,
    prefix: String,
    fold_diacritics: bool,
}

#[derive(Deserialize)]
struct RawTokenizerJson {
    model: RawWordPieceModelJson,
}

#[derive(Deserialize)]
struct RawWordPieceModelJson {
    vocab: HashMap<String, u32>,
    #[serde(default)]
    unk_token: Option<String>,
    #[serde(default)]
    continuing_subword_prefix: Option<String>,
}

impl WordPiece {
    /// Parses a HuggingFace `tokenizer.json` WordPiece vocabulary (used by `PSRC v1`)
    /// into the same compact zero-String pool layout used by `PSRC v2`.
    pub fn from_json_str(s: &str) -> Result<Self, String> {
        let raw: RawTokenizerJson = serde_json::from_str(s).map_err(|e| format!("tokenizer json: {e}"))?;
        let unk_id = raw.model.unk_token.as_deref().and_then(|u| raw.model.vocab.get(u).copied()).unwrap_or(u32::MAX);
        let cls_id = raw.model.vocab.get("[CLS]").copied().unwrap_or(u32::MAX);
        let sep_id = raw.model.vocab.get("[SEP]").copied().unwrap_or(u32::MAX);
        let prefix = raw.model.continuing_subword_prefix.unwrap_or_else(|| "##".to_string());

        const MAX_WORDPIECE_VOCAB_LEN: usize = 500_000;
        let max_id = if raw.model.vocab.is_empty() {
            0
        } else {
            let max_raw = raw.model.vocab.values().copied().max().unwrap_or(0) as usize;
            let len = max_raw.checked_add(1).ok_or("tokenizer vocab id overflow")?;
            if len > MAX_WORDPIECE_VOCAB_LEN {
                return Err(format!("tokenizer vocab id out of bounds ({len} > {MAX_WORDPIECE_VOCAB_LEN})"));
            }
            len
        };
        let mut ordered: Vec<Option<String>> = vec![None; max_id];
        for (tok, id) in raw.model.vocab {
            if let Some(slot) = ordered.get_mut(id as usize) {
                *slot = Some(tok);
            }
        }
        let mut vocab_pool = Vec::with_capacity(max_id.saturating_mul(8).min(8 << 20));
        let mut vocab_offsets = Vec::with_capacity(max_id + 1);
        let mut vocab_hash = HashMap::with_capacity(max_id);
        vocab_offsets.push(0u32);
        for (id, entry) in ordered.into_iter().enumerate() {
            if let Some(tok) = entry {
                let bytes = tok.as_bytes();
                vocab_hash.insert(fnv1a_64(bytes), id as u32);
                vocab_pool.extend_from_slice(bytes);
            }
            vocab_offsets.push(vocab_pool.len() as u32);
        }
        Ok(Self { vocab_pool, vocab_offsets, vocab_hash, unk_id, cls_id, sep_id, prefix, fold_diacritics: true })
    }

    pub fn from_binary_pool(
        pool: &[u8],
        offsets: &[u32],
        unk_id: u32,
        cls_id: u32,
        sep_id: u32,
    ) -> Result<Self, String> {
        const MAX_WORDPIECE_VOCAB_LEN: usize = 1_000_000;
        if offsets.is_empty() {
            return Err("corrupt vocab_offsets: empty".into());
        }
        let v = offsets.len() - 1;
        if v > MAX_WORDPIECE_VOCAB_LEN {
            return Err(format!("corrupt vocab_offsets: {v} exceeds limit"));
        }
        let mut vocab_hash = HashMap::with_capacity(v);
        for id in 0..v {
            let s = offsets[id] as usize;
            let e = offsets[id + 1] as usize;
            if e > pool.len() || s > e {
                return Err("corrupt vocab_offsets".into());
            }
            vocab_hash.insert(fnv1a_64(&pool[s..e]), id as u32);
        }
        Ok(Self {
            vocab_pool: pool.to_vec(),
            vocab_offsets: offsets.to_vec(),
            vocab_hash,
            unk_id,
            cls_id,
            sep_id,
            prefix: "##".to_string(),
            fold_diacritics: true,
        })
    }

    #[inline]
    fn lookup(&self, token: &str) -> Option<u32> {
        let id = *self.vocab_hash.get(&fnv1a_64(token.as_bytes()))?;
        let s = self.vocab_offsets[id as usize] as usize;
        let e = self.vocab_offsets[id as usize + 1] as usize;
        if &self.vocab_pool[s..e] == token.as_bytes() {
            Some(id)
        } else {
            None
        }
    }

    pub fn encode(&self, text: &str) -> Vec<u32> {
        let owned;
        let input = if self.fold_diacritics {
            owned = fold_latin_to_ascii(text);
            owned.as_str()
        } else {
            text
        };
        let mut ids = Vec::new();
        for token in bert_pre_tokenize(input) {
            self.encode_word(&token, &mut ids);
        }
        ids
    }

    pub fn encode_word(&self, word: &str, out: &mut Vec<u32>) {
        if word.len() > 200 {
            if self.unk_id != u32::MAX {
                out.push(self.unk_id);
            }
            return;
        }
        if let Some(id) = self.lookup(word) {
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
                if let Some(id) = self.lookup(candidate) {
                    found = Some((id, end_idx));
                    break;
                }
                end_idx -= 1;
            }
            if let Some((id, next_idx)) = found {
                sub_ids.push(id);
                start_idx = next_idx;
            } else {
                if self.unk_id != u32::MAX {
                    out.push(self.unk_id);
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

pub fn bert_pre_tokenize(text: &str) -> Vec<String> {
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
