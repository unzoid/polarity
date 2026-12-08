//! Chromecast from the desktop app (#443, phase 1): the receivers on the network as `cast://devices`, a link
//! played on one, its controls, and what it does as `cast://status` (src/components/player/chromecast.ts).
//! The protocol is polar_cast's. Desktop only: phones and TVs have their own casting.
//!
//! Phase 1 casts links from the web only: the TV fetches the link itself, so it can't reach a link on this
//! computer (the torrent engine's, a download, a file) or one that needs the add-on's request headers.

use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex as StdMutex;
use std::time::Duration;

use polar_cast::discovery::{self, Device};
use polar_cast::{Command, Event, Load, Session, Status};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, State};
use tokio::sync::{mpsc, Mutex};

use crate::commands::CmdError;
use crate::locks::Locked;

/// Debounce bursty mDNS `ServiceResolved` responses into one `cast://devices` emit.
const DEVICES_DEBOUNCE: Duration = Duration::from_millis(150);
/// Stop background mDNS browsing after this long without a `cast_devices` call or active cast
/// so multicast queries don't drain laptop battery while browsing the library.
const BROWSE_IDLE: Duration = Duration::from_secs(10 * 60);

#[derive(Default)]
pub struct Cast {
    /// Active mDNS browser daemon, started lazily off the main thread and stopped when idle.
    daemon: Mutex<Option<discovery::ServiceDaemon>>,
    /// Bumped each time `cast_devices` is called or a cast ends; idle timer stops browsing if unchanged.
    browse_gen: AtomicU64,
    /// Handle of the currently scheduled idle-teardown task so rescheduling replaces it cleanly.
    idle_task: StdMutex<Option<tauri::async_runtime::JoinHandle<()>>>,
    /// Bumped whenever the mDNS browser is torn down or restarted so stale event loops stop
    /// mutating `devices` or emitting outdated lists.
    daemon_gen: AtomicU64,
    /// The receivers found, by their service's full name.
    devices: StdMutex<HashMap<String, Device>>,
    /// The cast running, and its number.
    session: Mutex<Option<(u64, Session)>>,
    casts: AtomicU64,
}

impl Cast {
    /// Clears cached receivers and invalidates any previous discovery loop, returning the new
    /// discovery generation and whether any cached devices were removed.
    fn reset_devices(&self) -> (u64, bool) {
        let mut devices = self.devices.locked();
        let epoch = self.daemon_gen.fetch_add(1, Ordering::SeqCst) + 1;
        let had = !devices.is_empty();
        devices.clear();
        (epoch, had)
    }
}

/// What the page hears about a cast.
#[derive(Serialize, Clone)]
#[serde(tag = "kind", rename_all = "camelCase")]
enum Update {
    Status {
        cast: u64,
        #[serde(flatten)]
        status: Status,
    },
    Failed {
        cast: u64,
        reason: String,
    },
    Ended {
        cast: u64,
        reason: &'static str,
    },
}

/// The receivers by name, each once (a TV can answer under more than one service name).
fn list(cast: &Cast) -> Vec<Device> {
    let mut seen = std::collections::HashSet::new();
    let mut v: Vec<Device> = cast.devices.locked().values().filter(|d| seen.insert(d.id.clone())).cloned().collect();
    v.sort_by_key(|d| d.name.to_lowercase());
    v
}

/// The receivers found so far; the first call starts looking off the main thread, and changes
/// come as debounced `cast://devices` events. Browsing pauses automatically after [`BROWSE_IDLE`].
#[tauri::command]
pub async fn cast_devices(app: AppHandle, cast: State<'_, Cast>) -> Result<Vec<Device>, CmdError> {
    if cfg!(target_os = "android") {
        return Ok(Vec::new());
    }
    let gen = cast.browse_gen.fetch_add(1, Ordering::SeqCst) + 1;
    let mut daemon = cast.daemon.lock().await;
    if daemon.is_none() {
        // Starting a fresh mDNS browser: discard any stale cached receivers so TVs that left the
        // network while browsing was stopped don't linger until restart.
        let (disc_gen, _) = cast.reset_devices();
        match tokio::task::spawn_blocking(discovery::browse).await {
            Ok(Ok((d, events))) => {
                *daemon = Some(d);
                let app_ev = app.clone();
                tauri::async_runtime::spawn(async move {
                    use discovery::ServiceEvent;
                    let mut dirty = false;
                    let mut flush = tokio::time::Instant::now();
                    loop {
                        let maybe = if dirty {
                            tokio::select! {
                                res = events.recv_async() => Some(res),
                                _ = tokio::time::sleep_until(flush) => {
                                    dirty = false;
                                    let cast = app_ev.state::<Cast>();
                                    if cast.daemon_gen.load(Ordering::SeqCst) != disc_gen {
                                        break;
                                    }
                                    let _ = app_ev.emit("cast://devices", list(&cast));
                                    None
                                }
                            }
                        } else {
                            Some(events.recv_async().await)
                        };
                        let Some(res) = maybe else { continue };
                        let Ok(event) = res else { break };
                        let cast = app_ev.state::<Cast>();
                        let changed = {
                            let mut devices = cast.devices.locked();
                            if cast.daemon_gen.load(Ordering::SeqCst) != disc_gen {
                                break;
                            }
                            match event {
                                ServiceEvent::ServiceResolved(s) => match discovery::device(&s) {
                                    Some(d) => devices.insert(s.fullname.clone(), d.clone()) != Some(d),
                                    None => false,
                                },
                                ServiceEvent::ServiceRemoved(_, name) => devices.remove(&name).is_some(),
                                _ => false,
                            }
                        };
                        if changed && !dirty {
                            dirty = true;
                            flush = tokio::time::Instant::now() + DEVICES_DEBOUNCE;
                        }
                    }
                    if dirty {
                        let cast = app_ev.state::<Cast>();
                        if cast.daemon_gen.load(Ordering::SeqCst) == disc_gen {
                            let _ = app_ev.emit("cast://devices", list(&cast));
                        }
                    }
                });
            }
            Ok(Err(e)) => tracing::info!("cast: can't look for receivers: {e}"),
            Err(e) => tracing::info!("cast: discovery task failed: {e}"),
        }
    }
    drop(daemon);
    schedule_browse_idle(&app, &cast, gen);
    Ok(list(&cast))
}

/// Schedules (or replaces) bounded idle teardown for the mDNS `ServiceDaemon`. If a cast session
/// is still running when `BROWSE_IDLE` elapses, the timer continues waiting until idle so the
/// daemon never leaks after long casts.
fn schedule_browse_idle(app: &AppHandle, cast: &Cast, gen: u64) {
    let idle_app = app.clone();
    let handle = tauri::async_runtime::spawn(async move {
        loop {
            tokio::time::sleep(BROWSE_IDLE).await;
            let cast = idle_app.state::<Cast>();
            if cast.browse_gen.load(Ordering::SeqCst) != gen {
                return;
            }
            if cast.session.lock().await.is_some() {
                continue;
            }
            let (stale, cleared) = {
                let mut daemon = cast.daemon.lock().await;
                if cast.browse_gen.load(Ordering::SeqCst) != gen {
                    return;
                }
                if cast.session.lock().await.is_some() {
                    continue;
                }
                let taken = daemon.take();
                let cleared = if taken.is_some() {
                    // Clear cached receivers when mDNS stops so offline TVs never persist until restart.
                    let (cleared_gen, had) = cast.reset_devices();
                    had.then_some(cleared_gen)
                } else {
                    None
                };
                (taken, cleared)
            };
            if cleared.is_some_and(|g| cast.daemon_gen.load(Ordering::SeqCst) == g) {
                let _ = idle_app.emit("cast://devices", Vec::<Device>::new());
            }
            if let Some(d) = stale {
                let _ = tokio::task::spawn_blocking(move || {
                    let _ = d.shutdown();
                })
                .await;
            }
            return;
        }
    });
    if let Some(prev) = cast.idle_task.locked().replace(handle) {
        prev.abort();
    }
}

/// When a cast ends while mDNS browsing is still running, start a fresh `BROWSE_IDLE` window.
async fn reschedule_browse_idle_if_running(app: &AppHandle, cast: &Cast) {
    let has_daemon = cast.daemon.lock().await.is_some();
    if has_daemon {
        let gen = cast.browse_gen.fetch_add(1, Ordering::SeqCst) + 1;
        schedule_browse_idle(app, cast, gen);
    }
}

/// A link the TV could fetch itself: canonical `http(s)`, no credentials, not this computer's own
/// loopback address (including IPv4-mapped IPv6, non-canonical IPv4, or `localhost.`), and not an
/// always-blocked metadata/link-local/unspecified address.
fn parse_reachable_url(url: &str) -> Option<reqwest::Url> {
    if !polar_player::allow::is_web_url(url) {
        return None;
    }
    let parsed = reqwest::Url::parse(url.trim()).ok()?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return None;
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return None;
    }
    let host = parsed.host_str()?;
    let norm = polar_addon::net_guard::normalize_host(host);
    if norm.is_empty() {
        return None;
    }
    if polar_addon::net_guard::is_this_machine(&parsed) || polar_addon::net_guard::is_always_blocked_url(&parsed) {
        return None;
    }
    if let Ok(IpAddr::V6(v6)) = norm.parse::<IpAddr>() {
        if let Some(v4) = v6.to_ipv4_mapped() {
            if v4.is_loopback() || polar_addon::net_guard::is_always_blocked_ip(IpAddr::V4(v4)) {
                return None;
            }
        }
    }
    Some(parsed)
}

#[cfg(test)]
fn reachable(url: &str) -> bool {
    parse_reachable_url(url).is_some()
}

/// Cast artwork must be a public `https` URL (never loopback, LAN, metadata, or credentialed).
fn parse_artwork_url(url: &str) -> Option<String> {
    let trimmed = url.trim();
    if trimmed.len() >= 2048 {
        return None;
    }
    let parsed = reqwest::Url::parse(trimmed).ok()?;
    polar_addon::pictures::allowed(&parsed, false).then(|| parsed.to_string())
}

/// Play `url` on the receiver `device` (its id), from `start` seconds. Any cast already running stops.
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn cast_play(
    app: AppHandle,
    cast: State<'_, Cast>,
    device: String,
    url: String,
    title: String,
    subtitle: Option<String>,
    artwork: Option<String>,
    start: f64,
) -> Result<u64, CmdError> {
    let parsed_url = parse_reachable_url(&url)
        .ok_or_else(|| CmdError::Unsupported("the TV can only play links from the web".into()))?;
    let to = list(&cast)
        .into_iter()
        .find(|d| d.id == device)
        .ok_or_else(|| CmdError::NotFound("that TV isn't on the network any more".into()))?;
    let cut = |s: &str| s.chars().filter(|c| !c.is_control()).take(200).collect::<String>();
    let load = Load {
        url: parsed_url.to_string(),
        title: cut(&title),
        subtitle: cut(subtitle.as_deref().unwrap_or("")),
        image: artwork.as_deref().and_then(parse_artwork_url),
        start: if start.is_finite() { start.max(0.0) } else { 0.0 },
    };
    let id = cast.casts.fetch_add(1, Ordering::SeqCst) + 1;
    // Tear down any previous cast cleanly before connecting, while `cast.session` is unlocked so
    // `cast_stop` / `cast_control` never block or deadlock on network/TLS handshakes.
    let previous = cast.session.lock().await.take();
    if let Some((_, prev_session)) = previous {
        prev_session.stop().await;
    }
    if cast.casts.load(Ordering::SeqCst) != id {
        return Err(CmdError::Player("cast cancelled".into()));
    }
    let (tx, mut rx) = mpsc::unbounded_channel();
    let session = Session::start(to.addr, load, tx).await.map_err(CmdError::Player)?;
    {
        let mut slot = cast.session.lock().await;
        if cast.casts.load(Ordering::SeqCst) != id {
            // Stopped or superseded by a newer cast while connecting: tear this one down cleanly.
            drop(slot);
            session.stop().await;
            return Err(CmdError::Player("cast cancelled".into()));
        }
        *slot = Some((id, session));
    }
    tauri::async_runtime::spawn(async move {
        while let Some(event) = rx.recv().await {
            let (update, over) = match event {
                Event::Status(status) => (Update::Status { cast: id, status }, false),
                Event::Failed(reason) => (Update::Failed { cast: id, reason }, true),
                Event::Ended(reason) => (Update::Ended { cast: id, reason }, true),
            };
            let _ = app.emit("cast://status", update);
            if over {
                break;
            }
        }
        let cast = app.state::<Cast>();
        let ended_active = {
            let mut slot = cast.session.lock().await;
            if slot.as_ref().is_some_and(|(n, _)| *n == id) {
                slot.take();
                true
            } else {
                false
            }
        };
        if ended_active {
            reschedule_browse_idle_if_running(&app, &cast).await;
        }
    });
    Ok(id)
}

/// play, pause, seek (to `value` seconds), volume (`value` 0–1), mute / unmute.
#[tauri::command]
pub async fn cast_control(cast: State<'_, Cast>, action: String, value: Option<f64>) -> Result<(), CmdError> {
    let v = value.filter(|v| v.is_finite()).unwrap_or(0.0);
    let command = match action.as_str() {
        "play" => Command::Play,
        "pause" => Command::Pause,
        "seek" => Command::Seek(v.max(0.0)),
        "volume" => Command::Volume(v.clamp(0.0, 1.0)),
        "mute" => Command::Mute(true),
        "unmute" => Command::Mute(false),
        _ => return Err(CmdError::Unsupported(format!("no cast control `{action}`"))),
    };
    let slot = cast.session.lock().await;
    match slot.as_ref() {
        Some((_, s)) if s.send(command) => Ok(()),
        _ => Err(CmdError::NotFound("nothing is casting".into())),
    }
}

/// Stop casting: the app on the TV closes.
#[tauri::command]
pub async fn cast_stop(app: AppHandle, cast: State<'_, Cast>) -> Result<(), CmdError> {
    // Bump generation so any in-flight `cast_play` still connecting tears down on completion.
    cast.casts.fetch_add(1, Ordering::SeqCst);
    let previous = cast.session.lock().await.take();
    if let Some((_, prev_session)) = previous {
        prev_session.stop().await;
    }
    reschedule_browse_idle_if_running(&app, &cast).await;
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::net::SocketAddr;

    use super::{list, parse_artwork_url, reachable, Cast, Device};
    use crate::locks::Locked;

    #[test]
    fn only_links_the_tv_can_fetch_itself() {
        assert!(reachable("https://media.example.com/film.mp4"));
        assert!(reachable("http://192.168.1.20:8096/film.mkv"));
        for local in [
            "http://127.0.0.1:47630/torrent/0",
            "http://127.1:8008/setup/eureka_info",
            "http://2130706433:8008/setup/eureka_info",
            "http://0x7f000001:8008/setup/eureka_info",
            "http://localhost/film.mp4",
            "http://localhost.:8008/setup",
            "http://sub.localhost./a",
            "http://[::1]:8000/a",
            "http://[::ffff:127.0.0.1]:8008/setup",
            "http://[::ffff:0.0.0.0]/a",
            "http://0.0.0.0/a",
            "http://0.1.2.3/a",
            "http://169.254.169.254/latest/meta-data/",
            "http://[fd00:ec2::254]/latest/meta-data/",
            "http://metadata.goog/computeMetadata/v1/",
            "http://user@127.0.0.1/a",
            "https://user:pass@media.example.com/film.mp4",
            "file:///C:/film.mkv",
            "C:\\film.mkv",
        ] {
            assert!(!reachable(local), "{local}");
        }
    }

    #[test]
    fn cast_artwork_allows_only_public_https() {
        assert!(parse_artwork_url("https://images.example.com/poster.jpg").is_some());
        for bad in [
            "http://127.0.0.1:8008/setup/reboot",
            "http://[::ffff:127.0.0.1]:8008/setup/reboot",
            "http://127.1:8008/setup/reboot",
            "http://localhost.:8008/setup/reboot",
            "http://192.168.1.20:8096/poster.jpg",
            "https://192.168.1.20/poster.jpg",
            "https://169.254.169.254/latest/meta-data/",
            "http://images.example.com/poster.jpg",
            "https://user:pass@images.example.com/poster.jpg",
        ] {
            assert!(parse_artwork_url(bad).is_none(), "artwork must reject {bad}");
        }
    }

    #[test]
    fn reset_devices_clears_stale_entries_and_bumps_generation() {
        let cast = Cast::default();
        let addr: SocketAddr = "192.0.2.50:8009".parse().unwrap();
        cast.devices.locked().insert(
            "living-room._googlecast._tcp.local.".into(),
            Device { id: "tv-1".into(), name: "Living Room".into(), model: "Chromecast".into(), addr },
        );
        assert_eq!(list(&cast).len(), 1);
        let (gen1, had1) = cast.reset_devices();
        assert_eq!(gen1, 1);
        assert!(had1);
        assert!(list(&cast).is_empty());
        let (gen2, had2) = cast.reset_devices();
        assert_eq!(gen2, 2);
        assert!(!had2);
    }
}
