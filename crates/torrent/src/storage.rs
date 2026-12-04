//! Streaming-oriented `librqbit` storage backend.
//!
//! Compared with `librqbit`'s default `FilesystemStorage`:
//! - **Lazy file creation**: only creates/opens files when bytes are actually written, avoiding
//!   hundreds of synchronous file-create syscalls on multi-file torrents.
//! - **Piece-level write coalescing**: stages incoming 16 KiB chunks in a bounded per-piece RAM
//!   buffer, lets SHA-1 `check_piece()` hash straight from RAM (0 disk reads), and flushes each
//!   verified piece to disk in a single contiguous write (`on_piece_completed`) — 64x–256x fewer
//!   disk write syscalls and zero disk writes for corrupt pieces.
//! - **Bounded hot RAM read cache**: promotes verified pieces into a bounded LRU so `FileStream`
//!   reads sequential playback data directly from memory with zero disk syscalls or Windows kernel
//!   handle lock contention.
//! - **Non-sparse zero-fill guard**: marks newly created Windows files sparse before writing and
//!   never eagerly pre-allocates gigabytes via `set_len` during initialization.

use std::collections::{HashMap, HashSet, VecDeque};
use std::fs::{File, OpenOptions};
use std::io::{self, IoSlice};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError, RwLock};

use anyhow::{Context, bail};
use librqbit::storage::{BoxStorageFactory, StorageFactory, StorageFactoryExt, TorrentStorage};
use librqbit::{FileInfos, ManagedTorrentShared, TorrentMetadata};
use librqbit_core::lengths::{Lengths, ValidPieceIndex};

/// Maximum RAM used to stage in-flight (unverified) pieces before spilling to disk.
const MAX_STAGING_BYTES: usize = if cfg!(target_os = "android") { 12 * 1024 * 1024 } else { 32 * 1024 * 1024 };

/// Maximum RAM used to keep recently verified pieces hot for immediate `FileStream` reads.
const MAX_HOT_CACHE_BYTES: usize = if cfg!(target_os = "android") { 8 * 1024 * 1024 } else { 24 * 1024 * 1024 };

#[derive(Clone)]
pub struct StreamStorageFactory {
    root_dir: PathBuf,
}

impl StreamStorageFactory {
    pub fn new(root_dir: PathBuf) -> Self {
        Self { root_dir }
    }
}

impl StorageFactory for StreamStorageFactory {
    type Storage = StreamStorage;

    fn create(&self, shared: &ManagedTorrentShared, metadata: &TorrentMetadata) -> anyhow::Result<Self::Storage> {
        let hash = hex_id20(&shared.info_hash);
        Ok(StreamStorage {
            output_folder: self.root_dir.join(hash),
            lengths: *metadata.lengths(),
            file_infos: metadata.file_infos.clone(),
            files: Vec::new(),
            cache: Mutex::new(PieceCache::default()),
        })
    }

    fn clone_box(&self) -> BoxStorageFactory {
        self.clone().boxed()
    }
}

fn hex_id20(id: &librqbit::dht::Id20) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(40);
    for b in id.0 {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0xf) as usize] as char);
    }
    out
}

struct LazyFile {
    path: PathBuf,
    padding: bool,
    fd: RwLock<Option<File>>,
}

impl LazyFile {
    fn new(path: PathBuf, padding: bool) -> Self {
        Self { path, padding, fd: RwLock::new(None) }
    }

    fn take_clone(&self) -> Self {
        let taken = self.fd.write().unwrap_or_else(PoisonError::into_inner).take();
        Self { path: self.path.clone(), padding: self.padding, fd: RwLock::new(taken) }
    }

    fn close(&self) {
        self.fd.write().unwrap_or_else(PoisonError::into_inner).take();
    }

    fn pread_exact(&self, offset: u64, buf: &mut [u8]) -> anyhow::Result<()> {
        if buf.is_empty() {
            return Ok(());
        }
        if self.padding {
            buf.fill(0);
            return Ok(());
        }
        {
            let g = self.fd.read().unwrap_or_else(PoisonError::into_inner);
            if let Some(f) = g.as_ref() {
                return file_pread_exact(f, offset, buf);
            }
        }
        let mut g = self.fd.write().unwrap_or_else(PoisonError::into_inner);
        if g.is_none() {
            match OpenOptions::new().read(true).write(true).open(&self.path) {
                Ok(f) => *g = Some(f),
                Err(e) if e.kind() == io::ErrorKind::NotFound => {
                    return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "file not yet created").into());
                }
                Err(e) => return Err(e).with_context(|| format!("error opening {:?} for read", self.path)),
            }
        }
        let f = g.as_ref().context("bug: file missing after open")?;
        file_pread_exact(f, offset, buf)
    }

    fn pwrite_all(&self, offset: u64, buf: &[u8]) -> anyhow::Result<()> {
        if buf.is_empty() || self.padding {
            return Ok(());
        }
        {
            let g = self.fd.read().unwrap_or_else(PoisonError::into_inner);
            if let Some(f) = g.as_ref() {
                return file_pwrite_all(f, offset, buf);
            }
        }
        let mut g = self.fd.write().unwrap_or_else(PoisonError::into_inner);
        if g.is_none() {
            if let Some(parent) = self.path.parent() {
                std::fs::create_dir_all(parent).with_context(|| format!("error creating dir {parent:?}"))?;
            }
            let f = OpenOptions::new()
                .create(true)
                .truncate(false)
                .read(true)
                .write(true)
                .open(&self.path)
                .with_context(|| format!("error opening {:?} for write", self.path))?;
            #[cfg(windows)]
            let _ = mark_file_sparse(&f);
            *g = Some(f);
        }
        let f = g.as_ref().context("bug: file missing after create")?;
        file_pwrite_all(f, offset, buf)
    }

    fn truncate_if_larger(&self, len: u64) -> anyhow::Result<()> {
        if self.padding {
            return Ok(());
        }
        let g = self.fd.read().unwrap_or_else(PoisonError::into_inner);
        if let Some(f) = g.as_ref() {
            if f.metadata()?.len() > len {
                f.set_len(len)?;
            }
        }
        Ok(())
    }
}

struct StagingPiece {
    data: Vec<u8>,
    /// Sorted, non-overlapping byte ranges written into `data`.
    dirty: Vec<Range<usize>>,
    /// Set once this piece has been flushed to disk due to eviction; any late writer
    /// holding a cloned `Arc` sees `spilled == true` and falls back to disk directly.
    spilled: bool,
}

impl StagingPiece {
    fn new(len: usize) -> Self {
        Self { data: vec![0u8; len], dirty: Vec::with_capacity(4), spilled: false }
    }

    /// Returns `true` if written into staging RAM, or `false` if this piece was already
    /// spilled to disk and the caller must write directly to disk instead.
    fn write(&mut self, offset: usize, src: &[u8]) -> bool {
        if self.spilled {
            return false;
        }
        let end = offset + src.len();
        self.data[offset..end].copy_from_slice(src);
        record_dirty(&mut self.dirty, offset, end);
        true
    }

    fn covers(&self, start: usize, end: usize) -> bool {
        !self.spilled && self.dirty.iter().any(|r| r.start <= start && end <= r.end)
    }
}

fn record_dirty(dirty: &mut Vec<Range<usize>>, mut start: usize, mut end: usize) {
    if start >= end {
        return;
    }
    // Fast path: sequential append at or after the start of the last range (cannot touch earlier ranges).
    if let Some(last) = dirty.last_mut() {
        if start >= last.start {
            if start <= last.end {
                last.end = last.end.max(end);
            } else {
                dirty.push(start..end);
            }
            return;
        }
    }
    let pos = dirty.partition_point(|r| r.end < start);
    let mut merge_end = pos;
    while merge_end < dirty.len() && dirty[merge_end].start <= end {
        start = start.min(dirty[merge_end].start);
        end = end.max(dirty[merge_end].end);
        merge_end += 1;
    }
    dirty.splice(pos..merge_end, std::iter::once(start..end));
}

#[derive(Default)]
struct PieceCache {
    staging: HashMap<u32, Arc<Mutex<StagingPiece>>>,
    staging_order: VecDeque<u32>,
    staging_bytes: usize,
    /// Pieces currently being flushed to disk during eviction; still visible to `pread_exact`
    /// until their disk flush completes so there is never a RAM->disk visibility gap.
    spilling: HashMap<u32, Arc<Mutex<StagingPiece>>>,
    spilled: HashSet<u32>,

    hot: HashMap<u32, Arc<[u8]>>,
    hot_order: VecDeque<u32>,
    hot_bytes: usize,
}

impl PieceCache {
    fn insert_hot(&mut self, piece_idx: u32, data: Arc<[u8]>) {
        let len = data.len();
        if len > MAX_HOT_CACHE_BYTES {
            return;
        }
        if let Some(prev) = self.hot.remove(&piece_idx) {
            self.hot_bytes = self.hot_bytes.saturating_sub(prev.len());
            self.hot_order.retain(|&p| p != piece_idx);
        }
        while self.hot_bytes + len > MAX_HOT_CACHE_BYTES {
            let Some(old) = self.hot_order.pop_front() else { break };
            if let Some(evicted) = self.hot.remove(&old) {
                self.hot_bytes = self.hot_bytes.saturating_sub(evicted.len());
            }
        }
        self.hot_bytes += len;
        self.hot.insert(piece_idx, data);
        self.hot_order.push_back(piece_idx);
    }
}

pub struct StreamStorage {
    output_folder: PathBuf,
    lengths: Lengths,
    file_infos: FileInfos,
    files: Vec<LazyFile>,
    cache: Mutex<PieceCache>,
}

impl StreamStorage {
    fn piece_len(&self, piece_idx: u32) -> anyhow::Result<usize> {
        let valid = self.lengths.validate_piece_index(piece_idx).context("piece index out of range")?;
        Ok(self.lengths.piece_length(valid) as usize)
    }

    fn flush_piece_range(&self, piece_idx: u32, range_start: usize, bytes: &[u8]) -> anyhow::Result<()> {
        if bytes.is_empty() {
            return Ok(());
        }
        let valid = self.lengths.validate_piece_index(piece_idx).context("piece index out of range")?;
        let mut abs = self.lengths.piece_offset(valid) + range_start as u64;
        let mut remaining = bytes;
        let mut fi_idx = self.file_infos.partition_point(|fi| fi.offset_in_torrent + fi.len <= abs);
        while !remaining.is_empty() {
            let fi = self.file_infos.get(fi_idx).context("piece flush offset past torrent end")?;
            if fi.len == 0 {
                fi_idx += 1;
                continue;
            }
            let file_off = abs - fi.offset_in_torrent;
            let take = (remaining.len() as u64).min(fi.len - file_off) as usize;
            if !fi.attrs.padding {
                let lf = self.files.get(fi_idx).context("no such file")?;
                lf.pwrite_all(file_off, &remaining[..take])?;
            }
            remaining = &remaining[take..];
            abs += take as u64;
            fi_idx += 1;
        }
        Ok(())
    }

    /// Flushes any dirty ranges of an evicted staging piece to disk while holding only its
    /// per-piece mutex (never `self.cache`), marks it `spilled = true`, and clears `spilling`.
    fn spill_staging_piece(&self, piece_idx: u32, piece: &Arc<Mutex<StagingPiece>>) -> anyhow::Result<()> {
        {
            let mut guard = piece.lock().unwrap_or_else(PoisonError::into_inner);
            if !guard.spilled {
                for r in &guard.dirty {
                    self.flush_piece_range(piece_idx, r.start, &guard.data[r.start..r.end])?;
                }
                guard.spilled = true;
                guard.dirty.clear();
            }
        }
        let mut cache = self.cache.lock().unwrap_or_else(PoisonError::into_inner);
        if cache.spilling.get(&piece_idx).is_some_and(|p| Arc::ptr_eq(p, piece)) {
            cache.spilling.remove(&piece_idx);
        }
        Ok(())
    }

    fn write_slice(&self, file_id: usize, mut file_off: u64, mut src: &[u8]) -> anyhow::Result<()> {
        if src.is_empty() {
            return Ok(());
        }
        let fi = self.file_infos.get(file_id).context("no such file")?;
        if fi.attrs.padding {
            return Ok(());
        }
        let dpl = self.lengths.default_piece_length() as u64;
        let mut abs = fi.offset_in_torrent + file_off;

        while !src.is_empty() {
            let piece_idx = (abs / dpl) as u32;
            let piece_off = (abs % dpl) as usize;
            let piece_len = self.piece_len(piece_idx)?;
            let room = piece_len.checked_sub(piece_off).context("write offset past piece end")?;
            if room == 0 {
                bail!("write offset at or past piece end");
            }
            let take = src.len().min(room);
            let chunk = &src[..take];

            let mut victims: Vec<(u32, Arc<Mutex<StagingPiece>>)> = Vec::new();
            let target = {
                let mut cache = self.cache.lock().unwrap_or_else(PoisonError::into_inner);
                // If this piece was somehow cached as hot and is being rewritten, invalidate it.
                if let Some(prev) = cache.hot.remove(&piece_idx) {
                    cache.hot_bytes = cache.hot_bytes.saturating_sub(prev.len());
                    cache.hot_order.retain(|&p| p != piece_idx);
                }
                if cache.spilled.contains(&piece_idx) || piece_len > MAX_STAGING_BYTES {
                    None
                } else if let Some(existing) = cache.staging.get(&piece_idx) {
                    Some(existing.clone())
                } else {
                    while cache.staging_bytes + piece_len > MAX_STAGING_BYTES {
                        let Some(old_idx) = cache.staging_order.pop_front() else { break };
                        if let Some(old_piece) = cache.staging.remove(&old_idx) {
                            let old_len = self.piece_len(old_idx).unwrap_or(0);
                            cache.staging_bytes = cache.staging_bytes.saturating_sub(old_len);
                            cache.spilled.insert(old_idx);
                            // Keep visible in `spilling` until disk flush completes.
                            cache.spilling.insert(old_idx, old_piece.clone());
                            victims.push((old_idx, old_piece));
                        }
                    }
                    let piece = Arc::new(Mutex::new(StagingPiece::new(piece_len)));
                    cache.staging_bytes += piece_len;
                    cache.staging.insert(piece_idx, piece.clone());
                    cache.staging_order.push_back(piece_idx);
                    Some(piece)
                }
            };

            // Spill evicted incomplete pieces outside the cache lock.
            for (v_idx, v_piece) in victims {
                self.spill_staging_piece(v_idx, &v_piece)?;
            }

            let wrote_to_ram = match target {
                Some(piece) => piece.lock().unwrap_or_else(PoisonError::into_inner).write(piece_off, chunk),
                None => false,
            };
            if !wrote_to_ram {
                let lf = self.files.get(file_id).context("no such file")?;
                lf.pwrite_all(file_off, chunk)?;
            }

            src = &src[take..];
            file_off += take as u64;
            abs += take as u64;
        }
        Ok(())
    }
}

impl TorrentStorage for StreamStorage {
    fn init(&mut self, _shared: &ManagedTorrentShared, metadata: &TorrentMetadata) -> anyhow::Result<()> {
        // Ensure the torrent's own subfolder exists immediately (expected by callers/tests),
        // while keeping every individual file handle lazy until first write.
        std::fs::create_dir_all(&self.output_folder)
            .with_context(|| format!("error creating torrent folder {:?}", self.output_folder))?;
        self.lengths = *metadata.lengths();
        self.file_infos = metadata.file_infos.clone();
        self.files = metadata
            .file_infos
            .iter()
            .map(|fi| LazyFile::new(self.output_folder.join(&fi.relative_filename), fi.attrs.padding))
            .collect();
        Ok(())
    }

    fn pread_exact(&self, file_id: usize, mut offset: u64, mut buf: &mut [u8]) -> anyhow::Result<()> {
        if buf.is_empty() {
            return Ok(());
        }
        let fi = self.file_infos.get(file_id).context("no such file")?;
        if fi.attrs.padding {
            buf.fill(0);
            return Ok(());
        }
        let dpl = self.lengths.default_piece_length() as u64;
        let mut abs = fi.offset_in_torrent + offset;

        while !buf.is_empty() {
            let piece_idx = (abs / dpl) as u32;
            let piece_off = (abs % dpl) as usize;
            let piece_len = self.piece_len(piece_idx)?;
            let room = piece_len.checked_sub(piece_off).context("read offset past piece end")?;
            if room == 0 {
                bail!("read offset at or past piece end");
            }
            let take = buf.len().min(room);

            let (hot_hit, staging_hit) = {
                let cache = self.cache.lock().unwrap_or_else(PoisonError::into_inner);
                let staged = cache.staging.get(&piece_idx).or_else(|| cache.spilling.get(&piece_idx)).cloned();
                (cache.hot.get(&piece_idx).cloned(), staged)
            };

            let mut filled = false;
            if let Some(hot) = hot_hit {
                buf[..take].copy_from_slice(&hot[piece_off..piece_off + take]);
                filled = true;
            } else if let Some(staged) = staging_hit {
                let sp = staged.lock().unwrap_or_else(PoisonError::into_inner);
                if sp.covers(piece_off, piece_off + take) {
                    buf[..take].copy_from_slice(&sp.data[piece_off..piece_off + take]);
                    filled = true;
                }
            }

            if !filled {
                let lf = self.files.get(file_id).context("no such file")?;
                lf.pread_exact(offset, &mut buf[..take])?;
            }

            buf = &mut buf[take..];
            offset += take as u64;
            abs += take as u64;
        }
        Ok(())
    }

    fn pwrite_all(&self, file_id: usize, offset: u64, buf: &[u8]) -> anyhow::Result<()> {
        self.write_slice(file_id, offset, buf)
    }

    fn pwrite_all_vectored(&self, file_id: usize, offset: u64, bufs: [IoSlice<'_>; 2]) -> anyhow::Result<usize> {
        let l0 = bufs[0].len();
        let l1 = bufs[1].len();
        if l0 > 0 {
            self.write_slice(file_id, offset, &bufs[0])?;
        }
        if l1 > 0 {
            self.write_slice(file_id, offset + l0 as u64, &bufs[1])?;
        }
        Ok(l0 + l1)
    }

    fn on_piece_completed(&self, piece_index: ValidPieceIndex) -> anyhow::Result<()> {
        let idx = piece_index.get();
        // Keep `idx` visible in `staging` while flushing to disk so concurrent readers never
        // observe a gap between staging and hot/disk.
        let staged = self.cache.lock().unwrap_or_else(PoisonError::into_inner).staging.get(&idx).cloned();

        if let Some(piece_arc) = staged {
            {
                let guard = piece_arc.lock().unwrap_or_else(PoisonError::into_inner);
                if !guard.spilled && !guard.data.is_empty() {
                    // Single contiguous disk flush for the entire verified piece.
                    self.flush_piece_range(idx, 0, &guard.data)?;
                }
            }
            // Atomically move from `staging` -> `hot` under `self.cache` lock.
            let mut cache = self.cache.lock().unwrap_or_else(PoisonError::into_inner);
            cache.spilled.remove(&idx);
            cache.spilling.remove(&idx);
            if let Some(removed) = cache.staging.remove(&idx) {
                let len = self.lengths.piece_length(piece_index) as usize;
                cache.staging_bytes = cache.staging_bytes.saturating_sub(len);
                cache.staging_order.retain(|&p| p != idx);
                // Drop our extra local clone so `Arc::try_unwrap` succeeds when uncontended (zero copy).
                drop(piece_arc);
                let arc: Arc<[u8]> = match Arc::try_unwrap(removed) {
                    Ok(m) => Arc::from(m.into_inner().unwrap_or_else(PoisonError::into_inner).data),
                    Err(shared) => {
                        // Another thread still holds a clone; copy without emptying `shared.data`.
                        let guard = shared.lock().unwrap_or_else(PoisonError::into_inner);
                        Arc::from(guard.data.as_slice())
                    }
                };
                if !arc.is_empty() {
                    cache.insert_hot(idx, arc);
                }
            }
        } else {
            let mut cache = self.cache.lock().unwrap_or_else(PoisonError::into_inner);
            cache.spilled.remove(&idx);
        }
        Ok(())
    }

    fn remove_file(&self, file_id: usize, filename: &Path) -> anyhow::Result<()> {
        if let Some(lf) = self.files.get(file_id) {
            lf.close();
        }
        match std::fs::remove_file(self.output_folder.join(filename)) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e.into()),
        }
    }

    fn remove_directory_if_empty(&self, path: &Path) -> anyhow::Result<()> {
        let full = self.output_folder.join(path);
        match std::fs::read_dir(&full) {
            Ok(mut entries) => {
                if entries.next().is_none() {
                    match std::fs::remove_dir(&full) {
                        Ok(()) => Ok(()),
                        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
                        Err(e) => Err(e).with_context(|| format!("error removing {full:?}")),
                    }
                } else {
                    Ok(())
                }
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e.into()),
        }
    }

    fn ensure_file_length(&self, file_id: usize, length: u64) -> anyhow::Result<()> {
        // Never eagerly zero-fill multi-gigabyte files on non-sparse filesystems (e.g. exFAT):
        // sparse writes extend on demand and only truncate if an existing file is strictly larger.
        let lf = self.files.get(file_id).context("no such file")?;
        lf.truncate_if_larger(length)
    }

    fn take(&self) -> anyhow::Result<Box<dyn TorrentStorage>> {
        // Flush any dirty staged/spilling pieces before handing off ownership.
        let (pending, hot, hot_order, hot_bytes) = {
            let mut cache = self.cache.lock().unwrap_or_else(PoisonError::into_inner);
            let mut pending: Vec<(u32, Arc<Mutex<StagingPiece>>)> = cache.staging.drain().collect();
            pending.extend(cache.spilling.drain());
            cache.staging_order.clear();
            cache.staging_bytes = 0;
            cache.spilled.clear();
            let hot = std::mem::take(&mut cache.hot);
            let hot_order = std::mem::take(&mut cache.hot_order);
            let hot_bytes = std::mem::take(&mut cache.hot_bytes);
            (pending, hot, hot_order, hot_bytes)
        };
        for (idx, piece) in pending {
            self.spill_staging_piece(idx, &piece)?;
        }
        let files = self.files.iter().map(LazyFile::take_clone).collect();
        Ok(Box::new(StreamStorage {
            output_folder: self.output_folder.clone(),
            lengths: self.lengths,
            file_infos: self.file_infos.clone(),
            files,
            cache: Mutex::new(PieceCache {
                hot,
                hot_order,
                hot_bytes,
                ..PieceCache::default()
            }),
        }))
    }
}

#[cfg(unix)]
fn file_pread_exact(file: &File, offset: u64, buf: &mut [u8]) -> anyhow::Result<()> {
    use std::os::unix::fs::FileExt;
    file.read_exact_at(buf, offset)?;
    Ok(())
}

#[cfg(windows)]
fn file_pread_exact(file: &File, mut offset: u64, mut buf: &mut [u8]) -> anyhow::Result<()> {
    use std::os::windows::fs::FileExt;
    while !buf.is_empty() {
        let n = file.seek_read(buf, offset)?;
        if n == 0 {
            return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "eof").into());
        }
        offset += n as u64;
        buf = &mut buf[n..];
    }
    Ok(())
}

#[cfg(not(any(unix, windows)))]
fn file_pread_exact(_file: &File, _offset: u64, _buf: &mut [u8]) -> anyhow::Result<()> {
    bail!("pread_exact not implemented on this platform")
}

#[cfg(unix)]
fn file_pwrite_all(file: &File, offset: u64, buf: &[u8]) -> anyhow::Result<()> {
    use std::os::unix::fs::FileExt;
    file.write_all_at(buf, offset)?;
    Ok(())
}

#[cfg(windows)]
fn file_pwrite_all(file: &File, mut offset: u64, mut buf: &[u8]) -> anyhow::Result<()> {
    use std::os::windows::fs::FileExt;
    while !buf.is_empty() {
        let n = file.seek_write(buf, offset)?;
        if n == 0 {
            bail!("zero-byte write");
        }
        offset += n as u64;
        buf = &buf[n..];
    }
    Ok(())
}

#[cfg(not(any(unix, windows)))]
fn file_pwrite_all(_file: &File, _offset: u64, _buf: &[u8]) -> anyhow::Result<()> {
    bail!("pwrite_all not implemented on this platform")
}

#[cfg(windows)]
fn mark_file_sparse(file: &File) -> bool {
    use std::ffi::c_void;
    use std::os::windows::io::AsRawHandle;

    // CTL_CODE(FILE_DEVICE_FILE_SYSTEM = 9, 49, METHOD_BUFFERED = 0, FILE_SPECIAL_ACCESS = 0)
    const FSCTL_SET_SPARSE: u32 = 0x0009_00C4;

    #[link(name = "kernel32")]
    extern "system" {
        fn DeviceIoControl(
            h_device: *mut c_void,
            dw_io_control_code: u32,
            lp_in_buffer: *const c_void,
            n_in_buffer_size: u32,
            lp_out_buffer: *mut c_void,
            n_out_buffer_size: u32,
            lp_bytes_returned: *mut u32,
            lp_overlapped: *mut c_void,
        ) -> i32;
    }

    let mut bytes_returned: u32 = 0;
    // SAFETY: `file` is open for the duration of the call; FSCTL_SET_SPARSE takes no input/output buffers.
    unsafe {
        DeviceIoControl(
            file.as_raw_handle(),
            FSCTL_SET_SPARSE,
            std::ptr::null(),
            0,
            std::ptr::null_mut(),
            0,
            &mut bytes_returned,
            std::ptr::null_mut(),
        ) != 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dirty_ranges_coalesce_in_order_and_out_of_order() {
        let mut ranges = Vec::new();
        record_dirty(&mut ranges, 0, 16);
        record_dirty(&mut ranges, 16, 32);
        record_dirty(&mut ranges, 48, 64);
        assert_eq!(ranges, vec![0..32, 48..64]);
        record_dirty(&mut ranges, 32, 48);
        assert_eq!(ranges, vec![0..64]);
    }
}
