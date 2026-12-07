//! Polarity's independent MIT black-bar and banding detector (not derived from
//! FFmpeg's GPL `vf_cropdetect.c`), used on builds without `cropdetect` and to
//! judge edge crispness for faster cropping.

use crate::crop::Rect;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PixelFormat {
    Luma8,
    Bgr0,
    Rgb8,
}

#[derive(Debug, Clone, Copy)]
pub struct Frame<'a> {
    pub w: usize,
    pub h: usize,
    pub stride: usize,
    pub format: PixelFormat,
    pub data: &'a [u8],
}

impl Frame<'_> {
    fn fits(&self) -> bool {
        let bytes = match self.format {
            PixelFormat::Luma8 => 1,
            PixelFormat::Bgr0 => 4,
            PixelFormat::Rgb8 => 3,
        };
        let Some(row_bytes) = self.w.checked_mul(bytes) else {
            return false;
        };
        self.w > 0
            && self.h > 0
            && self.stride >= row_bytes
            && self
                .stride
                .checked_mul(self.h - 1)
                .and_then(|s| s.checked_add(row_bytes))
                .is_some_and(|n| n <= self.data.len())
    }

    fn luma(&self, x: usize, y: usize) -> u8 {
        let off = y * self.stride;
        let (r, g, b) = match self.format {
            PixelFormat::Luma8 => return self.data[off + x],
            PixelFormat::Bgr0 => {
                let p = &self.data[off + x * 4..][..3];
                (p[2], p[1], p[0])
            }
            PixelFormat::Rgb8 => {
                let p = &self.data[off + x * 3..][..3];
                (p[0], p[1], p[2])
            }
        };
        ((u32::from(r) * 54 + u32::from(g) * 183 + u32::from(b) * 19) >> 8) as u8
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Measured {
    pub rect: Rect,
    pub crisp: [bool; 4],
}

impl Measured {
    pub fn scaled(self, from: (i64, i64), to: (i64, i64)) -> Measured {
        if from == to || from.0 <= 0 || from.1 <= 0 {
            return self;
        }
        let at = |v: i64, f: i64, t: i64| (v * t + f / 2) / f;
        let r = self.rect;
        let (x0, x1) = (at(r.x, from.0, to.0), at(r.x + r.w, from.0, to.0));
        let (y0, y1) = (at(r.y, from.1, to.1), at(r.y + r.h, from.1, to.1));
        Measured { rect: Rect { w: x1 - x0, h: y1 - y0, x: x0, y: y0 }, ..self }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Levels {
    pub black: u8,
    pub limit: u8,
}

pub const SDR: Levels = Levels { black: 0, limit: 12 };
pub const HDR: Levels = Levels { black: 0, limit: 9 };

pub fn levels_for(gamma: Option<&str>) -> Levels {
    match gamma {
        Some("pq" | "hlg") => HDR,
        _ => SDR,
    }
}

const SAMPLES: usize = 512;
const BAR_LIT_PERMILLE: usize = 10;
pub const CRISP_LINES: usize = 3;
const CRISP_LIT_PERCENT: usize = 25;

/// Zero-copy black-bar detection directly over a decoded NV12 / YUV420p Y-plane buffer
/// (avoiding PNG encoding, temp-disk I/O, and RGB conversion).
pub fn detect_luma_plane(y_plane: &[u8], w: usize, h: usize, stride: usize, levels: Levels) -> Option<Measured> {
    detect(&Frame { w, h, stride, format: PixelFormat::Luma8, data: y_plane }, levels)
}

pub fn detect(frame: &Frame, levels: Levels) -> Option<Measured> {
    if !frame.fits() {
        return None;
    }
    let threshold = u16::from(levels.black) + u16::from(levels.limit);
    match frame.format {
        PixelFormat::Luma8 => detect_with(frame, threshold, |data, stride, x, y| data[y * stride + x]),
        PixelFormat::Bgr0 => detect_with(frame, threshold, |data, stride, x, y| {
            let off = y * stride + x * 4;
            ((u32::from(data[off + 2]) * 54 + u32::from(data[off + 1]) * 183 + u32::from(data[off]) * 19) >> 8) as u8
        }),
        PixelFormat::Rgb8 => detect_with(frame, threshold, |data, stride, x, y| {
            let off = y * stride + x * 3;
            ((u32::from(data[off]) * 54 + u32::from(data[off + 1]) * 183 + u32::from(data[off + 2]) * 19) >> 8) as u8
        }),
    }
}

#[inline]
fn detect_with<F: Fn(&[u8], usize, usize, usize) -> u8>(frame: &Frame, threshold: u16, luma: F) -> Option<Measured> {
    let (w, h, stride, data) = (frame.w, frame.h, frame.stride, frame.data);

    // Check whether a row is a bar (`lit_count * 1000 / n <= BAR_LIT_PERMILLE`), exiting as soon
    // as enough lit samples prove it is picture.
    let row_is_bar = |y: usize| -> bool {
        let n = w.min(SAMPLES);
        let mut lit = 0usize;
        for i in 0..n {
            let x = (2 * i + 1) * w / (2 * n);
            if u16::from(luma(data, stride, x, y)) > threshold {
                lit += 1;
                if lit * 1000 / n > BAR_LIT_PERMILLE {
                    return false;
                }
            }
        }
        true
    };
    let row_is_crisp = |y: usize| -> bool {
        let n = w.min(SAMPLES);
        let mut lit = 0usize;
        for i in 0..n {
            let x = (2 * i + 1) * w / (2 * n);
            if u16::from(luma(data, stride, x, y)) > threshold {
                lit += 1;
                if lit * 1000 / n >= CRISP_LIT_PERCENT * 10 {
                    return true;
                }
            }
            let remaining = n - 1 - i;
            if (lit + remaining) * 1000 / n < CRISP_LIT_PERCENT * 10 {
                return false;
            }
        }
        lit * 1000 / n >= CRISP_LIT_PERCENT * 10
    };

    let top = (0..h).take_while(|&i| row_is_bar(i)).count();
    if top == h {
        return None;
    }
    let bottom = (0..h - top).take_while(|&i| row_is_bar(h - 1 - i)).count();
    // Columns are judged only over the picture's rows, so a letterbox doesn't dilute them.
    let (y0, y1) = (top, h - bottom);
    let col_span = y1 - y0;
    let col_n = col_span.min(SAMPLES);

    let col_is_bar = |x: usize| -> bool {
        let mut lit = 0usize;
        for i in 0..col_n {
            let y = y0 + (2 * i + 1) * col_span / (2 * col_n);
            if u16::from(luma(data, stride, x, y)) > threshold {
                lit += 1;
                if lit * 1000 / col_n > BAR_LIT_PERMILLE {
                    return false;
                }
            }
        }
        true
    };
    let col_is_crisp = |x: usize| -> bool {
        let mut lit = 0usize;
        for i in 0..col_n {
            let y = y0 + (2 * i + 1) * col_span / (2 * col_n);
            if u16::from(luma(data, stride, x, y)) > threshold {
                lit += 1;
                if lit * 1000 / col_n >= CRISP_LIT_PERCENT * 10 {
                    return true;
                }
            }
            let remaining = col_n - 1 - i;
            if (lit + remaining) * 1000 / col_n < CRISP_LIT_PERCENT * 10 {
                return false;
            }
        }
        lit * 1000 / col_n >= CRISP_LIT_PERCENT * 10
    };

    let left = (0..w).take_while(|&i| col_is_bar(i)).count();
    let right = (0..w - left).take_while(|&i| col_is_bar(w - 1 - i)).count();
    Some(Measured {
        rect: Rect { w: (w - left - right) as i64, h: (h - top - bottom) as i64, x: left as i64, y: top as i64 },
        crisp: [
            top > 0 && (top..(top + CRISP_LINES).min(h - bottom)).any(row_is_crisp),
            bottom > 0 && (bottom..(bottom + CRISP_LINES).min(h - top)).any(|i| row_is_crisp(h - 1 - i)),
            left > 0 && (left..(left + CRISP_LINES).min(w - right)).any(col_is_crisp),
            right > 0 && (right..(right + CRISP_LINES).min(w - left)).any(|i| col_is_crisp(w - 1 - i)),
        ],
    })
}

pub const DEBAND_ON_SCORE: f32 = 5.0;
pub const DEBAND_OFF_SCORE: f32 = 3.5;

/// CAMBI-inspired two-scale banding severity score (worst 10% tile pooling).
pub fn banding_score(frame: &Frame<'_>) -> f32 {
    if !frame.fits() || frame.w < 32 || frame.h < 32 {
        return 0.0;
    }
    let (step_x, step_y) = ((frame.w / 320).max(1) * 2, (frame.h / 180).max(1) * 2);
    let (gw, gh) = ((frame.w / step_x).max(1), (frame.h / step_y).max(1));
    if gw < 16 || gh < 16 {
        return 0.0;
    }
    let mut grid = vec![0u8; gw * gh];
    for gy in 0..gh {
        let (y0, y1) = (gy * step_y, (gy * step_y + step_y / 2).min(frame.h - 1));
        for gx in 0..gw {
            let (x0, x1) = (gx * step_x, (gx * step_x + step_x / 2).min(frame.w - 1));
            let sum = frame.luma(x0, y0) as u16
                + frame.luma(x1, y0) as u16
                + frame.luma(x0, y1) as u16
                + frame.luma(x1, y1) as u16;
            grid[gy * gw + gx] = ((sum + 2) / 4) as u8;
        }
    }
    let s1 = scale_banding(&grid, gw, gh);
    let (gw2, gh2) = (gw / 2, gh / 2);
    let s2 = if gw2 >= 12 && gh2 >= 12 {
        let mut g2 = vec![0u8; gw2 * gh2];
        for y in 0..gh2 {
            for x in 0..gw2 {
                let sum = grid[2 * y * gw + 2 * x] as u16
                    + grid[2 * y * gw + 2 * x + 1] as u16
                    + grid[(2 * y + 1) * gw + 2 * x] as u16
                    + grid[(2 * y + 1) * gw + 2 * x + 1] as u16;
                g2[y * gw2 + x] = ((sum + 2) / 4) as u8;
            }
        }
        scale_banding(&g2, gw2, gh2)
    } else {
        0.0
    };
    s1.max(s2)
}

pub fn needs_deband(frame: &Frame<'_>) -> bool {
    banding_score(frame) >= DEBAND_ON_SCORE
}

fn scale_banding(grid: &[u8], w: usize, h: usize) -> f32 {
    const TILE: usize = 8;
    let (tx, ty) = (w.saturating_sub(4) / TILE, h.saturating_sub(4) / TILE);
    if tx == 0 || ty == 0 {
        return 0.0;
    }
    let mut tiles = Vec::with_capacity(tx * ty);
    for by in 0..ty {
        for bx in 0..tx {
            let (mut plateau_steps, mut step_events, mut flat_pixels, mut textured_pixels) = (0.0f32, 0u32, 0u32, 0u32);
            for y in 2 + by * TILE..2 + (by + 1) * TILE {
                let row = y * w;
                for x in 2 + bx * TILE..2 + (bx + 1) * TILE {
                    let (c, l1, r1, u1, d1) = (
                        grid[row + x],
                        grid[row + x - 1],
                        grid[row + x + 1],
                        grid[(y - 1) * w + x],
                        grid[(y + 1) * w + x],
                    );
                    let (l2, r2, u2, d2) =
                        (grid[row + x - 2], grid[row + x + 2], grid[(y - 2) * w + x], grid[(y + 2) * w + x]);
                    let vals = [c, l1, r1, u1, d1, l2, r2, u2, d2];
                    let span = vals.into_iter().max().unwrap() - vals.into_iter().min().unwrap();
                    if span > 14 {
                        textured_pixels += 1;
                    } else if span == 0 {
                        flat_pixels += 1;
                    } else {
                        let is_step = |a: u8, b: u8, opp: u8| c == a && c == b && (2..=8).contains(&c.abs_diff(opp));
                        if is_step(l1, l2, r1) || is_step(r1, r2, l1) || is_step(u1, u2, d1) || is_step(d1, d2, u1) {
                            let jump =
                                c.abs_diff(r1).max(c.abs_diff(l1)).max(c.abs_diff(d1)).max(c.abs_diff(u1)) as f32;
                            let dark_weight = if c < 64 {
                                1.4
                            } else if c < 128 {
                                1.15
                            } else {
                                1.0
                            };
                            plateau_steps += (jump.min(6.0) / 3.0) * dark_weight;
                            step_events += 1;
                        }
                    }
                }
            }
            tiles.push(if textured_pixels > 8 || step_events == 0 || flat_pixels < 4 {
                0.0
            } else {
                let ratio = (flat_pixels as f32 / (TILE * TILE) as f32).min(1.0);
                (plateau_steps * (0.5 + ratio) * 2.4).min(24.0)
            });
        }
    }
    tiles.sort_by(|a, b| b.total_cmp(a));
    let top_n = (tiles.len() / 10).max(1);
    tiles[..top_n].iter().sum::<f32>() / top_n as f32
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn letterboxed(
        w: usize,
        h: usize,
        (v, hz): (usize, usize),
        paint: impl Fn(usize, usize) -> u8,
    ) -> Vec<u8> {
        let mut seed = 0x2545_f491_u32;
        let mut noise = move || {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            (seed % 9) as u8
        };
        let mut out = vec![0; w * h];
        for y in 0..h {
            for x in 0..w {
                let bar = y < v || y >= h - v || x < hz || x >= w - hz;
                out[y * w + x] = if bar { noise() } else { paint(x, y) };
            }
        }
        out
    }

    pub(crate) fn scene(x: usize, y: usize) -> u8 {
        (60 + (x * 7 + y * 13) % 150) as u8
    }

    fn luma(w: usize, h: usize, data: &[u8]) -> Frame<'_> {
        Frame { w, h, stride: w, format: PixelFormat::Luma8, data }
    }

    #[test]
    fn finds_letterbox_pillarbox_windowbox_full_and_black() {
        for (w, h, bars, rect, crisp) in [
            (1920, 1080, (140, 0), Rect { w: 1920, h: 800, x: 0, y: 140 }, [true, true, false, false]),
            (1920, 1080, (0, 240), Rect { w: 1440, h: 1080, x: 240, y: 0 }, [false, false, true, true]),
            (1920, 1080, (60, 100), Rect { w: 1720, h: 960, x: 100, y: 60 }, [true, true, true, true]),
            (1280, 720, (0, 0), Rect { w: 1280, h: 720, x: 0, y: 0 }, [false; 4]),
        ] {
            let data = letterboxed(w, h, bars, scene);
            assert_eq!(detect(&luma(w, h, &data), SDR), Some(Measured { rect, crisp }));
        }
        let black = letterboxed(1280, 720, (0, 0), |_, _| 5);
        assert_eq!(detect(&luma(1280, 720, &black), SDR), None);
    }

    #[test]
    fn dark_specks_limited_range_and_tracker_integration() {
        let night = |x: usize, y: usize| {
            let depth = y.saturating_sub(140);
            if depth < 60 {
                (depth * ((x * 37 + y * 11) % 101) / 160) as u8
            } else {
                scene(x, y)
            }
        };
        let m = detect(&luma(1920, 1080, &letterboxed(1920, 1080, (140, 0), night)), SDR).unwrap();
        assert!((150..180).contains(&m.rect.y) && !m.crisp[0] && m.crisp[1], "{m:?}");

        let mut specks = letterboxed(1920, 1080, (140, 0), scene);
        for x in (0..1920).step_by(400) {
            specks[20 * 1920 + x] = 255;
        }
        assert_eq!(detect(&luma(1920, 1080, &specks), SDR).unwrap().rect.y, 140);

        let limited: Vec<u8> = letterboxed(1920, 1080, (140, 0), scene).into_iter().map(|v| v.max(16)).collect();
        assert_eq!(detect(&luma(1920, 1080, &limited), Levels { black: 16, ..SDR }).unwrap().rect.y, 140);

        use crate::crop::CropTracker;
        let (w, h) = (960, 540);
        let (full, scope, black) =
            (letterboxed(w, h, (0, 0), scene), letterboxed(w, h, (70, 0), scene), letterboxed(w, h, (0, 0), |_, _| 3));
        let mut t = CropTracker::default();
        let shown: Vec<_> = [&full, &full, &scope, &scope, &black, &black, &scope, &full]
            .into_iter()
            .map(|d| {
                t.update_measured(1, (960, 540), (960, 540), detect(&luma(w, h, d), SDR));
                t.bars(1).0
            })
            .collect();
        assert_eq!(shown, [0, 0, 70, 70, 70, 70, 70, 0]);
    }

    #[test]
    fn reads_bgr0_rgb8_and_scales_to_video_pixels() {
        let (w, h, stride) = (640, 360, 640 * 4 + 64);
        let gray = letterboxed(w, h, (45, 0), scene);
        let mut data = vec![0u8; stride * h];
        for y in 0..h {
            for x in 0..w {
                let v = gray[y * w + x];
                data[y * stride + x * 4..][..4].copy_from_slice(&[v, v, v, 0]);
            }
        }
        let frame = Frame { w, h, stride, format: PixelFormat::Bgr0, data: &data };
        assert_eq!(detect(&frame, SDR).unwrap().rect, Rect { w: 640, h: 270, x: 0, y: 45 });
        assert_eq!(detect(&Frame { data: &data[..stride * (h - 1)], ..frame }, SDR), None);

        let rgb: Vec<u8> = letterboxed(w, h, (45, 20), scene).into_iter().flat_map(|v| [v, v, v]).collect();
        let m =
            detect(&Frame { w, h, stride: w * 3, format: PixelFormat::Rgb8, data: &rgb }, levels_for(Some("bt.1886")))
                .unwrap();
        assert_eq!(m.rect, Rect { w: 600, h: 270, x: 20, y: 45 });
        let s = m.scaled((640, 360), (720, 480));
        assert_eq!((s.rect, s.crisp), (Rect { w: 675, h: 360, x: 23, y: 60 }, m.crisp));
        assert_eq!((m.scaled((640, 360), (640, 360)), levels_for(Some("pq"))), (m, HDR));
    }

    #[test]
    fn cambi_distinguishes_banded_gradients_from_clean_and_textured_frames() {
        let (w, h) = (320, 180);
        let black = vec![16u8; w * h];
        assert_eq!(banding_score(&luma(w, h, &black)), 0.0);
        assert!(!needs_deband(&luma(w, h, &black)));

        let textured = letterboxed(w, h, (0, 0), scene);
        assert!(banding_score(&luma(w, h, &textured)) < DEBAND_OFF_SCORE);

        let smooth = letterboxed(w, h, (0, 0), |x, _| (20 + (x / 2).min(180)) as u8);
        assert!(banding_score(&luma(w, h, &smooth)) < DEBAND_ON_SCORE);

        let banded = letterboxed(w, h, (0, 0), |x, _| 16 + ((x / 16) as u8).saturating_mul(4));
        assert!(banding_score(&luma(w, h, &banded)) >= DEBAND_ON_SCORE && needs_deband(&luma(w, h, &banded)));
    }

    #[test]
    fn detect_luma_plane_with_padded_stride_matches_rgb8_exactly() {
        let (w, h, stride) = (640, 360, 704); // 64-byte aligned NV12 stride padding
        let gray = letterboxed(w, h, (45, 20), scene);
        let mut padded_y = vec![0xAAu8; stride * h];
        for y in 0..h {
            padded_y[y * stride..y * stride + w].copy_from_slice(&gray[y * w..(y + 1) * w]);
        }
        let rgb: Vec<u8> = gray.iter().flat_map(|&v| [v, v, v]).collect();
        let from_y = detect_luma_plane(&padded_y, w, h, stride, SDR).unwrap();
        let from_rgb = detect(&Frame { w, h, stride: w * 3, format: PixelFormat::Rgb8, data: &rgb }, SDR).unwrap();
        assert_eq!(from_y, from_rgb);
        assert_eq!(from_y.rect, Rect { w: 600, h: 270, x: 20, y: 45 });
    }

    #[test]
    fn rejects_undersized_stride_and_overflowing_width_without_panicking() {
        let buf = vec![0u8; 64 * 64];
        // stride == 64 < 64 * 4 (Bgr0) and < 64 * 3 (Rgb8): must return 0.0 / None instead of panicking.
        let bad_bgr0 = Frame { w: 64, h: 64, stride: 64, format: PixelFormat::Bgr0, data: &buf };
        let bad_rgb8 = Frame { w: 64, h: 64, stride: 64, format: PixelFormat::Rgb8, data: &buf };
        let zero_stride = Frame { w: 64, h: 64, stride: 0, format: PixelFormat::Luma8, data: &buf };
        let overflow_w = Frame { w: usize::MAX, h: 64, stride: usize::MAX, format: PixelFormat::Bgr0, data: &buf };

        for f in [bad_bgr0, bad_rgb8, zero_stride, overflow_w] {
            assert_eq!(banding_score(&f), 0.0);
            assert!(!needs_deband(&f));
            assert_eq!(detect(&f, SDR), None);
        }
    }
}
