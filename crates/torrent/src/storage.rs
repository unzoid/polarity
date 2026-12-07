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
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError, RwLock};
use std::time::Duration;

use anyhow::{bail, Context};
use librqbit::storage::{BoxStorageFactory, StorageFactory, StorageFactoryExt, TorrentStorage};
use librqbit::{FileInfos, ManagedTorrentShared, TorrentMetadata};
use librqbit_core::lengths::{Lengths, ValidPieceIndex};

/// Computes dynamic staging RAM budget from the torrent's piece length so 4–16 MiB pieces do not
/// thrash staging while keeping memory bounded on both desktop and Android.
pub(crate) fn staging_budget_for_piece(piece_len: usize) -> usize {
    let pl = piece_len.max(16 * 1024);
    if cfg!(target_os = "android") {
        (2usize.saturating_mul(pl)).clamp(24 * 1024 * 1024, 48 * 1024 * 1024)
    } else {
        (8usize.saturating_mul(pl)).clamp(64 * 1024 * 1024, 128 * 1024 * 1024)
    }
}

/// Computes dynamic hot-read LRU cache budget from the torrent's piece length.
pub(crate) fn hot_budget_for_piece(piece_len: usize) -> usize {
    let pl = piece_len.max(16 * 1024);
    if cfg!(target_os = "android") {
        (2usize.saturating_mul(pl)).clamp(16 * 1024 * 1024, 32 * 1024 * 1024)
    } else {
        (4usize.saturating_mul(pl)).clamp(48 * 1024 * 1024, 96 * 1024 * 1024)
    }
}

#[derive(Clone)]
pub struct StreamStorageFactory {
    root_dir: PathBuf,
    explicit_folder: Option<PathBuf>,
    max_file_bytes: Option<(usize, u64)>,
}

impl StreamStorageFactory {
    pub fn new(root_dir: PathBuf) -> Self {
        Self { root_dir, explicit_folder: None, max_file_bytes: None }
    }

    pub fn for_folder(folder: PathBuf) -> Self {
        Self { root_dir: folder.clone(), explicit_folder: Some(folder), max_file_bytes: None }
    }

    pub fn with_cache_limit(mut self, file_idx: usize, cache_bytes: u64) -> Self {
        self.max_file_bytes = (cache_bytes > 0).then_some((file_idx, cache_bytes));
        self
    }
}

impl StorageFactory for StreamStorageFactory {
    type Storage = StreamStorage;

    fn create(&self, shared: &ManagedTorrentShared, metadata: &TorrentMetadata) -> anyhow::Result<Self::Storage> {
        let output_folder = match &self.explicit_folder {
            Some(folder) => folder.clone(),
            None => self.root_dir.join(hex_id20(&shared.info_hash)),
        };
        let dpl = metadata.lengths().default_piece_length() as usize;
        Ok(StreamStorage {
            output_folder,
            max_file_bytes: self.max_file_bytes,
            lengths: *metadata.lengths(),
            file_infos: metadata.file_infos.clone(),
            files: Vec::new(),
            cache: Mutex::new(PieceCache::with_budgets(staging_budget_for_piece(dpl), hot_budget_for_piece(dpl))),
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
    /// Total dirty bytes written so far (kept mirrored in `StagingEntry::written`).
    dirty_bytes: usize,
    /// Set once this piece has been flushed to disk due to eviction; any late writer
    /// holding a cloned `Arc` sees `spilled == true` and falls back to disk directly.
    spilled: bool,
}

impl StagingPiece {
    fn new(len: usize) -> Self {
        Self { data: vec![0u8; len], dirty: Vec::with_capacity(4), dirty_bytes: 0, spilled: false }
    }

    /// Returns `Some(total_dirty_bytes)` if written into staging RAM, or `None` if this piece was
    /// already spilled to disk and the caller must write directly to disk instead.
    fn write(&mut self, offset: usize, src: &[u8]) -> Option<usize> {
        if self.spilled {
            return None;
        }
        let end = offset + src.len();
        self.data[offset..end].copy_from_slice(src);
        record_dirty(&mut self.dirty, offset, end);
        self.dirty_bytes = self.dirty.iter().map(|r| r.end - r.start).sum();
        Some(self.dirty_bytes)
    }

    fn covers(&self, start: usize, end: usize) -> bool {
        !self.spilled && self.dirty.iter().any(|r| r.start <= start && end <= r.end)
    }
}

struct StagingEntry {
    piece: Arc<Mutex<StagingPiece>>,
    len: usize,
    /// Approximate dirty bytes written to `piece`, readable under `self.cache` without locking `piece`.
    written: Arc<AtomicUsize>,
    /// Last write sequence touching this piece (lets abandoned pre-seek pieces age out cleanly).
    last_touch: Arc<AtomicU64>,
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

struct PieceCache {
    staging_budget: usize,
    hot_budget: usize,
    write_seq: u64,
    staging: HashMap<u32, StagingEntry>,
    staging_bytes: usize,
    /// Pieces currently being flushed to disk during eviction; still visible to `pread_exact`
    /// until their disk flush completes so there is never a RAM->disk visibility gap.
    spilling: HashMap<u32, Arc<Mutex<StagingPiece>>>,
    spilled: HashSet<u32>,

    hot: HashMap<u32, Arc<[u8]>>,
    hot_order: VecDeque<u32>,
    hot_bytes: usize,
    /// Pieces present in `hot` whose disk flush failed and have NOT yet been persisted to disk.
    /// These entries must NEVER be evicted from `hot` until a subsequent disk flush succeeds.
    dirty_hot: HashSet<u32>,
}

impl PieceCache {
    fn with_budgets(staging_budget: usize, hot_budget: usize) -> Self {
        Self {
            staging_budget,
            hot_budget,
            write_seq: 0,
            staging: HashMap::new(),
            staging_bytes: 0,
            spilling: HashMap::new(),
            spilled: HashSet::new(),
            hot: HashMap::new(),
            hot_order: VecDeque::new(),
            hot_bytes: 0,
            dirty_hot: HashSet::new(),
        }
    }

    fn next_seq(&mut self) -> u64 {
        self.write_seq = self.write_seq.wrapping_add(1);
        self.write_seq
    }

    /// Selects the best staged piece to evict: least-complete first, breaking ties by highest
    /// piece index (furthest from playback head). Returns `(victim_idx, protect_against_higher)`
    /// where `protect_against_higher` is true when even the weakest staged piece is well-progressed
    /// (>= 50%) and recently active, so a newly started far-ahead piece should spill directly instead.
    fn pick_eviction_victim(&self, incoming_idx: u32) -> Option<(u32, bool)> {
        let stale_window = (self.staging.len().max(1) as u64).saturating_mul(8);
        let best = self
            .staging
            .iter()
            .map(|(&idx, entry)| {
                let written = entry.written.load(Ordering::Relaxed);
                let len = entry.len.max(1);
                let pct = ((written as u128 * 1000) / len as u128) as u16;
                let age = self.write_seq.wrapping_sub(entry.last_touch.load(Ordering::Relaxed));
                let recent_half = pct >= 500 && age <= stale_window;
                (idx, recent_half, pct)
            })
            // Lowest `recent_half`, then lowest `pct`, then highest `idx` (smallest `Reverse(idx)`).
            .min_by_key(|&(idx, recent_half, pct)| (recent_half, pct, std::cmp::Reverse(idx)))?;
        let (victim_idx, recent_half, _pct) = best;
        let protect = recent_half && victim_idx < incoming_idx;
        Some((victim_idx, protect))
    }

    /// Inserts a verified piece into `hot`, evicting ONLY clean (persisted-to-disk) entries to stay
    /// within `hot_budget`. Clean pieces are skipped if dirty pieces already fill `hot_budget`;
    /// dirty pieces are bounded at `2 * hot_budget` so persistent disk errors (e.g. ENOSPC) cannot
    /// grow RAM unboundedly.
    fn insert_hot(&mut self, piece_idx: u32, data: Arc<[u8]>, dirty: bool) {
        let len = data.len();
        if !dirty && len > self.hot_budget {
            return;
        }
        if let Some(prev) = self.hot.remove(&piece_idx) {
            self.hot_bytes = self.hot_bytes.saturating_sub(prev.len());
            self.hot_order.retain(|&p| p != piece_idx);
            self.dirty_hot.remove(&piece_idx);
        }
        self.evict_clean_hot(len);
        if !dirty && self.hot_bytes + len > self.hot_budget {
            // Already persisted to disk; skip caching rather than exceeding `hot_budget`.
            return;
        }
        if dirty {
            let dirty_cap = self.hot_budget.saturating_mul(2).max(len);
            while self.hot_bytes + len > dirty_cap {
                let Some(old) = self.hot_order.pop_front() else { break };
                self.dirty_hot.remove(&old);
                if let Some(evicted) = self.hot.remove(&old) {
                    self.hot_bytes = self.hot_bytes.saturating_sub(evicted.len());
                }
            }
        }
        self.hot_bytes += len;
        self.hot.insert(piece_idx, data);
        self.hot_order.push_back(piece_idx);
        if dirty {
            self.dirty_hot.insert(piece_idx);
        } else {
            self.dirty_hot.remove(&piece_idx);
        }
    }

    fn evict_clean_hot(&mut self, incoming_len: usize) {
        while self.hot_bytes + incoming_len > self.hot_budget {
            let Some(pos) = self.hot_order.iter().position(|idx| !self.dirty_hot.contains(idx)) else {
                break;
            };
            let Some(old) = self.hot_order.remove(pos) else { break };
            if let Some(evicted) = self.hot.remove(&old) {
                self.hot_bytes = self.hot_bytes.saturating_sub(evicted.len());
            }
        }
    }

    /// Collects all dirty hot entries in FIFO order so callers can retry persisting them to disk
    /// outside the cache lock before clearing their dirty marker.
    fn dirty_hot_entries(&self) -> Vec<(u32, Arc<[u8]>)> {
        if self.dirty_hot.is_empty() {
            return Vec::new();
        }
        self.hot_order
            .iter()
            .filter(|idx| self.dirty_hot.contains(idx))
            .filter_map(|&idx| self.hot.get(&idx).map(|d| (idx, d.clone())))
            .collect()
    }
}

pub struct StreamStorage {
    output_folder: PathBuf,
    max_file_bytes: Option<(usize, u64)>,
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

    fn read_piece_range(&self, piece_idx: u32, range_start: usize, mut buf: &mut [u8]) -> anyhow::Result<()> {
        if buf.is_empty() {
            return Ok(());
        }
        let valid = self.lengths.validate_piece_index(piece_idx).context("piece index out of range")?;
        let mut abs = self.lengths.piece_offset(valid) + range_start as u64;
        let mut fi_idx = self.file_infos.partition_point(|fi| fi.offset_in_torrent + fi.len <= abs);
        while !buf.is_empty() {
            let fi = self.file_infos.get(fi_idx).context("piece read offset past torrent end")?;
            if fi.len == 0 {
                fi_idx += 1;
                continue;
            }
            let file_off = abs - fi.offset_in_torrent;
            let take = (buf.len() as u64).min(fi.len - file_off) as usize;
            if fi.attrs.padding {
                buf[..take].fill(0);
            } else {
                let lf = self.files.get(fi_idx).context("no such file")?;
                lf.pread_exact(file_off, &mut buf[..take])?;
            }
            buf = &mut buf[take..];
            abs += take as u64;
            fi_idx += 1;
        }
        Ok(())
    }

    fn assemble_verified_piece(&self, piece_idx: u32, guard: &StagingPiece) -> anyhow::Result<Vec<u8>> {
        let mut full = guard.data.clone();
        let mut cursor = 0usize;
        for r in &guard.dirty {
            if cursor < r.start {
                self.read_piece_range(piece_idx, cursor, &mut full[cursor..r.start])?;
            }
            cursor = r.end;
        }
        if cursor < full.len() {
            self.read_piece_range(piece_idx, cursor, &mut full[cursor..])?;
        }
        Ok(full)
    }

    fn flush_piece_range_with_retry(&self, piece_idx: u32, range_start: usize, bytes: &[u8]) -> anyhow::Result<()> {
        // Generous retry budget (~785 ms total) for transient Windows Defender / AV sharing locks.
        // Non-transient errors (e.g. ENOSPC, IsADirectory) fail immediately on attempt 0.
        const BACKOFFS_MS: [u64; 6] = [10, 25, 50, 100, 200, 400];
        let mut attempt = 0;
        loop {
            match self.flush_piece_range(piece_idx, range_start, bytes) {
                Ok(()) => return Ok(()),
                Err(e) if attempt < BACKOFFS_MS.len() && is_transient_flush_error(&e) => {
                    std::thread::sleep(Duration::from_millis(BACKOFFS_MS[attempt]));
                    attempt += 1;
                }
                Err(e) => return Err(e),
            }
        }
    }

    /// Inserts a verified piece into `hot`, attempting a single non-sleeping flush for any
    /// previously dirty hot pieces outside the cache lock before clearing their dirty markers.
    fn insert_hot_safe(&self, piece_idx: u32, data: Arc<[u8]>, dirty: bool) {
        if data.is_empty() {
            return;
        }
        let candidates = {
            let cache = self.cache.lock().unwrap_or_else(PoisonError::into_inner);
            cache.dirty_hot_entries()
        };
        let mut flushed = Vec::new();
        for (old_idx, old_bytes) in candidates {
            // Single non-sleeping probe flush so multiple dirty pieces never stall every completion.
            if self.flush_piece_range(old_idx, 0, &old_bytes).is_ok() {
                flushed.push((old_idx, old_bytes));
            }
        }
        let mut cache = self.cache.lock().unwrap_or_else(PoisonError::into_inner);
        for (old_idx, old_bytes) in flushed {
            // Guard against ABA if `old_idx` was concurrently rewritten while we flushed.
            if cache.hot.get(&old_idx).is_some_and(|cur| Arc::ptr_eq(cur, &old_bytes)) {
                cache.dirty_hot.remove(&old_idx);
            }
        }
        cache.insert_hot(piece_idx, data, dirty);
    }

    /// Flushes any dirty ranges of an evicted staging piece to disk while holding only its
    /// per-piece mutex (never `self.cache`), marks it `spilled = true`, and clears `spilling`.
    fn spill_staging_piece(&self, piece_idx: u32, piece: &Arc<Mutex<StagingPiece>>) -> anyhow::Result<()> {
        {
            let mut guard = piece.lock().unwrap_or_else(PoisonError::into_inner);
            if !guard.spilled {
                for r in &guard.dirty {
                    self.flush_piece_range_with_retry(piece_idx, r.start, &guard.data[r.start..r.end])?;
                }
                guard.spilled = true;
                guard.dirty.clear();
                guard.dirty_bytes = 0;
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

            enum Lookup {
                Hit(Arc<Mutex<StagingPiece>>, Arc<AtomicUsize>),
                Disk(Option<Arc<Mutex<StagingPiece>>>),
                NeedAlloc,
            }

            let lookup = {
                let mut cache = self.cache.lock().unwrap_or_else(PoisonError::into_inner);
                // If this piece was somehow cached as hot and is being rewritten, invalidate it.
                if let Some(prev) = cache.hot.remove(&piece_idx) {
                    cache.hot_bytes = cache.hot_bytes.saturating_sub(prev.len());
                    cache.hot_order.retain(|&p| p != piece_idx);
                    cache.dirty_hot.remove(&piece_idx);
                }
                if cache.spilled.contains(&piece_idx) || piece_len > cache.staging_budget {
                    Lookup::Disk(cache.spilling.get(&piece_idx).cloned())
                } else if let Some(existing) = cache.staging.get(&piece_idx) {
                    let piece = existing.piece.clone();
                    let written = existing.written.clone();
                    let last_touch = existing.last_touch.clone();
                    let seq = cache.next_seq();
                    last_touch.store(seq, Ordering::Relaxed);
                    Lookup::Hit(piece, written)
                } else if cache.staging_bytes + piece_len > cache.staging_budget
                    && cache.pick_eviction_victim(piece_idx).is_some_and(|(_, protect)| protect)
                {
                    // All staged pieces are closer to playback head and well-progressed: spill
                    // this far-ahead incoming piece directly instead of evicting them.
                    cache.spilled.insert(piece_idx);
                    Lookup::Disk(cache.spilling.get(&piece_idx).cloned())
                } else {
                    Lookup::NeedAlloc
                }
            };

            let mut victims: Vec<(u32, Arc<Mutex<StagingPiece>>)> = Vec::new();
            let mut spilling_to_finish: Option<Arc<Mutex<StagingPiece>>> = None;
            let target = match lookup {
                Lookup::Hit(piece, written) => Some((piece, written)),
                Lookup::Disk(sp) => {
                    spilling_to_finish = sp;
                    None
                }
                Lookup::NeedAlloc => {
                    // Allocate outside `self.cache` lock so multi-MB zero-fill never blocks peers/readers.
                    let fresh_piece = Arc::new(Mutex::new(StagingPiece::new(piece_len)));
                    let fresh_written = Arc::new(AtomicUsize::new(0));
                    let mut cache = self.cache.lock().unwrap_or_else(PoisonError::into_inner);
                    if cache.spilled.contains(&piece_idx) || piece_len > cache.staging_budget {
                        spilling_to_finish = cache.spilling.get(&piece_idx).cloned();
                        None
                    } else if let Some(existing) = cache.staging.get(&piece_idx) {
                        let piece = existing.piece.clone();
                        let written = existing.written.clone();
                        let last_touch = existing.last_touch.clone();
                        let seq = cache.next_seq();
                        last_touch.store(seq, Ordering::Relaxed);
                        Some((piece, written))
                    } else {
                        let mut spill_incoming = false;
                        while cache.staging_bytes + piece_len > cache.staging_budget {
                            let Some((old_idx, protect)) = cache.pick_eviction_victim(piece_idx) else { break };
                            if protect {
                                spill_incoming = true;
                                break;
                            }
                            if let Some(old_entry) = cache.staging.remove(&old_idx) {
                                cache.staging_bytes = cache.staging_bytes.saturating_sub(old_entry.len);
                                cache.spilled.insert(old_idx);
                                // Keep visible in `spilling` until disk flush completes.
                                cache.spilling.insert(old_idx, old_entry.piece.clone());
                                victims.push((old_idx, old_entry.piece));
                            }
                        }
                        if spill_incoming || cache.staging_bytes + piece_len > cache.staging_budget {
                            cache.spilled.insert(piece_idx);
                            spilling_to_finish = cache.spilling.get(&piece_idx).cloned();
                            None
                        } else {
                            let seq = cache.next_seq();
                            cache.staging_bytes += piece_len;
                            cache.staging.insert(
                                piece_idx,
                                StagingEntry {
                                    piece: fresh_piece.clone(),
                                    len: piece_len,
                                    written: fresh_written.clone(),
                                    last_touch: Arc::new(AtomicU64::new(seq)),
                                },
                            );
                            Some((fresh_piece, fresh_written))
                        }
                    }
                }
            };

            // Spill ALL evicted incomplete pieces outside the cache lock without short-circuiting.
            let mut spill_err: Option<anyhow::Error> = None;
            for (v_idx, v_piece) in victims {
                if let Err(e) = self.spill_staging_piece(v_idx, &v_piece) {
                    if spill_err.is_none() {
                        spill_err = Some(e);
                    }
                }
            }
            if let Some(e) = spill_err {
                return Err(e);
            }

            if let Some(sp) = spilling_to_finish {
                self.spill_staging_piece(piece_idx, &sp)?;
            }

            let wrote_to_ram = match target {
                Some((piece, written)) => {
                    match piece.lock().unwrap_or_else(PoisonError::into_inner).write(piece_off, chunk) {
                        Some(total_dirty) => {
                            written.store(total_dirty, Ordering::Relaxed);
                            true
                        }
                        None => false,
                    }
                }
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
        if !metadata.file_infos.iter().all(|fi| crate::engine::stays_inside(&fi.relative_filename)) {
            bail!("{}", crate::engine::UNSAFE_NAMES);
        }
        if let Some((file_idx, cap)) = self.max_file_bytes {
            if let Some(fi) = metadata.file_infos.get(file_idx) {
                if fi.len > cap {
                    bail!(
                        "This file ({:.1} GB) is larger than the torrent cache limit ({:.1} GB) in Settings → Sources.",
                        fi.len as f64 / 1e9,
                        cap as f64 / 1e9
                    );
                }
            }
        }
        let dpl = metadata.lengths().default_piece_length() as usize;
        {
            let mut cache = self.cache.lock().unwrap_or_else(PoisonError::into_inner);
            cache.staging_budget = staging_budget_for_piece(dpl);
            cache.hot_budget = hot_budget_for_piece(dpl);
        }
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
                let staged =
                    cache.staging.get(&piece_idx).map(|e| &e.piece).or_else(|| cache.spilling.get(&piece_idx)).cloned();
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
        enum CompletedSource {
            Staging(Arc<Mutex<StagingPiece>>),
            Spilling(Arc<Mutex<StagingPiece>>),
            None,
        }
        // Keep `idx` visible in `staging` / `spilling` while flushing to disk so concurrent
        // readers never observe a gap between staging/spilling and hot/disk.
        let source = {
            let cache = self.cache.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some(e) = cache.staging.get(&idx) {
                CompletedSource::Staging(e.piece.clone())
            } else if let Some(p) = cache.spilling.get(&idx) {
                CompletedSource::Spilling(p.clone())
            } else {
                CompletedSource::None
            }
        };

        match source {
            CompletedSource::Staging(piece_arc) => {
                let mut flush_err: Option<anyhow::Error> = None;
                let mut fallback_hot: Option<Arc<[u8]>> = None;
                {
                    let mut guard = piece_arc.lock().unwrap_or_else(PoisonError::into_inner);
                    if !guard.spilled && !guard.data.is_empty() {
                        // Single contiguous disk flush for the entire verified piece (with retry
                        // on transient Windows sharing/AV locks). Never leak `staging_bytes` on error,
                        // and never silently return Ok(()) when disk persistence fails.
                        match self.flush_piece_range_with_retry(idx, 0, &guard.data) {
                            Ok(()) => {
                                guard.spilled = true;
                                guard.dirty.clear();
                                guard.dirty_bytes = 0;
                            }
                            Err(e) => {
                                tracing::warn!(
                                    "disk flush failed for verified piece {idx}, pinning dirty in RAM: {e:#}"
                                );
                                fallback_hot = Some(Arc::from(guard.data.as_slice()));
                                flush_err = Some(e);
                            }
                        }
                    }
                }
                // Remove from `staging` under `self.cache` lock ONLY (never lock `StagingPiece` or
                // allocate/copy multi-MB buffers while holding `self.cache`).
                let removed = {
                    let mut cache = self.cache.lock().unwrap_or_else(PoisonError::into_inner);
                    cache.spilled.remove(&idx);
                    if cache.spilling.get(&idx).is_some_and(|p| Arc::ptr_eq(p, &piece_arc)) {
                        cache.spilling.remove(&idx);
                    }
                    cache.staging.remove(&idx).map(|entry| {
                        cache.staging_bytes = cache.staging_bytes.saturating_sub(entry.len);
                        entry.piece
                    })
                };
                // Drop our extra local clone so `Arc::try_unwrap` succeeds zero-copy when uncontended.
                drop(piece_arc);
                if let Some(arc) = fallback_hot.take() {
                    self.insert_hot_safe(idx, arc, true);
                    if let Some(e) = flush_err {
                        return Err(e);
                    }
                } else if let Some(removed_arc) = removed {
                    // Extract/copy verified bytes OUTSIDE `self.cache` lock to preserve lock ordering.
                    let hot_data: Arc<[u8]> = match Arc::try_unwrap(removed_arc) {
                        Ok(m) => Arc::from(m.into_inner().unwrap_or_else(PoisonError::into_inner).data),
                        Err(shared) => {
                            let guard = shared.lock().unwrap_or_else(PoisonError::into_inner);
                            Arc::from(guard.data.as_slice())
                        }
                    };
                    self.insert_hot_safe(idx, hot_data, false);
                }
            }
            CompletedSource::Spilling(piece_arc) => {
                let mut flush_err: Option<anyhow::Error> = None;
                let mut fallback_hot: Option<Arc<[u8]>> = None;
                let mut keep_in_spilling = false;
                {
                    let mut guard = piece_arc.lock().unwrap_or_else(PoisonError::into_inner);
                    if !guard.spilled && !guard.dirty.is_empty() {
                        for r in &guard.dirty {
                            if let Err(e) = self.flush_piece_range_with_retry(idx, r.start, &guard.data[r.start..r.end])
                            {
                                tracing::warn!(
                                    "disk flush failed for spilling verified piece {idx}, pinning dirty in RAM: {e:#}"
                                );
                                match self.assemble_verified_piece(idx, &guard) {
                                    Ok(full) => fallback_hot = Some(Arc::from(full)),
                                    Err(_) => keep_in_spilling = true,
                                }
                                flush_err = Some(e);
                                break;
                            }
                        }
                        if flush_err.is_none() {
                            guard.spilled = true;
                            guard.dirty.clear();
                            guard.dirty_bytes = 0;
                        }
                    }
                }
                if !keep_in_spilling {
                    let mut cache = self.cache.lock().unwrap_or_else(PoisonError::into_inner);
                    cache.spilled.remove(&idx);
                    if cache.spilling.get(&idx).is_some_and(|p| Arc::ptr_eq(p, &piece_arc)) {
                        cache.spilling.remove(&idx);
                    }
                }
                drop(piece_arc);
                if let Some(arc) = fallback_hot.take() {
                    self.insert_hot_safe(idx, arc, true);
                }
                if let Some(e) = flush_err {
                    return Err(e);
                }
            }
            CompletedSource::None => {
                let mut cache = self.cache.lock().unwrap_or_else(PoisonError::into_inner);
                cache.spilled.remove(&idx);
            }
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
        let (pending, staging_budget, hot_budget, hot, hot_order, hot_bytes, mut dirty_hot) = {
            let mut cache = self.cache.lock().unwrap_or_else(PoisonError::into_inner);
            let mut pending: Vec<(u32, Arc<Mutex<StagingPiece>>)> =
                cache.staging.drain().map(|(k, e)| (k, e.piece)).collect();
            pending.extend(cache.spilling.drain());
            cache.staging_bytes = 0;
            cache.spilled.clear();
            let staging_budget = cache.staging_budget;
            let hot_budget = cache.hot_budget;
            let hot = std::mem::take(&mut cache.hot);
            let hot_order = std::mem::take(&mut cache.hot_order);
            let hot_bytes = std::mem::take(&mut cache.hot_bytes);
            let dirty_hot = std::mem::take(&mut cache.dirty_hot);
            (pending, staging_budget, hot_budget, hot, hot_order, hot_bytes, dirty_hot)
        };
        let mut spill_err: Option<anyhow::Error> = None;
        for (idx, piece) in pending {
            if let Err(e) = self.spill_staging_piece(idx, &piece) {
                if spill_err.is_none() {
                    spill_err = Some(e);
                }
            }
        }
        if let Some(e) = spill_err {
            return Err(e);
        }
        // Best-effort persist any dirty hot pieces during handoff; keep still-dirty ones pinned.
        let dirty_ids: Vec<u32> = dirty_hot.iter().copied().collect();
        for idx in dirty_ids {
            if let Some(bytes) = hot.get(&idx) {
                if self.flush_piece_range_with_retry(idx, 0, bytes).is_ok() {
                    dirty_hot.remove(&idx);
                }
            }
        }
        let files = self.files.iter().map(LazyFile::take_clone).collect();
        let mut new_cache = PieceCache::with_budgets(staging_budget, hot_budget);
        new_cache.hot = hot;
        new_cache.hot_order = hot_order;
        new_cache.hot_bytes = hot_bytes;
        new_cache.dirty_hot = dirty_hot;
        Ok(Box::new(StreamStorage {
            output_folder: self.output_folder.clone(),
            max_file_bytes: self.max_file_bytes,
            lengths: self.lengths,
            file_infos: self.file_infos.clone(),
            files,
            cache: Mutex::new(new_cache),
        }))
    }
}

fn is_transient_flush_error(err: &anyhow::Error) -> bool {
    err.chain().filter_map(|e| e.downcast_ref::<io::Error>()).any(|io_err| {
        matches!(io_err.kind(), io::ErrorKind::PermissionDenied | io::ErrorKind::WouldBlock)
            || matches!(io_err.raw_os_error(), Some(32 | 33))
    })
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

    #[test]
    fn dynamic_budgets_scale_with_piece_length() {
        if cfg!(target_os = "android") {
            assert_eq!(staging_budget_for_piece(256 * 1024), 24 * 1024 * 1024);
            assert_eq!(staging_budget_for_piece(16 * 1024 * 1024), 32 * 1024 * 1024);
            assert_eq!(staging_budget_for_piece(32 * 1024 * 1024), 48 * 1024 * 1024);
            assert_eq!(hot_budget_for_piece(16 * 1024 * 1024), 32 * 1024 * 1024);
        } else {
            assert_eq!(staging_budget_for_piece(256 * 1024), 64 * 1024 * 1024);
            assert_eq!(staging_budget_for_piece(8 * 1024 * 1024), 64 * 1024 * 1024);
            assert_eq!(staging_budget_for_piece(16 * 1024 * 1024), 128 * 1024 * 1024);
            assert_eq!(staging_budget_for_piece(32 * 1024 * 1024), 128 * 1024 * 1024);
            assert_eq!(hot_budget_for_piece(4 * 1024 * 1024), 48 * 1024 * 1024);
            assert_eq!(hot_budget_for_piece(16 * 1024 * 1024), 64 * 1024 * 1024);
            assert_eq!(hot_budget_for_piece(32 * 1024 * 1024), 96 * 1024 * 1024);
        }
    }

    fn make_test_storage(dir: &Path, total_pieces: u32, piece_len: u32, staging_budget: usize) -> StreamStorage {
        let total_len = u64::from(total_pieces) * u64::from(piece_len);
        let lengths = Lengths::new(total_len, piece_len).unwrap();
        let file_info = librqbit::file_info::FileInfo {
            relative_filename: PathBuf::from("video.mkv"),
            offset_in_torrent: 0,
            piece_range: 0..total_pieces,
            len: total_len,
            attrs: Default::default(),
        };
        let path = dir.join("video.mkv");
        StreamStorage {
            output_folder: dir.to_path_buf(),
            max_file_bytes: None,
            lengths,
            file_infos: vec![file_info],
            files: vec![LazyFile::new(path, false)],
            cache: Mutex::new(PieceCache::with_budgets(staging_budget, staging_budget)),
        }
    }

    #[test]
    fn staging_eviction_protects_nearly_complete_head_pieces_and_evicts_highest_index() {
        let dir = std::env::temp_dir().join(format!("polar-storage-evict-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        const PL: u32 = 16 * 1024;
        // Staging budget holds exactly 2 pieces.
        let storage = make_test_storage(&dir, 16, PL, (2 * PL) as usize);

        // Write 75% of piece 0 and 75% of piece 1 (both head pieces actively filling).
        let chunk = vec![0xAA; 12 * 1024];
        storage.pwrite_all(0, 0, &chunk).unwrap();
        storage.pwrite_all(0, u64::from(PL), &chunk).unwrap();

        // A stray peer writes 1 chunk of far-ahead piece 10 -> piece 10 must spill directly,
        // keeping pieces 0 and 1 safely in RAM staging!
        storage.pwrite_all(0, 10 * u64::from(PL), &[0xBB; 4 * 1024]).unwrap();
        {
            let cache = storage.cache.lock().unwrap();
            assert!(cache.staging.contains_key(&0), "piece 0 must stay staged");
            assert!(cache.staging.contains_key(&1), "piece 1 must stay staged");
            assert!(!cache.staging.contains_key(&10), "far-ahead piece 10 should spill instead of evicting head");
            assert!(cache.spilled.contains(&10));
        }

        // Now test backward seek: stage pieces 12 (25%) and 14 (25%), then piece 2 arrives ->
        // highest piece index (14) must be evicted rather than FIFO oldest.
        let storage2 = make_test_storage(&dir.join("s2"), 16, PL, (2 * PL) as usize);
        std::fs::create_dir_all(dir.join("s2")).unwrap();
        let small = vec![0xCC; 4 * 1024];
        storage2.pwrite_all(0, 14 * u64::from(PL), &small).unwrap();
        storage2.pwrite_all(0, 12 * u64::from(PL), &small).unwrap();
        storage2.pwrite_all(0, 2 * u64::from(PL), &small).unwrap();
        {
            let cache = storage2.cache.lock().unwrap();
            assert!(cache.staging.contains_key(&2));
            assert!(cache.staging.contains_key(&12));
            assert!(!cache.staging.contains_key(&14), "highest-index piece 14 must be evicted first");
        }

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn on_piece_completed_handles_concurrent_reader_and_flush_failure_without_leaking_staging() {
        let dir = std::env::temp_dir().join(format!("polar-storage-c7-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        const PL: u32 = 16 * 1024;
        let storage = make_test_storage(&dir, 4, PL, (4 * PL) as usize);

        // 1. Concurrent reader holds a clone of StagingPiece Arc when on_piece_completed runs.
        let piece0: Vec<u8> = (0..PL).map(|i| (i % 251) as u8).collect();
        storage.pwrite_all(0, 0, &piece0).unwrap();
        let held_clone = storage.cache.lock().unwrap().staging.get(&0).unwrap().piece.clone();
        let valid0 = storage.lengths.validate_piece_index(0).unwrap();
        storage.on_piece_completed(valid0).unwrap();
        drop(held_clone);

        {
            let cache = storage.cache.lock().unwrap();
            assert_eq!(cache.staging_bytes, 0);
            assert!(cache.staging.is_empty());
            assert!(cache.hot.contains_key(&0));
        }
        let mut out = vec![0u8; PL as usize];
        storage.pread_exact(0, 0, &mut out).unwrap();
        assert_eq!(out, piece0);

        // 2. Simulated disk flush failure (directory blocking file creation): `on_piece_completed`
        // must propagate the error instead of silently returning Ok(()), `staging_bytes` must still
        // drop to 0, and verified bytes must stay pinned in `hot` + `dirty_hot` even when hot cache
        // fills past budget (never silently evicted until disk flush succeeds!).
        let dir_fail = dir.join("fail");
        std::fs::create_dir_all(dir_fail.join("video.mkv")).unwrap(); // directory at file path -> open fails!
        let storage_fail = make_test_storage(&dir_fail, 5, PL, (2 * PL) as usize);
        let piece1: Vec<u8> = (0..PL).map(|i| ((i * 7) % 251) as u8).collect();
        storage_fail.pwrite_all(0, 0, &piece1).unwrap();
        let valid_f0 = storage_fail.lengths.validate_piece_index(0).unwrap();
        assert!(
            storage_fail.on_piece_completed(valid_f0).is_err(),
            "on_piece_completed must fail when disk persistence fails"
        );
        {
            let cache = storage_fail.cache.lock().unwrap();
            assert_eq!(cache.staging_bytes, 0, "staging_bytes must not leak on flush failure");
            assert!(cache.hot.contains_key(&0), "piece must stay pinned hot in RAM when disk flush fails");
            assert!(cache.dirty_hot.contains(&0), "unflushed piece must be marked dirty_hot");
        }
        // Filling hot past hot_budget (2 * PL) with more pieces must NOT evict dirty piece 0!
        for idx in 1..4u32 {
            let data = vec![(idx as u8) * 17; PL as usize];
            storage_fail.insert_hot_safe(idx, Arc::from(data), false);
        }
        {
            let cache = storage_fail.cache.lock().unwrap();
            assert!(cache.hot.contains_key(&0), "dirty piece 0 must never be evicted while unflushed");
            assert!(cache.dirty_hot.contains(&0));
        }
        let mut out2 = vec![0u8; PL as usize];
        storage_fail.pread_exact(0, 0, &mut out2).unwrap();
        assert_eq!(out2, piece1);

        // Once the disk obstacle clears, inserting another piece flushes piece 0 to disk and
        // clears its dirty flag so it can be evicted safely without losing bytes.
        std::fs::remove_dir(dir_fail.join("video.mkv")).unwrap();
        storage_fail.insert_hot_safe(4, Arc::from(vec![0x55; PL as usize]), false);
        {
            let cache = storage_fail.cache.lock().unwrap();
            assert!(!cache.dirty_hot.contains(&0), "piece 0 should have flushed to disk once unblocked");
        }
        let mut out3 = vec![0u8; PL as usize];
        storage_fail.pread_exact(0, 0, &mut out3).unwrap();
        assert_eq!(out3, piece1);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn write_slice_flushes_all_victims_without_short_circuiting_and_on_piece_completed_flushes_spilling() {
        let dir = std::env::temp_dir().join(format!("polar-storage-media5-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        const PL: u32 = 16 * 1024;

        // 1. Multi-file storage where file 0 is blocked by a directory while file 1 is writable.
        //    Evicting both a piece in file 0 and a piece in file 1 in one `write_slice` call must
        //    still flush the writable victim instead of short-circuiting on the first error.
        let mf_dir = dir.join("multifile");
        std::fs::create_dir_all(mf_dir.join("a.bin")).unwrap(); // blocks file 0 flush
        let total_len = 4 * u64::from(PL);
        let lengths = Lengths::new(total_len, PL).unwrap();
        let file_infos = vec![
            librqbit::file_info::FileInfo {
                relative_filename: PathBuf::from("a.bin"),
                offset_in_torrent: 0,
                piece_range: 0..1,
                len: u64::from(PL),
                attrs: Default::default(),
            },
            librqbit::file_info::FileInfo {
                relative_filename: PathBuf::from("b.bin"),
                offset_in_torrent: u64::from(PL),
                piece_range: 1..4,
                len: 3 * u64::from(PL),
                attrs: Default::default(),
            },
        ];
        // Start with staging_budget = 2 * PL; stage piece 0 (in blocked a.bin) and piece 1 (in writable b.bin),
        // then shrink staging_budget to PL so piece 2 evicts BOTH victims in one `write_slice` call!
        let mf = StreamStorage {
            output_folder: mf_dir.clone(),
            max_file_bytes: None,
            lengths,
            file_infos,
            files: vec![LazyFile::new(mf_dir.join("a.bin"), false), LazyFile::new(mf_dir.join("b.bin"), false)],
            cache: Mutex::new(PieceCache::with_budgets((2 * PL) as usize, (2 * PL) as usize)),
        };
        let p0_part = vec![0x11u8; 4 * 1024];
        let p1_part = vec![0x22u8; 4 * 1024];
        mf.pwrite_all(0, 0, &p0_part).unwrap();
        mf.pwrite_all(1, 0, &p1_part).unwrap();
        mf.cache.lock().unwrap().staging_budget = PL as usize;
        // Piece 2 forces eviction of both piece 0 and piece 1; write_slice returns Err because a.bin failed,
        // yet b.bin's victim (piece 1) MUST have been flushed and removed from `cache.spilling`!
        assert!(mf.pwrite_all(1, u64::from(PL), &[0x33u8; 4 * 1024]).is_err());
        {
            let cache = mf.cache.lock().unwrap();
            assert!(cache.spilling.contains_key(&0), "blocked piece 0 stays in spilling");
            assert!(!cache.spilling.contains_key(&1), "writable piece 1 must be flushed despite piece 0 error");
        }
        let disk_b = std::fs::read(mf_dir.join("b.bin")).unwrap();
        assert_eq!(&disk_b[..4 * 1024], p1_part.as_slice());

        // 2. Piece left in `cache.spilling` with `!guard.spilled` (first half in spilling RAM,
        //    second half on disk): `on_piece_completed` must flush the spilling half to disk without
        //    clobbering the second half and must remove the piece from `cache.spilling`.
        let sp_dir = dir.join("spilling_ok");
        std::fs::create_dir_all(&sp_dir).unwrap();
        let sp = make_test_storage(&sp_dir, 4, PL, (2 * PL) as usize);
        let half = (PL / 2) as usize;
        let first_half: Vec<u8> = (0..half).map(|i| ((i * 3 + 1) % 251) as u8).collect();
        let second_half: Vec<u8> = (0..half).map(|i| ((i * 5 + 7) % 251) as u8).collect();
        let mut piece = StagingPiece::new(PL as usize);
        piece.write(0, &first_half).unwrap();
        {
            let mut cache = sp.cache.lock().unwrap();
            cache.spilled.insert(0);
            cache.spilling.insert(0, Arc::new(Mutex::new(piece)));
        }
        // Write second half directly to disk (as happens when a piece is already marked spilled).
        sp.files[0].pwrite_all(half as u64, &second_half).unwrap();
        let valid0 = sp.lengths.validate_piece_index(0).unwrap();
        sp.on_piece_completed(valid0).unwrap();
        {
            let cache = sp.cache.lock().unwrap();
            assert!(!cache.spilling.contains_key(&0), "spilling entry must be removed on completion");
            assert!(!cache.spilled.contains(&0));
        }
        let on_disk = std::fs::read(sp_dir.join("video.mkv")).unwrap();
        assert_eq!(&on_disk[..half], first_half.as_slice());
        assert_eq!(&on_disk[half..PL as usize], second_half.as_slice());

        // 3. Spilling piece whose flush fails in `on_piece_completed`: must return Err, remove from
        //    `cache.spilling`, and pin the full verified piece in `dirty_hot` so bytes are never lost.
        let sf_dir = dir.join("spilling_fail");
        std::fs::create_dir_all(sf_dir.join("video.mkv")).unwrap(); // blocks disk flush
        let sf = make_test_storage(&sf_dir, 2, PL, (2 * PL) as usize);
        let full_bytes: Vec<u8> = (0..PL as usize).map(|i| ((i * 11 + 3) % 251) as u8).collect();
        let mut full_piece = StagingPiece::new(PL as usize);
        full_piece.write(0, &full_bytes).unwrap();
        {
            let mut cache = sf.cache.lock().unwrap();
            cache.spilled.insert(0);
            cache.spilling.insert(0, Arc::new(Mutex::new(full_piece)));
        }
        let valid_sf0 = sf.lengths.validate_piece_index(0).unwrap();
        assert!(sf.on_piece_completed(valid_sf0).is_err());
        {
            let cache = sf.cache.lock().unwrap();
            assert!(!cache.spilling.contains_key(&0), "spilling entry must be moved to dirty_hot");
            assert!(cache.hot.contains_key(&0));
            assert!(cache.dirty_hot.contains(&0));
        }
        let mut read_back = vec![0u8; PL as usize];
        sf.pread_exact(0, 0, &mut read_back).unwrap();
        assert_eq!(read_back, full_bytes);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
