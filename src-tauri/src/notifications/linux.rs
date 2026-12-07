//! Linux: the desktop's notification service, org.freedesktop.Notifications on the session bus
//! (GNOME, KDE, and the standalone daemons all provide it). A note's default action is its click.

use super::{clicked, Note, Permission};
use std::collections::{HashMap, VecDeque};
use std::sync::{Mutex, OnceLock};
use zbus::blocking::{Connection, Proxy};
use zbus::zvariant::Value;

const DEST: &str = "org.freedesktop.Notifications";
const PATH: &str = "/org/freedesktop/Notifications";
const MAX_SHOWN: usize = 64;

#[derive(Default)]
struct Shown {
    /// Our note id → the service's, so a newer note about the same thing replaces it.
    by_note: HashMap<String, u32>,
    /// The service's id → (our note id, what a click opens).
    payloads: HashMap<u32, (String, String)>,
    /// Insertion order of daemon ids for FIFO eviction.
    order: VecDeque<u32>,
}

impl Shown {
    fn insert(&mut self, note_id: String, daemon_id: u32, payload: String) {
        // Evict any prior daemon id previously mapped to this note id.
        if let Some(old_daemon_id) = self.by_note.insert(note_id.clone(), daemon_id) {
            if old_daemon_id != daemon_id {
                self.payloads.remove(&old_daemon_id);
                self.order.retain(|&x| x != old_daemon_id);
            }
        }
        // If the daemon reused `daemon_id` (e.g. after daemon restart), drop its stale note mapping.
        if let Some((prev_note, _)) = self.payloads.remove(&daemon_id) {
            if prev_note != note_id && self.by_note.get(&prev_note) == Some(&daemon_id) {
                self.by_note.remove(&prev_note);
            }
            self.order.retain(|&x| x != daemon_id);
        }
        // FIFO-evict the oldest entry when at capacity instead of clearing all active notifications.
        while self.payloads.len() >= MAX_SHOWN {
            let Some(oldest_id) = self.order.pop_front() else { break };
            if let Some((oldest_note, _)) = self.payloads.remove(&oldest_id) {
                if self.by_note.get(&oldest_note) == Some(&oldest_id) {
                    self.by_note.remove(&oldest_note);
                }
            }
        }
        self.payloads.insert(daemon_id, (note_id, payload));
        self.order.push_back(daemon_id);
    }

    fn remove_daemon_id(&mut self, daemon_id: u32) -> Option<String> {
        let (note_id, payload) = self.payloads.remove(&daemon_id)?;
        if self.by_note.get(&note_id) == Some(&daemon_id) {
            self.by_note.remove(&note_id);
        }
        self.order.retain(|&x| x != daemon_id);
        Some(payload)
    }
}

static BUS: OnceLock<Option<Connection>> = OnceLock::new();
static SHOWN: Mutex<Option<Shown>> = Mutex::new(None);

fn bus() -> Option<&'static Connection> {
    BUS.get_or_init(|| match Connection::session() {
        Ok(c) => Some(c),
        Err(e) => {
            tracing::info!("notifications: no session bus: {e}");
            None
        }
    })
    .as_ref()
}

fn proxy(bus: &Connection) -> zbus::Result<Proxy<'static>> {
    Proxy::new(bus, DEST, PATH, DEST)
}

/// The body is read as a little markup by most services: shown as text.
fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// Listens for clicks and closes on a thread of its own.
pub fn start() {
    std::thread::spawn(|| {
        let Some(bus) = bus() else { return };
        let signals = proxy(bus).and_then(|p| p.receive_all_signals());
        let signals = match signals {
            Ok(s) => s,
            Err(e) => return tracing::info!("notifications: signals not heard: {e}"),
        };
        for message in signals {
            let header = message.header();
            match header.member().map(|m| m.as_str()) {
                Some("ActionInvoked") => {
                    let Ok((id, action)) = message.body().deserialize::<(u32, String)>() else { continue };
                    if action != "default" {
                        continue;
                    }
                    let payload =
                        SHOWN.lock().unwrap_or_else(|e| e.into_inner()).as_mut().and_then(|s| s.remove_daemon_id(id));
                    if let Some(payload) = payload {
                        clicked(payload);
                    }
                }
                Some("NotificationClosed") => {
                    let Ok((id, _reason)) = message.body().deserialize::<(u32, u32)>() else { continue };
                    if let Some(shown) = SHOWN.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
                        shown.remove_daemon_id(id);
                    }
                }
                _ => {}
            }
        }
    });
}

/// Nothing to ask on Linux: there's a service or there isn't.
pub async fn permission() -> Permission {
    tauri::async_runtime::spawn_blocking(|| if bus().is_some() { "granted" } else { "denied" })
        .await
        .unwrap_or("denied")
}

pub async fn request() -> Permission {
    permission().await
}

pub async fn show(note: Note) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let bus = bus().ok_or("no session bus")?;
        let proxy = proxy(bus).map_err(|e| e.to_string())?;
        let replaces = SHOWN
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .and_then(|s| s.by_note.get(&note.id).copied())
            .unwrap_or(0);
        let hints: HashMap<&str, Value> = HashMap::new();
        let id: u32 = proxy
            .call(
                "Notify",
                &(
                    "Polarity",
                    replaces,
                    "",
                    note.title.as_str(),
                    escape(&note.body),
                    vec!["default", "Open"],
                    hints,
                    -1i32,
                ),
            )
            .map_err(|e| e.to_string())?;
        let mut shown = SHOWN.lock().unwrap_or_else(|e| e.into_inner());
        let shown = shown.get_or_insert_with(Shown::default);
        shown.insert(note.id, id, note.payload);
        Ok(())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markup_is_shown_as_text() {
        assert_eq!(escape("<b>S1 & S2</b>"), "&lt;b&gt;S1 &amp; S2&lt;/b&gt;");
    }

    #[test]
    fn shown_evicts_replaced_ids_and_fifo_caps_without_clearing_recent() {
        let mut s = Shown::default();
        // Replacing a note with a new daemon id evicts the old daemon id.
        s.insert("ep-1".into(), 10, "p1".into());
        s.insert("ep-1".into(), 11, "p2".into());
        assert!(s.remove_daemon_id(10).is_none());
        assert_eq!(s.payloads.len(), 1);
        assert_eq!(s.remove_daemon_id(11).as_deref(), Some("p2"));
        assert!(s.by_note.is_empty());

        // Inserting past MAX_SHOWN evicts only the oldest entries, preserving recent ones.
        for i in 0..(MAX_SHOWN as u32 + 5) {
            s.insert(format!("n-{i}"), i + 1, format!("p-{i}"));
        }
        assert_eq!(s.payloads.len(), MAX_SHOWN);
        assert!(s.remove_daemon_id(1).is_none());
        assert_eq!(s.remove_daemon_id(MAX_SHOWN as u32 + 5).as_deref(), Some("p-68"));
    }
}
