//! Torrents the user's add-ons return, through the engine Polarity had already. It starts with the first
//! one that is played, and gives nothing to others unless the user turns that on.

use crate::memory::Torrenting;
use polar_addon::Stream;
use polar_torrent::{Engine, Limits, Options, Request};
pub use polar_torrent::{EpisodeHint, Step};
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, PoisonError};
use tokio::runtime::Handle;
use tokio::sync::Mutex;

pub struct Torrents {
    /// Where what was fetched stays until the next torrent.
    folder: PathBuf,
    /// It is another one when others are to get something, or not any more.
    engine: Mutex<Option<Running>>,
    /// The same without waiting.
    running: std::sync::Mutex<Option<Arc<Engine>>>,
    /// Bumped on every `open` and `cancel` so a cancel during cold engine start still wins.
    requested: AtomicU64,
}

struct Running {
    engine: Arc<Engine>,
    gives: bool,
}

impl Torrenting {
    fn limits(&self) -> Limits {
        let bytes = |megabits: u32| NonZeroU32::new(megabits.saturating_mul(1_000_000 / 8));
        Limits {
            cache_bytes: self.most_bytes().unwrap_or(0),
            download_bps: bytes(self.down),
            upload_bps: self.up.and_then(bytes),
            disable_upload: self.up.is_none(),
            keep_sharing: self.up.is_some() && self.keeps_sharing,
        }
    }

    /// How large a file may be, if there is a limit.
    pub fn most_bytes(&self) -> Option<u64> {
        (self.room > 0).then_some(u64::from(self.room) * 1_000_000_000)
    }
}

/// A torrent that is being played. It ends with this.
pub struct Playing {
    pub url: String,
    engine: Arc<Engine>,
    turn: u64,
    limits: Limits,
    runtime: Handle,
}

impl Drop for Playing {
    fn drop(&mut self) {
        let (engine, turn, limits) = (self.engine.clone(), self.turn, self.limits);
        self.runtime.spawn(async move { engine.close_if_generation(turn, limits).await });
    }
}

impl Torrents {
    pub fn new(folder: PathBuf) -> Self {
        Self { folder, engine: Mutex::default(), running: Default::default(), requested: AtomicU64::new(0) }
    }

    /// The engine that gives to others, or the one that can't.
    async fn engine(&self, gives: bool) -> Result<Arc<Engine>, String> {
        let mut running = self.engine.lock().await;
        if let Some(known) = running.as_ref().filter(|known| known.gives == gives) {
            return Ok(known.engine.clone());
        }
        if let Some(old) = running.take() {
            old.engine.shutdown().await;
        }
        let nodes = Some(self.folder.with_extension("nodes"));
        let options = Options { dht_state: nodes, disable_upload: !gives, ..Options::default() };
        let engine = Engine::start_with(self.folder.clone(), options).await.map(Arc::new)?;
        *self.running() = Some(engine.clone());
        *running = Some(Running { engine: engine.clone(), gives });
        Ok(engine)
    }

    fn running(&self) -> std::sync::MutexGuard<'_, Option<Arc<Engine>>> {
        self.running.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Begins to fetch the file a stream means, in the order it is played, and serves it on this computer.
    /// Whatever played before ends.
    pub async fn open(
        &self,
        stream: &Stream,
        episode: Option<EpisodeHint>,
        wishes: Torrenting,
        tell: impl Fn(Step) + Send + Sync + 'static,
    ) -> Result<Playing, String> {
        let info_hash = stream.info_hash.clone().ok_or("This source is not a torrent.")?;
        let request_id = self.requested.fetch_add(1, Ordering::AcqRel).wrapping_add(1);
        let engine = self.engine(wishes.up.is_some()).await?;
        if self.requested.load(Ordering::Acquire) != request_id {
            return Err("Opening this torrent was cancelled.".into());
        }
        let turn = engine.reserve_generation();
        if self.requested.load(Ordering::Acquire) != request_id {
            engine.reserve_generation();
            return Err("Opening this torrent was cancelled.".into());
        }
        let mut playing =
            Playing { url: String::new(), engine, turn, limits: wishes.limits(), runtime: Handle::current() };
        let hinted = stream.behavior_hints.as_ref().and_then(|hints| hints.get("filename")?.as_str());
        let request = Request {
            info_hash,
            file_idx: stream.file_idx.map(|index| index as usize),
            sources: stream.sources.clone().unwrap_or_default(),
            filename: hinted.map(str::trim).filter(|name| !name.is_empty()).map(str::to_owned),
            episode_hint: episode,
        };
        let opened = playing.engine.open_for_generation(turn, &request, playing.limits, Arc::new(tell)).await?;
        playing.url = opened.url;
        Ok(playing)
    }

    /// Gives up what is still being opened.
    pub fn cancel(&self) {
        self.requested.fetch_add(1, Ordering::AcqRel);
        if let Some(engine) = self.running().as_ref() {
            engine.reserve_generation();
        }
    }

    pub async fn finish(&self) {
        let engine = self.running().take();
        if let Some(engine) = engine {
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
    fn nothing_goes_out_unless_somebody_wants_that() {
        let plain = Torrenting::default().limits();
        assert_eq!(plain, Limits::default());
        assert!(plain.disable_upload);
        let kept = Torrenting { keeps_sharing: true, ..Torrenting::default() }.limits();
        assert!(kept.disable_upload && !kept.keep_sharing, "there is nothing to go on with");
        let own = Torrenting { room: 20, down: 8, up: Some(4), keeps_sharing: true }.limits();
        let speeds = [own.download_bps, own.upload_bps].map(|speed| speed.map(NonZeroU32::get));
        assert_eq!((own.cache_bytes, speeds), (20_000_000_000, [Some(1_000_000), Some(500_000)]));
        assert!(own.keep_sharing && !own.disable_upload);
        let free = Torrenting { up: Some(0), ..Torrenting::default() }.limits();
        assert!(!free.disable_upload && free.upload_bps.is_none());
    }

    #[test]
    fn free_room_is_that_of_the_disk() {
        let below = std::env::temp_dir().join("not").join("there");
        assert!(free_room(&below).is_some_and(|free| free > 0));
        assert!(room(&below).is_some_and(|[all, free]| all > free));
    }
}
