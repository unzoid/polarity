//! macOS and iOS: Now Playing through apple/now_playing.m.

use std::ffi::{c_char, c_int, CString};
use std::sync::OnceLock;

use tauri::AppHandle;

use super::{pressed, NowPlaying};

extern "C" {
    #[allow(clippy::too_many_arguments)]
    fn polar_now_playing_set(
        title: *const c_char,
        subtitle: *const c_char,
        artwork_bytes: *const u8,
        artwork_len: usize,
        artwork_gen: u64,
        clear_artwork: c_int,
        playing: c_int,
        position: f64,
        duration: f64,
        rate: f64,
        can_next: c_int,
        can_previous: c_int,
    );
    fn polar_now_playing_set_artwork(artwork_gen: u64, artwork_bytes: *const u8, artwork_len: usize);
    fn polar_now_playing_clear(artwork_gen: u64);
}

/// Where the remote commands go: set the first time something plays.
static APP: OnceLock<AppHandle> = OnceLock::new();

/// A remote command from now_playing.m, on the main thread.
#[no_mangle]
pub extern "C" fn polar_media_command(action: c_int, position: f64) {
    let Some(app) = APP.get() else { return };
    let action = match action {
        0 => "play",
        1 => "pause",
        2 => "toggle",
        3 => "next",
        4 => "previous",
        5 => return pressed(app, "seek", Some(position)),
        _ => return,
    };
    pressed(app, action, None);
}

/// Text for C: no NUL inside it (NowPlaying::checked already drops control characters).
fn c_text(s: &str) -> CString {
    CString::new(s.replace('\0', "")).unwrap_or_default()
}

pub fn update(
    app: &AppHandle,
    now: Option<&NowPlaying>,
    artwork_gen: u64,
    clear_artwork: bool,
    artwork_bytes: Option<&[u8]>,
) {
    let _ = APP.set(app.clone());
    let Some(now) = now else {
        // SAFETY: FFI call with plain integer generation.
        unsafe { polar_now_playing_clear(artwork_gen) };
        return;
    };
    let title = c_text(&now.title);
    let subtitle = c_text(&now.subtitle);
    let (art_ptr, art_len) = match artwork_bytes.filter(|b| !b.is_empty()) {
        Some(bytes) => (bytes.as_ptr(), bytes.len()),
        None => (std::ptr::null(), 0),
    };
    // SAFETY: `title`, `subtitle`, and `art_ptr` (when non-null, valid for `art_len` bytes) remain
    // alive for the duration of the synchronous FFI call; `now_playing.m` copies them before returning.
    unsafe {
        polar_now_playing_set(
            title.as_ptr(),
            subtitle.as_ptr(),
            art_ptr,
            art_len,
            artwork_gen,
            clear_artwork.into(),
            now.playing.into(),
            now.position,
            now.duration,
            now.rate,
            now.can_next.into(),
            now.can_previous.into(),
        )
    }
}

pub fn set_artwork(artwork_gen: u64, bytes: &[u8]) {
    if bytes.is_empty() {
        return;
    }
    // SAFETY: `bytes` is valid for `bytes.len()` bytes during the call and copied synchronously by `now_playing.m`.
    unsafe { polar_now_playing_set_artwork(artwork_gen, bytes.as_ptr(), bytes.len()) }
}
