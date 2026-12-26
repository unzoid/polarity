//! Decode the last opening screen from the ordinary disk cache while the window opens.
//! A hint is just a cache file number and a size. It can never make a network request.

use super::{Fit, LARGEST_FILE, Picture, WASH, draw};
use crate::backend::Backend;
use crate::keep;
use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use tokio::sync::oneshot;

// Cap both the number of speculative reads and the memory for the decoded BGRA pixels (32 MiB).
const COUNT: usize = 24;
const PIXELS: u64 = 8 << 20;
type Hint = (u64, Fit);

#[derive(Default)]
struct Hints {
    items: Vec<Hint>,
    pixels: u64,
}

impl Hints {
    fn add(&mut self, hint: Hint) -> bool {
        let (width, height) = match hint.1 {
            Fit::Cover { width, height } | Fit::Veiled { width, height } | Fit::Logo { width, height } => {
                (width, height)
            }
            Fit::Wash { .. } => WASH,
            Fit::Blurred => (192, 108),
            Fit::Whole | Fit::Icon { .. } => return false,
        };
        if !(1..=8192).contains(&width) || !(1..=8192).contains(&height) {
            return false;
        }
        let pixels = self.pixels + u64::from(width) * u64::from(height);
        if pixels > PIXELS || self.items.len() >= COUNT || self.items.contains(&hint) {
            return false;
        }
        self.pixels = pixels;
        self.items.push(hint);
        true
    }

    fn read(path: &Path) -> Option<Self> {
        let items: Vec<Hint> = serde_json::from_slice(&read_file(path, 8192)?).ok()?;
        let mut hints = Self::default();
        for item in items {
            hints.add(item);
        }
        Some(hints)
    }
}

fn read_file(path: &Path, limit: usize) -> Option<Vec<u8>> {
    let file = std::fs::File::open(path).ok()?;
    let meta = file.metadata().ok()?;
    if !meta.is_file() || meta.len() > limit as u64 {
        return None;
    }
    let mut bytes = Vec::with_capacity(meta.len() as usize);
    file.take(limit as u64).read_to_end(&mut bytes).ok()?;
    Some(bytes)
}

pub struct Opening {
    path: PathBuf,
    previous: Hints,
    current: Hints,
    pending: HashMap<Hint, oneshot::Receiver<Picture>>,
}

pub enum Prepared {
    Ready(Picture),
    Pending(oneshot::Receiver<Picture>),
}

impl Opening {
    /// Called on the worker that opens the library. Stale and missing entries are harmless.
    pub fn prepare(backend: &Backend) -> Self {
        let pictures = &backend.pictures;
        let path = pictures.folder.join("opening.json");
        let previous = Hints::read(&path).unwrap_or_default();
        let mut pending = HashMap::new();
        for &(key, fit) in &previous.items {
            let (send, receive) = oneshot::channel();
            pending.insert((key, fit), receive);
            let file = pictures.folder.join(format!("{key:016x}"));
            let decoders = pictures.decoders.clone();
            backend.spawn(async move {
                let Ok(turn) = decoders.acquire_owned().await else { return };
                tokio::task::spawn_blocking(move || {
                    let _turn = turn;
                    if !send.is_closed()
                        && let Some(bytes) = read_file(&file, LARGEST_FILE)
                        && let Ok(picture) = draw(&bytes, fit)
                    {
                        let _ = send.send(picture);
                    }
                });
            });
        }
        Self { path, previous, current: Hints::default(), pending }
    }

    /// Only a view that asks for this very picture in this size may use it.
    pub fn request(&mut self, url: &str, fit: Fit) -> Option<Prepared> {
        if !url.starts_with("https://") && !url.starts_with("http://") {
            return None;
        }
        let hint = (keep::file_id(url), fit);
        self.current.add(hint);
        let mut job = self.pending.remove(&hint)?;
        match job.try_recv() {
            Ok(picture) => Some(Prepared::Ready(picture)),
            Err(oneshot::error::TryRecvError::Empty) => Some(Prepared::Pending(job)),
            // A cache miss completes the receiver. Polling it again would panic.
            Err(oneshot::error::TryRecvError::Closed) => None,
        }
    }

    /// Drop any unclaimed pictures and save just the sizes needed this time.
    pub fn finish(self, backend: &Backend) {
        let Self { path, current, previous, .. } = self;
        if !current.items.is_empty() && current.items != previous.items {
            backend.runtime.spawn_blocking(move || keep::write_json(&path, &current.items));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::folders::Folders;

    const CARD: Fit = Fit::Cover { width: 120, height: 80 };

    fn receive(prepared: Option<Prepared>) -> Option<Picture> {
        match prepared? {
            Prepared::Ready(picture) => Some(picture),
            Prepared::Pending(job) => job.blocking_recv().ok(),
        }
    }

    #[test]
    fn a_missed_read_before_the_first_frame_falls_back_to_normal_loading() {
        let address = "https://example.invalid/card";
        let (send, job) = oneshot::channel();
        let mut opening = Opening {
            path: PathBuf::new(),
            previous: Hints::default(),
            current: Hints::default(),
            pending: HashMap::from([((keep::file_id(address), CARD), job)]),
        };
        drop(send);
        assert!(opening.request(address, CARD).is_none());
    }

    #[test]
    fn speculative_work_is_bounded_even_for_bad_hints() {
        let mut hints = Hints::default();
        assert!(!hints.add((0, Fit::Whole)));
        assert!(!hints.add((0, Fit::Logo { width: 0, height: 16 })));
        assert!(!hints.add((0, Fit::Cover { width: u32::MAX, height: u32::MAX })));
        assert!(hints.add((0, Fit::Cover { width: 4096, height: 2048 })));
        assert!(!hints.add((1, CARD)));
        let mut hints = Hints::default();
        for id in 0..COUNT as u64 {
            assert!(hints.add((id, CARD)));
            assert!(!hints.add((id, CARD)));
        }
        assert!(!hints.add((COUNT as u64, CARD)));
    }

    #[test]
    fn only_a_matching_cached_picture_can_be_claimed() {
        let root = std::env::temp_dir().join(format!("polarity-opening-{}", std::process::id()));
        let backend = Backend::open(Folders::under(root.clone()), polar_app::ArcSecretStore::unavailable()).unwrap();
        let path = backend.pictures.folder.join("opening.json");
        let address = "https://example.invalid/card";
        let key = keep::file_id(address);
        let file = backend.pictures.folder.join(keep::file_name(address));
        keep::write(&path, b"broken").unwrap();
        assert!(Hints::read(&path).is_none());
        keep::write(&path, &[b' '; 8193]).unwrap();
        assert!(read_file(&path, 8192).is_none());
        keep::write_json(&path, &[(key, CARD)]).unwrap();
        let original = include_bytes!("../../art/clouds.jpg");
        keep::write(&file, original).unwrap();
        let mut opening = Opening::prepare(&backend);
        assert!(opening.request("file:local", CARD).is_none());
        assert!(opening.request("film:local", CARD).is_none());
        assert!(opening.current.items.is_empty());
        assert!(opening.request(address, Fit::Logo { width: 120, height: 80 }).is_none());
        let picture = receive(opening.request(address, CARD)).unwrap();
        assert_eq!(picture, draw(original, CARD).unwrap());
        assert!(opening.request(address, CARD).is_none());
        std::fs::remove_file(&file).unwrap();
        let mut missing = Opening::prepare(&backend);
        assert!(receive(missing.request(address, CARD)).is_none());
        drop(backend);
        let _ = std::fs::remove_dir_all(root);
    }
}
