//! OpenGL of Linux, whatever draws the windows there.

use anyhow::{Context as _, Result, ensure};
use std::ffi::{CStr, c_char, c_int, c_uint, c_void};
use std::mem::transmute;
use std::ptr::null_mut;
use std::sync::OnceLock;

const NONE: c_int = 0x3038;
const OPENGL_API: c_uint = 0x30A2;
const OPENGL_BIT: c_int = 0x0008;
const RENDERABLE_TYPE: c_int = 0x3040;
const SURFACE_TYPE: c_int = 0x3033;
const PBUFFER_BIT: c_int = 0x0001;
const MAJOR: c_int = 0x3098;
const MINOR: c_int = 0x30FB;
const PROFILE_MASK: c_int = 0x30FD;
const CORE: c_int = 1;
/// Mesa's displays that belong to nothing, and NVIDIA's that belong to a graphics card.
const SURFACELESS: c_uint = 0x31DD;
const DEVICE: c_uint = 0x313F;

type Any = *mut c_void;

struct Egl {
    find: unsafe extern "C" fn(*const c_char) -> Any,
    display: unsafe extern "C" fn(Any) -> Any,
    initialize: unsafe extern "C" fn(Any, *mut c_int, *mut c_int) -> c_uint,
    bind_api: unsafe extern "C" fn(c_uint) -> c_uint,
    choose: unsafe extern "C" fn(Any, *const c_int, *mut Any, c_int, *mut c_int) -> c_uint,
    create: unsafe extern "C" fn(Any, Any, Any, *const c_int) -> Any,
    make_current: unsafe extern "C" fn(Any, Any, Any, Any) -> c_uint,
    destroy: unsafe extern "C" fn(Any, Any) -> c_uint,
}

fn egl() -> Result<&'static Egl> {
    static EGL: OnceLock<Option<Egl>> = OnceLock::new();
    let load = || -> Result<Egl> {
        let library = super::library(&["libEGL.so.1", "libEGL.so"])?;
        // SAFETY: The types are those of EGL's own header.
        let egl = unsafe {
            Egl {
                find: *library.get(b"eglGetProcAddress\0")?,
                display: *library.get(b"eglGetDisplay\0")?,
                initialize: *library.get(b"eglInitialize\0")?,
                bind_api: *library.get(b"eglBindAPI\0")?,
                choose: *library.get(b"eglChooseConfig\0")?,
                create: *library.get(b"eglCreateContext\0")?,
                make_current: *library.get(b"eglMakeCurrent\0")?,
                destroy: *library.get(b"eglDestroyContext\0")?,
            }
        };
        std::mem::forget(library);
        Ok(egl)
    };
    EGL.get_or_init(|| load().ok()).as_ref().context("EGL is not installed")
}

pub struct Context {
    display: Any,
    context: Any,
}

impl Context {
    pub fn new() -> Result<Self> {
        let egl = egl()?;
        // SAFETY: Lists end with `NONE`, and a function is only called when EGL has it.
        unsafe {
            ensure!((egl.bind_api)(OPENGL_API) != 0, "EGL has no OpenGL");
            egl.displays().into_iter().find_map(|display| egl.context(display)).context("no OpenGL context")
        }
    }

    pub fn find(name: &CStr) -> *mut c_void {
        // SAFETY: It only looks.
        egl().map_or(null_mut(), |egl| unsafe { (egl.find)(name.as_ptr()) })
    }
}

impl Egl {
    /// All that might do, the best first.
    unsafe fn displays(&self) -> Vec<Any> {
        type Platform = unsafe extern "C" fn(c_uint, Any, *const c_int) -> Any;
        type Devices = unsafe extern "C" fn(c_int, *mut Any, *mut c_int) -> c_uint;
        // SAFETY: as in `Context::new`.
        unsafe {
            let mut all = Vec::new();
            let platform = (self.find)(c"eglGetPlatformDisplayEXT".as_ptr());
            if !platform.is_null() {
                let platform: Platform = transmute(platform);
                all.push(platform(SURFACELESS, null_mut(), std::ptr::null()));
                let devices = (self.find)(c"eglQueryDevicesEXT".as_ptr());
                if !devices.is_null() {
                    let devices: Devices = transmute(devices);
                    let (mut own, mut count) = ([null_mut(); 8], 0);
                    if devices(own.len() as c_int, own.as_mut_ptr(), &raw mut count) != 0 {
                        let count = usize::try_from(count).unwrap_or(0).min(own.len());
                        all.extend(own[..count].iter().map(|device| platform(DEVICE, *device, std::ptr::null())));
                    }
                }
            }
            all.push((self.display)(null_mut()));
            all.retain(|display| !display.is_null());
            all
        }
    }

    unsafe fn context(&self, display: Any) -> Option<Context> {
        let wanted = [RENDERABLE_TYPE, OPENGL_BIT, SURFACE_TYPE, PBUFFER_BIT, NONE];
        let version = [MAJOR, 3, MINOR, 3, PROFILE_MASK, CORE, NONE];
        let (mut config, mut count) = (null_mut(), 0);
        // SAFETY: as in `Context::new`.
        unsafe {
            if (self.initialize)(display, null_mut(), null_mut()) == 0 {
                return None;
            }
            // Without one, a context fits every surface, and there is none here.
            if (self.choose)(display, wanted.as_ptr(), &raw mut config, 1, &raw mut count) == 0 || count == 0 {
                config = null_mut();
            }
            let context = (self.create)(display, config, null_mut(), version.as_ptr());
            if context.is_null() {
                return None;
            }
            if (self.make_current)(display, null_mut(), null_mut(), context) == 0 {
                (self.destroy)(display, context);
                return None;
            }
            Some(Context { display, context })
        }
    }
}

impl Drop for Context {
    fn drop(&mut self) {
        let Ok(egl) = egl() else { return };
        // SAFETY: It is this thread's.
        unsafe {
            (egl.make_current)(self.display, null_mut(), null_mut(), null_mut());
            (egl.destroy)(self.display, self.context);
        }
    }
}
