//! The few functions of libmpv that are used, as `mpv/client.h`, `mpv/render.h` and `mpv/render_gl.h` have them.

use anyhow::{Context as _, Result};
use libloading::Library;
use std::ffi::{CStr, c_char, c_int, c_void};
use std::path::PathBuf;
use std::sync::OnceLock;

pub type Handle = *mut c_void;

pub const API_TYPE: c_int = 1;
pub const GL_INIT: c_int = 2;
pub const GL_TARGET: c_int = 3;
pub const HAS_FRAME: u64 = 1;

#[repr(C)]
pub struct Parameter {
    pub kind: c_int,
    pub data: *mut c_void,
}

impl Parameter {
    pub const END: Self = Self { kind: 0, data: std::ptr::null_mut() };
}

#[repr(C)]
pub struct GlInit {
    pub find: extern "C" fn(*mut c_void, *const c_char) -> *mut c_void,
    pub context: *mut c_void,
}

#[repr(C)]
pub struct GlTarget {
    pub frame: c_int,
    pub width: c_int,
    pub height: c_int,
    /// Zero when it isn't known.
    pub format: c_int,
}

type Order = unsafe extern "C" fn(*mut c_void);

pub struct Api {
    pub create: unsafe extern "C" fn() -> Handle,
    pub set_option: unsafe extern "C" fn(Handle, *const c_char, *const c_char) -> c_int,
    pub initialize: unsafe extern "C" fn(Handle) -> c_int,
    pub destroy: Order,
    pub render_create: unsafe extern "C" fn(*mut *mut c_void, Handle, *mut Parameter) -> c_int,
    pub render_tell: unsafe extern "C" fn(*mut c_void, extern "C" fn(*mut c_void), *mut c_void),
    pub render_update: unsafe extern "C" fn(*mut c_void) -> u64,
    pub render: unsafe extern "C" fn(*mut c_void, *mut Parameter) -> c_int,
    pub render_shown: Order,
    pub render_free: Order,
    describe: unsafe extern "C" fn(c_int) -> *const c_char,
}

impl Api {
    pub fn error(&self, code: c_int) -> String {
        // SAFETY: mpv has a text for every number, which it never frees.
        unsafe { CStr::from_ptr((self.describe)(code)) }.to_string_lossy().into_owned()
    }

    fn of(library: &Library) -> Result<Self, libloading::Error> {
        // SAFETY: The types are those of mpv's headers.
        unsafe {
            Ok(Self {
                create: *library.get(b"mpv_create\0")?,
                set_option: *library.get(b"mpv_set_option_string\0")?,
                initialize: *library.get(b"mpv_initialize\0")?,
                destroy: *library.get(b"mpv_terminate_destroy\0")?,
                render_create: *library.get(b"mpv_render_context_create\0")?,
                render_tell: *library.get(b"mpv_render_context_set_update_callback\0")?,
                render_update: *library.get(b"mpv_render_context_update\0")?,
                render: *library.get(b"mpv_render_context_render\0")?,
                render_shown: *library.get(b"mpv_render_context_report_swap\0")?,
                render_free: *library.get(b"mpv_render_context_free\0")?,
                describe: *library.get(b"mpv_error_string\0")?,
            })
        }
    }
}

const NAMES: &[&str] = if cfg!(windows) {
    &["libmpv-2.dll"]
} else if cfg!(target_os = "macos") {
    &["libmpv.2.dylib", "libmpv.dylib"]
} else {
    &["libmpv.so.2", "libmpv.so.1"]
};

/// That of the app first, then that of the system.
fn places() -> impl Iterator<Item = PathBuf> {
    let beside = std::env::current_exe().ok().and_then(|app| Some(app.parent()?.to_owned())).into_iter();
    let own = beside.flat_map(|folder| ["", "../Frameworks", "../lib/polarity"].map(|inside| folder.join(inside)));
    let folders = own.chain(["/opt/homebrew/lib", "/usr/local/lib", ""].map(PathBuf::from));
    let folders: Vec<_> = std::env::var_os("POLARITY_LIBMPV").map(PathBuf::from).into_iter().chain(folders).collect();
    folders.into_iter().flat_map(|folder| NAMES.iter().map(move |name| folder.join(name)))
}

/// libmpv, which stays loaded once it was found.
pub fn loaded() -> Result<&'static Api> {
    static API: OnceLock<Api> = OnceLock::new();
    if let Some(api) = API.get() {
        return Ok(api);
    }
    let mut last = None;
    for place in places() {
        if place.is_absolute() && !place.is_file() {
            continue;
        }
        // SAFETY: Loading mpv runs nothing but the set-up of its own libraries.
        match unsafe { Library::new(&place) }.and_then(|library| Ok((Api::of(&library)?, library))) {
            Ok((api, library)) => {
                std::mem::forget(library);
                return Ok(API.get_or_init(|| api));
            }
            Err(error) => last = Some(error),
        }
    }
    Err(last.map_or_else(|| anyhow::anyhow!("nowhere"), anyhow::Error::from)).context("libmpv is not installed")
}
