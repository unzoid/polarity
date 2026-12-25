//! OpenGL without a window, for mpv to draw with, and the little that is needed of it here.

use anyhow::{Context as _, Result, ensure};
use std::ffi::{CStr, c_void};
use std::mem::transmute;
use std::ptr::null;

#[cfg(target_os = "macos")]
#[path = "cgl.rs"]
mod system;
#[cfg(all(unix, not(target_os = "macos")))]
#[path = "egl.rs"]
mod system;
#[cfg(windows)]
#[path = "wgl.rs"]
mod system;

/// It is the thread's own from when it is made until it is dropped.
pub use system::Context;

const TEXTURE_2D: u32 = 0x0DE1;
const FRAMEBUFFER: u32 = 0x8D40;
const COLOR_ATTACHMENT: u32 = 0x8CE0;
const COMPLETE: u32 = 0x8CD5;
const RGBA8: u32 = 0x8058;
const BGRA: u32 = 0x80E1;
const UNSIGNED_BYTE: u32 = 0x1401;

type Many = unsafe extern "system" fn(i32, *mut u32);
type Bind = unsafe extern "system" fn(u32, u32);
type Image = unsafe extern "system" fn(u32, i32, i32, i32, i32, i32, u32, u32, *const c_void);
type Read = unsafe extern "system" fn(i32, i32, i32, i32, u32, u32, *mut c_void);

pub struct Gl {
    bind_texture: Bind,
    image: Image,
    bind_frame: Bind,
    read: Read,
    texture: u32,
    frame: u32,
    size: [u32; 2],
}

impl Gl {
    /// Of the context of this thread.
    pub fn new() -> Result<Self> {
        let find = |name: &'static CStr| {
            let found = Context::find(name);
            ensure!(!found.is_null(), "OpenGL has no {}", name.to_string_lossy());
            Ok(found)
        };
        // SAFETY: The types are those of OpenGL's own header, and the context is current.
        unsafe {
            let make_textures: Many = transmute(find(c"glGenTextures")?);
            let make_frames: Many = transmute(find(c"glGenFramebuffers")?);
            let attach: unsafe extern "system" fn(u32, u32, u32, u32, i32) =
                transmute(find(c"glFramebufferTexture2D")?);
            let check: unsafe extern "system" fn(u32) -> u32 = transmute(find(c"glCheckFramebufferStatus")?);
            let mut gl = Self {
                bind_texture: transmute::<*mut c_void, Bind>(find(c"glBindTexture")?),
                image: transmute::<*mut c_void, Image>(find(c"glTexImage2D")?),
                bind_frame: transmute::<*mut c_void, Bind>(find(c"glBindFramebuffer")?),
                read: transmute::<*mut c_void, Read>(find(c"glReadPixels")?),
                texture: 0,
                frame: 0,
                size: [0; 2],
            };
            make_textures(1, &raw mut gl.texture);
            make_frames(1, &raw mut gl.frame);
            gl.target([16, 16]);
            (gl.bind_frame)(FRAMEBUFFER, gl.frame);
            attach(FRAMEBUFFER, COLOR_ATTACHMENT, TEXTURE_2D, gl.texture, 0);
            let state = check(FRAMEBUFFER);
            (gl.bind_frame)(FRAMEBUFFER, 0);
            ensure!(state == COMPLETE, "OpenGL can't draw into a texture ({state:#x})");
            Ok(gl)
        }
    }

    /// What mpv draws into.
    pub fn target(&mut self, size: [u32; 2]) -> u32 {
        if self.size != size {
            self.size = size;
            let [width, height] = size.map(|side| side as i32);
            // SAFETY: The texture is ours, and gets no pixels.
            unsafe {
                (self.bind_texture)(TEXTURE_2D, self.texture);
                (self.image)(TEXTURE_2D, 0, RGBA8 as i32, width, height, 0, BGRA, UNSIGNED_BYTE, null());
                (self.bind_texture)(TEXTURE_2D, 0);
            }
        }
        self.frame
    }

    /// Waits until everything is drawn.
    pub fn read(&self, size: [u32; 2], into: &mut Vec<u8>) {
        into.resize(4 * size[0] as usize * size[1] as usize, 0);
        // SAFETY: There is room for all pixels, which are four bytes each, so rows have nothing between them.
        unsafe {
            (self.bind_frame)(FRAMEBUFFER, self.frame);
            (self.read)(0, 0, size[0] as i32, size[1] as i32, BGRA, UNSIGNED_BYTE, into.as_mut_ptr().cast());
            (self.bind_frame)(FRAMEBUFFER, 0);
        }
    }
}

#[allow(dead_code)]
fn library(names: &[&str]) -> Result<libloading::Library> {
    // SAFETY: These are libraries of the system.
    names
        .iter()
        .find_map(|name| unsafe { libloading::Library::new(name) }.ok())
        .with_context(|| format!("no {}", names[0]))
}
