//! Small files that make the next start quick. All of them can be deleted at any time.

use serde::{Serialize, de::DeserializeOwned};
use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_secs())
}

/// A file name for `key`: FNV-1a, which stays the same from one build to the next.
pub fn file_name(key: &str) -> String {
    format!("{:016x}", file_id(key))
}

pub(crate) fn file_id(key: &str) -> u64 {
    key.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| (hash ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3))
}

fn with_dir(path: &Path, mut act: impl FnMut(&Path, &Path) -> std::io::Result<()>) -> std::io::Result<()> {
    let unfinished = path.with_extension(format!("{:x}.part", std::process::id() ^ thread_number()));
    match act(path, &unfinished) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            let folder = path.parent().unwrap_or(Path::new("."));
            std::fs::create_dir_all(folder)?;
            act(path, &unfinished)
        }
        other => other,
    }
}

/// Replaces `path` in one step, so that nobody ever reads half of it.
pub fn write(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    with_dir(path, |path, unfinished| {
        std::fs::write(unfinished, bytes).inspect_err(|_| {
            let _ = std::fs::remove_file(unfinished);
        })?;
        std::fs::rename(unfinished, path).inspect_err(|_| {
            let _ = std::fs::remove_file(unfinished);
        })
    })
}

/// Streams `value` as JSON and replaces `path` in one step.
pub fn write_json<T: Serialize>(path: &Path, value: &T) -> std::io::Result<()> {
    with_dir(path, |path, unfinished| {
        let written = (|| -> std::io::Result<()> {
            let file = File::create(unfinished)?;
            let mut writer = BufWriter::with_capacity(8192, file);
            serde_json::to_writer(&mut writer, value).map_err(std::io::Error::other)?;
            writer.flush()
        })();
        if let Err(error) = written {
            let _ = std::fs::remove_file(unfinished);
            return Err(error);
        }
        std::fs::rename(unfinished, path).inspect_err(|_| {
            let _ = std::fs::remove_file(unfinished);
        })
    })
}

fn thread_number() -> u32 {
    use std::sync::atomic::{AtomicU32, Ordering};
    static NEXT: AtomicU32 = AtomicU32::new(1);
    thread_local!(static OWN: u32 = NEXT.fetch_add(1, Ordering::Relaxed) << 20);
    OWN.with(|own| *own)
}

/// Something of an outside server, with the time it was learned.
#[derive(serde::Serialize, serde::Deserialize)]
pub struct Kept<T> {
    pub saved: u64,
    pub value: T,
}

impl<T> Kept<T> {
    pub fn age(&self) -> u64 {
        now().saturating_sub(self.saved)
    }
}

/// A folder of them, one file for each key.
#[derive(Clone)]
pub struct Folder(PathBuf);

impl Folder {
    pub fn new(folder: PathBuf) -> Self {
        Self(folder)
    }

    fn path(&self, key: &str) -> PathBuf {
        self.0.join(file_name(key)).with_extension("json")
    }

    pub fn load<T: DeserializeOwned>(&self, key: &str) -> Option<Kept<T>> {
        let bytes = std::fs::read(self.path(key)).ok()?;
        serde_json::from_slice(&bytes).inspect_err(|error| tracing::debug!("a kept file is unreadable: {error}")).ok()
    }

    pub fn save<T: Serialize>(&self, key: &str, value: &T) {
        let kept = Kept { saved: now(), value };
        if let Err(error) = write_json(&self.path(key), &kept) {
            tracing::warn!("could not keep a list: {error}");
        }
    }
}

/// Deletes the files of `folder` that were written longest ago until the rest is smaller than `limit`.
pub fn shrink(folder: &Path, limit: u64) {
    let stale_part = Duration::from_secs(60);
    let files = |folder: &Path| std::fs::read_dir(folder).into_iter().flatten().flatten();
    let mut known: Vec<_> = files(folder)
        .filter_map(|entry| {
            let about = entry.metadata().ok().filter(|about| about.is_file())?;
            let modified = about.modified().ok()?;
            let path = entry.path();
            if path.extension().is_some_and(|ext| ext == "part") {
                if modified.elapsed().is_ok_and(|age| age > stale_part) {
                    let _ = std::fs::remove_file(&path);
                }
                return None;
            }
            Some((modified, about.len(), path))
        })
        .collect();
    let mut size: u64 = known.iter().map(|(_, size, _)| size).sum();
    known.sort();
    for (_, bytes, path) in known {
        if size <= limit {
            break;
        }
        if std::fs::remove_file(path).is_ok() {
            size -= bytes;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_kept_comes_back_and_the_oldest_goes_first() {
        let folder = std::env::temp_dir().join(format!("keep-{}", std::process::id()));
        let shelf = Folder::new(folder.clone());
        assert!(shelf.load::<Vec<u32>>("a").is_none());
        shelf.save("a", &vec![1, 2]);
        shelf.save("a", &vec![3]);
        let kept = shelf.load::<Vec<u32>>("a").unwrap();
        assert!(kept.value == [3] && kept.age() < 5);
        assert!(shelf.load::<String>("a").is_none(), "another shape is no reason to fail");

        let old = SystemTime::now() - std::time::Duration::from_secs(60);
        std::fs::File::options().write(true).open(shelf.path("a")).unwrap().set_modified(old).unwrap();
        shelf.save("b", &vec![0; 50]);
        shrink(&folder, 150);
        assert!(shelf.load::<Vec<u32>>("a").is_none() && shelf.load::<Vec<u32>>("b").is_some());
        std::fs::remove_dir_all(folder).unwrap();
    }
}
