//! Windows lets mpv draw into a window that lies inside the one of the app, below everything the app draws.

use anyhow::Context as _;
use futures::StreamExt as _;
use futures::channel::mpsc::unbounded;
use gpui::{App, Task, Window};
use polarity_backend::player::Player as Mpv;
use polarity_film::{Film, LIBRARY};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::OnceLock;
use uiui::{Below, Light, set_below};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Direct3D11::{ID3D11Device, ID3D11Texture2D};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, IsIconic, RegisterClassW, SWP_NOACTIVATE, SWP_NOZORDER, SetCursor,
    SetWindowPos, WINDOW_EX_STYLE, WNDCLASSW, WS_CHILD, WS_CLIPCHILDREN, WS_DISABLED, WS_EX_NOPARENTNOTIFY, WS_VISIBLE,
};
use windows::core::{PCWSTR, w};

const CLASS: PCWSTR = w!("PolarityVideo");

pub struct Video {
    window: HWND,
    size: Cell<[i32; 2]>,
}

extern "system" fn procedure(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    // SAFETY: This is what Windows called the procedure with.
    unsafe { DefWindowProcW(window, message, w, l) }
}

impl Video {
    pub fn new(inside: &Window) -> anyhow::Result<Self> {
        let handle = HasWindowHandle::window_handle(inside).map_err(|error| anyhow::anyhow!("{error}"))?;
        let RawWindowHandle::Win32(parent) = handle.as_raw() else { anyhow::bail!("not a window of Windows") };
        let parent = HWND(parent.hwnd.get() as *mut _);
        static REGISTERED: OnceLock<bool> = OnceLock::new();
        // SAFETY: The class names a procedure that lives as long as the program. The parent is a live window of
        // this thread, which is the one that runs its messages.
        unsafe {
            let program = GetModuleHandleW(None)?;
            REGISTERED.get_or_init(|| {
                let class = WNDCLASSW {
                    lpfnWndProc: Some(procedure),
                    hInstance: program.into(),
                    lpszClassName: CLASS,
                    ..Default::default()
                };
                RegisterClassW(&class) != 0
            });
            // A window that is off leaves the mouse and the keys to the one it is in.
            let style = WS_CHILD | WS_VISIBLE | WS_DISABLED | WS_CLIPCHILDREN;
            let window = CreateWindowExW(
                WINDOW_EX_STYLE(WS_EX_NOPARENTNOTIFY.0),
                CLASS,
                w!(""),
                style,
                0,
                0,
                16,
                16,
                Some(parent),
                None,
                Some(program.into()),
                None,
            )
            .context("no window for the video")?;
            Ok(Self { window, size: Cell::new([16, 16]) })
        }
    }

    /// What mpv is told to draw into.
    pub fn id(&self) -> isize {
        self.window.0 as isize
    }

    /// mpv draws by itself.
    pub fn begin(&self, _: &Mpv, _: &Window, _: &App) {}

    /// The film as a part of what the app draws, which it isn't here.
    pub fn backdrop(&self) -> Option<gpui::Empty> {
        None
    }

    /// Makes it as large as the window it is in.
    pub fn fill(&self, inside: &Window) {
        let (extent, scale) = (inside.viewport_size(), inside.scale_factor());
        let size = [extent.width, extent.height].map(|side| (f32::from(side) * scale).round() as i32);
        if self.size.replace(size) != size {
            // SAFETY: The window belongs to this thread and lives as long as this does.
            let moved =
                unsafe { SetWindowPos(self.window, None, 0, 0, size[0], size[1], SWP_NOACTIVATE | SWP_NOZORDER) };
            if let Err(error) = moved {
                tracing::warn!("the video keeps its size: {error}");
            }
        }
    }
}

impl Drop for Video {
    fn drop(&mut self) {
        // SAFETY: It was made on this thread and nobody else destroys it. It is gone already when the window
        // it was in is, which is no harm.
        unsafe { DestroyWindow(self.window) }.ok();
    }
}

/// Lets the glass of the player see the film.
pub struct Sight {
    film: Rc<Seen>,
    /// Draws the window again for every new frame of the film, as long as there is glass above it.
    _following: Task<()>,
}

struct Seen(Film);

impl Below for Seen {
    fn newest(&self, device: &ID3D11Device) -> Option<(u32, Light)> {
        let frame = self.0.frame(device)?;
        let light = match frame.light {
            polarity_film::Light::Screen => Light::Screen,
            polarity_film::Light::Pq { white } => Light::Pq { white },
            polarity_film::Light::Linear { white } => Light::Linear { white },
        };
        Some((frame.count, light))
    }

    fn read(&self, with: &mut dyn FnMut(&ID3D11Texture2D)) -> bool {
        self.0.read(with)
    }
}

impl Sight {
    pub fn new(window: &Window, cx: &App) -> anyhow::Result<Self> {
        let film = Rc::new(Seen(Film::new()?));
        if let Ok(RawWindowHandle::Win32(own)) = HasWindowHandle::window_handle(window).map(|handle| handle.as_raw()) {
            film.0.measure_white(own.hwnd.get());
        }
        let (told, mut frames) = unbounded();
        film.0.listen(move || {
            told.unbounded_send(()).ok();
        });
        let below: Rc<dyn Below> = film.clone();
        set_below(Some(&below), window);
        let seen = Rc::downgrade(&film);
        let _following = window.spawn(cx, async move |cx| {
            while frames.next().await.is_some() {
                // One picture is enough for all that came since.
                while frames.try_recv().is_ok() {}
                let Some(film) = seen.upgrade() else { return };
                if film.0.is_seen() && cx.update(|window, _| window.present_again()).is_err() {
                    return;
                }
            }
        });
        Ok(Self { film, _following })
    }

    /// What mpv needs to know: the library it loads, and who asks.
    pub fn plugin(&self) -> Option<(PathBuf, String)> {
        let folder = std::env::current_exe().ok()?.parent()?.to_owned();
        let library =
            [folder.join(LIBRARY), folder.join("deps").join(LIBRARY)].into_iter().find(|file| file.is_file())?;
        Some((library, self.film.0.name().to_owned()))
    }

    /// Glass sees nothing below the window from now on.
    pub fn end(self, window: &Window) {
        set_below(None, window);
    }
}

/// Whether nothing of the window is seen but its button in the taskbar.
pub fn is_minimized(window: &Window) -> bool {
    let handle = HasWindowHandle::window_handle(window).ok().map(|handle| handle.as_raw());
    let Some(RawWindowHandle::Win32(handle)) = handle else { return false };
    // SAFETY: it only asks, and an old window is no window.
    unsafe { IsIconic(HWND(handle.hwnd.get() as *mut _)) }.as_bool()
}

/// Hides the mouse pointer until the mouse moves.
pub fn hide_pointer(_: &App) {
    // SAFETY: No pointer is one that can always be set.
    unsafe { SetCursor(None) };
}
