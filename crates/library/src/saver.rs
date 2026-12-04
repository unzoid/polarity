//! Writing a data file without holding up whoever changed it (critique H8, M4).
//!
//! Commands change the data in memory and call [`Saver::mark`]; a thread of
//! its own writes the file a moment later, so the player saving progress every
//! few seconds or a burst of sync merges costs one write, off the UI thread.
//! [`Saver::flush`] writes what is pending and waits (app exit). A failed
//! write is kept for [`Saver::error`] until one succeeds, so the next command
//! can still say the change wasn't saved.
//!
//! [`write_atomic`] is how every data file reaches the disk: a temp file,
//! flushed, renamed over the old one, then the folder flushed, so a crash or a
//! power cut leaves either the old file or the new one, never half of one.
//! On Linux and macOS the file is readable by its owner only: it holds API
//! keys and add-on links where there is no keychain to take them ([`crate::vault`]).

use std::fs;
use std::io::{self, Write};
use std::panic::{self, AssertUnwindSafe};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant};

static TMP_SEQ: AtomicU64 = AtomicU64::new(0);

/// Replaces `path` with `bytes`, all or nothing.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let mut name = path.file_name().unwrap_or_default().to_owned();
    name.push(format!(".{}.{seq}.tmp", std::process::id()));
    let tmp = path.with_file_name(name);

    let mut options = fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);

    // Avoid `create_dir_all` stat syscall on every steady-state write; create only when missing.
    let mut file = match options.open(&tmp) {
        Ok(f) => f,
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            if let Some(dir) = path.parent() {
                fs::create_dir_all(dir)?;
            }
            options.open(&tmp)?
        }
        Err(e) => return Err(e),
    };
    // `mode` only applies to a new file; a temp left over from a crash keeps its own.
    #[cfg(unix)]
    if let Err(e) = file.set_permissions(std::os::unix::fs::PermissionsExt::from_mode(0o600)) {
        drop(file);
        let _ = fs::remove_file(&tmp);
        return Err(e);
    }
    if let Err(e) = file.write_all(bytes).and_then(|()| file.sync_all()) {
        drop(file);
        let _ = fs::remove_file(&tmp);
        return Err(e);
    }
    drop(file);

    if let Err(e) = rename_replacing(&tmp, path) {
        let _ = fs::remove_file(&tmp);
        return Err(e);
    }
    // The rename itself is only durable once the folder is. Windows can't
    // open a folder this way and flushes renames on its own.
    #[cfg(unix)]
    if let Some(dir) = path.parent() {
        fs::File::open(dir)?.sync_all()?;
    }
    Ok(())
}

/// Renames `tmp` over `path`, retrying briefly on Windows transient sharing/access violations
/// (e.g. antivirus or search indexer holding a short read handle on `path`).
fn rename_replacing(tmp: &Path, path: &Path) -> io::Result<()> {
    #[cfg(windows)]
    {
        const BACKOFF_MS: [u64; 5] = [10, 20, 40, 80, 120];
        let mut attempt = 0;
        loop {
            match fs::rename(tmp, path) {
                Ok(()) => return Ok(()),
                Err(e)
                    if attempt < BACKOFF_MS.len()
                        && (e.kind() == io::ErrorKind::PermissionDenied
                            || matches!(e.raw_os_error(), Some(5 | 32))) =>
                {
                    thread::sleep(Duration::from_millis(BACKOFF_MS[attempt]));
                    attempt += 1;
                }
                Err(e) => return Err(e),
            }
        }
    }
    #[cfg(not(windows))]
    {
        fs::rename(tmp, path)
    }
}

/// Writes in the background, at most once per `delay` however often it is asked.
pub struct Saver {
    shared: Arc<Shared>,
    handle: Option<thread::JoinHandle<()>>,
}

struct Shared {
    state: Mutex<State>,
    changed: Condvar,
    has_error: AtomicBool,
}

#[derive(Default)]
struct State {
    /// Bumped by every `mark`.
    marked: u64,
    /// The `marked` value the last completed write attempt covered (success or failure).
    attempted: u64,
    /// The `marked` value the last *successful* write covered.
    written: u64,
    /// Write without waiting out the delay.
    hurry: bool,
    /// Stop the worker thread once any pending work completes.
    shutdown: bool,
    error: Option<String>,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        // A panic in `write` happens outside the lock; a poisoned lock still
        // holds plain counters, so keep going.
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }
}

impl Saver {
    /// Starts the writer thread. `write` reads the current data and writes it
    /// (with [`write_atomic`]); its error is what [`Saver::error`] returns.
    pub fn spawn(delay: Duration, mut write: impl FnMut() -> Result<(), String> + Send + 'static) -> Self {
        let shared = Arc::new(Shared {
            state: Mutex::default(),
            changed: Condvar::new(),
            has_error: AtomicBool::new(false),
        });
        let worker = shared.clone();
        let handle = thread::Builder::new()
            .name("polar-saver".into())
            .spawn(move || loop {
                let mut state = worker.lock();
                while state.marked == state.attempted && !state.shutdown {
                    state = worker.changed.wait(state).unwrap_or_else(|e| e.into_inner());
                }
                if state.shutdown && state.marked == state.attempted {
                    break;
                }
                // Gather whatever else changes within the delay into this write.
                if !delay.is_zero() {
                    let due = Instant::now() + delay;
                    while !state.hurry && !state.shutdown {
                        let left = due.saturating_duration_since(Instant::now());
                        if left.is_zero() {
                            break;
                        }
                        state = worker.changed.wait_timeout(state, left).unwrap_or_else(|e| e.into_inner()).0;
                    }
                }
                let covers = state.marked;
                state.hurry = false;
                drop(state);
                // A panicking `write` must not end the thread: nothing would be written again.
                let result = panic::catch_unwind(AssertUnwindSafe(&mut write))
                    .unwrap_or_else(|_| Err("the writer panicked".to_owned()));
                let mut state = worker.lock();
                state.attempted = covers;
                match result {
                    Ok(()) => {
                        state.written = covers;
                        state.error = None;
                        worker.has_error.store(false, Ordering::Release);
                    }
                    Err(err) => {
                        state.error = Some(err);
                        worker.has_error.store(true, Ordering::Release);
                    }
                }
                worker.changed.notify_all();
            })
            .expect("can't start the saver thread");
        Self { shared, handle: Some(handle) }
    }

    /// The data changed: write it soon.
    pub fn mark(&self) {
        let mut state = self.shared.lock();
        let was_idle = state.marked == state.attempted;
        state.marked += 1;
        // Only wake the worker on idle -> pending transition; avoid spurious wakeups in delay loop.
        if was_idle {
            self.shared.changed.notify_one();
        }
    }

    /// The data changed in a way someone chose (a setting, the library): write it
    /// now, without waiting out the delay, so quitting or a crash right after
    /// doesn't lose it. Doesn't wait for the write.
    pub fn mark_now(&self) {
        let mut state = self.shared.lock();
        state.marked += 1;
        state.hurry = true;
        self.shared.changed.notify_one();
    }

    /// Writes what is pending now and waits for it. If the latest write attempt
    /// previously failed, retries once so transient errors don't silently drop data on exit.
    pub fn flush(&self) {
        let mut state = self.shared.lock();
        if state.written >= state.marked {
            return;
        }
        // Previous attempt covering `state.marked` failed: bump to trigger one fresh retry.
        if state.attempted >= state.marked {
            state.marked += 1;
        }
        let target = state.marked;
        state.hurry = true;
        self.shared.changed.notify_one();
        while state.attempted < target {
            state = self.shared.changed.wait(state).unwrap_or_else(|e| e.into_inner());
        }
    }

    /// Why the last write failed, until one succeeds.
    pub fn error(&self) -> Option<String> {
        if !self.shared.has_error.load(Ordering::Acquire) {
            return None;
        }
        self.shared.lock().error.clone()
    }
}

impl Drop for Saver {
    fn drop(&mut self) {
        {
            let mut state = self.shared.lock();
            state.shutdown = true;
            state.hurry = true;
            self.shared.changed.notify_all();
        }
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn counting(delay: Duration) -> (Saver, Arc<AtomicUsize>) {
        let writes = Arc::new(AtomicUsize::new(0));
        let counter = writes.clone();
        let saver = Saver::spawn(delay, move || {
            counter.fetch_add(1, Ordering::SeqCst);
            Ok(())
        });
        (saver, writes)
    }

    #[test]
    fn many_marks_within_the_delay_are_one_write() {
        let (saver, writes) = counting(Duration::from_millis(200));
        for _ in 0..50 {
            saver.mark();
        }
        saver.flush();
        assert_eq!(writes.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn a_mark_is_written_after_the_delay_without_a_flush() {
        let (saver, writes) = counting(Duration::from_millis(10));
        saver.mark();
        let until = Instant::now() + Duration::from_secs(5);
        while writes.load(Ordering::SeqCst) == 0 && Instant::now() < until {
            thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(writes.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn flush_does_not_wait_out_the_delay() {
        let (saver, writes) = counting(Duration::from_secs(60));
        saver.mark();
        let start = Instant::now();
        saver.flush();
        assert!(start.elapsed() < Duration::from_secs(5));
        assert_eq!(writes.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn mark_now_is_written_without_waiting_out_the_delay() {
        let (saver, writes) = counting(Duration::from_secs(60));
        saver.mark_now();
        let until = Instant::now() + Duration::from_secs(5);
        while writes.load(Ordering::SeqCst) == 0 && Instant::now() < until {
            thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(writes.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn flush_with_nothing_pending_returns_and_writes_nothing() {
        let (saver, writes) = counting(Duration::from_millis(10));
        saver.flush();
        assert_eq!(writes.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn a_mark_during_a_write_gets_its_own_write() {
        let gate = Arc::new((Mutex::new(false), Condvar::new()));
        let writes = Arc::new(AtomicUsize::new(0));
        let (g, w) = (gate.clone(), writes.clone());
        let saver = Saver::spawn(Duration::ZERO, move || {
            if w.fetch_add(1, Ordering::SeqCst) == 0 {
                // Hold the first write until the test has marked again.
                let (open, cv) = &*g;
                let mut open = open.lock().unwrap();
                while !*open {
                    open = cv.wait(open).unwrap();
                }
            }
            Ok(())
        });
        saver.mark();
        while writes.load(Ordering::SeqCst) == 0 {
            thread::sleep(Duration::from_millis(1));
        }
        saver.mark();
        *gate.0.lock().unwrap() = true;
        gate.1.notify_all();
        saver.flush();
        assert_eq!(writes.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn an_error_stays_until_a_write_succeeds() {
        let fail = Arc::new(Mutex::new(true));
        let f = fail.clone();
        let saver =
            Saver::spawn(Duration::ZERO, move || if *f.lock().unwrap() { Err("disk full".into()) } else { Ok(()) });
        saver.mark();
        saver.flush();
        assert_eq!(saver.error().as_deref(), Some("disk full"));
        *fail.lock().unwrap() = false;
        saver.mark();
        saver.flush();
        assert_eq!(saver.error(), None);
    }

    #[test]
    fn write_atomic_replaces_the_file_and_leaves_no_temp() {
        let dir = std::env::temp_dir().join(format!("polar-saver-{}", std::process::id()));
        let path = dir.join("data.json");
        write_atomic(&path, b"one").unwrap();
        write_atomic(&path, b"two").unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"two");
        #[cfg(unix)]
        assert_eq!(std::os::unix::fs::PermissionsExt::mode(&fs::metadata(&path).unwrap().permissions()) & 0o777, 0o600);
        assert!(!dir.join("data.json.tmp").exists());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn flush_retries_a_previously_failed_write() {
        let fail = Arc::new(Mutex::new(true));
        let writes = Arc::new(AtomicUsize::new(0));
        let (f, w) = (fail.clone(), writes.clone());
        let saver = Saver::spawn(Duration::ZERO, move || {
            w.fetch_add(1, Ordering::SeqCst);
            if *f.lock().unwrap() {
                Err("transient lock".into())
            } else {
                Ok(())
            }
        });
        saver.mark();
        saver.flush();
        assert_eq!(saver.error().as_deref(), Some("transient lock"));
        assert_eq!(writes.load(Ordering::SeqCst), 1);
        // Transient failure clears before app exit; flush retries without needing a new mark().
        *fail.lock().unwrap() = false;
        saver.flush();
        assert_eq!(saver.error(), None);
        assert_eq!(writes.load(Ordering::SeqCst), 2);
        // Now written cleanly: a second flush does nothing.
        saver.flush();
        assert_eq!(writes.load(Ordering::SeqCst), 2);
    }
}
