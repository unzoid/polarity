//! Windows: the window's SystemMediaTransportControls. The keyboard's media keys, a headset's buttons
//! and the media overlay (volume flyout, lock screen, Quick Settings) all reach the app through them.

use std::sync::{Arc, Mutex};

use tauri::{AppHandle, WebviewWindow};
use windows::core::{Ref, HSTRING};
use windows::Foundation::{TimeSpan, TypedEventHandler};
use windows::Media::{
    MediaPlaybackStatus, MediaPlaybackType, PlaybackPositionChangeRequestedEventArgs, SystemMediaTransportControls,
    SystemMediaTransportControlsButton, SystemMediaTransportControlsButtonPressedEventArgs,
    SystemMediaTransportControlsTimelineProperties,
};
use windows::Storage::Streams::{DataWriter, InMemoryRandomAccessStream, RandomAccessStreamReference};
use windows::Win32::Foundation::HWND;
use windows::Win32::System::WinRT::ISystemMediaTransportControlsInterop;

use super::{pressed, NowPlaying};

struct Session {
    controls: SystemMediaTransportControls,
    /// The title, subtitle and artwork generation shown, so they're only sent again when they change.
    shown: Option<(String, String, u64)>,
    /// Generation of the active artwork slot (guarded when async artwork bytes arrive).
    artwork_gen: u64,
    /// Cached WinRT thumbnail reference for `artwork_gen`, if loaded from Rust-fetched bytes.
    thumbnail: Option<(u64, RandomAccessStreamReference)>,
    /// Last transport state sent so unchanged ticks skip redundant WinRT COM calls on the UI thread.
    transport: Option<(bool, bool, bool, u64)>,
}

/// Made the first time something plays, kept for the window's life (its button handlers with it).
static SESSION: Mutex<Option<Session>> = Mutex::new(None);

fn span(secs: f64) -> TimeSpan {
    const MAX_SECS: f64 = 86_400.0 * 365.0;
    let clamped = if secs.is_finite() { secs.clamp(0.0, MAX_SECS) } else { 0.0 };
    TimeSpan { Duration: (clamped * 10_000_000.0) as i64 }
}

fn thumbnail_from_bytes(bytes: &[u8]) -> windows::core::Result<RandomAccessStreamReference> {
    let stream = InMemoryRandomAccessStream::new()?;
    let output = stream.GetOutputStreamAt(0)?;
    let writer = DataWriter::CreateDataWriter(&output)?;
    writer.WriteBytes(bytes)?;
    writer.StoreAsync()?.join()?;
    writer.FlushAsync()?.join()?;
    let _ = writer.DetachStream()?;
    stream.Seek(0)?;
    RandomAccessStreamReference::CreateFromStream(&stream)
}

fn open(app: &AppHandle, hwnd: HWND) -> windows::core::Result<SystemMediaTransportControls> {
    let interop = windows::core::factory::<SystemMediaTransportControls, ISystemMediaTransportControlsInterop>()?;
    let controls: SystemMediaTransportControls = unsafe { interop.GetForWindow(hwnd)? };
    controls.SetIsPlayEnabled(true)?;
    controls.SetIsPauseEnabled(true)?;
    let to_page = app.clone();
    controls.ButtonPressed(&TypedEventHandler::new(
        move |_: Ref<SystemMediaTransportControls>, args: Ref<SystemMediaTransportControlsButtonPressedEventArgs>| {
            let action = match args.ok()?.Button()? {
                SystemMediaTransportControlsButton::Play => "play",
                SystemMediaTransportControlsButton::Pause => "pause",
                SystemMediaTransportControlsButton::Stop => "pause",
                SystemMediaTransportControlsButton::Next => "next",
                SystemMediaTransportControlsButton::Previous => "previous",
                _ => return Ok(()),
            };
            pressed(&to_page, action, None);
            Ok(())
        },
    ))?;
    let to_page = app.clone();
    controls.PlaybackPositionChangeRequested(&TypedEventHandler::new(
        move |_: Ref<SystemMediaTransportControls>, args: Ref<PlaybackPositionChangeRequestedEventArgs>| {
            let at = args.ok()?.RequestedPlaybackPosition()?.Duration as f64 / 10_000_000.0;
            pressed(&to_page, "seek", Some(at));
            Ok(())
        },
    ))?;
    Ok(controls)
}

pub fn update(
    app: &AppHandle,
    window: &WebviewWindow,
    now: Option<&NowPlaying>,
    artwork_gen: u64,
    clear_artwork: bool,
    artwork_bytes: Option<&[u8]>,
) -> Result<(), String> {
    let mut guard = SESSION.lock().unwrap_or_else(|e| e.into_inner());
    if guard.is_none() {
        // Nothing has played yet: nothing to clear.
        if now.is_none() {
            return Ok(());
        }
        let hwnd = HWND(window.hwnd().map_err(|e| e.to_string())?.0);
        *guard = Some(Session {
            controls: open(app, hwnd).map_err(|e| e.to_string())?,
            shown: None,
            artwork_gen,
            thumbnail: None,
            transport: None,
        });
    }
    let session = guard.as_mut().expect("made above");
    show(session, now, artwork_gen, clear_artwork, artwork_bytes).map_err(|e| e.to_string())
}

pub fn set_artwork(app: &AppHandle, artwork_gen: u64, bytes: Arc<[u8]>) {
    let Ok(thumb) = thumbnail_from_bytes(&bytes) else { return };
    let _ = app.run_on_main_thread(move || {
        let mut guard = SESSION.lock().unwrap_or_else(|e| e.into_inner());
        let Some(session) = guard.as_mut() else { return };
        if session.artwork_gen != artwork_gen || session.shown.is_none() {
            return;
        }
        if let Ok(d) = session.controls.DisplayUpdater() {
            if d.SetThumbnail(&thumb).is_ok() {
                let _ = d.Update();
                session.thumbnail = Some((artwork_gen, thumb));
            }
        }
    });
}

fn show(
    s: &mut Session,
    now: Option<&NowPlaying>,
    artwork_gen: u64,
    clear_artwork: bool,
    artwork_bytes: Option<&[u8]>,
) -> windows::core::Result<()> {
    let c = &s.controls;
    let Some(now) = now else {
        // The player closed: off the overlay, and the media keys go back to other apps.
        s.shown = None;
        s.artwork_gen = artwork_gen;
        s.thumbnail = None;
        s.transport = None;
        c.SetPlaybackStatus(MediaPlaybackStatus::Closed)?;
        c.DisplayUpdater()?.ClearAll()?;
        return c.SetIsEnabled(false);
    };
    if artwork_gen >= s.artwork_gen {
        s.artwork_gen = artwork_gen;
        if clear_artwork {
            s.thumbnail = None;
        }
    }
    let transport = (now.playing, now.can_next, now.can_previous, now.rate.to_bits());
    if s.transport != Some(transport) {
        c.SetIsEnabled(true)?;
        c.SetIsNextEnabled(now.can_next)?;
        c.SetIsPreviousEnabled(now.can_previous)?;
        c.SetPlaybackStatus(if now.playing { MediaPlaybackStatus::Playing } else { MediaPlaybackStatus::Paused })?;
        c.SetPlaybackRate(now.rate)?;
        s.transport = Some(transport);
    }
    let shown = (now.title.clone(), now.subtitle.clone(), artwork_gen);
    if s.shown.as_ref() != Some(&shown) {
        let d = c.DisplayUpdater()?;
        d.ClearAll()?;
        d.SetType(MediaPlaybackType::Video)?;
        let v = d.VideoProperties()?;
        v.SetTitle(&HSTRING::from(&now.title))?;
        v.SetSubtitle(&HSTRING::from(&now.subtitle))?;
        if let Some((g, ref thumb)) = s.thumbnail {
            if g == artwork_gen {
                d.SetThumbnail(thumb)?;
            }
        } else if let Some(bytes) = artwork_bytes.filter(|b| !b.is_empty()) {
            if let Ok(thumb) = thumbnail_from_bytes(bytes) {
                d.SetThumbnail(&thumb)?;
                s.thumbnail = Some((artwork_gen, thumb));
            }
        }
        d.Update()?;
        s.shown = Some(shown);
    }
    let t = SystemMediaTransportControlsTimelineProperties::new()?;
    t.SetStartTime(span(0.0))?;
    t.SetMinSeekTime(span(0.0))?;
    if now.duration > 0.0 {
        t.SetEndTime(span(now.duration))?;
        t.SetMaxSeekTime(span(now.duration))?;
    } else {
        // Indeterminate / live streams: satisfy StartTime <= MinSeekTime <= MaxSeekTime <= EndTime
        // and StartTime <= Position <= EndTime without failing with E_INVALIDARG.
        t.SetEndTime(span(now.position))?;
        t.SetMaxSeekTime(span(0.0))?;
    }
    t.SetPosition(span(now.position))?;
    c.UpdateTimelineProperties(&t)
}
