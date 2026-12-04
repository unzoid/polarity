//! Deterministic weekly Smart-Search index binary delta patcher (`PDLT v1`).
//!
//! Produces compact, fail-closed binary patches between two versions of a `PSRC v2`
//! `polar-search-v2.bin` bundle using content-addressed copy/insert operations compressed with
//! zlib (`flate2`) and verified end-to-end with FIPS 180-4 SHA-256 base and target digests.
//!
//! ## Wire Format (`PDLT v1`)
//! - Bytes `0..4`:   Magic `b"PDLT"`
//! - Byte  `4`:      Version (`1u8`)
//! - Byte  `5`:      Flags (`0u8`, reserved)
//! - Bytes `6..14`:  `target_len` (`u64` little-endian)
//! - Bytes `14..46`: `base_sha256` (`[u8; 32]`)
//! - Bytes `46..78`: `target_sha256` (`[u8; 32]`)
//! - Bytes `78..`:   Zlib-compressed instruction stream:
//!   - `0x00` (`OP_END`): clean end-of-stream marker
//!   - `0x01` (`OP_COPY`): `base_offset: varint`, `len: varint`
//!   - `0x02` (`OP_INSERT`): `len: varint`, followed by `len` literal bytes

use std::io::{Read, Write};

use flate2::read::ZlibDecoder;
use flate2::write::ZlibEncoder;
use flate2::Compression;

/// 4-byte file magic for Polarity binary delta patches.
pub const PDLT_MAGIC: &[u8; 4] = b"PDLT";
/// Current `PDLT` wire format version.
pub const PDLT_VERSION: u8 = 1;
/// Fixed header length in bytes: magic(4) + version(1) + flags(1) + target_len(8) + 2*sha256(64).
pub const PDLT_HEADER_LEN: usize = 78;

const OP_END: u8 = 0x00;
const OP_COPY: u8 = 0x01;
const OP_INSERT: u8 = 0x02;

const ANCHOR_WINDOW: usize = 16;
const ANCHOR_STRIDE: usize = 8;
const MIN_MATCH_LEN: usize = 12;
const EMPTY_SLOT: u32 = u32::MAX;

/// Safety cap on reconstructed target size (256 MiB) to guard against malformed header OOM.
const MAX_TARGET_BYTES: usize = 256 * 1024 * 1024;
/// Safety cap on decompressed op-stream bytes to defend against zip bombs.
const MAX_OP_STREAM_BYTES: u64 = 256 * 1024 * 1024 + (16 * 1024 * 1024);

/// Parsed `PDLT v1` patch header metadata.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeltaHeader {
    pub version: u8,
    pub flags: u8,
    pub target_len: u64,
    pub base_sha256: [u8; 32],
    pub target_sha256: [u8; 32],
}

/// Errors returned by [`inspect_delta`] or [`apply_delta`].
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DeltaError {
    #[error("patch header truncated or invalid magic")]
    InvalidHeader,
    #[error("unsupported delta format version {0}")]
    UnsupportedVersion(u8),
    #[error("unsupported delta flags 0x{0:02x}")]
    UnsupportedFlags(u8),
    #[error("target length {0} exceeds safety limit")]
    TargetTooLarge(u64),
    #[error("base file SHA-256 mismatch (patch does not match installed index)")]
    BaseHashMismatch,
    #[error("corrupt zlib payload: {0}")]
    DecompressFailed(String),
    #[error("corrupt delta instruction stream: {0}")]
    CorruptStream(&'static str),
    #[error("copy range out of bounds of base buffer")]
    CopyOutOfBounds,
    #[error("reconstructed output length mismatch (expected {expected}, got {actual})")]
    LengthMismatch { expected: usize, actual: usize },
    #[error("reconstructed target SHA-256 mismatch (patch corrupted or tampered)")]
    TargetHashMismatch,
}

/// Parses and validates a `PDLT v1` header without decompressing the op stream.
pub fn inspect_delta(patch: &[u8]) -> Result<DeltaHeader, DeltaError> {
    if patch.len() < PDLT_HEADER_LEN || &patch[0..4] != PDLT_MAGIC {
        return Err(DeltaError::InvalidHeader);
    }
    let version = patch[4];
    if version != PDLT_VERSION {
        return Err(DeltaError::UnsupportedVersion(version));
    }
    let flags = patch[5];
    if flags != 0 {
        return Err(DeltaError::UnsupportedFlags(flags));
    }
    let target_len = u64::from_le_bytes(patch[6..14].try_into().unwrap());
    if target_len > MAX_TARGET_BYTES as u64 {
        return Err(DeltaError::TargetTooLarge(target_len));
    }
    let mut base_sha256 = [0u8; 32];
    base_sha256.copy_from_slice(&patch[14..46]);
    let mut target_sha256 = [0u8; 32];
    target_sha256.copy_from_slice(&patch[46..78]);

    Ok(DeltaHeader { version, flags, target_len, base_sha256, target_sha256 })
}

/// Builds a deterministic `PDLT v1` binary delta transforming `base` into `target`.
pub fn build_delta(base: &[u8], target: &[u8]) -> Vec<u8> {
    let base_hash = sha256(base);
    let target_hash = sha256(target);
    let op_stream = encode_ops(base, target);

    let mut encoder = ZlibEncoder::new(Vec::with_capacity(op_stream.len() / 2 + 64), Compression::default());
    encoder.write_all(&op_stream).expect("in-memory zlib compression cannot fail");
    let compressed = encoder.finish().expect("in-memory zlib finish cannot fail");

    let mut out = Vec::with_capacity(PDLT_HEADER_LEN + compressed.len());
    out.extend_from_slice(PDLT_MAGIC);
    out.push(PDLT_VERSION);
    out.push(0u8); // flags
    out.extend_from_slice(&(target.len() as u64).to_le_bytes());
    out.extend_from_slice(&base_hash);
    out.extend_from_slice(&target_hash);
    out.extend_from_slice(&compressed);
    out
}

/// Applies a `PDLT v1` delta to `base`, failing closed on any header error, base SHA-256
/// mismatch, zlib corruption, out-of-bounds copy, length mismatch, or target SHA-256 mismatch.
pub fn apply_delta(base: &[u8], patch: &[u8]) -> Result<Vec<u8>, DeltaError> {
    let header = inspect_delta(patch)?;
    if sha256(base) != header.base_sha256 {
        return Err(DeltaError::BaseHashMismatch);
    }

    let compressed = &patch[PDLT_HEADER_LEN..];
    if compressed.is_empty() {
        return Err(DeltaError::CorruptStream("empty compressed payload"));
    }

    let decoder = ZlibDecoder::new(compressed);
    let mut bounded = decoder.take(MAX_OP_STREAM_BYTES + 1);
    let mut op_stream = Vec::new();
    bounded.read_to_end(&mut op_stream).map_err(|e| DeltaError::DecompressFailed(e.to_string()))?;
    if op_stream.len() as u64 > MAX_OP_STREAM_BYTES {
        return Err(DeltaError::CorruptStream("op stream exceeds safety limit"));
    }

    let target_len = usize::try_from(header.target_len).map_err(|_| DeltaError::TargetTooLarge(header.target_len))?;
    let mut out = Vec::with_capacity(target_len);
    let mut i = 0usize;
    let mut saw_end = false;

    while i < op_stream.len() {
        let op = op_stream[i];
        i += 1;
        match op {
            OP_END => {
                saw_end = true;
                break;
            }
            OP_COPY => {
                let off_u64 =
                    read_varint(&op_stream, &mut i).ok_or(DeltaError::CorruptStream("truncated copy offset"))?;
                let len_u64 =
                    read_varint(&op_stream, &mut i).ok_or(DeltaError::CorruptStream("truncated copy length"))?;
                let off = usize::try_from(off_u64).map_err(|_| DeltaError::CopyOutOfBounds)?;
                let len = usize::try_from(len_u64).map_err(|_| DeltaError::CopyOutOfBounds)?;
                let end = off.checked_add(len).ok_or(DeltaError::CopyOutOfBounds)?;
                if end > base.len() {
                    return Err(DeltaError::CopyOutOfBounds);
                }
                if out.len().saturating_add(len) > target_len {
                    return Err(DeltaError::LengthMismatch {
                        expected: target_len,
                        actual: out.len().saturating_add(len),
                    });
                }
                out.extend_from_slice(&base[off..end]);
            }
            OP_INSERT => {
                let len_u64 =
                    read_varint(&op_stream, &mut i).ok_or(DeltaError::CorruptStream("truncated insert length"))?;
                let len = usize::try_from(len_u64).map_err(|_| DeltaError::CorruptStream("insert length overflow"))?;
                let end = i.checked_add(len).ok_or(DeltaError::CorruptStream("insert slice overflow"))?;
                if end > op_stream.len() {
                    return Err(DeltaError::CorruptStream("truncated insert literal bytes"));
                }
                if out.len().saturating_add(len) > target_len {
                    return Err(DeltaError::LengthMismatch {
                        expected: target_len,
                        actual: out.len().saturating_add(len),
                    });
                }
                out.extend_from_slice(&op_stream[i..end]);
                i = end;
            }
            _ => return Err(DeltaError::CorruptStream("unknown opcode")),
        }
    }

    if !saw_end || i != op_stream.len() {
        return Err(DeltaError::CorruptStream("missing OP_END or trailing bytes"));
    }
    if out.len() != target_len {
        return Err(DeltaError::LengthMismatch { expected: target_len, actual: out.len() });
    }
    if sha256(&out) != header.target_sha256 {
        return Err(DeltaError::TargetHashMismatch);
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// Deterministic Content-Matched Copy/Insert Encoder
// ---------------------------------------------------------------------------

fn encode_ops(base: &[u8], target: &[u8]) -> Vec<u8> {
    let mut ops = Vec::with_capacity(64 + target.len() / 16);
    if target.is_empty() {
        ops.push(OP_END);
        return ops;
    }
    if base.len() < ANCHOR_WINDOW || target.len() < MIN_MATCH_LEN {
        emit_insert(&mut ops, target);
        ops.push(OP_END);
        return ops;
    }

    // Build deterministic 2-way anchor table over `base` (fixed FNV-1a hash, zero randomness).
    let max_indexable = base.len().min(u32::MAX as usize - 1);
    let approx_entries = (max_indexable.saturating_sub(ANCHOR_WINDOW)) / ANCHOR_STRIDE + 1;
    let table_len = (approx_entries * 2).next_power_of_two().clamp(1024, 1 << 21);
    let mask = table_len - 1;
    let mut table = vec![[EMPTY_SLOT; 2]; table_len];

    let mut pos = 0usize;
    while pos + ANCHOR_WINDOW <= max_indexable {
        let idx = (hash16(&base[pos..pos + ANCHOR_WINDOW]) as usize) & mask;
        let slot = &mut table[idx];
        // Deterministic 2-slot ring keeping the two most recent anchors for this hash bucket.
        slot[1] = slot[0];
        slot[0] = pos as u32;
        pos += ANCHOR_STRIDE;
    }

    let mut t = 0usize;
    let mut lit_start = 0usize;
    let mut last_base_end = 0usize;
    let mut last_target_end = 0usize;

    while t + MIN_MATCH_LEN <= target.len() {
        let mut best: Option<(usize, usize, usize)> = None; // (base_start, target_start, match_len)

        // 1. In-place alignment hint: catches fixed-offset record mutations immediately.
        let aligned_base = last_base_end.saturating_add(t.saturating_sub(last_target_end));
        if aligned_base + MIN_MATCH_LEN <= base.len()
            && base[aligned_base..aligned_base + MIN_MATCH_LEN] == target[t..t + MIN_MATCH_LEN]
        {
            best = Some(extend_match(base, target, aligned_base, t, lit_start));
        }

        // 2. Content-addressed hash lookup: re-syncs immediately after insertions/deletions shift offsets.
        if best.is_none() && t + ANCHOR_WINDOW <= target.len() {
            let idx = (hash16(&target[t..t + ANCHOR_WINDOW]) as usize) & mask;
            for &cand in &table[idx] {
                if cand == EMPTY_SLOT {
                    continue;
                }
                let b = cand as usize;
                if b + ANCHOR_WINDOW <= base.len() && base[b..b + ANCHOR_WINDOW] == target[t..t + ANCHOR_WINDOW] {
                    let m = extend_match(base, target, b, t, lit_start);
                    if best.is_none_or(|cur| m.2 > cur.2) {
                        best = Some(m);
                    }
                }
            }
        }

        if let Some((b_start, t_start, len)) = best {
            if len >= MIN_MATCH_LEN {
                if t_start > lit_start {
                    emit_insert(&mut ops, &target[lit_start..t_start]);
                }
                emit_copy(&mut ops, b_start, len);
                t = t_start + len;
                lit_start = t;
                last_base_end = b_start + len;
                last_target_end = t;
                continue;
            }
        }
        t += 1;
    }

    if lit_start < target.len() {
        emit_insert(&mut ops, &target[lit_start..]);
    }
    ops.push(OP_END);
    ops
}

#[inline]
fn extend_match(
    base: &[u8],
    target: &[u8],
    mut b_start: usize,
    mut t_start: usize,
    lit_start: usize,
) -> (usize, usize, usize) {
    // Extend backward up to the uncommitted literal boundary to recover exact match start even
    // when ANCHOR_STRIDE skipped a few matching bytes.
    while b_start > 0 && t_start > lit_start && base[b_start - 1] == target[t_start - 1] {
        b_start -= 1;
        t_start -= 1;
    }

    let max_len = (base.len() - b_start).min(target.len() - t_start);
    let b_slice = &base[b_start..b_start + max_len];
    let t_slice = &target[t_start..t_start + max_len];

    // Fast 8-byte word comparison followed by tail bytes.
    let mut len = 0usize;
    while len + 8 <= max_len && b_slice[len..len + 8] == t_slice[len..len + 8] {
        len += 8;
    }
    while len < max_len && b_slice[len] == t_slice[len] {
        len += 1;
    }
    (b_start, t_start, len)
}

#[inline]
fn hash16(window: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let a = u64::from_le_bytes(window[0..8].try_into().unwrap());
    let b = u64::from_le_bytes(window[8..16].try_into().unwrap());
    h ^= a;
    h = h.wrapping_mul(0x0000_0100_0000_01b3);
    h ^= b;
    h = h.wrapping_mul(0x0000_0100_0000_01b3);
    h ^ (h >> 33)
}

fn emit_copy(out: &mut Vec<u8>, base_offset: usize, len: usize) {
    out.push(OP_COPY);
    push_varint(out, base_offset as u64);
    push_varint(out, len as u64);
}

fn emit_insert(out: &mut Vec<u8>, bytes: &[u8]) {
    out.push(OP_INSERT);
    push_varint(out, bytes.len() as u64);
    out.extend_from_slice(bytes);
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

// ---------------------------------------------------------------------------
// Zero-Dependency Pure-Rust FIPS 180-4 SHA-256
// ---------------------------------------------------------------------------

const SHA256_K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5, 0xd807aa98,
    0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786,
    0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8,
    0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13,
    0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819,
    0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a,
    0x5b9cca4f, 0x682e6ff3, 0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
    0xc67178f2,
];

/// Computes the standard FIPS 180-4 SHA-256 digest of `data`.
pub fn sha256(data: &[u8]) -> [u8; 32] {
    let mut h: [u32; 8] =
        [0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19];

    let (chunks, rem) = data.as_chunks::<64>();
    for block in chunks {
        compress_sha256_block(&mut h, block);
    }

    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut pad = [0u8; 128];
    pad[..rem.len()].copy_from_slice(rem);
    pad[rem.len()] = 0x80;
    let final_len = if rem.len() < 56 { 64 } else { 128 };
    pad[final_len - 8..final_len].copy_from_slice(&bit_len.to_be_bytes());

    compress_sha256_block(&mut h, pad[..64].try_into().unwrap());
    if final_len == 128 {
        compress_sha256_block(&mut h, pad[64..128].try_into().unwrap());
    }

    let mut out = [0u8; 32];
    for (i, word) in h.iter().enumerate() {
        out[i * 4..(i + 1) * 4].copy_from_slice(&word.to_be_bytes());
    }
    out
}

#[inline]
fn compress_sha256_block(h: &mut [u32; 8], block: &[u8; 64]) {
    let mut w = [0u32; 64];
    for i in 0..16 {
        w[i] = u32::from_be_bytes([block[i * 4], block[i * 4 + 1], block[i * 4 + 2], block[i * 4 + 3]]);
    }
    for i in 16..64 {
        let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
        let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
        w[i] = w[i - 16].wrapping_add(s0).wrapping_add(w[i - 7]).wrapping_add(s1);
    }

    let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = *h;
    for i in 0..64 {
        let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
        let ch = (e & f) ^ ((!e) & g);
        let temp1 = hh.wrapping_add(s1).wrapping_add(ch).wrapping_add(SHA256_K[i]).wrapping_add(w[i]);
        let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
        let maj = (a & b) ^ (a & c) ^ (b & c);
        let temp2 = s0.wrapping_add(maj);

        hh = g;
        g = f;
        f = e;
        e = d.wrapping_add(temp1);
        d = c;
        c = b;
        b = a;
        a = temp1.wrapping_add(temp2);
    }

    h[0] = h[0].wrapping_add(a);
    h[1] = h[1].wrapping_add(b);
    h[2] = h[2].wrapping_add(c);
    h[3] = h[3].wrapping_add(d);
    h[4] = h[4].wrapping_add(e);
    h[5] = h[5].wrapping_add(f);
    h[6] = h[6].wrapping_add(g);
    h[7] = h[7].wrapping_add(hh);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex_digest(bytes: &[u8]) -> String {
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    }

    /// Deterministic xorshift64* PRNG for synthetic `PSRC v2` binary buffers.
    struct Rng(u64);
    impl Rng {
        fn next_u64(&mut self) -> u64 {
            let mut x = self.0;
            x ^= x >> 12;
            x ^= x << 25;
            x ^= x >> 27;
            self.0 = x;
            x.wrapping_mul(0x2545_f491_4f6c_dd1d)
        }
        fn fill(&mut self, buf: &mut [u8]) {
            for chunk in buf.chunks_mut(8) {
                let v = self.next_u64().to_le_bytes();
                chunk.copy_from_slice(&v[..chunk.len()]);
            }
        }
    }

    /// Builds a realistic synthetic `PSRC v2` buffer: magic header + packed metadata table +
    /// quantized int4 vector block + tone vectors + string pool.
    fn synthetic_psrc_v2(size: usize, seed: u64) -> Vec<u8> {
        let mut buf = vec![0u8; size];
        buf[0..4].copy_from_slice(b"PSRC");
        buf[4..8].copy_from_slice(&2u32.to_le_bytes()); // v2
        buf[8..12].copy_from_slice(&40_000u32.to_le_bytes()); // n_docs
        let mut rng = Rng(seed);
        rng.fill(&mut buf[16..]);
        buf
    }

    #[test]
    fn sha256_matches_nist_test_vectors() {
        assert_eq!(hex_digest(&sha256(b"")), "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855");
        assert_eq!(hex_digest(&sha256(b"abc")), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        assert_eq!(
            hex_digest(&sha256(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq")),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );
    }

    #[test]
    fn edge_cases_empty_and_identical_buffers() {
        for (base, target) in [
            (Vec::new(), Vec::new()),
            (Vec::new(), b"fresh-index-payload".to_vec()),
            (b"old-index-payload".to_vec(), Vec::new()),
            (synthetic_psrc_v2(65_536, 1), synthetic_psrc_v2(65_536, 1)),
        ] {
            let patch = build_delta(&base, &target);
            let applied = apply_delta(&base, &patch).unwrap();
            assert_eq!(applied, target);
            if base == target && !base.is_empty() {
                assert!(patch.len() < 128, "identical buffer patch should be tiny, got {} B", patch.len());
            }
        }
    }

    #[test]
    fn lossless_roundtrip_and_over_85_percent_reduction_on_psrc_v2_mutations() {
        let base = synthetic_psrc_v2(512 * 1024, 0x5053_5243_0002);
        let mut rng = Rng(0x9e37_79b9_7f4a_7c15);

        // Case A: ~2% scattered mutations + mid-file insertion & deletion (shifting offsets!).
        let mut target_2pct = base.clone();
        // Update header revision bytes
        target_2pct[12..16].copy_from_slice(&202_650u32.to_le_bytes());
        // Mutate 32 scattered 256-byte record slices (~8 KB = 1.56%)
        for k in 0..32usize {
            let off = 4096 + k * 14_000;
            rng.fill(&mut target_2pct[off..off + 256]);
        }
        // Insert 2 KB of brand-new weekly releases in the middle of the index (shifts all trailing bytes!)
        let mut inserted = vec![0u8; 2048];
        rng.fill(&mut inserted);
        target_2pct.splice(200_000..200_000, inserted);
        // Delete 512 bytes near the end (shifts tail again)
        target_2pct.drain(450_000..450_512);

        let patch_2pct = build_delta(&base, &target_2pct);
        assert_eq!(patch_2pct, build_delta(&base, &target_2pct), "delta builder must be deterministic");
        let applied_2pct = apply_delta(&base, &patch_2pct).unwrap();
        assert_eq!(applied_2pct, target_2pct);

        let reduction_2pct = 1.0 - (patch_2pct.len() as f64 / target_2pct.len() as f64);
        println!(
            "[PDLT v1 metrics] 2% mutation + mid-file insert/delete: full={} B, patch={} B, reduction={:.2}%",
            target_2pct.len(),
            patch_2pct.len(),
            reduction_2pct * 100.0
        );
        assert!(
            reduction_2pct > 0.85,
            "expected >85% reduction on 2% PSRC v2 mutation, got {:.2}% (patch={} B, full={} B)",
            reduction_2pct * 100.0,
            patch_2pct.len(),
            target_2pct.len()
        );

        // Case B: ~5% mutations (in-place edits + appended weekly batch).
        let mut target_5pct = base.clone();
        for k in 0..64usize {
            let off = 2048 + k * 7_500;
            rng.fill(&mut target_5pct[off..off + 320]); // 20 KB mutated
        }
        let mut appended = vec![0u8; 6144]; // +6 KB appended (~5.0% total change)
        rng.fill(&mut appended);
        target_5pct.extend_from_slice(&appended);

        let patch_5pct = build_delta(&base, &target_5pct);
        let applied_5pct = apply_delta(&base, &patch_5pct).unwrap();
        assert_eq!(applied_5pct, target_5pct);

        let reduction_5pct = 1.0 - (patch_5pct.len() as f64 / target_5pct.len() as f64);
        println!(
            "[PDLT v1 metrics] 5% mutation + appended releases: full={} B, patch={} B, reduction={:.2}%",
            target_5pct.len(),
            patch_5pct.len(),
            reduction_5pct * 100.0
        );
        assert!(
            reduction_5pct > 0.85,
            "expected >85% reduction on 5% PSRC v2 mutation, got {:.2}% (patch={} B, full={} B)",
            reduction_5pct * 100.0,
            patch_5pct.len(),
            target_5pct.len()
        );
    }

    #[test]
    fn fail_closed_on_base_mismatch_and_tamper() {
        let base = synthetic_psrc_v2(64 * 1024, 42);
        let mut target = base.clone();
        target[1024..1536].fill(0xAB);
        let patch = build_delta(&base, &target);

        let header = inspect_delta(&patch).unwrap();
        assert_eq!(header.version, PDLT_VERSION);
        assert_eq!(header.target_len, target.len() as u64);
        assert_eq!(header.base_sha256, sha256(&base));
        assert_eq!(header.target_sha256, sha256(&target));

        // 1. Base mismatch (1-bit flip in base) fails closed immediately.
        let mut wrong_base = base.clone();
        wrong_base[999] ^= 0x01;
        assert_eq!(apply_delta(&wrong_base, &patch), Err(DeltaError::BaseHashMismatch));

        // 2. Tampered magic / version / flags / target hash fail closed.
        let mut bad_magic = patch.clone();
        bad_magic[0] ^= 0x01;
        assert_eq!(apply_delta(&base, &bad_magic), Err(DeltaError::InvalidHeader));

        let mut bad_ver = patch.clone();
        bad_ver[4] = 99;
        assert_eq!(apply_delta(&base, &bad_ver), Err(DeltaError::UnsupportedVersion(99)));

        let mut bad_target_hash = patch.clone();
        bad_target_hash[50] ^= 0x80;
        assert_eq!(apply_delta(&base, &bad_target_hash), Err(DeltaError::TargetHashMismatch));

        // 3. 1-bit tamper in compressed op stream fails closed.
        let mut bad_payload = patch.clone();
        let mid = PDLT_HEADER_LEN + (patch.len() - PDLT_HEADER_LEN) / 2;
        bad_payload[mid] ^= 0x01;
        assert!(apply_delta(&base, &bad_payload).is_err());

        // 4. Truncated patch fails closed.
        assert!(apply_delta(&base, &patch[..patch.len() - 5]).is_err());
        assert_eq!(apply_delta(&base, &patch[..10]), Err(DeltaError::InvalidHeader));
    }
}
