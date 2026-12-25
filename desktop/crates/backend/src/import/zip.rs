//! The texts in a zip file. Nothing in one is trusted.

use flate2::read::DeflateDecoder;
use std::io::Read as _;

const MOST_FILES: usize = 10_000;
const LARGEST: usize = 32 * 1024 * 1024;
const LARGEST_OF_ALL: usize = 64 * 1024 * 1024;
const END: usize = 22;

fn short(bytes: &[u8], at: usize) -> Option<usize> {
    Some(usize::from(u16::from_le_bytes(bytes.get(at..at + 2)?.try_into().ok()?)))
}

fn long(bytes: &[u8], at: usize) -> Option<usize> {
    usize::try_from(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?)).ok()
}

/// The files whose path is `wanted`, with their paths. `None` if it is no zip file or a broken one.
pub fn texts(bytes: &[u8], wanted: impl Fn(&str) -> bool) -> Option<Vec<(String, String)>> {
    let last = bytes.len().checked_sub(END)?;
    // A comment can follow the end.
    let end = (last.saturating_sub(0xffff)..=last).rev().find(|at| bytes[*at..].starts_with(b"PK\x05\x06"))?;
    let (count, mut at) = (short(bytes, end + 10)?, long(bytes, end + 16)?);
    if count > MOST_FILES {
        return None;
    }
    let mut left = LARGEST_OF_ALL;
    let mut all = Vec::new();
    for _ in 0..count {
        if !bytes.get(at..)?.starts_with(b"PK\x01\x02") {
            return None;
        }
        let (flags, method, packed) = (short(bytes, at + 8)?, short(bytes, at + 10)?, long(bytes, at + 20)?);
        let (name, local) = (short(bytes, at + 28)?, long(bytes, at + 42)?);
        let path = String::from_utf8_lossy(bytes.get(at + 46..at + 46 + name)?).into_owned();
        at += 46 + name + short(bytes, at + 30)? + short(bytes, at + 32)?;
        let is_locked = flags & 1 != 0;
        if is_locked || !wanted(&path) {
            continue;
        }
        if !bytes.get(local..)?.starts_with(b"PK\x03\x04") {
            return None;
        }
        let start = local + 30 + short(bytes, local + 26)? + short(bytes, local + 28)?;
        let body = bytes.get(start..start.checked_add(packed)?)?;
        let most = left.min(LARGEST);
        let mut text = Vec::new();
        match method {
            0 => text.extend_from_slice(body),
            8 => drop(DeflateDecoder::new(body).take(most as u64 + 1).read_to_end(&mut text).ok()?),
            _ => continue,
        }
        if text.len() > most {
            return None;
        }
        left -= text.len();
        all.push((path, String::from_utf8_lossy(&text).into_owned()));
    }
    Some(all)
}

#[cfg(test)]
pub fn zip(files: &[(&str, &str)]) -> Vec<u8> {
    use std::io::Write as _;
    let (mut all, mut index) = (Vec::new(), Vec::new());
    for (path, text) in files {
        let mut packed = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::default());
        packed.write_all(text.as_bytes()).unwrap();
        let packed = packed.finish().unwrap();
        let sizes = [(packed.len() as u32).to_le_bytes(), (text.len() as u32).to_le_bytes()].concat();
        let name = (path.len() as u16).to_le_bytes();
        index.extend(
            [b"PK\x01\x02".as_slice(), &[20, 0, 20, 0, 0, 0, 8, 0, 0, 0, 0, 0, 0, 0, 0, 0], &sizes, &name, &[0; 12]]
                .concat(),
        );
        index.extend((all.len() as u32).to_le_bytes());
        index.extend(path.as_bytes());
        all.extend(
            [
                b"PK\x03\x04".as_slice(),
                &[20, 0, 0, 0, 8, 0, 0, 0, 0, 0, 0, 0, 0, 0],
                &sizes,
                &name,
                &[0; 2],
                path.as_bytes(),
                &packed,
            ]
            .concat(),
        );
    }
    let (start, count) = ((all.len() as u32).to_le_bytes(), (files.len() as u16).to_le_bytes());
    let size = (index.len() as u32).to_le_bytes();
    all.extend(index);
    all.extend([b"PK\x05\x06".as_slice(), &[0; 4], &count, &count, &size, &start, &[0; 2]].concat());
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_is_wanted_is_read() {
        let bytes = zip(&[("a/one.csv", "Name\nOne"), ("two.txt", "no")]);
        assert_eq!(texts(&bytes, |path| path.ends_with(".csv")), Some(vec![("a/one.csv".into(), "Name\nOne".into())]));
    }

    #[test]
    fn a_broken_one_is_refused() {
        let bytes = zip(&[("one.csv", "Name\nOne")]);
        assert_eq!(texts(b"PK", |_| true), None);
        for end in 0..bytes.len() {
            assert_eq!(texts(&bytes[..end], |_| true), None, "{end}");
        }
        for at in 0..bytes.len() {
            let mut other = bytes.clone();
            other[at] ^= 0xff;
            texts(&other, |_| true);
        }
    }
}
