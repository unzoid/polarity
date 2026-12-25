//! The icon beside the clock, for as long as the window is hidden. The app runs on without it.

use crate::shell::Shell;
use anyhow::Context as _;
use futures::StreamExt as _;
use futures::channel::mpsc::{UnboundedSender, unbounded};
use gpui::{Context, Task, Window};
use polarity_backend::channel::OWN;
use polarity_backend::say;
use polarity_backend::words::t;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::cell::RefCell;
use std::sync::OnceLock;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Shell::{
    NIF_ICON, NIF_MESSAGE, NIF_SHOWTIP, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_SETVERSION, NIN_SELECT, NOTIFYICON_VERSION_4,
    NOTIFYICONDATAW, Shell_NotifyIconW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DestroyWindow, GetCursorPos,
    GetSystemMetrics, HICON, IMAGE_ICON, LR_SHARED, LoadImageW, MF_STRING, RegisterClassW, RegisterWindowMessageW,
    SM_CXSMICON, SM_CYSMICON, SW_HIDE, SW_SHOW, SetForegroundWindow, SetMenuDefaultItem, ShowWindow, TPM_NONOTIFY,
    TPM_RETURNCMD, TPM_RIGHTBUTTON, TrackPopupMenu, WINDOW_EX_STYLE, WM_APP, WM_CONTEXTMENU, WNDCLASSW, WS_POPUP,
};
use windows::core::{HSTRING, PCWSTR, w};

const CLASS: PCWSTR = w!("PolarityTray");
/// What the icon tells its window with.
const TOLD: u32 = WM_APP + 1;
/// The one the arrow keys and Enter choose.
const NIN_KEYSELECT: u32 = NIN_SELECT + 1;
const OPEN: usize = 1;
const QUIT: usize = 2;

enum Wish {
    Open,
    Quit,
}

thread_local! {
    static WISHES: RefCell<Option<UnboundedSender<Wish>>> = const { RefCell::new(None) };
}

fn wish(wish: Wish) {
    WISHES.with_borrow(|wishes| wishes.as_ref().map(|wishes| wishes.unbounded_send(wish)));
}

/// The message Windows sends when its bar was made anew, which has no icons then.
fn begun_again() -> u32 {
    static MESSAGE: OnceLock<u32> = OnceLock::new();
    // SAFETY: The name is a constant that ends with a zero.
    *MESSAGE.get_or_init(|| unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) })
}

fn icon(window: HWND) -> NOTIFYICONDATAW {
    let mut data = NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: window,
        uID: 1,
        uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP | NIF_SHOWTIP,
        uCallbackMessage: TOLD,
        ..Default::default()
    };
    data.Anonymous.uVersion = NOTIFYICON_VERSION_4;
    for (to, from) in data.szTip.iter_mut().take(127).zip(OWN.name.encode_utf16()) {
        *to = from;
    }
    // SAFETY: The icon is part of the program file, and shared, so that nobody has to let go of it.
    unsafe {
        if let Ok(module) = GetModuleHandleW(None)
            && let [wide, high] = [SM_CXSMICON, SM_CYSMICON].map(|side| GetSystemMetrics(side))
            && let Ok(image) = LoadImageW(
                Some(module.into()),
                PCWSTR(std::ptr::without_provenance(1)),
                IMAGE_ICON,
                wide,
                high,
                LR_SHARED,
            )
        {
            data.hIcon = HICON(image.0);
        }
    }
    data
}

fn put(window: HWND) -> bool {
    let data = icon(window);
    // SAFETY: Windows only reads the data during the call.
    unsafe { Shell_NotifyIconW(NIM_ADD, &data).as_bool() && Shell_NotifyIconW(NIM_SETVERSION, &data).as_bool() }
}

fn ask(window: HWND) {
    // SAFETY: The menu lives until the end of this, and the window is one of this thread.
    unsafe {
        let Ok(menu) = CreatePopupMenu() else { return };
        AppendMenuW(menu, MF_STRING, OPEN, &HSTRING::from(say!("Open {name}"; name = OWN.name))).ok();
        AppendMenuW(menu, MF_STRING, QUIT, &HSTRING::from(t("Quit"))).ok();
        SetMenuDefaultItem(menu, OPEN as u32, 0).ok();
        let mut at = POINT::default();
        GetCursorPos(&mut at).ok();
        // Only so does it go away when somebody presses elsewhere.
        let _ = SetForegroundWindow(window);
        let chosen =
            TrackPopupMenu(menu, TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON, at.x, at.y, None, window, None);
        DestroyMenu(menu).ok();
        match chosen.0 as usize {
            OPEN => wish(Wish::Open),
            QUIT => wish(Wish::Quit),
            _ => {}
        }
    }
}

extern "system" fn procedure(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match message {
        TOLD => {
            match l.0 as u32 & 0xffff {
                NIN_SELECT | NIN_KEYSELECT => wish(Wish::Open),
                WM_CONTEXTMENU => ask(window),
                _ => {}
            }
            return LRESULT(0);
        }
        message if message == begun_again() => _ = put(window),
        _ => {}
    }
    // SAFETY: This is what Windows called the procedure with.
    unsafe { DefWindowProcW(window, message, w, l) }
}

pub struct Tray {
    window: HWND,
    _hearing: Task<()>,
}

impl Tray {
    /// Puts the icon there. The window comes back when somebody presses it.
    pub fn new(window: &mut Window, cx: &mut Context<Shell>) -> anyhow::Result<Self> {
        static REGISTERED: OnceLock<bool> = OnceLock::new();
        // SAFETY: The class names a procedure that lives as long as the program, and the window belongs to this
        // thread, which is the one that runs its messages.
        let own = unsafe {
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
            // Nobody sees it. It has to be one of its own to hear of a new bar.
            let none = WINDOW_EX_STYLE::default();
            CreateWindowExW(none, CLASS, w!(""), WS_POPUP, 0, 0, 0, 0, None, None, Some(program.into()), None)
                .context("no window for the icon")?
        };
        let (wishes, mut hears) = unbounded();
        let hearing = cx.spawn_in(window, async move |shell, cx| {
            while let Some(wish) = hears.next().await {
                let done = shell.update_in(cx, |shell, window, cx| match wish {
                    Wish::Open => shell.come_back(window),
                    Wish::Quit => cx.quit(),
                });
                if done.is_err() {
                    return;
                }
            }
        });
        WISHES.set(Some(wishes));
        let tray = Self { window: own, _hearing: hearing };
        anyhow::ensure!(put(own), "Windows takes no icon");
        Ok(tray)
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        WISHES.set(None);
        // SAFETY: Both were made on this thread, and nobody else takes them away.
        unsafe {
            let _ = Shell_NotifyIconW(NIM_DELETE, &icon(self.window));
            DestroyWindow(self.window).ok();
        }
    }
}

fn turn(window: &Window, is_seen: bool) {
    if let Ok(RawWindowHandle::Win32(own)) = HasWindowHandle::window_handle(window).map(|handle| handle.as_raw()) {
        // SAFETY: It is the window of the app, which is there.
        let _ = unsafe { ShowWindow(HWND(own.hwnd.get() as *mut _), if is_seen { SW_SHOW } else { SW_HIDE }) };
    }
}

pub fn hide(window: &Window) {
    turn(window, false);
}

pub fn show(window: &Window) {
    turn(window, true);
}
