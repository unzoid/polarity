//! mpv as a part of the app, for systems where no other process can draw into a window of ours. It draws
//! every frame of the film into memory, on a thread of its own, and the app draws that below everything else.

mod api;
mod context;

use anyhow::{Context as _, Result, ensure};
use api::{Api, Handle, Parameter};
use std::ffi::{CStr, CString, c_int, c_void};
use std::ptr::null_mut;
use std::sync::{Arc, Condvar, Mutex, PoisonError};

/// An mpv that runs. It is steered through its own socket, which is one of the options.
pub struct Core {
    api: &'static Api,
    handle: Handle,
}

// SAFETY: libmpv allows its functions on every thread.
unsafe impl Send for Core {}
unsafe impl Sync for Core {}

impl Core {
    /// `options` are those of the command line, `--name=value`. One that mpv doesn't know is left out, and `told`.
    pub fn new(options: &[String], told: impl Fn(&str)) -> Result<Arc<Self>> {
        let api = api::loaded()?;
        // SAFETY: These are libmpv's functions, called as its header says.
        unsafe {
            let handle = (api.create)();
            ensure!(!handle.is_null(), "mpv did not start");
            let core = Arc::new(Self { api, handle });
            for option in options {
                let (name, value) = option.trim_start_matches("--").split_once('=').unwrap_or((option, "yes"));
                let [own, value] = [CString::new(name)?, CString::new(value)?];
                if (api.set_option)(handle, own.as_ptr(), value.as_ptr()) < 0 {
                    told(name);
                }
            }
            let begun = (api.initialize)(handle);
            ensure!(begun >= 0, "mpv did not start: {}", api.error(begun));
            Ok(core)
        }
    }

    pub fn is_installed() -> bool {
        api::loaded().is_ok()
    }
}

impl Drop for Core {
    fn drop(&mut self) {
        // SAFETY: Nobody else has the handle any more.
        unsafe { (self.api.destroy)(self.handle) };
    }
}

/// A frame of the film as it is shown: with its bars and subtitles, and as large as the window.
#[derive(Default)]
pub struct Frame {
    pub size: [u32; 2],
    /// Blue, green, red and one more byte, the upper row first.
    pub pixels: Vec<u8>,
    /// Another one for every frame.
    pub count: u64,
}

#[derive(Default)]
struct State {
    size: [u32; 2],
    is_new: bool,
    ends: bool,
    /// The newest one, until somebody has looked at it.
    frame: Option<Frame>,
    /// One that was looked at, whose memory is used again.
    spare: Option<Frame>,
}

#[derive(Default)]
struct Shared {
    state: Mutex<State>,
    changed: Condvar,
}

impl Shared {
    fn change(&self, with: impl FnOnce(&mut State)) {
        with(&mut self.state.lock().unwrap_or_else(PoisonError::into_inner));
        self.changed.notify_all();
    }
}

/// Draws the film of a [`Core`] until it is dropped.
pub struct Picture {
    shared: Arc<Shared>,
}

impl Picture {
    /// `told` is called for every new frame, on another thread.
    pub fn new(core: Arc<Core>, told: impl Fn() + Send + 'static) -> Result<Self> {
        let shared = Arc::<Shared>::default();
        let own = shared.clone();
        let (begun, begins) = std::sync::mpsc::channel();
        std::thread::Builder::new().name("film".into()).spawn(move || match Drawing::new(core, &own) {
            Ok(drawing) => {
                begun.send(Ok(())).ok();
                drawing.run(&own, told);
            }
            Err(error) => drop(begun.send(Err(error))),
        })?;
        begins.recv().context("the film's thread ended")??;
        Ok(Self { shared })
    }

    /// How large frames are from now on, in pixels.
    pub fn resize(&self, size: [u32; 2]) {
        if self.shared.state.lock().unwrap_or_else(PoisonError::into_inner).size != size {
            self.shared.change(|state| (state.size, state.is_new) = (size, true));
        }
    }

    /// Looks at the newest frame, if nobody has yet.
    pub fn take<R>(&self, with: impl FnOnce(&Frame) -> R) -> Option<R> {
        let frame = self.shared.state.lock().unwrap_or_else(PoisonError::into_inner).frame.take()?;
        let result = with(&frame);
        self.shared.state.lock().unwrap_or_else(PoisonError::into_inner).spare = Some(frame);
        Some(result)
    }
}

impl Drop for Picture {
    fn drop(&mut self) {
        self.shared.change(|state| state.ends = true);
    }
}

/// What the film's thread has. The order matters: mpv's drawing ends while its context is there, and mpv last.
struct Drawing {
    renderer: *mut c_void,
    gl: context::Gl,
    core: Arc<Core>,
    _context: context::Context,
}

extern "C" fn find(_: *mut c_void, name: *const std::ffi::c_char) -> *mut c_void {
    // SAFETY: mpv gives a name that ends with a zero.
    context::Context::find(unsafe { CStr::from_ptr(name) })
}

/// mpv calls it from any of its threads, and wants it to do nothing but tell.
extern "C" fn has_new(shared: *mut c_void) {
    // SAFETY: It is the one below, which outlives mpv's drawing.
    unsafe { &*shared.cast_const().cast::<Shared>() }.change(|state| state.is_new = true);
}

impl Drawing {
    fn new(core: Arc<Core>, shared: &Arc<Shared>) -> Result<Self> {
        let context = context::Context::new()?;
        let gl = context::Gl::new()?;
        let mut renderer = null_mut();
        let init = api::GlInit { find, context: null_mut() };
        let mut parameters = [
            Parameter { kind: api::API_TYPE, data: c"opengl".as_ptr().cast_mut().cast() },
            Parameter { kind: api::GL_INIT, data: (&raw const init).cast_mut().cast() },
            Parameter::END,
        ];
        // SAFETY: The context is current on this thread, and the parameters live until mpv has read them.
        // `run` keeps what the callback is given.
        unsafe {
            let made = (core.api.render_create)(&raw mut renderer, core.handle, parameters.as_mut_ptr());
            ensure!(made >= 0, "mpv can't draw: {}", core.api.error(made));
            (core.api.render_tell)(renderer, has_new, Arc::as_ptr(shared).cast_mut().cast());
        }
        Ok(Self { renderer, gl, core, _context: context })
    }

    fn run(mut self, shared: &Arc<Shared>, told: impl Fn()) {
        let api = self.core.api;
        let (mut drawn, mut count) = ([0; 2], 0);
        loop {
            let (size, mut frame) = {
                let mut state = shared.state.lock().unwrap_or_else(PoisonError::into_inner);
                while !state.is_new && !state.ends {
                    state = shared.changed.wait(state).unwrap_or_else(PoisonError::into_inner);
                }
                if state.ends {
                    return;
                }
                state.is_new = false;
                let spare = state.spare.take();
                (state.size, spare.unwrap_or_default())
            };
            // SAFETY: The renderer lives until this is dropped.
            let has_frame = unsafe { (api.render_update)(self.renderer) } & api::HAS_FRAME != 0;
            if size.contains(&0) || (!has_frame && drawn == size) {
                shared.state.lock().unwrap_or_else(PoisonError::into_inner).spare = Some(frame);
                continue;
            }
            let target = api::GlTarget {
                frame: self.gl.target(size) as c_int,
                width: size[0] as c_int,
                height: size[1] as c_int,
                format: 0,
            };
            let mut parameters =
                [Parameter { kind: api::GL_TARGET, data: (&raw const target).cast_mut().cast() }, Parameter::END];
            // SAFETY: The context is current on this thread, and the target has this size.
            unsafe { (api.render)(self.renderer, parameters.as_mut_ptr()) };
            drawn = size;
            count += 1;
            frame.size = size;
            frame.count = count;
            self.gl.read(size, &mut frame.pixels);
            // SAFETY: as above.
            unsafe { (api.render_shown)(self.renderer) };
            shared.state.lock().unwrap_or_else(PoisonError::into_inner).frame = Some(frame);
            told();
        }
    }
}

impl Drop for Drawing {
    fn drop(&mut self) {
        // SAFETY: Its context is still current here, and mpv calls nobody after this.
        unsafe { (self.core.api.render_free)(self.renderer) };
    }
}
