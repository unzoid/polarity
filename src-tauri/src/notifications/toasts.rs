//! Windows: toasts, under the app's id (the installer's Start menu shortcut carries it; a build
//! run without installing has no shortcut, and Windows then shows nothing). A click while the app
//! runs comes back through the toast's Activated event; desktops only notify while running.

use super::{clicked, Note, Permission};
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use windows::core::{IInspectable, Ref, HSTRING};
use windows::Data::Xml::Dom::XmlDocument;
use windows::Foundation::TypedEventHandler;
use windows::UI::Notifications::{
    NotificationSetting, ToastDismissedEventArgs, ToastFailedEventArgs, ToastNotification, ToastNotificationManager,
};

/// The bundle identifier (tauri.conf.json), which the installer gives the shortcut as its AppUserModelID.
const APP_ID: &str = crate::dev_channel::IDENTIFIER;
const MAX_TOASTS: usize = 32;

#[derive(Default)]
struct Toasts {
    entries: HashMap<String, (u64, ToastNotification)>,
    order: VecDeque<(String, u64)>,
}

impl Toasts {
    fn insert(&mut self, note_id: String, seq: u64, toast: ToastNotification) {
        if self.entries.contains_key(&note_id) {
            self.order.retain(|(id, _)| *id != note_id);
        }
        while self.entries.len() >= MAX_TOASTS {
            let Some((old_id, old_seq)) = self.order.pop_front() else { break };
            if self.entries.get(&old_id).is_some_and(|(s, _)| *s == old_seq) {
                self.entries.remove(&old_id);
            }
        }
        self.entries.insert(note_id.clone(), (seq, toast));
        self.order.push_back((note_id, seq));
    }

    fn remove_if_seq(&mut self, note_id: &str, seq: u64) {
        if self.entries.get(note_id).is_some_and(|(s, _)| *s == seq) {
            self.entries.remove(note_id);
            self.order.retain(|(id, s)| !(id == note_id && *s == seq));
        }
    }
}

/// The toasts on screen, by note id: kept so their click handlers live as long as they do.
static TOASTS: Mutex<Option<Toasts>> = Mutex::new(None);
static NEXT_TOAST_SEQ: AtomicU64 = AtomicU64::new(1);

pub fn start() {}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;").replace('\'', "&apos;")
}

/// A short tag for a note id: a newer toast with the same tag replaces the older one.
fn tag(id: &str) -> String {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    id.hash(&mut h);
    format!("{:016x}", h.finish())
}

/// Whether the user (or a policy) has turned Polarity's notifications off in Windows' settings.
pub async fn permission() -> Permission {
    tauri::async_runtime::spawn_blocking(|| {
        let setting =
            ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(APP_ID)).and_then(|n| n.Setting());
        match setting {
            Ok(NotificationSetting::Enabled) => "granted",
            Ok(_) => "denied",
            Err(e) => {
                tracing::info!("notifications: no toast setting: {e}");
                "denied"
            }
        }
    })
    .await
    .unwrap_or("denied")
}

/// Windows doesn't ask: on unless turned off in its settings.
pub async fn request() -> Permission {
    permission().await
}

pub async fn show(note: Note) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || show_toast(note).map_err(|e| e.to_string()))
        .await
        .map_err(|e| e.to_string())?
}

fn remove_toast(note_id: &str, seq: u64) {
    if let Some(toasts) = TOASTS.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        toasts.remove_if_seq(note_id, seq);
    }
}

fn show_toast(note: Note) -> windows::core::Result<()> {
    let xml = format!(
        "<toast><visual><binding template=\"ToastGeneric\"><text>{}</text><text>{}</text></binding></visual></toast>",
        escape(&note.title),
        escape(&note.body)
    );
    let doc = XmlDocument::new()?;
    doc.LoadXml(&HSTRING::from(xml))?;
    let toast = ToastNotification::CreateToastNotification(&doc)?;
    toast.SetTag(&HSTRING::from(tag(&note.id)))?;
    let seq = NEXT_TOAST_SEQ.fetch_add(1, Ordering::Relaxed);
    let payload = note.payload;
    toast.Activated(&TypedEventHandler::new(move |_: Ref<ToastNotification>, _: Ref<IInspectable>| {
        clicked(payload.clone());
        Ok(())
    }))?;
    let dismissed_id = note.id.clone();
    toast.Dismissed(&TypedEventHandler::new(move |_: Ref<ToastNotification>, _: Ref<ToastDismissedEventArgs>| {
        remove_toast(&dismissed_id, seq);
        Ok(())
    }))?;
    let failed_id = note.id.clone();
    toast.Failed(&TypedEventHandler::new(move |_: Ref<ToastNotification>, _: Ref<ToastFailedEventArgs>| {
        remove_toast(&failed_id, seq);
        Ok(())
    }))?;
    {
        let mut toasts = TOASTS.lock().unwrap_or_else(|e| e.into_inner());
        toasts.get_or_insert_with(Toasts::default).insert(note.id.clone(), seq, toast.clone());
    }
    if let Err(err) = ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(APP_ID))
        .and_then(|notifier| notifier.Show(&toast))
    {
        remove_toast(&note.id, seq);
        return Err(err);
    }
    Ok(())
}
