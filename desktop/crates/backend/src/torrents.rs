//! Torrents the user's add-ons return, through the engine Polarity had already. It starts with the first
//! one that is played, and gives nothing to others.

use polar_addon::Stream;
use polar_torrent::{Engine, Limits, Options, Request};
pub use polar_torrent::{EpisodeHint, Step};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use tokio::runtime::Handle;
use tokio::sync::OnceCell;

pub struct Torrents {
    /// Where what was fetched stays until the next torrent.
    folder: PathBuf,
    engine: OnceCell<Arc<Engine>>,
    /// Bumped on every `open` and `cancel` so a cancel during cold engine start still wins.
    requested: AtomicU64,
}

/// A torrent that is being played. It ends with this.
pub struct Playing {
    pub url: String,
    engine: Arc<Engine>,
    turn: u64,
    runtime: Handle,
}

impl Drop for Playing {
    fn drop(&mut self) {
        let (engine, turn) = (self.engine.clone(), self.turn);
        self.runtime.spawn(async move { engine.close_if_generation(turn, Limits::default()).await });
    }
}

impl Torrents {
    pub fn new(folder: PathBuf) -> Self {
        Self { folder, engine: OnceCell::new(), requested: AtomicU64::new(0) }
    }

    async fn engine(&self) -> Result<Arc<Engine>, String> {
        let start = async || {
            let options = Options { dht_state: Some(self.folder.with_extension("nodes")), ..Options::default() };
            Engine::start_with(self.folder.clone(), options).await.map(Arc::new)
        };
        self.engine.get_or_try_init(start).await.cloned()
    }

    /// Begins to fetch the file a stream means, in the order it is played, and serves it on this computer.
    /// Whatever played before ends.
    pub async fn open(
        &self,
        stream: &Stream,
        episode: Option<EpisodeHint>,
        tell: impl Fn(Step) + Send + Sync + 'static,
    ) -> Result<Playing, String> {
        let info_hash = stream.info_hash.clone().ok_or("This source is not a torrent.")?;
        let request_id = self.requested.fetch_add(1, Ordering::AcqRel).wrapping_add(1);
        let engine = self.engine().await?;
        if self.requested.load(Ordering::Acquire) != request_id {
            return Err("Opening this torrent was cancelled.".into());
        }
        let turn = engine.reserve_generation();
        if self.requested.load(Ordering::Acquire) != request_id {
            engine.reserve_generation();
            return Err("Opening this torrent was cancelled.".into());
        }
        let mut playing = Playing { url: String::new(), engine, turn, runtime: Handle::current() };
        let hinted = stream.behavior_hints.as_ref().and_then(|hints| hints.get("filename")?.as_str());
        let request = Request {
            info_hash,
            file_idx: stream.file_idx.map(|index| index as usize),
            sources: stream.sources.clone().unwrap_or_default(),
            filename: hinted.map(str::trim).filter(|name| !name.is_empty()).map(str::to_owned),
            episode_hint: episode,
        };
        // Films may be larger than any limit that would make sense for all of them.
        let opened = playing.engine.open_for_generation(turn, &request, Limits::default(), Arc::new(tell)).await?;
        playing.url = opened.url;
        Ok(playing)
    }

    /// Gives up what is still being opened.
    pub fn cancel(&self) {
        self.requested.fetch_add(1, Ordering::AcqRel);
        if let Some(engine) = self.engine.get() {
            engine.reserve_generation();
        }
    }

    pub async fn finish(&self) {
        if let Some(engine) = self.engine.get() {
            engine.shutdown().await;
        }
    }
}

/// How many bytes are still free on the disk of a folder, or of the first folder above it that exists.
pub fn free_room(folder: &Path) -> Option<u64> {
    room(folder).map(|[_, free]| free)
}

/// How large that disk is in bytes, and how much of it is free.
#[cfg(windows)]
pub fn room(folder: &Path) -> Option<[u64; 2]> {
    use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    let folder = folder.ancestors().find(|folder| folder.is_dir())?;
    let (mut free, mut all) = (0, 0);
    let name = windows::core::HSTRING::from(folder);
    // SAFETY: The path ends with a zero and the numbers are written before the call returns.
    unsafe { GetDiskFreeSpaceExW(&name, Some(&mut free), Some(&mut all), None) }.ok()?;
    Some([all, free])
}

#[cfg(unix)]
pub fn room(folder: &Path) -> Option<[u64; 2]> {
    use std::os::unix::ffi::OsStrExt as _;
    let folder = folder.ancestors().find(|folder| folder.is_dir())?;
    let folder = std::ffi::CString::new(folder.as_os_str().as_bytes()).ok()?;
    let mut about = std::mem::MaybeUninit::<libc::statvfs>::zeroed();
    // SAFETY: The path ends with a zero, and all of it is numbers.
    let about = unsafe { (libc::statvfs(folder.as_ptr(), about.as_mut_ptr()) == 0).then(|| about.assume_init()) }?;
    // Their sizes differ between systems.
    #[allow(clippy::unnecessary_cast)]
    Some([about.f_blocks, about.f_bavail].map(|blocks| blocks as u64 * about.f_frsize as u64))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn free_room_is_that_of_the_disk() {
        let below = std::env::temp_dir().join("not").join("there");
        assert!(free_room(&below).is_some_and(|free| free > 0));
        assert!(room(&below).is_some_and(|[all, free]| all > free));
    }
}
