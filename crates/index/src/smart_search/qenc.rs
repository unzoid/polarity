//! Pure-Rust Query Encoders for `PSRC v2` Section `QENC` (`SPEC_V2.md §3.9`):
//! - `encoder_kind == 1`: Tier 2A (Domain-Distilled Static + Phrase + SIF)
//! - `encoder_kind == 2`: Tier 2B (Pre-LN `L=3, H=256, FFN=1024, Heads=4` int8 Distilled Transformer)
//!
//! Zero external ML crates; identical output across Desktop, Mobile, 32-bit Android TV, and Apple TV.

use std::collections::HashMap;

use super::simd::{
    dot_f32, fwht_128, gelu_tanh, l2_normalize, layer_norm, matvec_f32_i8, matvec_i8_i8, quantize_i8_slice,
};
use super::text::{fold_latin_to_ascii, WordPiece};

pub struct BinReader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> BinReader<'a> {
    pub fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }

    pub fn remaining(&self) -> usize {
        self.data.len().saturating_sub(self.pos)
    }

    pub fn read_bytes(&mut self, n: usize) -> Result<&'a [u8], String> {
        let end = self.pos.checked_add(n).ok_or_else(|| format!("length overflow: need {n} bytes"))?;
        if end > self.data.len() {
            return Err(format!("unexpected EOF: need {n} bytes, have {}", self.remaining()));
        }
        let slice = &self.data[self.pos..end];
        self.pos = end;
        Ok(slice)
    }

    pub fn read_u8(&mut self) -> Result<u8, String> {
        Ok(self.read_bytes(1)?[0])
    }

    pub fn read_u16(&mut self) -> Result<u16, String> {
        let b = self.read_bytes(2)?;
        Ok(u16::from_le_bytes([b[0], b[1]]))
    }

    pub fn read_u32(&mut self) -> Result<u32, String> {
        let b = self.read_bytes(4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    pub fn read_u64(&mut self) -> Result<u64, String> {
        let b = self.read_bytes(8)?;
        Ok(u64::from_le_bytes(b.try_into().unwrap()))
    }

    pub fn read_f32(&mut self) -> Result<f32, String> {
        let b = self.read_bytes(4)?;
        Ok(f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    pub fn read_u32_vec(&mut self, n: usize) -> Result<Vec<u32>, String> {
        let bytes = n.checked_mul(4).ok_or("u32 vec length overflow")?;
        let b = self.read_bytes(bytes)?;
        let mut out = Vec::with_capacity(n);
        for &chunk in b.as_chunks::<4>().0 {
            out.push(u32::from_le_bytes(chunk));
        }
        Ok(out)
    }

    pub fn read_u16_vec(&mut self, n: usize) -> Result<Vec<u16>, String> {
        let bytes = n.checked_mul(2).ok_or("u16 vec length overflow")?;
        let b = self.read_bytes(bytes)?;
        let mut out = Vec::with_capacity(n);
        for &chunk in b.as_chunks::<2>().0 {
            out.push(u16::from_le_bytes(chunk));
        }
        Ok(out)
    }

    pub fn read_f32_vec(&mut self, n: usize) -> Result<Vec<f32>, String> {
        let bytes = n.checked_mul(4).ok_or("f32 vec length overflow")?;
        let b = self.read_bytes(bytes)?;
        let mut out = Vec::with_capacity(n);
        for &chunk in b.as_chunks::<4>().0 {
            out.push(f32::from_le_bytes(chunk));
        }
        Ok(out)
    }

    pub fn read_i8_vec(&mut self, n: usize) -> Result<Vec<i8>, String> {
        let b = self.read_bytes(n)?;
        Ok(b.iter().map(|&v| v as i8).collect())
    }
}

pub enum QueryEncoder {
    Tier2A(StaticPhraseEncoder),
    Tier2B(TransformerEncoder),
}

impl QueryEncoder {
    pub fn from_bytes(raw: &[u8]) -> Result<Self, String> {
        let mut r = BinReader::new(raw);
        let encoder_kind = r.read_u16()?;
        let out_dim = r.read_u16()? as usize;
        if out_dim != 128 {
            return Err(format!("QENC unsupported out_dim={out_dim} (expected 128)"));
        }
        let vocab_size = r.read_u32()? as usize;
        if vocab_size == 0 || vocab_size > 1_000_000 {
            return Err(format!("QENC invalid vocab_size={vocab_size}"));
        }
        let vocab_offsets_len = vocab_size.checked_add(1).ok_or("QENC vocab_size overflow")?;
        let _reserved = r.read_bytes(8)?;

        let unk_id = r.read_u32()?;
        let cls_id = r.read_u32()?;
        let sep_id = r.read_u32()?;
        let vocab_pool_len = r.read_u32()? as usize;
        let vocab_pool = r.read_bytes(vocab_pool_len)?;
        let vocab_offsets = r.read_u32_vec(vocab_offsets_len)?;
        let tokenizer = WordPiece::from_binary_pool(vocab_pool, &vocab_offsets, unk_id, cls_id, sep_id)?;

        match encoder_kind {
            1 => Ok(Self::Tier2A(StaticPhraseEncoder::parse(&mut r, tokenizer, vocab_size, out_dim)?)),
            2 => Ok(Self::Tier2B(TransformerEncoder::parse(&mut r, tokenizer, vocab_size, out_dim)?)),
            other => Err(format!("QENC unsupported encoder_kind={other}")),
        }
    }

    pub fn encoder_kind(&self) -> u16 {
        match self {
            Self::Tier2A(_) => 1,
            Self::Tier2B(_) => 2,
        }
    }

    /// Encodes a query into a unit-norm 128d vector in the **pre-FWHT** space,
    /// then applies `FWHT_128` when `apply_fwht` is true.
    pub fn encode(&self, text: &str, apply_fwht: bool) -> [f32; 128] {
        let mut v = match self {
            Self::Tier2A(enc) => enc.encode_raw(text),
            Self::Tier2B(enc) => enc.encode_raw(text),
        };
        if apply_fwht {
            fwht_128(&mut v);
        }
        v
    }
}

// ---------------------------------------------------------------------------
// Tier 2A: Domain-Distilled Static + Phrase + SIF Encoder (`encoder_kind == 1`)
// ---------------------------------------------------------------------------

pub struct StaticPhraseEncoder {
    tokenizer: WordPiece,
    vocab_size: usize,
    out_dim: usize,
    /// Normalized lowercase phrase -> ID in `vocab_size .. vocab_size + n_phrases`.
    phrases: HashMap<String, usize>,
    max_phrase_words: usize,
    emb_bits: u8,
    sif_weights: Vec<f32>,
    weights_u8: Vec<u8>, // packed u4 (+8) if emb_bits==4, raw i8 bits if emb_bits==8
    scales: Vec<f32>,
}

impl StaticPhraseEncoder {
    fn parse(r: &mut BinReader<'_>, tokenizer: WordPiece, vocab_size: usize, out_dim: usize) -> Result<Self, String> {
        let n_phrases = r.read_u32()? as usize;
        if n_phrases > 1_000_000 {
            return Err(format!("QENC invalid n_phrases={n_phrases}"));
        }
        let mut max_phrase_words = 0usize;
        let phrases = if n_phrases > 0 {
            let pool_len = r.read_u32()? as usize;
            let pool = r.read_bytes(pool_len)?;
            let offsets_len = n_phrases.checked_add(1).ok_or("QENC n_phrases overflow")?;
            let offsets = r.read_u32_vec(offsets_len)?;
            let mut map = HashMap::with_capacity(n_phrases);
            for i in 0..n_phrases {
                let s = offsets[i] as usize;
                let e = offsets[i + 1] as usize;
                if e > pool.len() || s > e {
                    return Err("corrupt QENC phrase_offsets".into());
                }
                let p = std::str::from_utf8(&pool[s..e]).map_err(|err| format!("phrase utf8: {err}"))?;
                let wc = p.split_whitespace().count();
                if wc > max_phrase_words {
                    max_phrase_words = wc;
                }
                map.insert(p.to_string(), vocab_size + i);
            }
            map
        } else {
            // Still consume empty pool_len + offsets[0] if written by builder when n_phrases == 0?
            // SPEC §3.9 Branch A says: n_phrases: u32 (extra phrase IDs stored as phrase_pool_len, phrase_pool, phrase_offsets[n_phrases+1]).
            // Always read pool_len + 1 offset so wire format is unambiguous!
            let pool_len = r.read_u32()? as usize;
            let _pool = r.read_bytes(pool_len)?;
            let _offsets = r.read_u32_vec(1)?;
            HashMap::new()
        };

        let n_total = vocab_size.checked_add(n_phrases).ok_or("QENC n_total overflow")?;
        let emb_bits = r.read_u8()?;
        let _pad = r.read_bytes(3)?;
        if emb_bits != 4 && emb_bits != 8 {
            return Err(format!("QENC Tier2A unsupported emb_bits={emb_bits}"));
        }
        let sif_weights = r.read_f32_vec(n_total)?;
        let row_bytes = if emb_bits == 4 { out_dim / 2 } else { out_dim };
        let w_len = n_total.checked_mul(row_bytes).ok_or("QENC weights length overflow")?;
        let weights_u8 = r.read_bytes(w_len)?.to_vec();
        let scales = r.read_f32_vec(n_total)?;

        Ok(Self {
            tokenizer,
            vocab_size,
            out_dim,
            phrases,
            max_phrase_words,
            emb_bits,
            sif_weights,
            weights_u8,
            scales,
        })
    }

    fn add_row(&self, id: usize, out: &mut [f32; 128]) {
        if id >= self.scales.len() {
            return;
        }
        let mult = self.sif_weights[id] * self.scales[id];
        if mult == 0.0 {
            return;
        }
        if self.emb_bits == 4 {
            let half = self.out_dim / 2;
            let row = &self.weights_u8[id * half..(id + 1) * half];
            for j in 0..half {
                let b = row[j];
                out[2 * j] += (i32::from(b >> 4) - 8) as f32 * mult;
                out[2 * j + 1] += (i32::from(b & 0x0F) - 8) as f32 * mult;
            }
        } else {
            let row = &self.weights_u8[id * self.out_dim..(id + 1) * self.out_dim];
            for (o, &b) in out.iter_mut().zip(row.iter()) {
                *o += f32::from(b as i8) * mult;
            }
        }
    }

    /// Exact forward pass (`SPEC_V2.md §3.9 Branch A`, pre-FWHT L2-normalized).
    pub fn encode_raw(&self, text: &str) -> [f32; 128] {
        let mut out = [0.0f32; 128];
        let folded = fold_latin_to_ascii(text);
        let words: Vec<&str> = folded.split_whitespace().collect();
        if words.is_empty() {
            return out;
        }

        let mut token_ids: Vec<usize> = Vec::with_capacity(words.len() * 2);
        if self.max_phrase_words >= 2 {
            let mut i = 0usize;
            let mut cand = String::new();
            while i < words.len() {
                let max_span = (words.len() - i).min(self.max_phrase_words);
                let mut matched = None;
                for span in (2..=max_span).rev() {
                    cand.clear();
                    for k in 0..span {
                        if k > 0 {
                            cand.push(' ');
                        }
                        let w = words[i + k].trim_matches(|c: char| !c.is_ascii_alphanumeric());
                        cand.push_str(w);
                    }
                    if let Some(&pid) = self.phrases.get(&cand) {
                        matched = Some((pid, span));
                        break;
                    }
                }
                if let Some((pid, span)) = matched {
                    token_ids.push(pid);
                    i += span;
                } else {
                    for id in self.tokenizer.encode(words[i]) {
                        let uid = id as usize;
                        if uid < self.vocab_size {
                            token_ids.push(uid);
                        }
                    }
                    i += 1;
                }
            }
        } else {
            for id in self.tokenizer.encode(&folded) {
                let uid = id as usize;
                if uid < self.vocab_size {
                    token_ids.push(uid);
                }
            }
        }

        for id in token_ids {
            self.add_row(id, &mut out);
        }
        l2_normalize(&mut out);
        out
    }
}

// ---------------------------------------------------------------------------
// Tier 2B: Pure-Rust Distilled Query Transformer (`encoder_kind == 2`)
// ---------------------------------------------------------------------------

struct Int8Linear {
    out_dim: usize,
    in_dim: usize,
    w_i8: Vec<i8>,
    w_scale: Vec<f32>,
    bias: Vec<f32>,
}

impl Int8Linear {
    fn parse(r: &mut BinReader<'_>, out_dim: usize, in_dim: usize) -> Result<Self, String> {
        let w_len = out_dim.checked_mul(in_dim).ok_or("Int8Linear dim overflow")?;
        let w_i8 = r.read_i8_vec(w_len)?;
        let w_scale = r.read_f32_vec(out_dim)?;
        let bias = r.read_f32_vec(out_dim)?;
        Ok(Self { out_dim, in_dim, w_i8, w_scale, bias })
    }

    /// Fast quantized matvec using pre-quantized `x_i8` + `x_scale` (for smooth LayerNorm inputs).
    #[inline]
    fn forward_i8(&self, x_i8: &[i8], x_scale: f32, out: &mut [f32]) {
        matvec_i8_i8(x_i8, x_scale, &self.w_i8, &self.w_scale, &self.bias, self.out_dim, self.in_dim, out);
    }

    /// Exact f32×i8 matvec (for post-GELU / attention-output inputs where outliers matter).
    #[inline]
    fn forward_f32(&self, x: &[f32], out: &mut [f32]) {
        matvec_f32_i8(x, &self.w_i8, &self.w_scale, &self.bias, self.out_dim, self.in_dim, out);
    }
}

struct TransformerLayer {
    ln1_w: Vec<f32>,
    ln1_b: Vec<f32>,
    wq: Int8Linear,
    wk: Int8Linear,
    wv: Int8Linear,
    wo: Int8Linear,
    ln2_w: Vec<f32>,
    ln2_b: Vec<f32>,
    w1: Int8Linear,
    w2: Int8Linear,
}

pub struct TransformerEncoder {
    tokenizer: WordPiece,
    vocab_size: usize,
    out_dim: usize,
    hidden: usize,
    ffn_dim: usize,
    n_heads: usize,
    max_seq: usize,
    emb_bits: u8,
    use_cls_sep: bool,
    ln_eps: f32,
    tok_emb: Vec<u8>,
    tok_scale: Vec<f32>,
    pos_emb: Vec<f32>,
    emb_ln_w: Vec<f32>,
    emb_ln_b: Vec<f32>,
    layers: Vec<TransformerLayer>,
    final_ln_w: Vec<f32>,
    final_ln_b: Vec<f32>,
    proj_w: Vec<f32>,
    proj_b: Vec<f32>,
}

impl TransformerEncoder {
    fn parse(r: &mut BinReader<'_>, tokenizer: WordPiece, vocab_size: usize, out_dim: usize) -> Result<Self, String> {
        let n_layers = r.read_u16()? as usize;
        let hidden = r.read_u16()? as usize;
        let ffn_dim = r.read_u16()? as usize;
        let n_heads = r.read_u16()? as usize;
        let max_seq = r.read_u16()? as usize;
        let emb_bits = r.read_u8()?;
        let use_cls_sep = r.read_u8()? != 0;
        let ln_eps = r.read_f32()?;

        if vocab_size == 0 {
            return Err("QENC Tier2B invalid vocab_size=0".into());
        }
        if hidden == 0
            || hidden > 4096
            || ffn_dim == 0
            || ffn_dim > 16384
            || n_heads == 0
            || !hidden.is_multiple_of(n_heads)
            || n_layers > 64
            || max_seq == 0
            || max_seq > 1024
            || (use_cls_sep && max_seq < 2)
        {
            return Err(format!(
                "QENC invalid transformer dims L={n_layers} H={hidden} ffn={ffn_dim} heads={n_heads} max_seq={max_seq} cls_sep={use_cls_sep}"
            ));
        }
        if emb_bits != 4 && emb_bits != 8 {
            return Err(format!("QENC Tier2B unsupported emb_bits={emb_bits}"));
        }
        if emb_bits == 4 && !hidden.is_multiple_of(2) {
            return Err(format!("QENC Tier2B odd hidden={hidden} incompatible with emb_bits=4"));
        }
        if !ln_eps.is_finite() || ln_eps <= 0.0 {
            return Err(format!("QENC Tier2B invalid ln_eps={ln_eps}"));
        }

        let row_bytes = if emb_bits == 4 { hidden / 2 } else { hidden };
        let emb_bytes = vocab_size.checked_mul(row_bytes).ok_or("QENC Tier2B emb overflow")?;
        let tok_emb = r.read_bytes(emb_bytes)?.to_vec();
        let tok_scale = r.read_f32_vec(vocab_size)?;
        let pos_len = max_seq.checked_mul(hidden).ok_or("QENC Tier2B pos_emb overflow")?;
        let pos_emb = r.read_f32_vec(pos_len)?;
        let emb_ln_w = r.read_f32_vec(hidden)?;
        let emb_ln_b = r.read_f32_vec(hidden)?;

        let mut layers = Vec::with_capacity(n_layers);
        for _ in 0..n_layers {
            let ln1_w = r.read_f32_vec(hidden)?;
            let ln1_b = r.read_f32_vec(hidden)?;
            let wq = Int8Linear::parse(r, hidden, hidden)?;
            let wk = Int8Linear::parse(r, hidden, hidden)?;
            let wv = Int8Linear::parse(r, hidden, hidden)?;
            let wo = Int8Linear::parse(r, hidden, hidden)?;
            let ln2_w = r.read_f32_vec(hidden)?;
            let ln2_b = r.read_f32_vec(hidden)?;
            let w1 = Int8Linear::parse(r, ffn_dim, hidden)?;
            let w2 = Int8Linear::parse(r, hidden, ffn_dim)?;
            layers.push(TransformerLayer { ln1_w, ln1_b, wq, wk, wv, wo, ln2_w, ln2_b, w1, w2 });
        }

        let final_ln_w = r.read_f32_vec(hidden)?;
        let final_ln_b = r.read_f32_vec(hidden)?;
        let proj_len = out_dim.checked_mul(hidden).ok_or("QENC Tier2B proj_w overflow")?;
        let proj_w = r.read_f32_vec(proj_len)?;
        let proj_b = r.read_f32_vec(out_dim)?;

        Ok(Self {
            tokenizer,
            vocab_size,
            out_dim,
            hidden,
            ffn_dim,
            n_heads,
            max_seq,
            emb_bits,
            use_cls_sep,
            ln_eps,
            tok_emb,
            tok_scale,
            pos_emb,
            emb_ln_w,
            emb_ln_b,
            layers,
            final_ln_w,
            final_ln_b,
            proj_w,
            proj_b,
        })
    }

    fn load_tok_emb(&self, id: usize, pos: usize, out: &mut [f32]) {
        let h = self.hidden;
        let idx = if id < self.vocab_size { id } else { (self.tokenizer.unk_id as usize).min(self.vocab_size - 1) };
        let scale = self.tok_scale[idx];
        let pos_row = &self.pos_emb[pos * h..(pos + 1) * h];
        if self.emb_bits == 4 {
            let half = h / 2;
            let row = &self.tok_emb[idx * half..(idx + 1) * half];
            for j in 0..half {
                let b = row[j];
                out[2 * j] = (i32::from(b >> 4) - 8) as f32 * scale + pos_row[2 * j];
                out[2 * j + 1] = (i32::from(b & 0x0F) - 8) as f32 * scale + pos_row[2 * j + 1];
            }
        } else {
            let row = &self.tok_emb[idx * h..(idx + 1) * h];
            for j in 0..h {
                out[j] = f32::from(row[j] as i8) * scale + pos_row[j];
            }
        }
    }

    /// Exact Pre-LN Transformer forward pass (`SPEC_V2.md §3.9 Branch B`, pre-FWHT L2-normalized).
    pub fn encode_raw(&self, text: &str) -> [f32; 128] {
        let mut raw_ids = self.tokenizer.encode(text);
        let mut ids: Vec<usize> = Vec::with_capacity(self.max_seq);
        if self.use_cls_sep {
            let cap = self.max_seq.saturating_sub(2);
            raw_ids.truncate(cap);
            ids.push(self.tokenizer.cls_id as usize);
            ids.extend(raw_ids.into_iter().map(|id| id as usize));
            ids.push(self.tokenizer.sep_id as usize);
        } else {
            raw_ids.truncate(self.max_seq);
            ids.extend(raw_ids.into_iter().map(|id| id as usize));
        }
        if ids.is_empty() {
            return [0.0f32; 128];
        }

        let seq = ids.len();
        let h = self.hidden;
        let head_dim = h / self.n_heads;
        let attn_scale = 1.0 / (head_dim as f32).sqrt();

        // Reusable scratch buffers
        let mut x = vec![0.0f32; seq * h];
        let mut tmp_in = vec![0.0f32; h];
        for (t, &id) in ids.iter().enumerate() {
            self.load_tok_emb(id, t, &mut tmp_in);
            layer_norm(&tmp_in, &self.emb_ln_w, &self.emb_ln_b, self.ln_eps, &mut x[t * h..(t + 1) * h]);
        }

        let mut h_ln = vec![0.0f32; h];
        let mut h_i8 = vec![0i8; h];
        let mut q = vec![0.0f32; seq * h];
        let mut k = vec![0.0f32; seq * h];
        let mut v = vec![0.0f32; seq * h];
        let mut ctx = vec![0.0f32; seq * h];
        let mut scores = vec![0.0f32; seq];
        let mut proj_o = vec![0.0f32; h];
        let mut ff1 = vec![0.0f32; self.ffn_dim];
        let mut ff2 = vec![0.0f32; h];

        for layer in &self.layers {
            // 1. Pre-LN + Q/K/V projections
            for t in 0..seq {
                layer_norm(&x[t * h..(t + 1) * h], &layer.ln1_w, &layer.ln1_b, self.ln_eps, &mut h_ln);
                let x_scale = quantize_i8_slice(&h_ln, &mut h_i8);
                layer.wq.forward_i8(&h_i8, x_scale, &mut q[t * h..(t + 1) * h]);
                layer.wk.forward_i8(&h_i8, x_scale, &mut k[t * h..(t + 1) * h]);
                layer.wv.forward_i8(&h_i8, x_scale, &mut v[t * h..(t + 1) * h]);
            }

            // 2. Bidirectional Multi-Head Attention
            ctx.fill(0.0);
            for head in 0..self.n_heads {
                let ho = head * head_dim;
                for i in 0..seq {
                    let qi = &q[i * h + ho..i * h + ho + head_dim];
                    let mut max_s = f32::NEG_INFINITY;
                    for j in 0..seq {
                        let kj = &k[j * h + ho..j * h + ho + head_dim];
                        let s = dot_f32(qi, kj) * attn_scale;
                        scores[j] = s;
                        if s > max_s {
                            max_s = s;
                        }
                    }
                    let mut denom = 0.0f32;
                    for s in scores.iter_mut() {
                        *s = (*s - max_s).exp();
                        denom += *s;
                    }
                    let inv = 1.0 / denom.max(1e-12);
                    let ci = &mut ctx[i * h + ho..i * h + ho + head_dim];
                    for j in 0..seq {
                        let prob = scores[j] * inv;
                        let vj = &v[j * h + ho..j * h + ho + head_dim];
                        for d in 0..head_dim {
                            ci[d] += prob * vj[d];
                        }
                    }
                }
            }

            // 3. Output projection + residual
            for t in 0..seq {
                layer.wo.forward_f32(&ctx[t * h..(t + 1) * h], &mut proj_o);
                let xt = &mut x[t * h..(t + 1) * h];
                for d in 0..h {
                    xt[d] += proj_o[d];
                }
            }

            // 4. Pre-LN + FFN (GELU_tanh) + residual
            for t in 0..seq {
                layer_norm(&x[t * h..(t + 1) * h], &layer.ln2_w, &layer.ln2_b, self.ln_eps, &mut h_ln);
                let x_scale = quantize_i8_slice(&h_ln, &mut h_i8);
                layer.w1.forward_i8(&h_i8, x_scale, &mut ff1);
                for u in ff1.iter_mut() {
                    *u = gelu_tanh(*u);
                }
                layer.w2.forward_f32(&ff1, &mut ff2);
                let xt = &mut x[t * h..(t + 1) * h];
                for d in 0..h {
                    xt[d] += ff2[d];
                }
            }
        }

        // 5. Final LayerNorm + mean-pool across 0..seq
        let mut pooled = vec![0.0f32; h];
        let inv_seq = 1.0 / (seq as f32);
        for t in 0..seq {
            layer_norm(&x[t * h..(t + 1) * h], &self.final_ln_w, &self.final_ln_b, self.ln_eps, &mut h_ln);
            for d in 0..h {
                pooled[d] += h_ln[d] * inv_seq;
            }
        }

        // 6. Linear projection -> out_dim (128) + L2 norm
        let mut out = [0.0f32; 128];
        for (r, slot) in out.iter_mut().enumerate().take(self.out_dim.min(128)) {
            let row = &self.proj_w[r * h..(r + 1) * h];
            *slot = dot_f32(row, &pooled) + self.proj_b[r];
        }
        l2_normalize(&mut out);
        out
    }
}
