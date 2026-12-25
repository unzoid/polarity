//! What both programs see: a few numbers, and events for "glass wants the film" and "there is a frame".

use std::sync::atomic::AtomicU32;
use windows::Win32::Foundation::{
    CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, INVALID_HANDLE_VALUE, S_OK, WAIT_OBJECT_0,
};
use windows::Win32::Graphics::Dxgi::IDXGIKeyedMutex;
use windows::Win32::System::Memory::{
    CreateFileMappingW, FILE_MAP_ALL_ACCESS, MEMORY_MAPPED_VIEW_ADDRESS, MapViewOfFile, OpenFileMappingW,
    PAGE_READWRITE, UnmapViewOfFile,
};
use windows::Win32::System::Threading::{CreateEventW, INFINITE, SetEvent, WaitForSingleObject};
use windows::core::{HSTRING, Interface as _};

pub const SPACE_SCREEN: u32 = 0;
pub const SPACE_PQ: u32 = 1;
pub const SPACE_LINEAR: u32 = 2;

/// Starts as zeros.
#[repr(C)]
pub struct Shared {
    /// Whether glass is drawn.
    pub wanted: AtomicU32,
    /// Which texture is the one in use. Another size or format is another texture.
    pub turn: AtomicU32,
    pub space: AtomicU32,
    /// Frames copied so far.
    pub count: AtomicU32,
    /// How many those were when glass began to be drawn.
    pub before: AtomicU32,
    pub closed: AtomicU32,
}

pub fn texture_name(name: &str, turn: u32) -> String {
    format!("Local\\{name}-{turn}")
}

/// The numbers and the events, for as long as somebody holds them.
pub struct Link {
    name: String,
    memory: HANDLE,
    view: MEMORY_MAPPED_VIEW_ADDRESS,
    want: HANDLE,
    fresh: HANDLE,
}

// SAFETY: handles belong to the process, and the memory only holds atomics.
unsafe impl Send for Link {}
unsafe impl Sync for Link {}

impl Link {
    pub fn create(name: &str) -> windows::core::Result<Self> {
        let own = HSTRING::from(format!("Local\\{name}"));
        let size = size_of::<Shared>() as u32;
        // SAFETY: Windows only reads the name.
        unsafe {
            let memory = CreateFileMappingW(INVALID_HANDLE_VALUE, None, PAGE_READWRITE, 0, size, &own)?;
            if GetLastError() == ERROR_ALREADY_EXISTS {
                CloseHandle(memory).ok();
                return Err(ERROR_ALREADY_EXISTS.into());
            }
            Self::new(name, memory)
        }
    }

    pub fn open(name: &str) -> windows::core::Result<Self> {
        // SAFETY: Windows only reads the name.
        unsafe {
            Self::new(name, OpenFileMappingW(FILE_MAP_ALL_ACCESS.0, false, &HSTRING::from(format!("Local\\{name}")))?)
        }
    }

    /// # Safety
    /// `memory` holds a [`Shared`] and belongs to nobody else.
    unsafe fn new(name: &str, memory: HANDLE) -> windows::core::Result<Self> {
        let event =
            |what: &str| unsafe { CreateEventW(None, false, false, &HSTRING::from(format!("Local\\{name}-{what}"))) };
        let mut link = Self {
            name: name.to_owned(),
            memory,
            view: MEMORY_MAPPED_VIEW_ADDRESS::default(),
            want: HANDLE::default(),
            fresh: HANDLE::default(),
        };
        link.view = unsafe { MapViewOfFile(memory, FILE_MAP_ALL_ACCESS, 0, 0, size_of::<Shared>()) };
        if link.view.Value.is_null() {
            return Err(windows::core::Error::from_thread());
        }
        link.want = event("want")?;
        link.fresh = event("fresh")?;
        Ok(link)
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn shared(&self) -> &Shared {
        // SAFETY: the view is as large as `Shared`, starts at a page and is there as long as `self`.
        unsafe { &*self.view.Value.cast::<Shared>() }
    }

    /// Wakes mpv's side.
    pub fn want(&self) {
        // SAFETY: the event is open.
        unsafe { SetEvent(self.want) }.ok();
    }

    /// Set when the app begins to want frames.
    pub fn wanting(&self) -> HANDLE {
        self.want
    }

    /// Wakes the app's side.
    pub fn tell(&self) {
        // SAFETY: the event is open.
        unsafe { SetEvent(self.fresh) }.ok();
    }

    /// Sleeps until there is a frame. `false` when there won't be any more.
    pub fn wait_for_frame(&self) -> bool {
        // SAFETY: the event is open.
        let woken = unsafe { WaitForSingleObject(self.fresh, INFINITE) } == WAIT_OBJECT_0;
        woken && self.shared().closed.load(std::sync::atomic::Ordering::Acquire) == 0
    }

    pub fn close(&self) {
        self.shared().closed.store(1, std::sync::atomic::Ordering::Release);
        self.want();
        self.tell();
    }
}

impl Drop for Link {
    fn drop(&mut self) {
        // SAFETY: nobody else closes them.
        unsafe {
            if !self.view.Value.is_null() {
                UnmapViewOfFile(self.view).ok();
            }
            for handle in [self.memory, self.want, self.fresh] {
                if !handle.is_invalid() {
                    CloseHandle(handle).ok();
                }
            }
        }
    }
}

/// Takes a texture for this program unless the other one has it for that many milliseconds.
pub fn take(lock: &IDXGIKeyedMutex, patience: u32) -> bool {
    // SAFETY: a call as the binding makes it. That one takes "not yet" for a success.
    unsafe { (lock.vtable().AcquireSync)(lock.as_raw(), 0, patience) == S_OK }
}
