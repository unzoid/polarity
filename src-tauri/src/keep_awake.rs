//! Cross-platform display keep-awake controller.
//!
//! Tracks two independent source bits so the frontend UI (`player_keep_awake`, bit 0) and
//! native in-process `libmpv` playback (bit 1) can never accidentally release each other's
//! active wake lock during episode transitions, source switches, or WebView hiccups:
//! - macOS: delegates to `src-tauri/src/macos/power.m` (direct IOKit `PreventUserIdleDisplaySleep`
//!   + `NSProcessInfo` activity + periodic `IOPMAssertionDeclareUserActivity` heartbeat).
//! - Windows: runs `SetThreadExecutionState` on a single dedicated worker thread (since Win32
//!   execution-state flags are per-thread) so HTML5 `<video>`, YouTube, trailers, and loading
//!   transitions stay awake alongside `mpv.exe`.
//! - Other targets (Linux / Android): Android handles screen wake via the WebView bridge; Linux
//!   currently acts as a tracked no-op.

const SOURCE_FRONTEND: u32 = 0;
const SOURCE_NATIVE_MPV: u32 = 1;

#[cfg_attr(not(windows), allow(dead_code))]
fn apply_source_bit(mask: u32, source: u32, on: bool) -> u32 {
    if source >= 32 {
        return mask;
    }
    let bit = 1u32 << source;
    if on {
        mask | bit
    } else {
        mask & !bit
    }
}

#[cfg(target_os = "macos")]
mod platform {
    extern "C" {
        fn polar_macos_set_keep_awake_source(source: u32, on: bool);
        fn polar_macos_clear_keep_awake();
    }

    pub(super) fn set_source(source: u32, on: bool) {
        unsafe { polar_macos_set_keep_awake_source(source, on) }
    }

    pub(super) fn clear_all() {
        unsafe { polar_macos_clear_keep_awake() }
    }
}

#[cfg(windows)]
mod platform {
    use std::sync::mpsc::{self, Sender};
    use std::sync::{Mutex, OnceLock};

    use super::apply_source_bit;

    const ES_CONTINUOUS: u32 = 0x8000_0000;
    const ES_SYSTEM_REQUIRED: u32 = 0x0000_0001;
    const ES_DISPLAY_REQUIRED: u32 = 0x0000_0002;

    extern "system" {
        fn SetThreadExecutionState(es_flags: u32) -> u32;
    }

    struct State {
        mask: u32,
        held: bool,
    }

    static STATE: Mutex<State> = Mutex::new(State { mask: 0, held: false });
    static WORKER: OnceLock<Sender<bool>> = OnceLock::new();

    fn worker() -> &'static Sender<bool> {
        WORKER.get_or_init(|| {
            let (tx, rx) = mpsc::channel::<bool>();
            let _ = std::thread::Builder::new().name("polar-keep-awake".into()).spawn(move || {
                while let Ok(on) = rx.recv() {
                    let flags =
                        if on { ES_CONTINUOUS | ES_DISPLAY_REQUIRED | ES_SYSTEM_REQUIRED } else { ES_CONTINUOUS };
                    let prev = unsafe { SetThreadExecutionState(flags) };
                    if prev == 0 {
                        tracing::warn!("SetThreadExecutionState({flags:#x}) failed");
                    }
                }
            });
            tx
        })
    }

    pub(super) fn set_source(source: u32, on: bool) {
        let Ok(mut state) = STATE.lock() else { return };
        state.mask = apply_source_bit(state.mask, source, on);
        let want = state.mask != 0;
        if want != state.held {
            state.held = want;
            let _ = worker().send(want);
        }
    }

    pub(super) fn clear_all() {
        let Ok(mut state) = STATE.lock() else { return };
        state.mask = 0;
        if state.held {
            state.held = false;
            if let Some(tx) = WORKER.get() {
                let _ = tx.send(false);
            }
        }
    }
}

#[cfg(not(any(target_os = "macos", windows)))]
mod platform {
    use std::sync::atomic::{AtomicU32, Ordering};

    static SOURCES: AtomicU32 = AtomicU32::new(0);

    pub(super) fn set_source(source: u32, on: bool) {
        if source >= 32 {
            return;
        }
        let bit = 1u32 << source;
        if on {
            SOURCES.fetch_or(bit, Ordering::SeqCst);
        } else {
            SOURCES.fetch_and(!bit, Ordering::SeqCst);
        }
    }

    pub(super) fn clear_all() {
        SOURCES.store(0, Ordering::SeqCst);
    }
}

/// Set or clear the frontend keep-awake source (bit 0, driven by `player_keep_awake`).
pub fn set_frontend(on: bool) {
    platform::set_source(SOURCE_FRONTEND, on);
}

/// Set or clear the native `libmpv` playback keep-awake source (bit 1).
pub fn set_native_mpv(on: bool) {
    platform::set_source(SOURCE_NATIVE_MPV, on);
}

/// Immediately release every keep-awake source (called on `RunEvent::Exit`).
pub fn clear_all() {
    platform::clear_all();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn source_bitmask_tracks_frontend_and_native_independently() {
        let mut mask = 0;
        mask = apply_source_bit(mask, SOURCE_FRONTEND, true);
        assert_ne!(mask, 0);
        mask = apply_source_bit(mask, SOURCE_NATIVE_MPV, true);
        mask = apply_source_bit(mask, SOURCE_FRONTEND, false);
        assert_ne!(mask, 0, "native mpv bit must keep mask active after frontend clears");
        mask = apply_source_bit(mask, SOURCE_NATIVE_MPV, false);
        assert_eq!(mask, 0);
        assert_eq!(apply_source_bit(mask, 32, true), 0, "out-of-range source bit is ignored");
    }

    #[cfg(target_os = "macos")]
    mod macos_live {
        use super::*;
        use std::ffi::{c_char, CString};
        use std::sync::Mutex;

        extern "C" {
            fn polar_macos_count_own_assertions(type_utf8: *const c_char) -> std::ffi::c_int;
        }

        static TEST_LOCK: Mutex<()> = Mutex::new(());

        fn count_assertions(kind: Option<&str>) -> i32 {
            match kind {
                Some(name) => {
                    let c = CString::new(name).unwrap();
                    unsafe { polar_macos_count_own_assertions(c.as_ptr()) }
                }
                None => unsafe { polar_macos_count_own_assertions(std::ptr::null()) },
            }
        }

        #[test]
        fn macos_keep_awake_acquires_holds_idempotently_and_releases_powerd_assertions() {
            let _guard = TEST_LOCK.lock().unwrap();
            clear_all();

            assert_eq!(count_assertions(Some("PreventUserIdleDisplaySleep")), 0);
            assert_eq!(count_assertions(Some("UserIsActive")), 0);

            // Acquire frontend source (bit 0): creates PreventUserIdleDisplaySleep + UserIsActive.
            set_frontend(true);
            let display_count = count_assertions(Some("PreventUserIdleDisplaySleep"));
            let user_active_count = count_assertions(Some("UserIsActive"));
            let total_after_first = count_assertions(None);
            assert!(display_count >= 1, "expected PreventUserIdleDisplaySleep >= 1, got {display_count}");
            assert!(user_active_count >= 1, "expected UserIsActive >= 1, got {user_active_count}");

            // Idempotent re-acquire must not duplicate or leak assertions.
            set_frontend(true);
            assert_eq!(count_assertions(None), total_after_first);

            // Independent source bits: enabling native_mpv and disabling frontend keeps assertions held.
            set_native_mpv(true);
            set_frontend(false);
            assert!(count_assertions(Some("PreventUserIdleDisplaySleep")) >= 1);
            assert!(count_assertions(Some("UserIsActive")) >= 1);

            // Releasing the last active source cleanly releases every assertion.
            set_native_mpv(false);
            assert_eq!(count_assertions(Some("PreventUserIdleDisplaySleep")), 0);
            assert_eq!(count_assertions(Some("UserIsActive")), 0);
            assert_eq!(count_assertions(None), 0);

            // clear_all drops assertions regardless of how many source bits are set.
            set_frontend(true);
            set_native_mpv(true);
            assert!(count_assertions(Some("PreventUserIdleDisplaySleep")) >= 1);
            clear_all();
            assert_eq!(count_assertions(Some("PreventUserIdleDisplaySleep")), 0);
            assert_eq!(count_assertions(Some("UserIsActive")), 0);
            assert_eq!(count_assertions(None), 0);
        }
    }
}
