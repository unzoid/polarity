//! The system's "now playing" while the player plays: the title, artwork and timeline in Windows' media
//! overlay, macOS's Now Playing and the iPhone's Lock Screen and Control Center, and the media keys,
//! headset buttons and those controls answered. The page sends what plays (`media_session`) and hears
//! what was pressed as `media://key` events (src/components/player/useMediaSession.ts).
//!
//! Windows: the window's SystemMediaTransportControls ([`smtc`]). macOS and iOS: MPNowPlayingInfoCenter
//! and MPRemoteCommandCenter (apple/now_playing.m, [`apple`]). Elsewhere nothing: the built-in player's
//! `<video>` has the web view's own media session there.

#[cfg(mpv_apple)]
mod apple;
#[cfg(windows)]
mod smtc;

#[cfg(any(mpv_apple, windows, test))]
use std::sync::Arc;
#[cfg(any(mpv_apple, windows))]
use std::sync::Mutex;

use serde::Deserialize;
use serde_json::json;
#[cfg(any(mpv_apple, windows))]
use tauri::Manager;
use tauri::{AppHandle, Emitter, WebviewWindow};

#[cfg(any(mpv_apple, windows))]
use crate::locks::Locked;

/// What plays, as the page has it.
#[derive(Debug, Clone, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct NowPlaying {
    pub title: String,
    /// The show, for an episode.
    #[serde(default)]
    pub subtitle: String,
    /// A poster or still, public https only (anything else is dropped).
    pub artwork: Option<String>,
    pub playing: bool,
    /// Seconds.
    pub position: f64,
    pub duration: f64,
    #[serde(default = "one")]
    pub rate: f64,
    /// Next and Previous do something (another episode).
    #[serde(default)]
    pub can_next: bool,
    #[serde(default)]
    pub can_previous: bool,
}

fn one() -> f64 {
    1.0
}

/// The most of a title or subtitle the system is given.
const TEXT_MAX: usize = 200;

impl NowPlaying {
    /// What the system is given: text cut short, artwork only from public https, numbers that make sense.
    fn checked(mut self) -> Self {
        let cut = |s: &str| s.chars().filter(|c| !c.is_control()).take(TEXT_MAX).collect::<String>();
        self.title = cut(&self.title);
        self.subtitle = cut(&self.subtitle);
        self.artwork = self.artwork.filter(|a| {
            a.len() < 2048 && reqwest::Url::parse(a.trim()).is_ok_and(|u| polar_addon::pictures::allowed(&u, false))
        });
        let finite = |n: f64| if n.is_finite() && n > 0.0 { n } else { 0.0 };
        self.duration = finite(self.duration);
        self.position = finite(self.position).min(if self.duration > 0.0 { self.duration } else { f64::MAX });
        self.rate = if self.rate.is_finite() && self.rate > 0.0 { self.rate } else { 1.0 };
        self
    }
}

#[cfg(any(mpv_apple, windows, test))]
#[derive(Default)]
struct ArtworkTracker {
    gen: u64,
    url: Option<String>,
    bytes: Option<Arc<[u8]>>,
}

#[cfg(any(mpv_apple, windows, test))]
#[derive(Debug, PartialEq)]
enum ArtworkAction {
    /// Same artwork URL as already active (or both `None` during playback).
    Unchanged { gen: u64, cached: Option<Arc<[u8]>> },
    /// Artwork cleared (either `media_session(None)` or switched to a title with no artwork).
    Clear { gen: u64 },
    /// Switched to a new artwork URL: clear displayed artwork now and fetch bytes under `gen`.
    Fetch { gen: u64, url: String },
}

#[cfg(any(mpv_apple, windows, test))]
impl ArtworkTracker {
    fn clear(&mut self) -> u64 {
        self.gen = self.gen.wrapping_add(1).max(1);
        self.url = None;
        self.bytes = None;
        self.gen
    }

    fn update(&mut self, next_url: Option<&str>) -> ArtworkAction {
        if self.url.as_deref() == next_url {
            return ArtworkAction::Unchanged { gen: self.gen, cached: self.bytes.clone() };
        }
        self.gen = self.gen.wrapping_add(1).max(1);
        self.url = next_url.map(str::to_owned);
        self.bytes = None;
        match next_url {
            Some(url) => ArtworkAction::Fetch { gen: self.gen, url: url.to_owned() },
            None => ArtworkAction::Clear { gen: self.gen },
        }
    }

    fn store_if_current(&mut self, gen: u64, bytes: Arc<[u8]>) -> bool {
        if self.gen != gen {
            return false;
        }
        self.bytes = Some(bytes);
        true
    }
}

#[cfg(any(mpv_apple, windows))]
static ARTWORK: Mutex<ArtworkTracker> = Mutex::new(ArtworkTracker { gen: 0, url: None, bytes: None });

#[cfg(any(mpv_apple, windows))]
fn spawn_artwork_fetch(app: AppHandle, gen: u64, url: String) {
    tauri::async_runtime::spawn(async move {
        let pictures = app.state::<crate::AppState>().pictures().clone();
        let Ok(bytes) = pictures.fetch(&url).await else { return };
        if bytes.is_empty() {
            return;
        }
        let bytes: Arc<[u8]> = Arc::from(bytes);
        if !ARTWORK.locked().store_if_current(gen, Arc::clone(&bytes)) {
            return;
        }
        #[cfg(mpv_apple)]
        apple::set_artwork(gen, &bytes);
        #[cfg(windows)]
        smtc::set_artwork(&app, gen, bytes);
    });
}

/// A media key, headset button or the system's controls, to the page: "play", "pause", "toggle",
/// "next", "previous", or "seek" with a position in seconds.
#[cfg_attr(not(any(windows, mpv_apple)), allow(dead_code))]
fn pressed(app: &AppHandle, action: &str, position: Option<f64>) {
    let _ = app.emit("media://key", json!({ "action": action, "position": position }));
}

/// Show what plays (or nothing, with `None`). Not async: Tauri runs it on the main thread, where the
/// window's media controls are made.
#[tauri::command]
pub fn media_session(app: AppHandle, window: WebviewWindow, now: Option<NowPlaying>) -> Result<(), String> {
    let now = now.map(NowPlaying::checked);
    #[cfg(any(mpv_apple, windows))]
    {
        let Some(now) = now else {
            let clear_gen = ARTWORK.locked().clear();
            #[cfg(windows)]
            return smtc::update(&app, &window, None, clear_gen, true, None);
            #[cfg(mpv_apple)]
            {
                let _ = window;
                apple::update(&app, None, clear_gen, true, None);
                return Ok(());
            }
        };
        let action = ARTWORK.locked().update(now.artwork.as_deref());
        let (art_gen, clear_art, cached_bytes, to_fetch) = match action {
            ArtworkAction::Unchanged { gen, cached } => (gen, false, cached, None),
            ArtworkAction::Clear { gen } => (gen, true, None, None),
            ArtworkAction::Fetch { gen, url } => (gen, true, None, Some(url)),
        };
        #[cfg(windows)]
        let res = smtc::update(&app, &window, Some(&now), art_gen, clear_art, cached_bytes.as_deref());
        #[cfg(mpv_apple)]
        let res = {
            let _ = (window, cached_bytes);
            apple::update(&app, Some(&now), art_gen, clear_art, None);
            Ok(())
        };
        if let Some(url) = to_fetch {
            spawn_artwork_fetch(app, art_gen, url);
        }
        res
    }
    #[cfg(not(any(mpv_apple, windows)))]
    {
        let _ = (app, window, now);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_system_gets_only_what_it_should() {
        let now = NowPlaying {
            title: format!("A\u{0}{}", "x".repeat(500)),
            subtitle: "Show".into(),
            artwork: Some("file:///C:/secret.png".into()),
            playing: true,
            position: 900.0,
            duration: 600.0,
            rate: f64::NAN,
            can_next: true,
            can_previous: false,
        }
        .checked();
        assert_eq!(now.title.chars().count(), TEXT_MAX);
        assert!(!now.title.contains('\u{0}'));
        assert_eq!(now.artwork, None);
        assert_eq!((now.position, now.rate), (600.0, 1.0));
        let web = NowPlaying { artwork: Some("https://image.example.com/p.jpg".into()), ..now.clone() }.checked();
        assert!(web.artwork.is_some());
        for bad in [
            "http://image.example.com/p.jpg",
            "https://127.0.0.1/p.jpg",
            "https://192.168.1.5/p.jpg",
            "https://169.254.169.254/latest/meta-data/",
            "https://[fd00:ec2::254]/p.jpg",
            "https://nas.local/p.jpg",
            "https://user:pass@image.example.com/p.jpg",
        ] {
            let rejected = NowPlaying { artwork: Some(bad.into()), ..now.clone() }.checked();
            assert_eq!(rejected.artwork, None, "artwork must reject {bad}");
        }
    }

    #[test]
    fn artwork_tracker_invalidates_stale_fetches_on_change_and_clear() {
        let mut t = ArtworkTracker::default();
        let a1 = t.update(Some("https://image.example.com/1.jpg"));
        let g1 = match a1 {
            ArtworkAction::Fetch { gen, ref url } if url == "https://image.example.com/1.jpg" => gen,
            other => panic!("expected Fetch, got {other:?}"),
        };
        // Same URL does not re-fetch.
        assert!(
            matches!(t.update(Some("https://image.example.com/1.jpg")), ArtworkAction::Unchanged { gen, .. } if gen == g1)
        );
        // Switching URL invalidates g1.
        let a2 = t.update(Some("https://image.example.com/2.jpg"));
        let g2 = match a2 {
            ArtworkAction::Fetch { gen, .. } => gen,
            other => panic!("expected Fetch, got {other:?}"),
        };
        assert_ne!(g1, g2);
        assert!(!t.store_if_current(g1, Arc::from(&b"old"[..])));
        assert!(t.store_if_current(g2, Arc::from(&b"new"[..])));
        // Clear invalidates g2.
        let g3 = t.clear();
        assert!(g3 > g2);
        assert!(!t.store_if_current(g2, Arc::from(&b"stale"[..])));
    }
}
