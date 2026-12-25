//! mpv's side: a script in the form of a library (mpv/client.h, "C plugins"). It looks at every frame just
//! before mpv puts it on the screen, on the thread that does, by standing in for `IDXGISwapChain::Present`.

use crate::VARIABLE;
use crate::shared::{Link, SPACE_LINEAR, SPACE_PQ, SPACE_SCREEN, take, texture_name};
use std::ffi::{CStr, c_char, c_int, c_void};
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock, PoisonError};
use windows::Win32::Foundation::{CloseHandle, HANDLE, HMODULE, WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_WARP;
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_RENDER_TARGET, D3D11_BIND_SHADER_RESOURCE, D3D11_CREATE_DEVICE_FLAG,
    D3D11_RESOURCE_MISC_SHARED_KEYEDMUTEX, D3D11_RESOURCE_MISC_SHARED_NTHANDLE, D3D11_SDK_VERSION,
    D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT, D3D11CreateDevice, ID3D11Device, ID3D11Texture2D,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_R16G16B16A16_FLOAT, DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, DXGI_SHARED_RESOURCE_READ, DXGI_SHARED_RESOURCE_WRITE, DXGI_SWAP_CHAIN_DESC1,
    DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL, DXGI_USAGE_RENDER_TARGET_OUTPUT, IDXGIFactory2, IDXGIKeyedMutex, IDXGIResource1,
    IDXGISwapChain,
};
use windows::Win32::System::LibraryLoader::{
    GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_PIN, GetModuleHandleExW,
};
use windows::Win32::System::Memory::{PAGE_PROTECTION_FLAGS, PAGE_READWRITE, VirtualProtect};
use windows::Win32::System::Threading::{CreateEventW, INFINITE, SetEvent, WaitForMultipleObjects};
use windows::core::{HRESULT, HSTRING, Interface as _, PCWSTR, Result};

#[repr(C)]
pub struct Handle {
    _private: [u8; 0],
}

#[repr(C)]
pub struct Event {
    id: c_int,
    _error: c_int,
    _userdata: u64,
    _data: *mut c_void,
}

const SHUTDOWN: c_int = 1;
const GAMMA: &CStr = c"video-target-params/gamma";

type Wake = unsafe extern "C" fn(*mut c_void);
type WaitEvent = unsafe extern "C" fn(*mut Handle, f64) -> *mut Event;
type SetWakeup = unsafe extern "C" fn(*mut Handle, Option<Wake>, *mut c_void);
type GetText = unsafe extern "C" fn(*mut Handle, *const c_char) -> *mut c_char;
type Order = unsafe extern "C" fn(*mut Handle, u64, *const *const c_char) -> c_int;
type Free = unsafe extern "C" fn(*mut c_void);

// mpv writes its functions into these before it opens the library.
#[unsafe(no_mangle)]
pub static mut pfn_mpv_wait_event: Option<WaitEvent> = None;
#[unsafe(no_mangle)]
pub static mut pfn_mpv_set_wakeup_callback: Option<SetWakeup> = None;
#[unsafe(no_mangle)]
pub static mut pfn_mpv_get_property_string: Option<GetText> = None;
#[unsafe(no_mangle)]
pub static mut pfn_mpv_command_async: Option<Order> = None;
#[unsafe(no_mangle)]
pub static mut pfn_mpv_free: Option<Free> = None;

unsafe extern "C" fn wake(event: *mut c_void) {
    // SAFETY: the event is open until the script ends.
    unsafe { SetEvent(HANDLE(event)) }.ok();
}

/// Runs on a thread of its own until mpv ends.
///
/// # Safety
/// Only mpv calls it, with the handle of this script.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mpv_open_cplugin(handle: *mut Handle) -> c_int {
    // SAFETY: mpv filled them in, and nobody writes them any more.
    let functions =
        unsafe { (pfn_mpv_wait_event, pfn_mpv_set_wakeup_callback, pfn_mpv_get_property_string, pfn_mpv_free) };
    let (Some(wait_event), Some(set_wakeup), Some(get_text), Some(free)) = functions else { return -1 };
    // SAFETY: as above.
    let Some(order) = (unsafe { pfn_mpv_command_async }) else { return -1 };
    let Some(link) = std::env::var(VARIABLE).ok().and_then(|name| Link::open(&name).ok()) else { return -1 };
    let link: &'static Link = LINK.get_or_init(|| link);
    let mpv = Mpv { handle, wait_event, get_text, order, free };
    // SAFETY: the event is closed after the last call that knows it.
    unsafe {
        let Ok(events) = CreateEventW(None, false, true, None) else { return -1 };
        set_wakeup(handle, Some(wake), events.0);
        follow(&mpv, link, events);
        set_wakeup(handle, None, std::ptr::null_mut());
        CloseHandle(events).ok();
    }
    0
}

struct Mpv {
    handle: *mut Handle,
    wait_event: WaitEvent,
    get_text: GetText,
    order: Order,
    free: Free,
}

impl Mpv {
    /// Hears what is new. `false` when mpv ends.
    fn hears(&self) -> bool {
        loop {
            // SAFETY: the handle is this script's own, and an event lives until the next call.
            match unsafe { (*(self.wait_event)(self.handle, 0.0)).id } {
                0 => return true,
                SHUTDOWN => return false,
                _ => {}
            }
        }
    }

    fn is(&self, property: &CStr, wanted: &CStr) -> bool {
        // SAFETY: mpv returns a text that is freed below, or nothing.
        unsafe {
            let text = (self.get_text)(self.handle, property.as_ptr());
            if text.is_null() {
                return false;
            }
            let is = CStr::from_ptr(text) == wanted;
            (self.free)(text.cast());
            is
        }
    }

    /// Has the frame drawn once more, which nothing else does while the film stands still.
    fn draw_again(&self) {
        let words = [c"show-text".as_ptr(), c" ".as_ptr(), c"1".as_ptr(), std::ptr::null()];
        // SAFETY: mpv copies the words during the call.
        unsafe { (self.order)(self.handle, 0, words.as_ptr()) };
    }
}

fn follow(mpv: &Mpv, link: &Link, events: HANDLE) {
    /// Longer than a frame of a film, in milliseconds.
    const SOON: u32 = 50;
    /// Enough for a frame that is already on its way when the film stops.
    const AT_ONCE: u32 = 4;
    /// The light can change with the film, and mpv doesn't say so.
    const LATER: u32 = 1000;
    let shared = link.shared();
    let mut patience = INFINITE;
    loop {
        // SAFETY: both are open.
        let woken = unsafe { WaitForMultipleObjects(&[events, link.wanting()], false, patience) };
        if shared.closed.load(Ordering::Acquire) != 0 {
            break;
        }
        if woken == WAIT_OBJECT_0 {
            if !mpv.hears() {
                break;
            }
        } else if shared.wanted.load(Ordering::Acquire) == 0 {
            // The texture is as large as the screen.
            *COPY.lock().unwrap_or_else(PoisonError::into_inner) = None;
            patience = INFINITE;
        } else {
            IS_PQ.store(mpv.is(GAMMA, c"pq").into(), Ordering::Release);
            if woken != WAIT_TIMEOUT {
                let soon = if mpv.is(c"pause", c"yes") { AT_ONCE } else { SOON };
                patience = if stand_in().is_ok() { soon } else { INFINITE };
            } else {
                if shared.count.load(Ordering::Acquire) == shared.before.load(Ordering::Acquire) {
                    mpv.draw_again();
                }
                patience = LATER;
            }
        }
    }
    shared.wanted.store(0, Ordering::Release);
}

static LINK: OnceLock<Link> = OnceLock::new();
static IS_PQ: AtomicU32 = AtomicU32::new(0);
static COPY: Mutex<Option<Shown>> = Mutex::new(None);
/// What `Present` is without this library.
static PRESENT: AtomicUsize = AtomicUsize::new(0);

type Present = unsafe extern "system" fn(*mut c_void, u32, u32) -> HRESULT;

unsafe extern "system" fn present(chain: *mut c_void, interval: u32, flags: u32) -> HRESULT {
    if let Some(link) = LINK.get()
        && link.shared().wanted.load(Ordering::Acquire) != 0
        // SAFETY: mpv calls it with a swapchain that lives through the call.
        && let Some(chain) = unsafe { IDXGISwapChain::from_raw_borrowed(&chain) }
    {
        // Without the frame the glass is dark, which is no reason to do anything about it here.
        let _ = keep(link, chain);
    }
    // SAFETY: it was the entry of the same table.
    unsafe { std::mem::transmute::<usize, Present>(PRESENT.load(Ordering::Acquire))(chain, interval, flags) }
}

/// Writes `present` into the table that all swapchains share.
fn stand_in() -> Result<()> {
    if PRESENT.load(Ordering::Acquire) != 0 {
        return Ok(());
    }
    // SAFETY: every description lives through its call, and the table is that of the system's own class.
    unsafe {
        // The library may never go, as mpv calls into it from now on.
        let mut own = HMODULE::default();
        let pinned = GET_MODULE_HANDLE_EX_FLAG_PIN | GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS;
        GetModuleHandleExW(pinned, PCWSTR(present as *const () as *const u16), &mut own)?;
        let mut device = None;
        let none = D3D11_CREATE_DEVICE_FLAG::default();
        D3D11CreateDevice(
            None,
            D3D_DRIVER_TYPE_WARP,
            HMODULE::default(),
            none,
            None,
            D3D11_SDK_VERSION,
            Some(&mut device),
            None,
            None,
        )?;
        let device = device.ok_or_else(windows::core::Error::empty)?;
        let small = DXGI_SWAP_CHAIN_DESC1 {
            Width: 8,
            Height: 8,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
            BufferCount: 2,
            SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
            ..Default::default()
        };
        let chain = CreateDXGIFactory1::<IDXGIFactory2>()?.CreateSwapChainForComposition(&device, &small, None)?;
        let chain: IDXGISwapChain = chain.cast()?;
        let entry = (&raw const chain.vtable().Present).cast_mut().cast::<usize>();
        let mut before = PAGE_PROTECTION_FLAGS::default();
        VirtualProtect(entry.cast(), size_of::<usize>(), PAGE_READWRITE, &mut before)?;
        PRESENT.store(entry.read(), Ordering::Release);
        AtomicUsize::from_ptr(entry).store(present as *const () as usize, Ordering::Release);
        VirtualProtect(entry.cast(), size_of::<usize>(), before, &mut before)
    }
}

struct Shown {
    is: D3D11_TEXTURE2D_DESC,
    /// The device, only to tell one from another.
    device: usize,
    texture: ID3D11Texture2D,
    lock: IDXGIKeyedMutex,
    /// The name is there for as long as this is.
    handle: HANDLE,
}

// SAFETY: textures can be used on every thread, one at a time.
unsafe impl Send for Shown {}

impl Drop for Shown {
    fn drop(&mut self) {
        // SAFETY: it was made for this texture alone.
        unsafe { CloseHandle(self.handle) }.ok();
    }
}

/// Copies the frame that is about to be shown.
fn keep(link: &Link, chain: &IDXGISwapChain) -> Result<()> {
    /// The app only holds the texture for as long as it takes to ask for a copy, in milliseconds.
    const PATIENCE: u32 = 2;
    let shared = link.shared();
    // SAFETY: every texture is used while it is held.
    unsafe {
        let next: ID3D11Texture2D = chain.GetBuffer(0)?;
        let device: ID3D11Device = chain.GetDevice()?;
        let own = device.as_raw() as usize;
        let mut is = D3D11_TEXTURE2D_DESC::default();
        next.GetDesc(&mut is);
        let mut copy = COPY.lock().unwrap_or_else(PoisonError::into_inner);
        let fits = |known: &Shown| {
            (known.is.Width, known.is.Height, known.is.Format, known.device) == (is.Width, is.Height, is.Format, own)
        };
        if !copy.as_ref().is_some_and(fits) {
            *copy = None;
            let turn = shared.turn.load(Ordering::Acquire).wrapping_add(1);
            *copy = Some(share(&device, own, is, &texture_name(link.name(), turn))?);
            shared.turn.store(turn, Ordering::Release);
        }
        let Some(known) = &*copy else { return Ok(()) };
        if !take(&known.lock, PATIENCE) {
            return Ok(());
        }
        device.GetImmediateContext()?.CopyResource(&known.texture, &next);
        known.lock.ReleaseSync(0)?;
        let space = match (is.Format, IS_PQ.load(Ordering::Acquire)) {
            (DXGI_FORMAT_R16G16B16A16_FLOAT, _) => SPACE_LINEAR,
            (_, 0) => SPACE_SCREEN,
            _ => SPACE_PQ,
        };
        shared.space.store(space, Ordering::Release);
        shared.count.fetch_add(1, Ordering::AcqRel);
    }
    link.tell();
    Ok(())
}

fn share(device: &ID3D11Device, own: usize, is: D3D11_TEXTURE2D_DESC, name: &str) -> Result<Shown> {
    let is = D3D11_TEXTURE2D_DESC {
        MipLevels: 1,
        ArraySize: 1,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Usage: D3D11_USAGE_DEFAULT,
        BindFlags: (D3D11_BIND_SHADER_RESOURCE.0 | D3D11_BIND_RENDER_TARGET.0) as u32,
        CPUAccessFlags: 0,
        MiscFlags: (D3D11_RESOURCE_MISC_SHARED_NTHANDLE.0 | D3D11_RESOURCE_MISC_SHARED_KEYEDMUTEX.0) as u32,
        ..is
    };
    let mut texture = None;
    // SAFETY: the description and the name live through their calls.
    unsafe {
        device.CreateTexture2D(&is, None, Some(&mut texture))?;
        let texture = texture.ok_or_else(windows::core::Error::empty)?;
        let access = DXGI_SHARED_RESOURCE_READ.0 | DXGI_SHARED_RESOURCE_WRITE.0;
        let lock = texture.cast()?;
        let handle = texture.cast::<IDXGIResource1>()?.CreateSharedHandle(None, access, &HSTRING::from(name))?;
        Ok(Shown { is, device: own, texture, lock, handle })
    }
}
