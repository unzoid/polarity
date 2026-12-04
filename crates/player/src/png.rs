//! Reads the PNG screenshots the pre-roll probe has mpv write
//! (docs/autocrop.md §3). mpv's JSON IPC can't carry `screenshot-raw`'s
//! bytes, so the probe asks for files with `--screenshot-png-compression=0`:
//! the image data is then stored, not compressed (zlib's level 0), and
//! reading it takes only undoing PNG's per-line filters. Anything else
//! (compressed data, interlacing, 16-bit or palette pixels) is `None`, and
//! the probe goes without that reading.

use crate::bars::{Frame, PixelFormat};

/// A decoded picture, 3 bytes (red, green, blue) per pixel, no padding.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Image {
    pub w: usize,
    pub h: usize,
    pub rgb: Vec<u8>,
}

impl Image {
    /// The picture as [`bars::detect`](crate::bars::detect) reads it.
    pub fn frame(&self) -> Frame<'_> {
        Frame { w: self.w, h: self.h, stride: self.w * 3, format: PixelFormat::Rgb8, data: &self.rgb }
    }
}

/// Larger pictures than this (pixels) aren't screenshots of a video.
const MAX_PIXELS: usize = 8192 * 8192;

/// Zero-copy cursor across a PNG's `IDAT` chunk payloads.
struct IdatCursor<'a> {
    chunks: Vec<&'a [u8]>,
    idx: usize,
    pos: usize,
}

impl<'a> IdatCursor<'a> {
    fn read_byte(&mut self) -> Option<u8> {
        while self.idx < self.chunks.len() {
            let chunk = self.chunks[self.idx];
            if self.pos < chunk.len() {
                let b = chunk[self.pos];
                self.pos += 1;
                return Some(b);
            }
            self.idx += 1;
            self.pos = 0;
        }
        None
    }

    fn read_exact(&mut self, mut dst: &mut [u8]) -> Option<()> {
        while !dst.is_empty() {
            while self.idx < self.chunks.len() && self.pos >= self.chunks[self.idx].len() {
                self.idx += 1;
                self.pos = 0;
            }
            let chunk = *self.chunks.get(self.idx)?;
            let take = dst.len().min(chunk.len() - self.pos);
            dst[..take].copy_from_slice(&chunk[self.pos..self.pos + take]);
            self.pos += take;
            dst = &mut dst[take..];
        }
        Some(())
    }
}

/// Streams uncompressed (stored) zlib blocks directly out of `IDAT` chunks
/// without allocating intermediate `zlib` or `raw` full-frame buffers.
struct StoredStream<'a> {
    idat: IdatCursor<'a>,
    block_rem: usize,
    final_block: bool,
}

impl<'a> StoredStream<'a> {
    fn new(mut idat: IdatCursor<'a>) -> Option<Self> {
        let cmf = idat.read_byte()?;
        let flg = idat.read_byte()?;
        if cmf & 0x0f != 8 || (u16::from(cmf) << 8 | u16::from(flg)) % 31 != 0 || flg & 0x20 != 0 {
            return None;
        }
        Some(Self { idat, block_rem: 0, final_block: false })
    }

    fn next_block(&mut self) -> Option<bool> {
        if self.final_block {
            return Some(false);
        }
        let head = self.idat.read_byte()?;
        if head & 0b110 != 0 {
            return None;
        }
        let mut hdr = [0u8; 4];
        self.idat.read_exact(&mut hdr)?;
        let len = u16::from_le_bytes([hdr[0], hdr[1]]);
        let nlen = u16::from_le_bytes([hdr[2], hdr[3]]);
        if len != !nlen {
            return None;
        }
        self.block_rem = usize::from(len);
        self.final_block = (head & 1) == 1;
        Some(true)
    }

    fn read_byte(&mut self) -> Option<u8> {
        let mut b = [0u8; 1];
        self.read_exact(&mut b)?;
        Some(b[0])
    }

    fn read_exact(&mut self, mut dst: &mut [u8]) -> Option<()> {
        while !dst.is_empty() {
            while self.block_rem == 0 {
                if !self.next_block()? {
                    return None;
                }
            }
            let take = dst.len().min(self.block_rem);
            self.idat.read_exact(&mut dst[..take])?;
            self.block_rem -= take;
            dst = &mut dst[take..];
        }
        Some(())
    }

    /// Ensure the stream finishes cleanly on a final block with no extra payload bytes.
    fn finish(mut self) -> Option<()> {
        if self.block_rem != 0 {
            return None;
        }
        while !self.final_block {
            if !self.next_block()? || self.block_rem != 0 {
                return None;
            }
        }
        Some(())
    }
}

/// Decode a PNG whose data is stored uncompressed; see the module notes.
pub fn decode_stored(file: &[u8]) -> Option<Image> {
    let mut rest = file.strip_prefix(b"\x89PNG\r\n\x1a\n")?;
    let mut header = None;
    let mut chunks = Vec::new();
    let mut idat_bytes = 0usize;
    while rest.len() >= 12 {
        let len = u32::from_be_bytes(rest[..4].try_into().ok()?) as usize;
        let kind = &rest[4..8];
        let data = rest.get(8..8usize.checked_add(len)?)?;
        match kind {
            b"IHDR" if data.len() == 13 => header = Some(data),
            b"IDAT" => {
                idat_bytes = idat_bytes.checked_add(data.len())?;
                chunks.push(data);
            }
            b"IEND" => break,
            _ => {}
        }
        rest = rest.get(12usize.checked_add(len)?..)?;
    }
    let h = header?;
    let (w, ht) =
        (u32::from_be_bytes(h[0..4].try_into().ok()?) as usize, u32::from_be_bytes(h[4..8].try_into().ok()?) as usize);
    let channels = match (h[8], h[9]) {
        (8, 0) => 1, // gray
        (8, 2) => 3, // RGB
        (8, 4) => 2, // gray and alpha
        (8, 6) => 4, // RGBA
        _ => return None,
    };
    if w == 0 || ht == 0 || w.checked_mul(ht)? > MAX_PIXELS || h[10] != 0 || h[11] != 0 || h[12] != 0 {
        return None;
    }
    let line = w.checked_mul(channels)?;
    let expected_raw = ht.checked_mul(line.checked_add(1)?)?;
    // Never allocate for a header claiming far more pixels than the stored IDAT data can hold.
    if expected_raw > idat_bytes {
        return None;
    }
    let mut stream = StoredStream::new(IdatCursor { chunks, idx: 0, pos: 0 })?;
    let mut rgb = Vec::with_capacity(w.checked_mul(ht)?.checked_mul(3)?);
    // Reusable single-row scratch buffers (allocated lazily only if non-filter-0 or non-RGB).
    let mut raw_row: Vec<u8> = Vec::new();
    let mut prev_opt: Option<Vec<u8>> = None;
    let mut cur: Vec<u8> = Vec::new();
    // Tracks whether the immediately preceding row sits directly at the tail of `rgb` (filter 0, RGB).
    let mut prev_in_rgb = false;

    for _ in 0..ht {
        let kind = stream.read_byte()?;
        if kind == 0 && channels == 3 {
            let start = rgb.len();
            rgb.resize(start + line, 0);
            stream.read_exact(&mut rgb[start..])?;
            prev_in_rgb = true;
            prev_opt = None;
            continue;
        }
        if raw_row.len() != line {
            raw_row.resize(line, 0);
        }
        stream.read_exact(&mut raw_row)?;
        let prev: &[u8] = if prev_in_rgb {
            &rgb[rgb.len() - line..]
        } else {
            prev_opt.get_or_insert_with(|| vec![0u8; line]).as_slice()
        };
        if cur.len() != line {
            cur.resize(line, 0);
        }
        unfilter(kind, &raw_row, prev, &mut cur, channels)?;
        match channels {
            1 | 2 => cur.chunks_exact(channels).for_each(|px| rgb.extend_from_slice(&[px[0]; 3])),
            3 => rgb.extend_from_slice(&cur),
            _ => cur.as_chunks::<4>().0.iter().for_each(|px| rgb.extend_from_slice(&px[..3])),
        }
        prev_in_rgb = false;
        let next_prev = prev_opt.take().unwrap_or_else(|| vec![0u8; line]);
        prev_opt = Some(cur);
        cur = next_prev;
    }
    stream.finish()?;
    Some(Image { w, h: ht, rgb })
}

/// Undo one line's PNG filter (`kind`) into `out`, given the line above.
fn unfilter(kind: u8, line: &[u8], prev: &[u8], out: &mut [u8], bpp: usize) -> Option<()> {
    for i in 0..line.len() {
        let a = if i >= bpp { out[i - bpp] } else { 0 };
        let b = prev[i];
        let c = if i >= bpp { prev[i - bpp] } else { 0 };
        let predicted = match kind {
            0 => 0,
            1 => a,
            2 => b,
            3 => ((u16::from(a) + u16::from(b)) / 2) as u8,
            4 => paeth(a, b, c),
            _ => return None,
        };
        out[i] = line[i].wrapping_add(predicted);
    }
    Some(())
}

fn paeth(a: u8, b: u8, c: u8) -> u8 {
    let p = i16::from(a) + i16::from(b) - i16::from(c);
    let (pa, pb, pc) = ((p - i16::from(a)).abs(), (p - i16::from(b)).abs(), (p - i16::from(c)).abs());
    if pa <= pb && pa <= pc {
        a
    } else if pb <= pc {
        b
    } else {
        c
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A PNG as mpv writes one at compression 0: `channels` 8-bit samples a
    /// pixel, line `y` filtered with `filters[y % len]`, the data stored in
    /// zlib blocks of at most `block` bytes and split over IDATs of `idat`.
    fn encode(w: usize, h: usize, channels: usize, px: &[u8], filters: &[u8], block: usize, idat: usize) -> Vec<u8> {
        let line = w * channels;
        let mut raw = Vec::new();
        for y in 0..h {
            let kind = filters[y % filters.len()];
            raw.push(kind);
            let cur = &px[y * line..][..line];
            let zero = vec![0; line];
            let prev = if y > 0 { &px[(y - 1) * line..][..line] } else { &zero[..] };
            for i in 0..line {
                let a = if i >= channels { cur[i - channels] } else { 0 };
                let c = if i >= channels { prev[i - channels] } else { 0 };
                let predicted = match kind {
                    0 => 0,
                    1 => a,
                    2 => prev[i],
                    3 => ((u16::from(a) + u16::from(prev[i])) / 2) as u8,
                    _ => paeth(a, prev[i], c),
                };
                raw.push(cur[i].wrapping_sub(predicted));
            }
        }
        let mut zlib = vec![0x78, 0x01];
        let blocks: Vec<&[u8]> = raw.chunks(block).collect();
        for (i, b) in blocks.iter().enumerate() {
            zlib.push(u8::from(i + 1 == blocks.len()));
            zlib.extend_from_slice(&(b.len() as u16).to_le_bytes());
            zlib.extend_from_slice(&(!(b.len() as u16)).to_le_bytes());
            zlib.extend_from_slice(b);
        }
        zlib.extend_from_slice(&[0; 4]); // adler-32, not checked
        let color = match channels {
            1 => 0,
            2 => 4,
            3 => 2,
            _ => 6,
        };
        let mut ihdr = Vec::new();
        ihdr.extend_from_slice(&(w as u32).to_be_bytes());
        ihdr.extend_from_slice(&(h as u32).to_be_bytes());
        ihdr.extend_from_slice(&[8, color, 0, 0, 0]);
        let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
        let mut chunk = |kind: &[u8], data: &[u8]| {
            out.extend_from_slice(&(data.len() as u32).to_be_bytes());
            out.extend_from_slice(kind);
            out.extend_from_slice(data);
            out.extend_from_slice(&[0; 4]); // crc, not checked
        };
        chunk(b"IHDR", &ihdr);
        chunk(b"tEXt", b"Software\0mpv");
        for part in zlib.chunks(idat) {
            chunk(b"IDAT", part);
        }
        chunk(b"IEND", &[]);
        out
    }

    fn picture(w: usize, h: usize, channels: usize) -> Vec<u8> {
        (0..w * h * channels).map(|i| ((i * 37) ^ (i / 7)) as u8).collect()
    }

    #[test]
    fn reads_every_filter_across_blocks_and_chunks() {
        let (w, h) = (33, 20);
        let px = picture(w, h, 3);
        let png = encode(w, h, 3, &px, &[0, 1, 2, 3, 4], 100, 64);
        assert_eq!(decode_stored(&png), Some(Image { w, h, rgb: px }));
    }

    #[test]
    fn gray_and_alpha_become_rgb() {
        let (w, h) = (9, 4);
        let gray = picture(w, h, 1);
        let img = decode_stored(&encode(w, h, 1, &gray, &[4, 1], 1000, 1000)).unwrap();
        assert_eq!(img.rgb, gray.iter().flat_map(|&v| [v; 3]).collect::<Vec<_>>());
        let rgba = picture(w, h, 4);
        let img = decode_stored(&encode(w, h, 4, &rgba, &[3], 50, 1000)).unwrap();
        assert_eq!(img.rgb, rgba.chunks(4).flat_map(|p| p[..3].to_vec()).collect::<Vec<_>>());
    }

    #[test]
    fn compressed_or_broken_files_are_none() {
        let (w, h) = (16, 8);
        let px = picture(w, h, 3);
        let png = encode(w, h, 3, &px, &[0], 1000, 1000);
        // The first block's header sits right after the 2-byte zlib header in the only IDAT.
        let idat = png.windows(4).position(|c| c == b"IDAT").unwrap() + 4;
        let mut fixed = png.clone();
        fixed[idat + 2] = 0b011; // final, fixed Huffman codes
        assert_eq!(decode_stored(&fixed), None);
        assert_eq!(decode_stored(&png[..png.len() - 40]), None, "cut short");
        assert_eq!(decode_stored(&png[1..]), None, "not a PNG");
        let mut sixteen = png.clone();
        let ihdr = png.windows(4).position(|c| c == b"IHDR").unwrap() + 4;
        sixteen[ihdr + 8] = 16;
        assert_eq!(decode_stored(&sixteen), None, "16-bit samples");
        let mut huge = png.clone();
        huge[ihdr..ihdr + 8].copy_from_slice(&[0, 0, 0x20, 0, 0, 0, 0x20, 0]);
        assert_eq!(decode_stored(&huge), None, "a header far larger than its data");
        let mut long = png.clone();
        long[idat - 8..idat - 4].copy_from_slice(&[0xff; 4]);
        assert_eq!(decode_stored(&long), None, "a chunk longer than the file");
    }

    #[test]
    fn a_letterboxed_screenshot_reaches_the_detector() {
        use crate::bars::{detect, tests::letterboxed, tests::scene, SDR};
        use crate::crop::Rect;
        let (w, h) = (480, 270);
        let rgb: Vec<u8> = letterboxed(w, h, (35, 0), scene).into_iter().flat_map(|v| [v, v / 2, v]).collect();
        let img = decode_stored(&encode(w, h, 3, &rgb, &[4], 65535, 8192)).unwrap();
        assert_eq!(detect(&img.frame(), SDR).unwrap().rect, Rect { w: 480, h: 200, x: 0, y: 35 });
    }
}
