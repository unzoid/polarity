//! Notices where the system doesn't keep them for later. The app says them itself while it is open.

use super::Notice;
use crate::link::Link;
use chrono::Utc;
use std::collections::VecDeque;
use std::sync::{Condvar, Mutex, OnceLock, PoisonError};
use std::time::Duration;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

/// Clocks change and computers sleep, so nobody waits for the next notice in one go.
const NAP: Duration = Duration::from_secs(300);

static TOLD: OnceLock<UnboundedSender<Notice>> = OnceLock::new();
static COMING: (Mutex<VecDeque<Notice>>, Condvar) = (Mutex::new(VecDeque::new()), Condvar::new());

/// What has to be shown from now on. Only the first who asks gets it.
pub fn heard() -> Option<UnboundedReceiver<Notice>> {
    let (told, heard) = unbounded_channel();
    TOLD.set(told).ok()?;
    std::thread::Builder::new().name("notices".into()).spawn(wait).ok()?;
    Some(heard)
}

fn wait() {
    let mut coming = COMING.0.lock().unwrap_or_else(PoisonError::into_inner);
    loop {
        let now = Utc::now();
        while let Some(due) = coming.pop_front_if(|next| next.at <= now) {
            TOLD.get().map(|told| told.send(due));
        }
        let until = coming.front().and_then(|next| (next.at - now).to_std().ok()).unwrap_or(NAP).min(NAP);
        coming = COMING.1.wait_timeout(coming, until).unwrap_or_else(PoisonError::into_inner).0;
    }
}

/// Puts all that is to come in the place of what was.
pub fn plan(all: &[Notice]) -> anyhow::Result<()> {
    *COMING.0.lock().unwrap_or_else(PoisonError::into_inner) = all.iter().cloned().collect();
    COMING.1.notify_all();
    Ok(())
}

pub fn show(title: &str, words: &str, link: &Link) -> anyhow::Result<()> {
    let notice = Notice { at: Utc::now(), title: title.into(), words: words.into(), link: link.clone() };
    TOLD.get().and_then(|told| told.send(notice).ok()).ok_or_else(|| anyhow::anyhow!("nobody shows it"))
}

/// The system was told nothing that stays.
pub fn forget() -> anyhow::Result<()> {
    Ok(())
}
