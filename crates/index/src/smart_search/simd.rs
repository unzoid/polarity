//! Pure-Rust SIMD & quantized math kernels (AVX2 / ARMv8 NEON / portable scalar fallback).
//! Matches `SPEC_V2.md §2.5` (FWHT_128), `§3.4` (`i8×i4` cosine dot), and `§3.9` (LayerNorm, GELU, INT8 linear).

/// Fixed 128-bit Rademacher sign constants from `SPEC_V2.md §2.5`.
pub const FWHT_SIGN_LO: u64 = 0x9E37_79B9_7F4A_7C15;
pub const FWHT_SIGN_HI: u64 = 0xD1B5_4A32_D192_ED03;
const INV_SQRT_128: f32 = 0.088_388_346; // 1.0 / sqrt(128.0)

/// Applies the exact 128-dim orthogonal Rademacher + Walsh-Hadamard transform in-place (`SPEC_V2.md §2.5`).
pub fn fwht_128(x: &mut [f32; 128]) {
    for (k, v) in x[..64].iter_mut().enumerate() {
        if ((FWHT_SIGN_LO >> k) & 1) == 1 {
            *v = -*v;
        }
    }
    for (k, v) in x[64..].iter_mut().enumerate() {
        if ((FWHT_SIGN_HI >> k) & 1) == 1 {
            *v = -*v;
        }
    }

    let mut h = 1usize;
    while h < 128 {
        let step = h << 1;
        let mut i = 0usize;
        while i < 128 {
            for j in i..i + h {
                let u = x[j];
                let v = x[j + h];
                x[j] = u + v;
                x[j + h] = u - v;
            }
            i += step;
        }
        h = step;
    }

    for v in x.iter_mut() {
        *v *= INV_SQRT_128;
    }
}

/// Applies L2 normalization in-place. Returns the pre-norm L2 length.
#[inline]
pub fn l2_normalize(x: &mut [f32]) -> f32 {
    let norm = x.iter().map(|&v| v * v).sum::<f32>().sqrt();
    if norm > 1e-12 {
        let inv = 1.0 / norm;
        for v in x.iter_mut() {
            *v *= inv;
        }
    }
    norm
}

/// Quantizes a float slice to symmetric `i8` (`[-127, 127]`) returning `(q_i8, scale)`.
pub fn quantize_i8_128(q: &[f32; 128]) -> ([i8; 128], f32) {
    let mut mx = 0.0f32;
    for &v in q {
        let a = v.abs();
        if a > mx {
            mx = a;
        }
    }
    if mx <= 1e-12 {
        return ([0i8; 128], 0.0);
    }
    let scale = mx / 127.0;
    let inv = 1.0 / scale;
    let mut out = [0i8; 128];
    for (o, &v) in out.iter_mut().zip(q.iter()) {
        *o = (v * inv).round().clamp(-127.0, 127.0) as i8;
    }
    (out, scale)
}

/// Quantizes an arbitrary slice `x` into `out` (`i8`) returning `scale`.
#[inline]
pub fn quantize_i8_slice(x: &[f32], out: &mut [i8]) -> f32 {
    let mut mx = 0.0f32;
    for &v in x {
        let a = v.abs();
        if a > mx {
            mx = a;
        }
    }
    if mx <= 1e-12 {
        out.fill(0);
        return 0.0;
    }
    let scale = mx / 127.0;
    let inv = 1.0 / scale;
    for (o, &v) in out.iter_mut().zip(x.iter()) {
        *o = (v * inv).round().clamp(-127.0, 127.0) as i8;
    }
    scale
}

/// Dequantizes a packed `int4 (+8)` 128-dim vector (64 bytes) with effective scale into `f32`.
pub fn dequant_packed_i4_128(packed: &[u8], eff_scale: f32) -> [f32; 128] {
    assert_eq!(packed.len(), 64, "dequant_packed_i4_128: packed must be 64 bytes");
    let mut out = [0.0f32; 128];
    for j in 0..64 {
        let b = packed[j];
        out[2 * j] = (i32::from(b >> 4) - 8) as f32 * eff_scale;
        out[2 * j + 1] = (i32::from(b & 0x0F) - 8) as f32 * eff_scale;
    }
    out
}

/// Exact integer dot product between quantized query `q_i8` (128 bytes) and packed `int4 (+8)`
/// document vector `packed` (64 bytes, hi nibble = even dim, lo nibble = odd dim).
#[inline]
pub fn dot_i8_packed_i4_128(q: &[i8; 128], packed: &[u8]) -> i32 {
    assert!(packed.len() >= 64, "dot_i8_packed_i4_128: packed must have at least 64 bytes");
    #[cfg(target_arch = "x86_64")]
    {
        if std::arch::is_x86_feature_detected!("avx2") {
            // SAFETY: AVX2 availability verified above and lengths are exact (128 / >= 64).
            return unsafe { dot_i8_packed_i4_128_avx2(q, packed) };
        }
    }
    dot_i8_packed_i4_128_scalar(q, packed)
}

/// Batch multi-view packed-int4 cosine scorer for `cand`: hoists CPU feature detection ONCE
/// and keeps the quantized 128-dim query in 4 AVX2 YMM registers across all 40k candidates!
pub fn score_views_packed_i4_128(
    cand: &[usize],
    q: &[i8; 128],
    q_scale: f32,
    view_packed: &[Vec<u8>],
    view_scales: &[Vec<f32>],
    out: &mut Vec<f32>,
) -> (f64, f64, f32) {
    assert_eq!(view_packed.len(), view_scales.len(), "score_views_packed_i4_128: view count mismatch");
    for (vp, vs) in view_packed.iter().zip(view_scales.iter()) {
        let need = vs.len().checked_mul(64).expect("score_views_packed_i4_128: view_packed overflow");
        assert!(vp.len() >= need, "score_views_packed_i4_128: view_packed shorter than scales * 64");
    }
    out.clear();
    out.reserve(cand.len());
    if q_scale == 0.0 || view_packed.is_empty() {
        out.resize(cand.len(), 0.0);
        return (0.0, 0.0, 0.0);
    }
    #[cfg(target_arch = "x86_64")]
    {
        if std::arch::is_x86_feature_detected!("avx2") {
            // SAFETY: AVX2 checked once outside the 40k loop; all view rows are 64 bytes.
            return unsafe { score_views_packed_i4_128_avx2(cand, q, q_scale, view_packed, view_scales, out) };
        }
    }
    let n_views = view_packed.len();
    let mut sum = 0.0f64;
    let mut sq = 0.0f64;
    let mut d_max = f32::NEG_INFINITY;
    for &idx in cand {
        let s0 = {
            let sc = view_scales[0][idx];
            if sc == 0.0 {
                0.0
            } else {
                (dot_i8_packed_i4_128_scalar(q, &view_packed[0][idx * 64..(idx + 1) * 64]) as f32) * (q_scale * sc)
            }
        };
        let score = if n_views >= 3 {
            let s1 = {
                let sc = view_scales[1][idx];
                if sc == 0.0 {
                    0.0
                } else {
                    (dot_i8_packed_i4_128_scalar(q, &view_packed[1][idx * 64..(idx + 1) * 64]) as f32) * (q_scale * sc)
                }
            };
            let s2 = {
                let sc = view_scales[2][idx];
                if sc == 0.0 {
                    0.0
                } else {
                    (dot_i8_packed_i4_128_scalar(q, &view_packed[2][idx * 64..(idx + 1) * 64]) as f32) * (q_scale * sc)
                }
            };
            0.50 * s0.max(s1).max(s2) + 0.20 * s0 + 0.15 * s1 + 0.15 * s2
        } else if n_views == 2 {
            let s1 = {
                let sc = view_scales[1][idx];
                if sc == 0.0 {
                    0.0
                } else {
                    (dot_i8_packed_i4_128_scalar(q, &view_packed[1][idx * 64..(idx + 1) * 64]) as f32) * (q_scale * sc)
                }
            };
            0.55 * s0.max(s1) + 0.25 * s0 + 0.20 * s1
        } else {
            s0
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

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
unsafe fn score_views_packed_i4_128_avx2(
    cand: &[usize],
    q: &[i8; 128],
    q_scale: f32,
    view_packed: &[Vec<u8>],
    view_scales: &[Vec<f32>],
    out: &mut Vec<f32>,
) -> (f64, f64, f32) {
    use std::arch::x86_64::*;

    // Keep all 128 bytes of q_i8 resident in 4 YMM registers across all 40k documents!
    let q0 = _mm256_loadu_si256(q.as_ptr() as *const __m256i);
    let q1 = _mm256_loadu_si256(q.as_ptr().add(32) as *const __m256i);
    let q2 = _mm256_loadu_si256(q.as_ptr().add(64) as *const __m256i);
    let q3 = _mm256_loadu_si256(q.as_ptr().add(96) as *const __m256i);
    let mask_lo128 = _mm_set1_epi8(0x0F);
    let bias8 = _mm256_set1_epi8(8);

    #[target_feature(enable = "avx2")]
    #[inline]
    #[allow(clippy::too_many_arguments)]
    unsafe fn dot_reg(
        p: *const u8,
        q0: __m256i,
        q1: __m256i,
        q2: __m256i,
        q3: __m256i,
        mask_lo128: __m128i,
        bias8: __m256i,
    ) -> i32 {
        let mut acc = _mm256_setzero_si256();
        let qs = [q0, q1, q2, q3];
        for (blk, &qv) in qs.iter().enumerate() {
            let p128 = _mm_loadu_si128(p.add(blk * 16) as *const __m128i);
            let hi128 = _mm_and_si128(_mm_srli_epi16(p128, 4), mask_lo128);
            let lo128 = _mm_and_si128(p128, mask_lo128);
            let d_lo = _mm_unpacklo_epi8(hi128, lo128);
            let d_hi = _mm_unpackhi_epi8(hi128, lo128);
            let d256 = _mm256_sub_epi8(_mm256_inserti128_si256(_mm256_castsi128_si256(d_lo), d_hi, 1), bias8);
            let d_lo16 = _mm256_cvtepi8_epi16(_mm256_castsi256_si128(d256));
            let d_hi16 = _mm256_cvtepi8_epi16(_mm256_extracti128_si256(d256, 1));
            let q_lo16 = _mm256_cvtepi8_epi16(_mm256_castsi256_si128(qv));
            let q_hi16 = _mm256_cvtepi8_epi16(_mm256_extracti128_si256(qv, 1));
            let sum32 = _mm256_add_epi32(_mm256_madd_epi16(d_lo16, q_lo16), _mm256_madd_epi16(d_hi16, q_hi16));
            acc = _mm256_add_epi32(acc, sum32);
        }
        hsum256_epi32(acc)
    }

    let n_views = view_packed.len();
    let p0 = view_packed[0].as_ptr();
    let sc0 = view_scales[0].as_slice();
    let mut sum = 0.0f64;
    let mut sq = 0.0f64;
    let mut d_max = f32::NEG_INFINITY;

    if n_views >= 3 {
        let p1 = view_packed[1].as_ptr();
        let sc1 = view_scales[1].as_slice();
        let p2 = view_packed[2].as_ptr();
        let sc2 = view_scales[2].as_slice();
        for &idx in cand {
            let off = idx * 64;
            let s0 = {
                let s = sc0[idx];
                if s == 0.0 {
                    0.0
                } else {
                    (dot_reg(p0.add(off), q0, q1, q2, q3, mask_lo128, bias8) as f32) * (q_scale * s)
                }
            };
            let s1 = {
                let s = sc1[idx];
                if s == 0.0 {
                    0.0
                } else {
                    (dot_reg(p1.add(off), q0, q1, q2, q3, mask_lo128, bias8) as f32) * (q_scale * s)
                }
            };
            let s2 = {
                let s = sc2[idx];
                if s == 0.0 {
                    0.0
                } else {
                    (dot_reg(p2.add(off), q0, q1, q2, q3, mask_lo128, bias8) as f32) * (q_scale * s)
                }
            };
            let score = 0.50 * s0.max(s1).max(s2) + 0.20 * s0 + 0.15 * s1 + 0.15 * s2;
            sum += f64::from(score);
            sq += f64::from(score) * f64::from(score);
            if score > d_max {
                d_max = score;
            }
            out.push(score);
        }
    } else if n_views == 2 {
        let p1 = view_packed[1].as_ptr();
        let sc1 = view_scales[1].as_slice();
        for &idx in cand {
            let off = idx * 64;
            let s0 = {
                let s = sc0[idx];
                if s == 0.0 {
                    0.0
                } else {
                    (dot_reg(p0.add(off), q0, q1, q2, q3, mask_lo128, bias8) as f32) * (q_scale * s)
                }
            };
            let s1 = {
                let s = sc1[idx];
                if s == 0.0 {
                    0.0
                } else {
                    (dot_reg(p1.add(off), q0, q1, q2, q3, mask_lo128, bias8) as f32) * (q_scale * s)
                }
            };
            let score = 0.55 * s0.max(s1) + 0.25 * s0 + 0.20 * s1;
            sum += f64::from(score);
            sq += f64::from(score) * f64::from(score);
            if score > d_max {
                d_max = score;
            }
            out.push(score);
        }
    } else {
        for &idx in cand {
            let s = sc0[idx];
            let score = if s == 0.0 {
                0.0
            } else {
                (dot_reg(p0.add(idx * 64), q0, q1, q2, q3, mask_lo128, bias8) as f32) * (q_scale * s)
            };
            sum += f64::from(score);
            sq += f64::from(score) * f64::from(score);
            if score > d_max {
                d_max = score;
            }
            out.push(score);
        }
    }
    (sum, sq, d_max)
}

#[inline]
fn dot_i8_packed_i4_128_scalar(q: &[i8; 128], packed: &[u8]) -> i32 {
    let mut acc0 = 0i32;
    let mut acc1 = 0i32;
    let mut acc2 = 0i32;
    let mut acc3 = 0i32;
    let mut j = 0usize;
    while j < 64 {
        let b0 = packed[j];
        let b1 = packed[j + 1];
        acc0 += i32::from(q[2 * j]) * (i32::from(b0 >> 4) - 8);
        acc1 += i32::from(q[2 * j + 1]) * (i32::from(b0 & 0x0F) - 8);
        acc2 += i32::from(q[2 * j + 2]) * (i32::from(b1 >> 4) - 8);
        acc3 += i32::from(q[2 * j + 3]) * (i32::from(b1 & 0x0F) - 8);
        j += 2;
    }
    (acc0 + acc1) + (acc2 + acc3)
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
unsafe fn dot_i8_packed_i4_128_avx2(q: &[i8; 128], packed: &[u8]) -> i32 {
    use std::arch::x86_64::*;

    // Pre-split q into even and odd 64-byte lanes? Actually unpack 16 packed bytes -> 32 i8s in order!
    let mask_lo = _mm256_set1_epi8(0x0F);
    let bias8 = _mm256_set1_epi8(8);
    let mut acc32 = _mm256_setzero_si256();

    // Process 16 packed bytes (= 32 dims) per iteration × 4 iterations = 128 dims.
    for blk in 0..4 {
        let p_ptr = packed.as_ptr().add(blk * 16) as *const __m128i;
        let p128 = _mm_loadu_si128(p_ptr);
        // Split hi/lo nibbles into two 128-bit vectors, interleave to match [hi0, lo0, hi1, lo1, ...].
        let hi128 = _mm_and_si128(_mm_srli_epi16(p128, 4), _mm_set1_epi8(0x0F));
        let lo128 = _mm_and_si128(p128, _mm_set1_epi8(0x0F));
        let d_lo = _mm_unpacklo_epi8(hi128, lo128); // dims 0..16
        let d_hi = _mm_unpackhi_epi8(hi128, lo128); // dims 16..32
        let d256_u = _mm256_inserti128_si256(_mm256_castsi128_si256(d_lo), d_hi, 1);
        let d256 = _mm256_sub_epi8(_mm256_and_si256(d256_u, mask_lo), bias8); // signed in [-8, +7]

        let q256 = _mm256_loadu_si256(q.as_ptr().add(blk * 32) as *const __m256i);

        // Exact i16 widen + madd_epi16 avoids `_mm256_sign_epi8` wrapping on `-128`.
        let d_lo16 = _mm256_cvtepi8_epi16(_mm256_castsi256_si128(d256));
        let d_hi16 = _mm256_cvtepi8_epi16(_mm256_extracti128_si256(d256, 1));
        let q_lo16 = _mm256_cvtepi8_epi16(_mm256_castsi256_si128(q256));
        let q_hi16 = _mm256_cvtepi8_epi16(_mm256_extracti128_si256(q256, 1));
        let sum32 = _mm256_add_epi32(_mm256_madd_epi16(d_lo16, q_lo16), _mm256_madd_epi16(d_hi16, q_hi16));
        acc32 = _mm256_add_epi32(acc32, sum32);
    }

    let hi128 = _mm256_extracti128_si256(acc32, 1);
    let sum128 = _mm_add_epi32(_mm256_castsi256_si128(acc32), hi128);
    let shuf = _mm_shuffle_epi32(sum128, 0b_01_00_11_10);
    let sum64 = _mm_add_epi32(sum128, shuf);
    let shuf2 = _mm_shuffle_epi32(sum64, 0b_00_00_00_01);
    let sum32 = _mm_add_epi32(sum64, shuf2);
    _mm_cvtsi128_si32(sum32)
}

/// Exact integer dot product `sum(a[i] * b[i])` for `i8` slices of equal length.
#[allow(dead_code)]
#[inline]
pub fn dot_i8_i8(a: &[i8], b: &[i8]) -> i32 {
    assert_eq!(a.len(), b.len(), "dot_i8_i8: slice lengths must match");
    #[cfg(target_arch = "x86_64")]
    {
        if a.len() >= 32 && std::arch::is_x86_feature_detected!("avx2") {
            // SAFETY: AVX2 checked and a.len() == b.len().
            return unsafe { dot_i8_i8_avx2(a, b) };
        }
    }
    dot_i8_i8_scalar(a, b)
}

#[inline]
fn dot_i8_i8_scalar(a: &[i8], b: &[i8]) -> i32 {
    let mut acc0 = 0i32;
    let mut acc1 = 0i32;
    let mut acc2 = 0i32;
    let mut acc3 = 0i32;
    let n = a.len();
    let mut i = 0usize;
    while i + 4 <= n {
        acc0 += i32::from(a[i]) * i32::from(b[i]);
        acc1 += i32::from(a[i + 1]) * i32::from(b[i + 1]);
        acc2 += i32::from(a[i + 2]) * i32::from(b[i + 2]);
        acc3 += i32::from(a[i + 3]) * i32::from(b[i + 3]);
        i += 4;
    }
    let mut sum = (acc0 + acc1) + (acc2 + acc3);
    while i < n {
        sum += i32::from(a[i]) * i32::from(b[i]);
        i += 1;
    }
    sum
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
unsafe fn dot_i8_i8_avx2(a: &[i8], b: &[i8]) -> i32 {
    use std::arch::x86_64::*;

    let n = a.len();
    let mut acc32 = _mm256_setzero_si256();
    let mut i = 0usize;
    // Use exact i16 widen+madd to avoid i16 saturation on (-128 * -128) pairs.
    while i + 32 <= n {
        let va = _mm256_loadu_si256(a.as_ptr().add(i) as *const __m256i);
        let vb = _mm256_loadu_si256(b.as_ptr().add(i) as *const __m256i);

        let a_lo = _mm256_cvtepi8_epi16(_mm256_castsi256_si128(va));
        let b_lo = _mm256_cvtepi8_epi16(_mm256_castsi256_si128(vb));
        let a_hi = _mm256_cvtepi8_epi16(_mm256_extracti128_si256(va, 1));
        let b_hi = _mm256_cvtepi8_epi16(_mm256_extracti128_si256(vb, 1));

        let p_lo = _mm256_madd_epi16(a_lo, b_lo);
        let p_hi = _mm256_madd_epi16(a_hi, b_hi);
        acc32 = _mm256_add_epi32(acc32, _mm256_add_epi32(p_lo, p_hi));
        i += 32;
    }
    let hi128 = _mm256_extracti128_si256(acc32, 1);
    let sum128 = _mm_add_epi32(_mm256_castsi256_si128(acc32), hi128);
    let shuf = _mm_shuffle_epi32(sum128, 0b_01_00_11_10);
    let sum64 = _mm_add_epi32(sum128, shuf);
    let shuf2 = _mm_shuffle_epi32(sum64, 0b_00_00_00_01);
    let mut sum = _mm_cvtsi128_si32(_mm_add_epi32(sum64, shuf2));
    while i < n {
        sum += i32::from(a[i]) * i32::from(b[i]);
        i += 1;
    }
    sum
}

/// Float dot product (auto-vectorized).
#[inline]
pub fn dot_f32(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b.iter()).map(|(&x, &y)| x * y).sum()
}

/// Exact float×int8 dot product `sum(x[i] * (w_i8[i] as f32))` for high-precision INT8 linear parity.
#[allow(dead_code)]
#[inline]
pub fn dot_f32_i8(x: &[f32], w: &[i8]) -> f32 {
    assert_eq!(x.len(), w.len(), "dot_f32_i8: slice lengths must match");
    #[cfg(target_arch = "x86_64")]
    {
        if x.len() >= 16 && std::arch::is_x86_feature_detected!("avx2") && std::arch::is_x86_feature_detected!("fma") {
            // SAFETY: AVX2+FMA detected and lengths match.
            return unsafe { dot_f32_i8_avx2(x, w) };
        }
    }
    dot_f32_i8_scalar(x, w)
}

#[inline]
fn dot_f32_i8_scalar(x: &[f32], w: &[i8]) -> f32 {
    let mut acc0 = 0.0f32;
    let mut acc1 = 0.0f32;
    let mut acc2 = 0.0f32;
    let mut acc3 = 0.0f32;
    let n = x.len();
    let mut i = 0usize;
    while i + 4 <= n {
        acc0 += x[i] * f32::from(w[i]);
        acc1 += x[i + 1] * f32::from(w[i + 1]);
        acc2 += x[i + 2] * f32::from(w[i + 2]);
        acc3 += x[i + 3] * f32::from(w[i + 3]);
        i += 4;
    }
    let mut sum = (acc0 + acc1) + (acc2 + acc3);
    while i < n {
        sum += x[i] * f32::from(w[i]);
        i += 1;
    }
    sum
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2,fma")]
unsafe fn dot_f32_i8_avx2(x: &[f32], w: &[i8]) -> f32 {
    use std::arch::x86_64::*;

    let n = x.len();
    let mut acc0 = _mm256_setzero_ps();
    let mut acc1 = _mm256_setzero_ps();
    let mut i = 0usize;
    while i + 16 <= n {
        let vx0 = _mm256_loadu_ps(x.as_ptr().add(i));
        let vw0 = _mm256_cvtepi32_ps(_mm256_cvtepi8_epi32(_mm_loadl_epi64(w.as_ptr().add(i) as *const __m128i)));
        acc0 = _mm256_fmadd_ps(vx0, vw0, acc0);

        let vx1 = _mm256_loadu_ps(x.as_ptr().add(i + 8));
        let vw1 = _mm256_cvtepi32_ps(_mm256_cvtepi8_epi32(_mm_loadl_epi64(w.as_ptr().add(i + 8) as *const __m128i)));
        acc1 = _mm256_fmadd_ps(vx1, vw1, acc1);
        i += 16;
    }
    let mut sum = hsum256_ps(_mm256_add_ps(acc0, acc1));
    while i < n {
        sum += x[i] * f32::from(w[i]);
        i += 1;
    }
    sum
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
#[inline]
unsafe fn hsum256_ps(v: std::arch::x86_64::__m256) -> f32 {
    use std::arch::x86_64::*;
    let hi = _mm256_extractf128_ps(v, 1);
    let lo = _mm256_castps256_ps128(v);
    let s128 = _mm_add_ps(lo, hi);
    let shuf = _mm_movehdup_ps(s128);
    let s64 = _mm_add_ps(s128, shuf);
    let shuf2 = _mm_movehl_ps(s64, s64);
    _mm_cvtss_f32(_mm_add_ss(s64, shuf2))
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
#[inline]
unsafe fn hsum256_epi32(v: std::arch::x86_64::__m256i) -> i32 {
    use std::arch::x86_64::*;
    let hi128 = _mm256_extracti128_si256(v, 1);
    let sum128 = _mm_add_epi32(_mm256_castsi256_si128(v), hi128);
    let shuf = _mm_shuffle_epi32(sum128, 0b_01_00_11_10);
    let sum64 = _mm_add_epi32(sum128, shuf);
    let shuf2 = _mm_shuffle_epi32(sum64, 0b_00_00_00_01);
    _mm_cvtsi128_si32(_mm_add_epi32(sum64, shuf2))
}

/// 4-row-tiled exact quantized `i8 × i8 -> f32` matrix-vector product (hoists CPU feature check
/// once and shares `x_i8` register loads across 4 output rows!). Exact for all `i8` inputs (`[-128, 127]`).
#[allow(clippy::too_many_arguments)]
pub fn matvec_i8_i8(
    x_i8: &[i8],
    x_scale: f32,
    w_i8: &[i8],
    w_scale: &[f32],
    bias: &[f32],
    out_dim: usize,
    in_dim: usize,
    out: &mut [f32],
) {
    let w_need = out_dim.checked_mul(in_dim).expect("matvec_i8_i8: out_dim * in_dim overflow");
    assert!(x_i8.len() >= in_dim, "matvec_i8_i8: x_i8 shorter than in_dim");
    assert!(w_i8.len() >= w_need, "matvec_i8_i8: w_i8 shorter than out_dim * in_dim");
    assert!(w_scale.len() >= out_dim, "matvec_i8_i8: w_scale shorter than out_dim");
    assert!(bias.len() >= out_dim, "matvec_i8_i8: bias shorter than out_dim");
    assert!(out.len() >= out_dim, "matvec_i8_i8: out shorter than out_dim");

    #[cfg(target_arch = "x86_64")]
    {
        if in_dim >= 32 && in_dim.is_multiple_of(32) && std::arch::is_x86_feature_detected!("avx2") {
            // SAFETY: AVX2 detected, in_dim is a multiple of 32, and all slice bounds verified above.
            unsafe {
                matvec_i8_i8_avx2(x_i8, x_scale, w_i8, w_scale, bias, out_dim, in_dim, out);
            }
            return;
        }
    }
    let x = &x_i8[..in_dim];
    for r in 0..out_dim {
        let row = &w_i8[r * in_dim..(r + 1) * in_dim];
        let acc = dot_i8_i8_scalar(x, row);
        out[r] = (acc as f32) * (x_scale * w_scale[r]) + bias[r];
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
#[allow(clippy::too_many_arguments)]
unsafe fn matvec_i8_i8_avx2(
    x_i8: &[i8],
    x_scale: f32,
    w_i8: &[i8],
    w_scale: &[f32],
    bias: &[f32],
    out_dim: usize,
    in_dim: usize,
    out: &mut [f32],
) {
    use std::arch::x86_64::*;

    let mut r = 0usize;
    while r + 4 <= out_dim {
        let w0 = w_i8.as_ptr().add(r * in_dim);
        let w1 = w_i8.as_ptr().add((r + 1) * in_dim);
        let w2 = w_i8.as_ptr().add((r + 2) * in_dim);
        let w3 = w_i8.as_ptr().add((r + 3) * in_dim);
        let mut a0 = _mm256_setzero_si256();
        let mut a1 = _mm256_setzero_si256();
        let mut a2 = _mm256_setzero_si256();
        let mut a3 = _mm256_setzero_si256();
        let mut c = 0usize;
        // Exact i16 widen + madd_epi16 avoids `_mm256_sign_epi8` wrapping `-(-128) -> -128`.
        while c < in_dim {
            let vx = _mm256_loadu_si256(x_i8.as_ptr().add(c) as *const __m256i);
            let x_lo = _mm256_cvtepi8_epi16(_mm256_castsi256_si128(vx));
            let x_hi = _mm256_cvtepi8_epi16(_mm256_extracti128_si256(vx, 1));

            let vw0 = _mm256_loadu_si256(w0.add(c) as *const __m256i);
            let p0 = _mm256_add_epi32(
                _mm256_madd_epi16(x_lo, _mm256_cvtepi8_epi16(_mm256_castsi256_si128(vw0))),
                _mm256_madd_epi16(x_hi, _mm256_cvtepi8_epi16(_mm256_extracti128_si256(vw0, 1))),
            );
            a0 = _mm256_add_epi32(a0, p0);

            let vw1 = _mm256_loadu_si256(w1.add(c) as *const __m256i);
            let p1 = _mm256_add_epi32(
                _mm256_madd_epi16(x_lo, _mm256_cvtepi8_epi16(_mm256_castsi256_si128(vw1))),
                _mm256_madd_epi16(x_hi, _mm256_cvtepi8_epi16(_mm256_extracti128_si256(vw1, 1))),
            );
            a1 = _mm256_add_epi32(a1, p1);

            let vw2 = _mm256_loadu_si256(w2.add(c) as *const __m256i);
            let p2 = _mm256_add_epi32(
                _mm256_madd_epi16(x_lo, _mm256_cvtepi8_epi16(_mm256_castsi256_si128(vw2))),
                _mm256_madd_epi16(x_hi, _mm256_cvtepi8_epi16(_mm256_extracti128_si256(vw2, 1))),
            );
            a2 = _mm256_add_epi32(a2, p2);

            let vw3 = _mm256_loadu_si256(w3.add(c) as *const __m256i);
            let p3 = _mm256_add_epi32(
                _mm256_madd_epi16(x_lo, _mm256_cvtepi8_epi16(_mm256_castsi256_si128(vw3))),
                _mm256_madd_epi16(x_hi, _mm256_cvtepi8_epi16(_mm256_extracti128_si256(vw3, 1))),
            );
            a3 = _mm256_add_epi32(a3, p3);

            c += 32;
        }
        out[r] = (hsum256_epi32(a0) as f32) * (x_scale * w_scale[r]) + bias[r];
        out[r + 1] = (hsum256_epi32(a1) as f32) * (x_scale * w_scale[r + 1]) + bias[r + 1];
        out[r + 2] = (hsum256_epi32(a2) as f32) * (x_scale * w_scale[r + 2]) + bias[r + 2];
        out[r + 3] = (hsum256_epi32(a3) as f32) * (x_scale * w_scale[r + 3]) + bias[r + 3];
        r += 4;
    }
    let x = &x_i8[..in_dim];
    while r < out_dim {
        let row = &w_i8[r * in_dim..(r + 1) * in_dim];
        let acc = dot_i8_i8_avx2(x, row);
        out[r] = (acc as f32) * (x_scale * w_scale[r]) + bias[r];
        r += 1;
    }
}

/// 4-row-tiled exact `f32 × i8 -> f32` matrix-vector product (hoists CPU feature check once
/// and shares `x` AVX2 register loads across 4 output rows!).
pub fn matvec_f32_i8(
    x: &[f32],
    w_i8: &[i8],
    w_scale: &[f32],
    bias: &[f32],
    out_dim: usize,
    in_dim: usize,
    out: &mut [f32],
) {
    let w_need = out_dim.checked_mul(in_dim).expect("matvec_f32_i8: out_dim * in_dim overflow");
    assert!(x.len() >= in_dim, "matvec_f32_i8: x shorter than in_dim");
    assert!(w_i8.len() >= w_need, "matvec_f32_i8: w_i8 shorter than out_dim * in_dim");
    assert!(w_scale.len() >= out_dim, "matvec_f32_i8: w_scale shorter than out_dim");
    assert!(bias.len() >= out_dim, "matvec_f32_i8: bias shorter than out_dim");
    assert!(out.len() >= out_dim, "matvec_f32_i8: out shorter than out_dim");

    #[cfg(target_arch = "x86_64")]
    {
        if in_dim >= 16
            && in_dim.is_multiple_of(8)
            && std::arch::is_x86_feature_detected!("avx2")
            && std::arch::is_x86_feature_detected!("fma")
        {
            // SAFETY: AVX2+FMA detected, in_dim is a multiple of 8, and all slice bounds verified above.
            unsafe {
                matvec_f32_i8_avx2(x, w_i8, w_scale, bias, out_dim, in_dim, out);
            }
            return;
        }
    }
    let xs = &x[..in_dim];
    for r in 0..out_dim {
        let row = &w_i8[r * in_dim..(r + 1) * in_dim];
        out[r] = dot_f32_i8_scalar(xs, row) * w_scale[r] + bias[r];
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2,fma")]
unsafe fn matvec_f32_i8_avx2(
    x: &[f32],
    w_i8: &[i8],
    w_scale: &[f32],
    bias: &[f32],
    out_dim: usize,
    in_dim: usize,
    out: &mut [f32],
) {
    use std::arch::x86_64::*;

    let mut r = 0usize;
    while r + 4 <= out_dim {
        let w0 = w_i8.as_ptr().add(r * in_dim);
        let w1 = w_i8.as_ptr().add((r + 1) * in_dim);
        let w2 = w_i8.as_ptr().add((r + 2) * in_dim);
        let w3 = w_i8.as_ptr().add((r + 3) * in_dim);
        let mut a0 = _mm256_setzero_ps();
        let mut a1 = _mm256_setzero_ps();
        let mut a2 = _mm256_setzero_ps();
        let mut a3 = _mm256_setzero_ps();
        let mut c = 0usize;
        while c < in_dim {
            let vx = _mm256_loadu_ps(x.as_ptr().add(c));

            let vw0 = _mm256_cvtepi32_ps(_mm256_cvtepi8_epi32(_mm_loadl_epi64(w0.add(c) as *const __m128i)));
            a0 = _mm256_fmadd_ps(vx, vw0, a0);

            let vw1 = _mm256_cvtepi32_ps(_mm256_cvtepi8_epi32(_mm_loadl_epi64(w1.add(c) as *const __m128i)));
            a1 = _mm256_fmadd_ps(vx, vw1, a1);

            let vw2 = _mm256_cvtepi32_ps(_mm256_cvtepi8_epi32(_mm_loadl_epi64(w2.add(c) as *const __m128i)));
            a2 = _mm256_fmadd_ps(vx, vw2, a2);

            let vw3 = _mm256_cvtepi32_ps(_mm256_cvtepi8_epi32(_mm_loadl_epi64(w3.add(c) as *const __m128i)));
            a3 = _mm256_fmadd_ps(vx, vw3, a3);

            c += 8;
        }
        out[r] = hsum256_ps(a0) * w_scale[r] + bias[r];
        out[r + 1] = hsum256_ps(a1) * w_scale[r + 1] + bias[r + 1];
        out[r + 2] = hsum256_ps(a2) * w_scale[r + 2] + bias[r + 2];
        out[r + 3] = hsum256_ps(a3) * w_scale[r + 3] + bias[r + 3];
        r += 4;
    }
    let xs = &x[..in_dim];
    while r < out_dim {
        let row = &w_i8[r * in_dim..(r + 1) * in_dim];
        out[r] = dot_f32_i8_avx2(xs, row) * w_scale[r] + bias[r];
        r += 1;
    }
}

/// Exact LayerNorm matching `SPEC_V2.md §3.9 Branch B`.
pub fn layer_norm(x: &[f32], w: &[f32], b: &[f32], eps: f32, out: &mut [f32]) {
    let n = x.len() as f32;
    let mean = x.iter().copied().sum::<f32>() / n;
    let var = x
        .iter()
        .map(|&v| {
            let d = v - mean;
            d * d
        })
        .sum::<f32>()
        / n;
    let inv_std = 1.0 / (var + eps).sqrt();
    for i in 0..x.len() {
        out[i] = (x[i] - mean) * inv_std * w[i] + b[i];
    }
}

/// Exact `gelu_tanh` matching `SPEC_V2.md §3.9 Branch B`.
#[inline]
pub fn gelu_tanh(u: f32) -> f32 {
    0.5 * u * (1.0 + (0.797_884_6_f32 * (u + 0.044715_f32 * u * u * u)).tanh())
}
