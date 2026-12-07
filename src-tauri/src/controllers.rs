//! Game controller detection, natively.
//!
//! The WebView's Gamepad API hides a controller until one of its buttons is
//! pressed (a fingerprinting guard), so the UI can't tell a controller is
//! plugged in — or say hello to it — until you've already used it. Here the
//! OS reports them as they come and go (gilrs: Windows.Gaming.Input / XInput
//! on Windows, evdev on Linux, IOKit on macOS), and the frontend hears about
//! it as `controller-connected` / `controller-disconnected` events. Input
//! itself still goes through the Gamepad API.
//!
//! Android and iOS have no gilrs backend: there the watcher never starts,
//! `controllers_list` answers `None`, and the UI falls back to the Gamepad API.

use std::sync::Mutex;

use serde::Serialize;
use tauri::{AppHandle, State};

use crate::locks::Locked;

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Controller {
    pub id: usize,
    pub name: String,
    /// Its charge, where the OS reports one (a wireless controller); `None` when wired or unknown.
    pub battery: Option<Battery>,
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Battery {
    /// 0–100.
    pub level: u8,
    pub charging: bool,
}

/// A controller's charge changing, sent as `controller-battery` (the notice shows the new level).
#[cfg(desktop)]
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct BatteryChange {
    id: usize,
    battery: Option<Battery>,
}

#[derive(Default)]
pub struct Controllers {
    /// `None` until the watcher is running (or if it couldn't start).
    connected: Mutex<Option<Vec<Controller>>>,
}

#[cfg(desktop)]
fn info(gilrs: &gilrs::Gilrs, id: gilrs::GamepadId) -> Controller {
    let pad = gilrs.gamepad(id);
    let name = pad.name().to_string();
    Controller { id: id.into(), battery: battery(&pad, &name), name }
}

/// Windows and Linux: what gilrs reads from the OS.
#[cfg(all(desktop, not(target_os = "macos")))]
fn battery(pad: &gilrs::Gamepad<'_>, _name: &str) -> Option<Battery> {
    use gilrs::PowerInfo;
    match pad.power_info() {
        PowerInfo::Discharging(level) => Some(Battery { level: level.min(100), charging: false }),
        PowerInfo::Charging(level) => Some(Battery { level: level.min(100), charging: true }),
        PowerInfo::Charged => Some(Battery { level: 100, charging: false }),
        PowerInfo::Wired | PowerInfo::Unknown => None,
    }
}

/// macOS: gilrs reads none there, so ask the GameController framework (macos/controller_battery.m).
#[cfg(target_os = "macos")]
fn battery(_pad: &gilrs::Gamepad<'_>, name: &str) -> Option<Battery> {
    use std::ffi::{c_char, c_int, CString};
    extern "C" {
        fn polar_macos_controller_battery(name: *const c_char, charging: *mut c_int) -> c_int;
    }
    let name = CString::new(name).ok()?;
    let mut charging: c_int = 0;
    // SAFETY: `name` is a valid C string for the call and `charging` a valid out pointer; the
    // function doesn't keep either.
    let level = unsafe { polar_macos_controller_battery(name.as_ptr(), &mut charging) };
    (level >= 0).then(|| Battery { level: level.min(100) as u8, charging: charging != 0 })
}

/// Watch for controllers on a thread of its own, for the life of the app.
#[cfg(desktop)]
pub fn watch(app: AppHandle) {
    use gilrs::{EventType, Gilrs};
    use std::time::{Duration, Instant};
    use tauri::{Emitter, Manager};

    /// After a controller connects, how long its charge is read again (the OS often has none at
    /// first), and how often. Only while its notice is likely on screen.
    const BATTERY_WATCH: Duration = Duration::from_secs(12);
    const BATTERY_EVERY: Duration = Duration::from_secs(1);
    /// Guard against tight CPU spin if `next_event_blocking(None)` returns `None` immediately
    /// (e.g. closed backend channel or OS event source failure).
    const FAST_NONE_THRESHOLD: Duration = Duration::from_millis(5);
    const FAST_NONE_BACKOFF: Duration = Duration::from_millis(50);
    const MAX_CONSECUTIVE_FAST_NONES: u32 = 16;

    std::thread::Builder::new()
        .name("controllers".into())
        .spawn(move || {
            let mut gilrs = match Gilrs::new() {
                Ok(g) => g,
                Err(gilrs::Error::NotImplemented(_)) => {
                    // Leave `connected` as `None` so the frontend falls back to the WebView Gamepad API.
                    tracing::info!("controller detection not implemented on this platform");
                    return;
                }
                Err(e) => {
                    tracing::warn!("controller detection unavailable: {e}");
                    return;
                }
            };
            let state = app.state::<Controllers>();
            let initial: Vec<Controller> = gilrs.gamepads().map(|(id, _)| info(&gilrs, id)).collect();
            let mut watch_battery = (!initial.is_empty()).then(|| Instant::now() + BATTERY_WATCH);
            *state.connected.locked() = Some(initial);
            let mut battery_read = Instant::now();
            let mut consecutive_fast_nones = 0u32;

            loop {
                // Sleep indefinitely when idle; only wake every BATTERY_EVERY while the post-connect battery window is active.
                let timeout = watch_battery.map(|_| BATTERY_EVERY);
                let before_wait = Instant::now();
                if let Some(ev) = gilrs.next_event_blocking(timeout) {
                    consecutive_fast_nones = 0;
                    match ev.event {
                        EventType::Connected => {
                            let c = info(&gilrs, ev.id);
                            {
                                let mut list = state.connected.locked();
                                let list = list.get_or_insert_with(Vec::new);
                                list.retain(|x| x.id != c.id);
                                list.push(c.clone());
                            }
                            let _ = app.emit("controller-connected", c);
                            watch_battery = Some(Instant::now() + BATTERY_WATCH);
                            battery_read = Instant::now();
                        }
                        EventType::Disconnected => {
                            let name = gilrs.gamepad(ev.id).name().to_string();
                            let c = Controller { id: ev.id.into(), name, battery: None };
                            if let Some(list) = state.connected.locked().as_mut() {
                                list.retain(|x| x.id != c.id);
                            }
                            let _ = app.emit("controller-disconnected", c);
                        }
                        _ => {}
                    }
                } else if timeout.is_none() {
                    if before_wait.elapsed() < FAST_NONE_THRESHOLD {
                        consecutive_fast_nones += 1;
                        if consecutive_fast_nones >= MAX_CONSECUTIVE_FAST_NONES {
                            tracing::warn!("controller watcher stopping after repeated empty blocking reads");
                            *state.connected.locked() = None;
                            return;
                        }
                        std::thread::sleep(FAST_NONE_BACKOFF);
                    } else {
                        consecutive_fast_nones = 0;
                    }
                } else {
                    consecutive_fast_nones = 0;
                }

                // Read the charge again, at most once a second (a stick held keeps events coming).
                let Some(until) = watch_battery else { continue };
                if Instant::now() >= until {
                    watch_battery = None;
                    continue;
                }
                if battery_read.elapsed() < BATTERY_EVERY {
                    continue;
                }
                battery_read = Instant::now();
                let ids: Vec<usize> = state.connected.locked().iter().flatten().map(|c| c.id).collect();
                for (id, pad) in gilrs.gamepads() {
                    let id: usize = id.into();
                    if !ids.contains(&id) {
                        continue;
                    }
                    let now = battery(&pad, pad.name());
                    let mut list = state.connected.locked();
                    let Some(c) = list.iter_mut().flatten().find(|c| c.id == id) else { continue };
                    if c.battery != now {
                        c.battery = now;
                        drop(list);
                        let _ = app.emit("controller-battery", BatteryChange { id, battery: now });
                    }
                }
            }
        })
        .expect("spawn controller watcher");
}

/// Phones and TVs: nothing to watch (see the module notes).
#[cfg(mobile)]
pub fn watch(_app: AppHandle) {}

/// Controllers connected right now; `None` if native detection isn't running.
#[tauri::command]
pub fn controllers_list(state: State<'_, Controllers>) -> Option<Vec<Controller>> {
    state.connected.locked().clone()
}
