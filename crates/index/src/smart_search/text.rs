//! Text normalization, diacritic folding, shared BM25F v2 tokenizer/stemmer,
//! WordPiece tokenizer, and stack-allocated Damerau-Levenshtein.

use std::collections::HashMap;

use serde::Deserialize;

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
// WordPiece Tokenizer (shared by v1 JSON vocab and v2 compact binary vocab)
// ---------------------------------------------------------------------------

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
    vocab_json: Option<HashMap<String, u32>>,
    vocab_pool: Vec<u8>,
    vocab_offsets: Vec<u32>,
    vocab_hash: HashMap<u64, u32>,
    pub unk_id: u32,
    pub cls_id: u32,
    pub sep_id: u32,
    prefix: String,
    fold_diacritics: bool,
}

impl WordPiece {
    pub fn from_json_str(s: &str) -> Result<Self, String> {
        let raw: RawTokenizer = serde_json::from_str(s).map_err(|e| format!("tokenizer json: {e}"))?;
        let unk_id = raw.model.unk_token.as_deref().and_then(|u| raw.model.vocab.get(u).copied()).unwrap_or(100);
        let cls_id = raw.model.vocab.get("[CLS]").copied().unwrap_or(101);
        let sep_id = raw.model.vocab.get("[SEP]").copied().unwrap_or(102);
        let prefix = raw.model.continuing_subword_prefix.unwrap_or_else(|| "##".to_string());
        Ok(Self {
            vocab_json: Some(raw.model.vocab),
            vocab_pool: Vec::new(),
            vocab_offsets: Vec::new(),
            vocab_hash: HashMap::new(),
            unk_id,
            cls_id,
            sep_id,
            prefix,
            fold_diacritics: false,
        })
    }

    pub fn from_binary_pool(
        pool: &[u8],
        offsets: &[u32],
        unk_id: u32,
        cls_id: u32,
        sep_id: u32,
    ) -> Result<Self, String> {
        let v = offsets.len().saturating_sub(1);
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
            vocab_json: None,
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
        if let Some(map) = &self.vocab_json {
            return map.get(token).copied();
        }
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
            out.push(self.unk_id);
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
                out.push(self.unk_id);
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
