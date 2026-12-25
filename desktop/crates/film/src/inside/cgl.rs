//! OpenGL of macOS.

use anyhow::{Result, ensure};
use std::ffi::{CStr, c_char, c_int, c_void};
use std::ptr::null_mut;

#[link(name = "OpenGL", kind = "framework")]
unsafe extern "C" {
    fn CGLChoosePixelFormat(attributes: *const c_int, format: *mut *mut c_void, count: *mut c_int) -> c_int;
    fn CGLDestroyPixelFormat(format: *mut c_void) -> c_int;
    fn CGLCreateContext(format: *mut c_void, share: *mut c_void, context: *mut *mut c_void) -> c_int;
    fn CGLDestroyContext(context: *mut c_void) -> c_int;
    fn CGLSetCurrentContext(context: *mut c_void) -> c_int;
}

unsafe extern "C" {
    fn dlsym(handle: *mut c_void, name: *const c_char) -> *mut c_void;
}

const PROFILE: c_int = 99;
const CORE_3_2: c_int = 0x3200;
const ACCELERATED: c_int = 73;
const ALLOW_OFFLINE: c_int = 96;
/// `RTLD_DEFAULT`: in everything the app has loaded.
const ANYWHERE: *mut c_void = -2_isize as *mut c_void;

pub struct Context(*mut c_void);

impl Context {
    pub fn new() -> Result<Self> {
        let mut context = null_mut();
        // A virtual machine has no graphics card.
        for wanted in [&[PROFILE, CORE_3_2, ACCELERATED, ALLOW_OFFLINE, 0][..], &[PROFILE, CORE_3_2, 0]] {
            let (mut format, mut count) = (null_mut(), 0);
            // SAFETY: The list ends with a zero, and what is made is destroyed once.
            unsafe {
                if CGLChoosePixelFormat(wanted.as_ptr(), &raw mut format, &raw mut count) == 0 && !format.is_null() {
                    CGLCreateContext(format, null_mut(), &raw mut context);
                    CGLDestroyPixelFormat(format);
                }
                if !context.is_null() {
                    let own = Self(context);
                    ensure!(CGLSetCurrentContext(context) == 0, "OpenGL's context can't be used");
                    return Ok(own);
                }
            }
        }
        anyhow::bail!("no OpenGL context")
    }

    pub fn find(name: &CStr) -> *mut c_void {
        // SAFETY: It only looks.
        unsafe { dlsym(ANYWHERE, name.as_ptr()) }
    }
}

impl Drop for Context {
    fn drop(&mut self) {
        // SAFETY: It is this thread's.
        unsafe {
            CGLSetCurrentContext(null_mut());
            CGLDestroyContext(self.0);
        }
    }
}
