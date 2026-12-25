//! The side of the app.

use crate::shared::{Link, SPACE_LINEAR, SPACE_PQ, texture_name};
use anyhow::Context as _;
use std::cell::{Cell, RefCell};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use windows::Win32::Devices::Display::{
    DISPLAYCONFIG_DEVICE_INFO_GET_SDR_WHITE_LEVEL, DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME,
    DISPLAYCONFIG_DEVICE_INFO_HEADER, DISPLAYCONFIG_SDR_WHITE_LEVEL, DISPLAYCONFIG_SOURCE_DEVICE_NAME,
    DisplayConfigGetDeviceInfo, GetDisplayConfigBufferSizes, QDC_ONLY_ACTIVE_PATHS, QueryDisplayConfig,
};
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Direct3D11::{ID3D11Device, ID3D11Device1, ID3D11Texture2D};
use windows::Win32::Graphics::Dxgi::{DXGI_SHARED_RESOURCE_READ, DXGI_SHARED_RESOURCE_WRITE, IDXGIKeyedMutex};
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFOEXW, MonitorFromWindow};
use windows::core::{HSTRING, Interface as _};

/// The variable that tells mpv's side where the app is.
pub const VARIABLE: &str = "POLARITY_FILM";
/// The library, beside the program.
pub const LIBRARY: &str = "polarity_film.dll";

/// How the numbers of a frame are meant.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Light {
    /// As the app draws.
    Screen,
    /// HDR10. White of the app has that many candelas per square metre.
    Pq { white: f32 },
    /// Linear, where one is 80 candelas per square metre.
    Linear { white: f32 },
}

/// The last frame.
#[derive(Clone, Copy, Debug)]
pub struct Frame {
    pub light: Light,
    /// Another one for every frame.
    pub count: u32,
}

/// The app's side.
pub struct Film {
    link: Arc<Link>,
    opened: RefCell<Option<(u32, usize, ID3D11Texture2D, IDXGIKeyedMutex)>>,
    asked: Cell<bool>,
    quiet: Cell<u32>,
    white: Cell<f32>,
}

impl Film {
    pub fn new() -> anyhow::Result<Self> {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let name = format!("polarity-film-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed));
        Ok(Self {
            link: Arc::new(Link::create(&name)?),
            opened: RefCell::default(),
            asked: Cell::new(false),
            quiet: Cell::new(0),
            white: Cell::new(200.0),
        })
    }

    /// What `VARIABLE` has to say to mpv.
    pub fn name(&self) -> &str {
        self.link.name()
    }

    /// The frame on the screen, for glass that is drawn now. There is none before mpv made the first.
    pub fn frame(&self, device: &ID3D11Device) -> Option<Frame> {
        self.asked.set(true);
        let shared = self.link.shared();
        let count = shared.count.load(Ordering::Acquire);
        if shared.wanted.load(Ordering::Acquire) == 0 {
            shared.before.store(count, Ordering::Release);
            shared.wanted.store(1, Ordering::Release);
            self.link.want();
        }
        if count == shared.before.load(Ordering::Acquire) {
            return None;
        }
        let turn = shared.turn.load(Ordering::Acquire);
        let mut opened = self.opened.borrow_mut();
        let own = device.as_raw() as usize;
        if !opened.as_ref().is_some_and(|(known, on, ..)| (*known, *on) == (turn, own)) {
            *opened = None;
            let (texture, lock) = self.open(device, turn).ok()?;
            *opened = Some((turn, own, texture, lock));
        }
        let light = match shared.space.load(Ordering::Acquire) {
            SPACE_PQ => Light::Pq { white: self.white.get() },
            SPACE_LINEAR => Light::Linear { white: self.white.get() },
            _ => Light::Screen,
        };
        Some(Frame { light, count })
    }

    fn open(&self, device: &ID3D11Device, turn: u32) -> anyhow::Result<(ID3D11Texture2D, IDXGIKeyedMutex)> {
        let name = HSTRING::from(texture_name(self.name(), turn));
        let access = DXGI_SHARED_RESOURCE_READ.0 | DXGI_SHARED_RESOURCE_WRITE.0;
        let device: ID3D11Device1 = device.cast()?;
        // SAFETY: it only opens a texture by its name.
        let texture: ID3D11Texture2D = unsafe { device.OpenSharedResourceByName(&name, access)? };
        let lock = texture.cast()?;
        Ok((texture, lock))
    }

    /// Reads the texture of the last frame, unless mpv writes it at the moment.
    pub fn read(&self, read: &mut dyn FnMut(&ID3D11Texture2D)) -> bool {
        let opened = self.opened.borrow();
        let Some((_, _, texture, lock)) = opened.as_ref().filter(|(.., lock)| crate::shared::take(lock, 0)) else {
            return false;
        };
        read(texture);
        // SAFETY: it was taken above.
        unsafe { lock.ReleaseSync(0) }.is_ok()
    }

    /// Whether the window has to be drawn again for a new frame. Glass that isn't drawn any more stops
    /// asking, and then so does the copying.
    pub fn is_seen(&self) -> bool {
        const PATIENCE: u32 = 3;
        let quiet = if self.asked.take() { 0 } else { self.quiet.get() + 1 };
        self.quiet.set(quiet);
        if quiet < PATIENCE {
            return true;
        }
        self.link.shared().wanted.store(0, Ordering::Release);
        self.link.want();
        *self.opened.borrow_mut() = None;
        false
    }

    /// Calls `each` for every new frame, on a thread of its own, until this is dropped.
    pub fn listen(&self, each: impl Fn() + Send + 'static) {
        let link = self.link.clone();
        let spawned = std::thread::Builder::new().name("film".into()).spawn(move || {
            while link.wait_for_frame() {
                each();
            }
        });
        drop(spawned);
    }

    /// Asks Windows how bright white is on the screen of a window, in candelas per square metre.
    pub fn measure_white(&self, window: isize) {
        if let Ok(white) = white(HWND(window as *mut _)) {
            self.white.set(white);
        }
    }
}

impl Drop for Film {
    fn drop(&mut self) {
        self.link.close();
    }
}

fn white(window: HWND) -> anyhow::Result<f32> {
    // SAFETY: every buffer is as large as it is said to be and lives through its call.
    unsafe {
        let mut monitor = MONITORINFOEXW::default();
        monitor.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
        GetMonitorInfoW(MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST), (&raw mut monitor).cast()).ok()?;
        let (mut paths, mut modes) = (0, 0);
        GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut paths, &mut modes).ok()?;
        let mut all = vec![Default::default(); paths as usize];
        let mut every = vec![Default::default(); modes as usize];
        QueryDisplayConfig(QDC_ONLY_ACTIVE_PATHS, &mut paths, all.as_mut_ptr(), &mut modes, every.as_mut_ptr(), None)
            .ok()?;
        for path in &all[..paths as usize] {
            let mut source = DISPLAYCONFIG_SOURCE_DEVICE_NAME {
                header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
                    r#type: DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME,
                    size: size_of::<DISPLAYCONFIG_SOURCE_DEVICE_NAME>() as u32,
                    adapterId: path.sourceInfo.adapterId,
                    id: path.sourceInfo.id,
                },
                ..Default::default()
            };
            if DisplayConfigGetDeviceInfo(&mut source.header) != 0 || source.viewGdiDeviceName != monitor.szDevice {
                continue;
            }
            let mut level = DISPLAYCONFIG_SDR_WHITE_LEVEL {
                header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
                    r#type: DISPLAYCONFIG_DEVICE_INFO_GET_SDR_WHITE_LEVEL,
                    size: size_of::<DISPLAYCONFIG_SDR_WHITE_LEVEL>() as u32,
                    adapterId: path.targetInfo.adapterId,
                    id: path.targetInfo.id,
                },
                ..Default::default()
            };
            if DisplayConfigGetDeviceInfo(&mut level.header) == 0 {
                return Ok(level.SDRWhiteLevel as f32 * 80.0 / 1000.0);
            }
        }
    }
    None.context("the screen is not known")
}
