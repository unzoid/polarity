//! Lets the screen show as many pictures in a second as go well with a film. Windows takes that back when
//! the app ends, however it ends.

use std::sync::mpsc::{Receiver, Sender, channel};
use tokio::sync::oneshot;
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Gdi::{
    CDS_FULLSCREEN, CDS_TYPE, ChangeDisplaySettingsExW, DEVMODEW, DISP_CHANGE_SUCCESSFUL, DM_BITSPERPEL,
    DM_DISPLAYFREQUENCY, DM_PELSHEIGHT, DM_PELSWIDTH, ENUM_CURRENT_SETTINGS, ENUM_DISPLAY_SETTINGS_MODE,
    EnumDisplaySettingsExW, GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFOEXW, MonitorFromWindow,
};
use windows::core::PCWSTR;

/// How far a screen may be from the pace of a film. mpv makes up for this much without anybody hearing it.
const SLACK: f64 = 0.0015;
/// Above this, a picture that stays a moment longer than the others is not seen.
const FAST: f64 = 150.0;

/// What Windows writes as a whole number.
fn exact(rate: u32) -> f64 {
    match rate {
        // Television is slower than what it is called by one in a thousand.
        23 | 29 | 47 | 59 | 71 | 119 | 143 | 239 => f64::from(rate + 1) / 1.001,
        rate => rate.into(),
    }
}

/// How far a screen is from showing each picture of a film equally long.
fn error(rate: f64, film: f64) -> f64 {
    let times = rate / film;
    if times < 0.99 { 1.0 } else { (times - times.round()).abs() / times }
}

/// The best among the `rates` of a screen that has the rate `now`. `None` if it has to stay as it is.
fn fitting(rates: &[u32], now: u32, film: f64) -> Option<u32> {
    if !(10.0..=121.0).contains(&film) || error(exact(now), film) < SLACK {
        return None;
    }
    let mut fit: Vec<_> = rates.iter().copied().filter(|rate| error(exact(*rate), film) < SLACK).collect();
    // Of two that are almost the same, the one that is closer to the film comes last.
    fit.sort_by(|one, other| {
        let round = |rate: &u32| exact(*rate).round();
        let off = |rate: &u32| error(exact(*rate), film);
        round(one).total_cmp(&round(other)).then(off(other).total_cmp(&off(one)))
    });
    // What it shows now says how much the cable can take.
    fit.iter().rfind(|rate| **rate <= now).or(fit.first()).copied()
}

fn mode(device: PCWSTR, which: ENUM_DISPLAY_SETTINGS_MODE) -> Option<DEVMODEW> {
    let mut mode = DEVMODEW { dmSize: size_of::<DEVMODEW>() as u16, ..Default::default() };
    // SAFETY: Windows writes no more than the size that is given with it.
    unsafe { EnumDisplaySettingsExW(device, which, &mut mode, Default::default()) }.as_bool().then_some(mode)
}

/// The name of the screen a window is on.
fn device(window: isize) -> [u16; 32] {
    let mut about = MONITORINFOEXW::default();
    about.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
    // SAFETY: A window that is gone is on the nearest screen, and the size says how much Windows may write.
    unsafe {
        let screen = MonitorFromWindow(HWND(window as *mut _), MONITOR_DEFAULTTONEAREST);
        GetMonitorInfoW(screen, (&raw mut about).cast()).ok().ok();
    }
    about.szDevice
}

fn change(device: PCWSTR, mode: Option<&DEVMODEW>, how: CDS_TYPE) -> bool {
    // SAFETY: Both live longer than the call.
    unsafe {
        ChangeDisplaySettingsExW(device, mode.map(|mode| mode as *const _), None, how, None) == DISP_CHANGE_SUCCESSFUL
    }
}

/// Changes the screen of `window` if that helps. Returns how many pictures it shows afterwards.
fn fit(window: isize, film: f64, changed: &mut Option<[u16; 32]>) -> Option<f64> {
    let name = device(window);
    let own = PCWSTR(name.as_ptr());
    let now = mode(own, ENUM_CURRENT_SETTINGS)?;
    let alike = |other: &DEVMODEW| {
        let size = |mode: &DEVMODEW| (mode.dmPelsWidth, mode.dmPelsHeight, mode.dmBitsPerPel);
        // SAFETY: For screens these are flags, which are plain numbers.
        size(other) == size(&now) && unsafe { other.Anonymous2.dmDisplayFlags == now.Anonymous2.dmDisplayFlags }
    };
    let modes: Vec<_> = (0..).map_while(|index| mode(own, ENUM_DISPLAY_SETTINGS_MODE(index))).filter(alike).collect();
    let rates: Vec<_> = modes.iter().map(|mode| mode.dmDisplayFrequency).collect();
    let Some(rate) = fitting(&rates, now.dmDisplayFrequency, film) else { return Some(exact(now.dmDisplayFrequency)) };
    let mut wanted = now;
    wanted.dmDisplayFrequency = rate;
    wanted.dmFields = DM_PELSWIDTH | DM_PELSHEIGHT | DM_BITSPERPEL | DM_DISPLAYFREQUENCY;
    if !change(own, Some(&wanted), CDS_FULLSCREEN) {
        tracing::warn!("the screen does not change to {rate} Hz");
        return Some(exact(now.dmDisplayFrequency));
    }
    tracing::info!("the screen shows {rate} Hz for a film with {film:.3}");
    *changed = Some(name);
    Some(exact(rate))
}

enum Order {
    Fit { window: isize, film: f64, told: oneshot::Sender<bool> },
    Restore,
}

fn work(orders: Receiver<Order>) {
    let mut changed = None;
    let restore = |changed: &mut Option<[u16; 32]>| {
        if let Some(name) = changed.take() {
            change(PCWSTR(name.as_ptr()), None, CDS_TYPE(0));
        }
    };
    for order in orders {
        match order {
            Order::Fit { window, film, told } => {
                let rate = fit(window, film, &mut changed);
                told.send(rate.is_some_and(|rate| rate < FAST && error(rate, film) < SLACK)).ok();
            }
            Order::Restore => restore(&mut changed),
        }
    }
    restore(&mut changed);
}

/// Changes the screen on a thread of its own, since windows hear of it at once. As it goes, the screen is as before.
pub struct Screen(Sender<Order>);

impl Screen {
    pub fn new() -> Self {
        let (orders, taken) = channel();
        std::thread::spawn(move || work(taken));
        Self(orders)
    }

    /// Tells whether the film goes at the pace of the screen from now on.
    pub fn fit(&self, window: isize, film: f64) -> oneshot::Receiver<bool> {
        let (told, answer) = oneshot::channel();
        self.0.send(Order::Fit { window, film, told }).ok();
        answer
    }

    pub fn restore(&self) {
        self.0.send(Order::Restore).ok();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_screen_shows_each_picture_equally_long() {
        let film = 24.0 / 1.001;
        let television = [23, 24, 25, 29, 30, 50, 59, 60, 100, 119, 120];
        assert_eq!(fitting(&television, 60, film), Some(23));
        assert_eq!(fitting(&television, 120, film), None, "five times each");
        assert_eq!(fitting(&television, 60, 25.0), Some(50));
        assert_eq!(fitting(&television, 60, 24.0), Some(24));
        assert_eq!(fitting(&television, 60, 30.0 / 1.001), None);
        assert_eq!(fitting(&[60, 144, 480], 480, film), None);
        assert_eq!(fitting(&[60, 144], 60, film), Some(144), "there is nothing slower");
        assert_eq!(fitting(&[60], 60, film), None, "there is nothing else");
        assert_eq!(fitting(&television, 60, 0.0), None);
        assert_eq!(fitting(&television, 24, 50.0), Some(50));
    }

    /// Nothing changes. Windows is only asked what the screen can do.
    #[test]
    #[ignore = "asks Windows about this screen"]
    fn windows_would_do_what_is_asked() {
        use windows::Win32::Graphics::Gdi::CDS_TEST;
        let name = device(0);
        let own = PCWSTR(name.as_ptr());
        let now = mode(own, ENUM_CURRENT_SETTINGS).unwrap();
        let mut rates: Vec<_> = (0..)
            .map_while(|index| mode(own, ENUM_DISPLAY_SETTINGS_MODE(index)))
            .filter(|mode| (mode.dmPelsWidth, mode.dmPelsHeight) == (now.dmPelsWidth, now.dmPelsHeight))
            .map(|mode| mode.dmDisplayFrequency)
            .collect();
        rates.dedup();
        println!("{}x{} at {} of {rates:?}", now.dmPelsWidth, now.dmPelsHeight, now.dmDisplayFrequency);
        for film in [24.0 / 1.001, 25.0, 30.0 / 1.001, 60.0] {
            println!("{film:.3}: {:?}", fitting(&rates, now.dmDisplayFrequency, film));
        }
        for rate in rates {
            let mut wanted = now;
            wanted.dmDisplayFrequency = rate;
            wanted.dmFields = DM_PELSWIDTH | DM_PELSHEIGHT | DM_BITSPERPEL | DM_DISPLAYFREQUENCY;
            assert!(change(own, Some(&wanted), CDS_TEST), "{rate}");
        }
    }
}
