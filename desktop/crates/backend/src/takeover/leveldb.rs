//! What a page kept in a web view of Windows, which is a LevelDB. It is only read, and all of it at once: the last
//! value of each key, wherever that is written.

use anyhow::{Context as _, ensure};
use std::collections::HashMap;
use std::path::Path;
use std::time::{Duration, Instant};

/// The addresses at which the web view had the older app.
const PAGES: [&str; 2] = ["_http://tauri.localhost", "_https://tauri.localhost"];
/// A web view that was just closed still writes for a moment.
const PATIENCE: Duration = Duration::from_secs(3);

const BLOCK: usize = 32 << 10;
const FOOTER: usize = 48;
const MAGIC: [u8; 8] = 0xdb47_7524_8b80_fb57_u64.to_le_bytes();

/// All that the page kept in the web view whose files are in `web`.
pub fn read(web: &Path) -> anyhow::Result<HashMap<String, String>> {
    let folder = web.join("Default").join("Local Storage").join("leveldb");
    if !folder.try_exists()? {
        return Ok(HashMap::new());
    }
    let _lock = wait(&folder.join("LOCK"))?;
    let mut last = Last::default();
    for file in std::fs::read_dir(&folder)? {
        let path = file?.path();
        let kind = path.extension().and_then(|kind| kind.to_str()).unwrap_or_default();
        let read = match kind {
            "ldb" | "sst" => table(&std::fs::read(&path)?, &mut last),
            "log" => log(&std::fs::read(&path)?, &mut last),
            _ => continue,
        };
        // A missing change could revive an older value. Retry before marking the transfer complete.
        read.context("could not read all the settings of the older app")?;
    }
    Ok(last.0.into_iter().filter_map(|(key, (_, value))| Some((name(&key)?, text(&value?)?))).collect())
}

/// Until nobody has it open any more, or for as long as somebody waits for a window.
fn wait(lock: &Path) -> anyhow::Result<Option<std::fs::File>> {
    let start = Instant::now();
    loop {
        match std::fs::File::options().read(true).write(true).open(lock) {
            Ok(file) if file.try_lock().is_ok() => return Ok(Some(file)),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            _ => {}
        }
        if start.elapsed() > PATIENCE {
            anyhow::bail!("the web view is still open");
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// The key a page used, if it is one of ours.
fn name(key: &[u8]) -> Option<String> {
    let page = PAGES.iter().find_map(|page| key.strip_prefix(page.as_bytes())?.strip_prefix(b"\0"));
    text(page?)
}

/// The first byte says how it is written.
fn text(bytes: &[u8]) -> Option<String> {
    match bytes.split_first()? {
        (0, rest) => {
            let units: Vec<_> =
                rest.as_chunks::<2>().0.iter().map(|unit| u16::from_le_bytes([unit[0], unit[1]])).collect();
            Some(String::from_utf16_lossy(&units))
        }
        (1, rest) => Some(rest.iter().map(|letter| char::from(*letter)).collect()),
        _ => None,
    }
}

/// For each key the number of its last change, and the value unless that took it away.
#[derive(Default)]
struct Last(HashMap<Vec<u8>, (u64, Option<Vec<u8>>)>);

impl Last {
    fn hear(&mut self, key: &[u8], number: u64, value: Option<&[u8]>) {
        if self.0.get(key).is_none_or(|(known, _)| *known <= number) {
            self.0.insert(key.to_owned(), (number, value.map(<[u8]>::to_owned)));
        }
    }
}

/// Reads one thing after the other.
struct Bytes<'a>(&'a [u8]);

impl<'a> Bytes<'a> {
    fn take(&mut self, count: usize) -> anyhow::Result<&'a [u8]> {
        let (taken, rest) = self.0.split_at_checked(count).context("it ends too early")?;
        self.0 = rest;
        Ok(taken)
    }

    /// A number of seven bits in each byte, the lowest ones first.
    fn number(&mut self) -> anyhow::Result<usize> {
        let mut number = 0_u64;
        for step in 0..10 {
            let byte = self.take(1)?[0];
            number |= u64::from(byte & 0x7f) << (7 * step).min(63);
            if byte < 0x80 {
                return Ok(usize::try_from(number)?);
            }
        }
        anyhow::bail!("a number does not end")
    }

    fn sized(&mut self) -> anyhow::Result<&'a [u8]> {
        let size = self.number()?;
        self.take(size)
    }
}

fn long(bytes: &[u8]) -> anyhow::Result<u64> {
    Ok(u64::from_le_bytes(bytes.try_into()?))
}

/// A file whose keys are in order. Its end says where the list of its blocks is.
fn table(file: &[u8], last: &mut Last) -> anyhow::Result<()> {
    ensure!(file.len() >= FOOTER && file.ends_with(&MAGIC), "it is no table");
    let mut footer = Bytes(&file[file.len() - FOOTER..]);
    footer.number()?;
    footer.number()?;
    let list = block(file, &mut footer)?;
    let mut places = Vec::new();
    each(&list, |_, place| {
        places.push(place.to_owned());
        Ok(())
    })?;
    for place in places {
        each(&block(file, &mut Bytes(&place))?, |key, value| {
            let (key, end) = key.split_at_checked(key.len().saturating_sub(8)).context("a key is too short")?;
            // The lowest byte says whether it is there or was taken away.
            let end = long(end)?;
            last.hear(key, end >> 8, (end & 0xff == 1).then_some(value));
            Ok(())
        })?;
    }
    Ok(())
}

/// The block at a place, which is where it begins and how long it is.
fn block(file: &[u8], place: &mut Bytes) -> anyhow::Result<Vec<u8>> {
    let (start, size) = (place.number()?, place.number()?);
    let mut from = Bytes(file.get(start..).context("a block is not there")?);
    let bytes = from.take(size)?;
    match from.take(1)?[0] {
        0 => Ok(bytes.to_owned()),
        1 => Ok(snap::raw::Decoder::new().decompress_vec(bytes)?),
        other => anyhow::bail!("a block is packed in way {other}"),
    }
}

/// The keys and values of a block. Each key only has what differs from the one before.
fn each(block: &[u8], mut hear: impl FnMut(&[u8], &[u8]) -> anyhow::Result<()>) -> anyhow::Result<()> {
    let count = block.last_chunk::<4>().context("a block is empty")?;
    let ends = (u32::from_le_bytes(*count) as usize).checked_add(1).and_then(|count| count.checked_mul(4));
    let end = ends.and_then(|ends| block.len().checked_sub(ends)).context("a block is too short")?;
    let (mut from, mut key) = (Bytes(&block[..end]), Vec::new());
    while !from.0.is_empty() {
        let (same, own, size) = (from.number()?, from.number()?, from.number()?);
        ensure!(same <= key.len(), "a key goes on from nothing");
        key.truncate(same);
        key.extend_from_slice(from.take(own)?);
        hear(&key, from.take(size)?)?;
    }
    Ok(())
}

/// The changes that are not in a table yet, in the order they came.
fn log(file: &[u8], last: &mut Last) -> anyhow::Result<()> {
    let mut whole = Vec::new();
    for block in file.chunks(BLOCK) {
        let mut from = Bytes(block);
        while from.0.len() >= 7 {
            let head = from.take(7)?;
            let (size, kind) = (usize::from(u16::from_le_bytes([head[4], head[5]])), head[6]);
            // Whoever wrote it was stopped in the middle, or made room ahead.
            let Ok(part) = from.take(size) else { return Ok(()) };
            match kind {
                1 | 2 => whole = part.to_owned(),
                3 | 4 => whole.extend_from_slice(part),
                _ => break,
            }
            if matches!(kind, 1 | 4) {
                changes(&whole, last)?;
            }
        }
    }
    Ok(())
}

/// Some changes that were made at once.
fn changes(batch: &[u8], last: &mut Last) -> anyhow::Result<()> {
    let mut from = Bytes(batch);
    let first = long(from.take(8)?)?;
    let count = u32::from_le_bytes(from.take(4)?.try_into()?);
    let end = first.checked_add(u64::from(count)).context("invalid sequence of changes")?;
    for number in first..end {
        match from.take(1)?[0] {
            0 => last.hear(from.sized()?, number, None),
            1 => {
                let key = from.sized()?;
                last.hear(key, number, Some(from.sized()?));
            }
            other => anyhow::bail!("a change of kind {other}"),
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::super::tests::{FIXTURES, web};
    use super::*;

    #[test]
    fn all_that_a_page_kept_is_read_as_it_was_last() {
        // Edge wrote it, with two tables, a value that was gone again, and one of somebody else.
        let kept = read(&Path::new(FIXTURES).join("web")).unwrap();
        // The same in another order is the same.
        let value = |text: &str| serde_json::from_str(text).unwrap_or_else(|_| serde_json::Value::from(text));
        let values = |all: &HashMap<String, String>| -> std::collections::BTreeMap<_, _> {
            let own = all.iter().filter(|(name, _)| name.starts_with("polar."));
            own.map(|(name, text)| (name.clone(), value(text))).collect()
        };
        assert_eq!(values(&kept), values(&web()));
        assert!(read(Path::new("not/there")).unwrap().is_empty());
    }

    #[test]
    fn a_broken_table_must_not_look_like_empty_settings() {
        let whole = Path::new(FIXTURES).join("web/Default/Local Storage/leveldb");
        let root = std::env::temp_dir().join(format!("polarity-leveldb-{}", std::process::id()));
        let folder = root.join("Default/Local Storage/leveldb");
        std::fs::create_dir_all(&folder).unwrap();
        for file in std::fs::read_dir(whole).unwrap().flatten() {
            let bytes = std::fs::read(file.path()).unwrap();
            // Cut anywhere, it is read as far as it goes and never ends the app.
            for end in (0..bytes.len()).step_by(bytes.len() / 40 + 1) {
                let mut last = Last::default();
                table(&bytes[..end], &mut last).ok();
                log(&bytes[..end], &mut last).ok();
                let mut turned = bytes.clone();
                turned[end] ^= 0x5a;
                table(&turned, &mut last).ok();
                log(&turned, &mut last).ok();
            }
            std::fs::write(folder.join(file.file_name()), &bytes[..bytes.len() / 2]).unwrap();
        }
        assert!(read(&root).is_err());
        std::fs::remove_dir_all(root).ok();
    }
}
