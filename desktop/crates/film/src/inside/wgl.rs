//! OpenGL of Windows. The app doesn't need it there, but the rest can be tried out with it.

use anyhow::{Context as _, Result, ensure};
use std::ffi::{CStr, c_void};
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Gdi::{GetDC, HDC, ReleaseDC};
use windows::Win32::Graphics::OpenGL::{
    ChoosePixelFormat, HGLRC, PFD_DOUBLEBUFFER, PFD_DRAW_TO_WINDOW, PFD_SUPPORT_OPENGL, PIXELFORMATDESCRIPTOR,
    SetPixelFormat, wglCreateContext, wglDeleteContext, wglGetProcAddress, wglMakeCurrent,
};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow, WINDOW_EX_STYLE, WINDOW_STYLE};
use windows::core::{PCSTR, w};

pub struct Context {
    window: HWND,
    device: HDC,
    context: HGLRC,
}

impl Context {
    pub fn new() -> Result<Self> {
        // SAFETY: The window is never shown, and is this thread's until it is destroyed.
        unsafe {
            let window = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("STATIC"),
                w!(""),
                WINDOW_STYLE(0),
                0,
                0,
                16,
                16,
                None,
                None,
                None,
                None,
            )?;
            let device = GetDC(Some(window));
            let wanted = PIXELFORMATDESCRIPTOR {
                nSize: size_of::<PIXELFORMATDESCRIPTOR>() as u16,
                nVersion: 1,
                dwFlags: PFD_DRAW_TO_WINDOW | PFD_SUPPORT_OPENGL | PFD_DOUBLEBUFFER,
                cColorBits: 32,
                ..Default::default()
            };
            let format = ChoosePixelFormat(device, &raw const wanted);
            ensure!(format != 0, "no OpenGL");
            SetPixelFormat(device, format, &raw const wanted)?;
            let context = wglCreateContext(device)?;
            wglMakeCurrent(device, context)?;
            Ok(Self { window, device, context })
        }
    }

    pub fn find(name: &CStr) -> *mut c_void {
        let name = PCSTR(name.as_ptr().cast());
        // SAFETY: It only looks. What OpenGL 1 had is in the library itself.
        unsafe {
            let own =
                wglGetProcAddress(name).or_else(|| GetProcAddress(GetModuleHandleW(w!("opengl32.dll")).ok()?, name));
            own.map_or(std::ptr::null_mut(), |own| own as *mut c_void)
        }
    }
}

impl Drop for Context {
    fn drop(&mut self) {
        // SAFETY: All of it is this thread's.
        unsafe {
            wglMakeCurrent(HDC::default(), HGLRC::default()).context("still current").ok();
            wglDeleteContext(self.context).ok();
            ReleaseDC(Some(self.window), self.device);
            DestroyWindow(self.window).ok();
        }
    }
}
