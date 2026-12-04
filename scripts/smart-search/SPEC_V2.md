# Polarity Smart Search v2 — Authoritative Technical Specification (`PSRC v2`)

**Status:** LOCKED for `feat/smart-search-v2` implementation.  

All multi-byte integers are **little-endian**. All floats are IEEE-754 little-endian (`<f4`).  
Runtime artifact filename: **`polar-search-v2.bin`** (kept separate from `polar-search-v1.bin`).

---

## 1. Compliance & Platform Guardrails

1. **Zero runtime LLM, $0/query, zero ONNX/C++ ML dependencies.** `crates/index` stays 100% pure Rust so it compiles cleanly for Desktop (Windows/macOS/Linux), Android/Android TV (32-bit ARMv7 & 64-bit ARM64), iOS, and Apple TV (`crates/ffi` UniFFI `staticlib` XCFramework).
2. **Offline data sources (`AGENTS.md` / `docs/data-sources.md`):** Wikidata (CC0 via QLever/WDQS), Wikimedia Pageviews (CC0), Fribb/anime-lists, SubQ Savant 1.4 (`subq-savant-1.4`) structured search cards, SubQ Snap 1.2 (`subq-snap-1.2`) calibrated 64-axis tones, and 100% Apache-2.0 open-weights embeddings (`Qwen/Qwen3-Embedding-0.6B` teacher → Apache-2.0 Tier 2A/2B student). **NEVER** use TMDB data, Wikipedia article prose (CC BY-SA), IMDb TSVs (NC), Letterboxd, or TVTropes offline.
3. **Target Budgets (@ 40k titles):**
   - Disk (`polar-search-v2.bin`): **18–26 MB**
   - Steady RAM: **<= 32 MB** (safe on 1–1.5 GB 32-bit Android TV)
   - Cold load: **<= 35 ms** desktop
   - Query latency: **<= 6 ms** desktop, **<= 15 ms** mobile, **<= 35 ms** 32-bit Android TV

---

## 2. Canonical Shared Constants

### 2.1 `CANONICAL_GENRES` (18 bits in `gmask: u32`, bit `1 << i`)
Exact order unchanged from v1:
```
0: Action       6: Drama        12: Mystery
1: Adventure    7: Family       13: Romance
2: Animation    8: Fantasy      14: Sci-Fi
3: Comedy       9: History      15: Thriller
4: Crime       10: Horror       16: War
5: Documentary 11: Music        17: Western
```

### 2.2 `MEDIA_TYPE` (`u8`)
- `0` = `"movie"`
- `1` = `"series"`
- `2` = `"anime"` (note: anime films carry `media_type = 2` AND `META_FLAG_IS_MOVIE = 0x01`, so compound `"anime movie"` and `"anime series"` queries both work!)

### 2.3 `CERT_BUCKET` (`u8`, 3 bits)
- `0` = Unknown / Unrated
- `1` = `G` (G / TV-Y / TV-G)
- `2` = `PG` (PG / TV-Y7 / TV-PG)
- `3` = `PG-13` (PG-13 / TV-14)
- `4` = `R` (R / TV-MA)
- `5` = `NC-17` (NC-17 / Adult)

### 2.4 Exact Ordered 64 `TONE_AXES` (`0..63`)
Indices `0..31` match v1 verbatim; indices `32..63` extend coverage:
```
 0: comforting            16: tearjerker           32: absurdist            48: monsters_creatures
 1: cozy                  17: satirical            33: bittersweet          49: true_story
 2: heartwarming          18: whodunit             34: cerebral             50: melancholic
 3: funny                 19: time_loop            35: eat_the_rich         51: nostalgic
 4: dark                  20: single_location      36: unreliable_narrator  52: campy
 5: bleak                 21: heist                37: slice_of_life        53: gritty_realistic
 6: scary                 22: revenge              38: isekai               54: epic_fantasy
 7: gory                  23: underdog             39: shonen               55: mystery_puzzle
 8: violent               24: political_intrigue   40: seinen               56: enemies_to_lovers
 9: intense_action        25: cyberpunk_steampunk  41: dystopian            57: road_trip
10: slow_burn             26: found_family         42: visually_stunning    58: workplace_drama
11: fast_paced            27: coming_of_age        43: bingeable            59: sports_competition
12: mind_bending          28: christmas_holiday    44: happy_ending         60: crime_syndicate
13: psychological         29: historical_war       45: noir                 61: female_led
14: romantic              30: survival             46: supernatural         62: arthouse_indie
15: family_friendly       31: crowd_pleaser        47: space_opera          63: music_driven
```

### 2.5 Fixed 128-Dim Orthogonal Hadamard Transform (`FWHT_128`)
Used on both document view vectors (at build time) and query vectors (at query time) to eliminate int4 quantization outliers while preserving exact inner products (`dot(FWHT(a), FWHT(b)) == dot(a, b)`):

1. **Rademacher Sign Flip** using exact 128-bit constant:
   - `SIGN_LO: u64 = 0x9E37_79B9_7F4A_7C15` (bits `0..63`)
   - `SIGN_HI: u64 = 0xD1B5_4A32_D192_ED03` (bits `64..127`)
   - For `k in 0..128`: `bit = if k < 64 { (SIGN_LO >> k) & 1 } else { (SIGN_HI >> (k - 64)) & 1 }`; if `bit == 1`, negate `x[k] = -x[k]`.
2. **Iterative Walsh-Hadamard Butterfly (`D = 128`):**
   ```text
   h = 1
   while h < 128:
       for i in range(0, 128, 2 * h):
           for j in range(i, i + h):
               u = x[j]
               v = x[j + h]
               x[j] = u + v
               x[j + h] = u - v
       h *= 2
   inv_sqrt_128 = 1.0 / sqrt(128.0)  # 0.08838834764831845
   for k in 0..128: x[k] *= inv_sqrt_128
   ```

### 2.6 Shared BM25F Tokenizer & Stemmer (MUST match verbatim in Python & Rust)
1. Lowercase ASCII; fold common Latin diacritics to ASCII (`éèêë->e`, `áàâäãå->a`, `íìîï->i`, `óòôöõø->o`, `úùûü->u`, `ñ->n`, `ç->c`, `ýÿ->y`, `ß->ss`, `æ->ae`, `œ->oe`).
2. Split into `[a-z0-9]+` tokens (hyphens/apostrophes/punctuation act as separators, except strip `'s` possessive before splitting so `"schindler's" -> "schindler"`, `"90's" -> "90s"`).
3. Drop tokens with `len <= 1` or in `STOPWORDS_V2`:
   ```
   a, an, the, and, or, but, of, in, on, at, to, for, with, about, by, from, as,
   is, are, was, were, be, been, being, have, has, had, do, does, did,
   it, its, this, that, these, those, i, me, my, you, your, we, our, they, them, their,
   he, him, his, she, her, hers, who, whom, which, what, where, when, while, into, onto,
   than, then, there, here, very, really, just, also, only, some, any, something,
   want, watch, looking, find, give, please, recommend, suggestion, suggestions
   ```
4. **Fixed Safe Stemmer** (replaces v1's broken `"series"->"sery"`, `"movies"->"movy"`):
   - Do NOT stem protected words: `series, movies, movie, species, anime, stories, zombies, comedies, tragedies, mysteries, fantasies, documentaries, biographies` -> map irregular plurals explicitly: `movies->movie, stories->story, zombies->zombie, comedies->comedy, tragedies->tragedy, mysteries->mystery, fantasies->fantasy, documentaries->documentary, biographies->biography` (keep `series`, `species`, `anime` unchanged).
   - Else if `len > 5 && ends_with("ies")`: replace `"ies"` with `"y"`.
   - Else if `len > 5 && ends_with("ing")` and not in `{king, ring, sing, wing, thing, bring, spring, string, swing, living, loving, coming, moving, making, taking, breaking, shining}`: strip `"ing"`.
   - Else if `len > 4 && ends_with("s") && !ends_with("ss") && !ends_with("us") && !ends_with("is")`: strip `"s"`.
5. **Canonical Bigram/Idiom Joining:** Before finalizing tokens, check adjacent raw (un-stopped, lowercased) bigrams/trigrams against the index's stored `phrase_lexicon` (stored in `BM25` section) and emit matched canonical compound tokens (e.g. `eat_the_rich`, `slow_burn`, `time_loop`, `found_family`, `unreliable_narrator`, `studio_ghibli`, `palme_dor`) alongside unigrams.

---

## 3. Binary File Format (`PSRC v2`)

### 3.1 Fixed Header (48 bytes)
| Offset | Type | Field | Value / Description |
|---|---|---|---|
| `0..4` | `[u8; 4]` | `magic` | `b"PSRC"` |
| `4..8` | `u32` | `version` | `2` |
| `8..12` | `u32` | `flags` | bit0: `HAS_GRAPH`, bit1: `HAS_ENTITIES`, bit2: `HAS_WHY_TAGS`, bit3: `FWHT_VECS` |
| `12..16` | `u32` | `n_docs` | Number of titles (`N`) |
| `16..18` | `u16` | `view_dim` | `128` |
| `18..20` | `u16` | `n_views` | `3` (`0=plot`, `1=vibe`, `2=queries`) |
| `20..22` | `u16` | `n_tones` | `64` |
| `22..24` | `u16` | `encoder_kind` | `1` = Tier 2A (Static+Phrase+SIF), `2` = Tier 2B (Distilled Transformer) |
| `24..28` | `u32` | `n_sections` | Number of section directory entries |
| `28..32` | `u32` | `dir_offset` | Byte offset to section directory (`48`) |
| `32..40` | `u64` | `build_unix_secs` | Build timestamp |
| `40..48` | `[u8; 8]` | `reserved` | Zeroes |

### 3.2 Section Directory (`n_sections × 32 bytes`, starting at `dir_offset`)
| Offset | Type | Field | Description |
|---|---|---|---|
| `0..4` | `[u8; 4]` | `tag` | 4CC (`META`, `VECS`, `TONE`, `BM25`, `ENTS`, `GRPH`, `QENC`) |
| `4..8` | `u32` | `codec` | `0` = raw, `1` = zlib |
| `8..16` | `u64` | `offset` | Absolute byte offset in file |
| `16..24` | `u64` | `stored_len` | Stored byte length in file |
| `24..32` | `u64` | `raw_len` | Uncompressed byte length |

### 3.3 Section `META` (`codec = 1` zlib)
Zero-JSON flat binary layout:
1. `n_why_tags: u16` followed by `n_why_tags` length-prefixed UTF-8 strings (`len: u8, bytes[len]`). Tag ID `0xFFFF` = none.
2. `string_pool_len: u32`, `string_pool: [u8; string_pool_len]` (UTF-8 concatenation of all `id`, `title`, and optional `alt_titles` joined by `'\x1f'`).
3. `n_docs` fixed **48-byte records**:
   - `id_off: u32, id_len: u16` (slice into `string_pool`, e.g. `"tt0133093"` or `"anilist:1234"`)
   - `title_off: u32, title_len: u16`
   - `alt_off: u32, alt_len: u16` (`'\x1f'`-separated alt/native/romaji/acronym titles)
   - `tmdb_id: u32` (`0` = None)
   - `anilist_id: u32` (`0` = None)
   - `gmask: u32` (18-bit canonical genre bitmask)
   - `year: u16` (`0` = unknown)
   - `runtime: u16` (minutes; `0` = unknown)
   - `country: [u8; 2]` (ASCII ISO-3166-1 alpha-2, e.g. `b"US"`, `b"JP"`, `b"\0\0"` if unknown)
   - `media_type: u8` (`0=movie, 1=series, 2=anime`)
   - `meta_flags: u8` (bit 0: `IS_MOVIE` for anime films; bit 1: `IS_SERIES` for anime series; bits `2..5`: `cert_bucket` `0..5`)
   - `acclaim_u8: u8` (`0..=255` -> `acclaim = u8 / 255.0`)
   - `notability_u8: u8` (`0..=255` -> `notability = u8 / 255.0`)
   - `why_tags: [u16; 3]` (indices into `why_tags` dictionary, `0xFFFF` = empty)
   - `reserved: [u8; 2]` (zeroes — total record size = **48 bytes exact**: `6+6+6+4+4+4+2+2+2+1+1+1+1+6+2 = 48`).

### 3.4 Section `VECS` (`codec = 0` raw, directly usable in RAM without `f32` expansion!)
- `n_views` (`3`) contiguous view blocks: View `0 = plot`, View `1 = vibe`, View `2 = queries`.
- Each view block stores:
  1. `packed: [u8; n_docs * (view_dim / 2)]` (`n_docs * 64 bytes` for `view_dim = 128`).
     - Each vector is L2-normalized, passed through `FWHT_128`, then symmetric clipped int4 quantized:
       - `rms = sqrt(mean(x^2))`
       - `clip = min(max(|x|), 3.2 * rms)` (if `clip < 1e-9`, `scale = 1.0`, else `scale = clip / 7.0`)
       - `q[k] = clamp(round(x[k] / scale), -7, 7)`
       - `u[k] = (q[k] + 8) as u8` (`1..=15`)
       - `packed[i * 64 + j] = (u[2*j] << 4) | u[2*j + 1]`
  2. `scales: [f32; n_docs]` (`n_docs * 4 bytes`) — stores `scale / post_quant_norm` so dot product against a unit-norm FWHT query `q` directly equals cosine similarity!
     - Specifically at build time: let `x_hat[k] = q[k] * scale`, `n_hat = norm(x_hat)`. Store `eff_scale = if n_hat > 1e-12 { scale / n_hat } else { 0.0 }`.
     - At query time: quantize FWHT query `q` to `q_i8` with `q_scale = max(|q|) / 127.0`; then `cos(q, d) ≈ (q_scale * eff_scale) * sum_k(q_i8[k] * (u[k] - 8))`!

### 3.5 Section `TONE` (`codec = 1` zlib)
- Raw payload: `n_docs * 32 bytes` (`64` axes packed as 4-bit nibbles).
- For doc `i`, axis `a in 0..64`:
  - `byte = tone_bytes[i * 32 + (a >> 1)]`
  - `nib = if (a & 1) == 0 { byte >> 4 } else { byte & 0x0F }`
  - `prob = (nib as f32) / 15.0` (calibrated `[0.0, 1.0]` in 16 levels).
- Rust keeps `tone_bytes` as `Vec<u8>` in RAM (1.28 MB @ 40k titles!).

### 3.6 Section `BM25` (`codec = 1` zlib)
Binary 3-field CSR BM25F + canonical bigram/idiom lexicon:
1. `avgdl: [f32; 3]` (`[avgdl_title, avgdl_entity, avgdl_body]`)
2. `doc_lens: [u16; n_docs * 3]` (interleaved `[title_len, entity_len, body_len]` per doc)
3. **Canonical Phrase Lexicon:** `n_phrases: u32`, followed by `n_phrases` entries of `(phrase_len: u8, phrase_utf8, token_len: u8, canonical_token_utf8)` (e.g. `"eat the rich" -> "eat_the_rich"`).
4. **Term Dictionary & CSR Postings:**
   - `n_terms: u32`
   - `term_pool_len: u32`, `term_pool: [u8; term_pool_len]`
   - `term_offsets: [u32; n_terms + 1]` (byte offsets into `term_pool`)
   - `idf: [f32; n_terms]` (`ln(1 + (N - df + 0.5) / (df + 0.5))`)
   - `posting_byte_offsets: [u32; n_terms + 1]` (byte offsets into `postings_stream`)
   - `postings_stream: [u8; total_bytes]` — for each term `t`, sequential entries until `posting_byte_offsets[t+1]`:
     - `doc_id_delta: uvarint` (LEB128 delta from previous `doc_id`, starting at 0; strictly ascending `doc_id`s)
     - `payload: u8`:
       - bits `5..8`: 3-bit field bitmask (`0x20 = title/alias`, `0x40 = entity`, `0x80 = body/plot/queries/sparse`)
       - bits `0..5`: `w_q: 1..=31` -> effective term weight `w = (w_q as f32) / 4.0` (integer TF `1..7` -> `4..28`; offline SPLADE/Doc2Query++ fractional weights `0.25..7.75` -> `1..31`).
- **BM25F scoring weights in Rust:** `field_boost = (if title { 2.6 } else { 0.0 }) + (if entity { 2.2 } else { 0.0 }) + (if body { 1.0 } else { 0.0 })`, `k1 = 1.2`, `b = 0.65`.

### 3.7 Section `ENTS` (`codec = 1` zlib)
Compact Entity CSR table (actors, directors/creators, studios/networks, franchises/collections, prestigious awards):
1. `n_entities: u32`
2. `name_pool_len: u32`, `name_pool: [u8; name_pool_len]` (normalized lowercase ASCII entity names, e.g. `"christopher nolan"`, `"a24"`, `"studio ghibli"`, `"palme dor"`)
3. `name_offsets: [u32; n_entities + 1]`
4. `entity_kinds: [u8; n_entities]` (`0=cast, 1=director_creator, 2=studio_network, 3=franchise, 4=award`)
5. `doc_byte_offsets: [u32; n_entities + 1]`
6. `doc_stream: [u8; total_bytes]` — LEB128 delta-varint ascending `doc_id`s per entity.

### 3.8 Section `GRPH` (`codec = 1` zlib)
Precomputed Top-K Offline Teacher kNN + Franchise Graph:
1. `id_width: u8` (`2` if `n_docs <= 65535`, else `4`)
2. `max_k: u8` (`20`)
3. `row_offsets: [u32; n_docs + 1]` (edge count offsets)
4. `neighbor_ids`: `total_edges × id_width` bytes (`u16` or `u32`)
5. `edge_meta: [u8; total_edges]`: bits `0..7` = `sim_u7` (`sim = (b & 0x7F) as f32 / 127.0`), bit `7` (`0x80`) = `same_franchise`.

### 3.9 Section `QENC` (`codec = 1` zlib)
Header prefix (`16 bytes`):
- `encoder_kind: u16` (`1` = Tier 2A, `2` = Tier 2B)
- `out_dim: u16` (`128`)
- `vocab_size: u32` (`V`)
- `reserved: [u8; 8]`

Followed by compact **WordPiece Vocab Table** (shared by both Tier 2A & Tier 2B):
- `unk_id: u32`, `cls_id: u32`, `sep_id: u32`
- `vocab_pool_len: u32`, `vocab_pool: [u8; vocab_pool_len]`
- `vocab_offsets: [u32; V + 1]` (UTF-8 token strings, `##` prefix for continuation subwords)

#### Branch A: `encoder_kind == 1` (Tier 2A: Domain-Distilled Static + Phrase + SIF)
- `n_phrases: u32` (extra phrase IDs `V .. V + n_phrases`, stored as `phrase_pool_len: u32, phrase_pool, phrase_offsets: [u32; n_phrases + 1]`)
- `n_total = V + n_phrases`
- `emb_bits: u8` (`4` or `8`), `pad: [u8; 3]`
- `sif_weights: [f32; n_total]` (IDF/SIF pooling weight per token/phrase)
- `weights`: `[n_total × out_dim]` (`int4` packed nibbles + `8` offset if `emb_bits==4`, or `i8` if `emb_bits==8`)
- `scales: [f32; n_total]`
- **Exact Forward Pass (Tier 2A):**
  1. Match longest non-overlapping phrases from `phrase_table` on normalized query, WordPiece-tokenize remaining spans -> token IDs `T`.
  2. `acc = sum_{id in T} sif_weights[id] * dequant_row(weights, scales, id)`
  3. L2-normalize `acc` -> apply `FWHT_128`!

#### Branch B: `encoder_kind == 2` (Tier 2B: Pure-Rust Distilled Query Transformer)
Fixed hyperparameters header (`16 bytes`):
- `n_layers: u16` (`3`)
- `hidden: u16` (`256`)
- `ffn_dim: u16` (`1024`)
- `n_heads: u16` (`4`, `head_dim = hidden / n_heads = 64`)
- `max_seq: u16` (`32`)
- `emb_bits: u8` (`8` recommended; `4` also supported)
- `use_cls_sep: u8` (`1` = wrap `[CLS] + tokens[..min(len, max_seq-2)] + [SEP]`)
- `ln_eps: f32` (`1e-5`)

**Exact Tensor Stream Order (all matrices row-major `[out_features, in_features]`):**
Every `INT8_LINEAR(out, in)` is stored as:
- `w_i8: [i8; out * in]` (per-output-row symmetric quantization: `scale[r] = max(|W[r,:]|) / 127.0`, `w_i8[r,c] = clamp(round(W[r,c] / scale[r]), -127, 127)`)
- `w_scale: [f32; out]`
- `bias: [f32; out]`

Stream:
1. `tok_emb`: `[V, H]` (`i8` if `emb_bits==8`, packed `u4 (+8)` if `emb_bits==4`) + `tok_scale: [f32; V]`
2. `pos_emb: [f32; max_seq * H]`
3. `emb_ln_w: [f32; H]`, `emb_ln_b: [f32; H]`
4. For each layer `l in 0..n_layers`:
   - `ln1_w: [f32; H]`, `ln1_b: [f32; H]`
   - `wq: INT8_LINEAR(H, H)`
   - `wk: INT8_LINEAR(H, H)`
   - `wv: INT8_LINEAR(H, H)`
   - `wo: INT8_LINEAR(H, H)`
   - `ln2_w: [f32; H]`, `ln2_b: [f32; H]`
   - `w1: INT8_LINEAR(FFN, H)`
   - `w2: INT8_LINEAR(H, FFN)`
5. `final_ln_w: [f32; H]`, `final_ln_b: [f32; H]`
6. `proj_w: [f32; out_dim * H]`, `proj_b: [f32; out_dim]` (`f32`, only 128 KB!)

**Exact Forward Pass (Tier 2B — Pre-LN, MUST match Python & Rust to `< 1e-3` cosine):**
1. Tokenize lowercased/diacritic-folded query via WordPiece -> `ids` of length `S <= max_seq` (with `[CLS]`/`[SEP]` if `use_cls_sep == 1`).
2. `x[t] = LayerNorm(dequant(tok_emb[ids[t]]) + pos_emb[t], emb_ln_w, emb_ln_b, ln_eps)` for `t in 0..S`.
3. For each layer `l in 0..n_layers`:
   - `h1[t] = LayerNorm(x[t], ln1_w, ln1_b, ln_eps)`
   - `Q = linear_i8(h1, wq)`, `K = linear_i8(h1, wk)`, `V = linear_i8(h1, wv)`
   - Bidirectional Multi-Head Attention (`head_dim = H / n_heads`, `scale = 1.0 / sqrt(head_dim)`):
     - `scores[h][i][j] = dot(Q[i, h*D..(h+1)*D], K[j, h*D..(h+1)*D]) * scale`
     - `probs = softmax(scores[h][i][0..S])`
     - `ctx[i, h*D..(h+1)*D] = sum_j probs[j] * V[j, h*D..(h+1)*D]`
   - `x[t] = x[t] + linear_i8(ctx[t], wo)`
   - `h2[t] = LayerNorm(x[t], ln2_w, ln2_b, ln_eps)`
   - `ff1 = gelu_tanh(linear_i8(h2[t], w1))` where `gelu_tanh(u) = 0.5 * u * (1.0 + tanh(0.7978845608 * (u + 0.044715 * u^3)))`
   - `x[t] = x[t] + linear_i8(ff1, w2)`
4. `x[t] = LayerNorm(x[t], final_ln_w, final_ln_b, ln_eps)`
5. Mean-pool across `0..S`: `pooled = (1.0 / S) * sum_{t=0..S-1} x[t]`
6. `out = proj_w * pooled + proj_b` (`out_dim = 128`)
7. L2-normalize `out` -> apply `FWHT_128`!

---

## 4. Rust / Tauri IPC / UniFFI Authoritative Contracts

### 4.1 `crates/index` Public Types (`serde(rename_all = "camelCase")`)

```rust
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SmartPivot {
    pub anchor_id: String,
    pub anchor_title: Option<String>,
    pub modifier: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SmartSearchRequest {
    pub query: String,
    #[serde(default = "default_limit")]
    pub limit: usize,                       // default 36, clamp 1..=60
    #[serde(default)]
    pub exclude_signals: Vec<String>,       // signal IDs dismissed by user ("era:1990s", "runtime:90")
    #[serde(default = "default_true")]
    pub allow_anime: bool,
    /// Optional parental certification ceiling (1=G..5=NC-17; None = no limit).
    pub cert_max: Option<u8>,
    /// When true and cert_max is Some, drop cert_bucket == 0 (unknown).
    #[serde(default)]
    pub hide_unrated: bool,
    /// Optional explicit "Like X, but ..." pivot launched from CardMenu / TitleView.
    pub pivot: Option<SmartPivot>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum SmartIntent {
    ExactTitle { anchor_id: String, anchor_title: String },
    FuzzyTitle { anchor_id: String, corrected_title: String },
    Person { name: String },
    PivotLike { anchor_id: String, anchor_title: String },
    FilterBrowse,
    SemanticVibe,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SmartSignal {
    /// Stable deterministic ID used for dismissal (e.g. "era:1990s", "exclude:scary",
    /// "runtime:100", "media:movie", "country:KR", "tone:slow_burn", "entity:a24", "pivot:tt1375666").
    pub id: String,
    /// "tone" | "exclude" | "era" | "country" | "quality" | "media" | "runtime" | "genre" | "entity" | "pivot"
    pub kind: String,
    pub label: String,
    pub removable: bool,
    pub hard_filter: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SmartRelaxation {
    pub drop_signal_id: String,
    pub label: String,        // e.g. "Drop Under 90m (14 matches)"
    pub hit_count: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SmartHit {
    pub id: String,
    pub tmdb_id: Option<u64>,
    pub anilist_id: Option<u32>,
    pub title: String,
    /// "movie" | "series" | "anime"
    pub media_type: String,
    pub is_movie: bool,       // true for movies AND anime films
    pub year: u16,
    pub runtime: u16,
    pub country: String,
    pub genres: Vec<String>,
    pub acclaim: f32,         // 0.0..1.0
    pub notability: f32,      // 0.0..1.0
    pub cert_bucket: u8,      // 0..=5
    pub score: f32,
    pub exact_title: bool,
    /// 1-3 short reasons why this matched (e.g. ["Slow burn", "Korean", "Revenge"]).
    pub match_reasons: Vec<String>,
    /// Up to 3 human micro-tags from META why_tags dict (e.g. ["Dream heist", "Mind-bending"]).
    pub why_tags: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SmartSearchOutput {
    pub query: String,                // echoed verbatim for race-free frontend merge
    pub intent: SmartIntent,
    pub confidence: f32,              // 0.0..1.0
    pub should_fetch_live_text: bool, // false for high-conf SemanticVibe/FilterBrowse/PivotLike/FuzzyTitle
    /// Legacy string alias ("exact" | "fuzzy" | "semantic") for smooth migration.
    pub mode: String,
    pub corrected_title: Option<String>,
    pub signals: Vec<SmartSignal>,
    pub relaxations: Vec<SmartRelaxation>,
    /// Optional 1-click disambiguation (e.g. literal title vs semantic query).
    pub disambiguation_query: Option<String>,
    pub disambiguation_label: Option<String>,
    pub hits: Vec<SmartHit>,
    /// For ExactTitle/FuzzyTitle mode: top-12 neighbors kept separate so Phase B never erases them.
    pub neighbors: Vec<SmartHit>,
    pub elapsed_ms: f32,
}
```

### 4.2 Tauri IPC Commands (`src-tauri/src/commands.rs`)
1. **`smart_search_v2(req: SmartSearchRequest) -> Result<SmartSearchResponseV2>`**:
   - Returns all fields of `SmartSearchOutput`, with each hit wrapped as `SmartSearchItemV2 { preview: MetaPreview, hit: SmartHit }` (where `preview` populates `certification` from `cert_bucket` when `>0`, `release_info` from `year`, `genres`, and Metahub fallback poster).
   - Keep legacy `smart_search(query, limit)` delegating to `smart_search_v2` for backward compat.
2. **`hydrate_smart_hits(items: Vec<HydrateRequestItem>) -> Result<Vec<HydratedMeta>>`**:
   - Input `HydrateRequestItem { id: String, media_type: String, tmdb_id: Option<u64>, anilist_id: Option<u32> }` (capped at 24 items).
   - Fetches TMDB details/images (when TMDB key configured, using existing day-long cache in `crates/index/src/tmdb.rs`) or AniList/Cinemeta poster+rating+certification in bounded parallel (`buffer_unordered(8)`), returning `Vec<HydratedMeta { id, poster, background, logo, imdb_rating, certification, runtime, description }>`.
   - Frontend applies updates **strictly in-place by `id` without reordering a single card**.
3. **Clean `commands.rs::search` & `commands.rs::anime_browse`:**
   - Remove redundant `state.smart_search.search()` calls inside `commands.rs::search` and `commands.rs::anime_browse` (stop appending `format!("{q} anime")` to non-anime queries!).

### 4.3 UniFFI (`crates/ffi/src/{model.rs, client.rs}`)
Expose `#[derive(uniffi::Record)]` mirrors:
- `SmartPivotInput`, `SmartSearchRequestFfi`, `SmartSignalFfi`, `SmartRelaxationFfi`, `SmartHitFfi` (containing `card: Card` + `media_type`, `year`, `runtime`, `country`, `acclaim`, `cert_bucket`, `score`, `exact_title`, `match_reasons`, `why_tags`), `SmartSearchOutputFfi` (with `intent_kind: String`, `anchor_id: Option<String>`, `anchor_title: Option<String>`, `corrected_title: Option<String>`, `confidence: f32`, `should_fetch_live_text: bool`, `signals`, `relaxations`, `hits`, `neighbors`, `elapsed_ms`).
- Methods on `PolarClient`: `pub async fn smart_search_v2(&self, req: SmartSearchRequestFfi) -> SmartSearchOutputFfi` and `pub async fn hydrate_smart_hits(&self, ids: Vec<HydrateItemFfi>) -> Vec<Card>`.

---

## 5. `polar-index` Evaluation CLI Contract

Add a binary or subcommand (usable WITHOUT `--features server`, e.g. `crates/index/src/bin/polar-search-eval.rs` so `cargo run --release -p polar-index --bin polar-search-eval -- ...` compiles fast with zero axum deps!):

```bash
cargo run --release -p polar-index --bin polar-search-eval -- \
  --index path/to/polar-search-v2.bin \
  --queries scripts/smart-search/eval_queries.jsonl \
  --top-k 20 \
  --out eval_results.jsonl
```
- Also supports `--v1` (or auto-detects `version == 1` vs `version == 2` from the `PSRC` header!) so the **exact same Rust CLI** benchmarks both `polar-search-v1.bin` and `polar-search-v2.bin` apples-to-apples!
- Also supports `--dump-query-vecs <queries.txt> --out <vecs.json>` to verify **Python vs Rust Tier 2B cosine parity `< 1e-3`** on the exact compiled Rust binary!
- **Input (`eval_queries.jsonl`):** One JSON object per line with at least `{"qid": "...", "query": "...", "archetype": "..."}`.
- **Output (`eval_results.jsonl`):**
  - First line (summary header): `{"_meta": true, "version": 2, "encoder_kind": 2, "n_docs": 40000, "load_ms": 18.4, "rss_mb": 26.2, "index_bytes": 21500000}`
  - Subsequent lines (one per query):
    ```json
    {
      "qid": "q001",
      "query": "like inception but funnier",
      "intent": "pivotLike",
      "mode": "semantic",
      "corrected_title": null,
      "signals": ["pivot:tt1375666", "tone:funny"],
      "elapsed_ms": 3.12,
      "hits": [
        {"id": "tt6710474", "title": "Everything Everywhere All at Once", "media_type": "movie", "year": 2022, "score": 0.912, "exact_title": false, "tones": {"scary": 0.07, "funny": 0.80}}
      ]
    }
    ```
  - Including `tones` for each returned hit (for any axes referenced by the query's `forbidden_tones` or all non-zero tones) lets `eval_search.py` compute **Negation Violation Rate** directly and objectively!
