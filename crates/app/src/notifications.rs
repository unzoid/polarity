//! Notification planning (capped to iOS's 60-pending limit), text sanitization, and strict
//! notification tap payload route validation (`src-tauri/src/notifications/mod.rs` &
//! `src/lib/notifications/messages.ts`).

use serde::{Deserialize, Serialize};

use crate::calendar::parse_air_date;
use crate::core::AppCore;
use crate::downloads::{DownloadItem, DownloadState};

/// Maximum pending scheduled notifications (iOS enforces 64 per app; leave headroom).
pub const MAX_PLANNED: usize = 60;
/// Maximum title/body length handed to the OS notification center.
pub const MAX_TEXT: usize = 300;
const MEDIA_ID_MAX: usize = 200;

/// Strips control characters and truncates at `MAX_TEXT` Unicode scalar values.
pub fn clip_text(text: &str) -> String {
    let clean: String = text.chars().filter(|c| !c.is_control()).collect();
    match clean.char_indices().nth(MAX_TEXT) {
        Some((at, _)) => format!("{}…", &clean[..at]),
        None => clean,
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "name", rename_all = "kebab-case")]
pub enum NotificationRoute {
    Detail {
        #[serde(rename = "type")]
        kind: String,
        id: String,
    },
    Library,
    Downloads,
    Party {
        code: String,
    },
}

pub fn encode_notification_route(route: &NotificationRoute) -> String {
    serde_json::to_string(route).unwrap_or_default()
}

/// Strictly validates an untrusted notification tap payload before navigating inside the app.
pub fn validate_notification_route(payload: &str) -> Option<NotificationRoute> {
    if payload.is_empty() || payload.len() > 1024 {
        return None;
    }
    let route: NotificationRoute = serde_json::from_str(payload).ok()?;
    match route {
        NotificationRoute::Detail { kind, id } => {
            if kind != "movie" && kind != "series" {
                return None;
            }
            if id.is_empty() || id.len() > MEDIA_ID_MAX || id.chars().any(|c| c.is_whitespace() || c.is_control()) {
                return None;
            }
            Some(NotificationRoute::Detail { kind, id })
        }
        NotificationRoute::Library => Some(NotificationRoute::Library),
        NotificationRoute::Downloads => Some(NotificationRoute::Downloads),
        NotificationRoute::Party { code } => {
            let norm = polar_party::normalize_code(&code);
            if norm.len() == polar_party::CODE_LENGTH && norm == code {
                Some(NotificationRoute::Party { code: norm })
            } else {
                None
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlannedNotification {
    pub id: String,
    pub title: String,
    pub body: String,
    pub payload: String,
    /// UTC epoch milliseconds when the notification should fire.
    pub fire_at_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImmediateNotification {
    pub id: String,
    pub title: String,
    pub body: String,
    pub payload: String,
}

fn ep_code(season: u32, episode: u32) -> String {
    if season == 0 {
        format!("Special {episode}")
    } else {
        format!("S{season} E{episode}")
    }
}

/// Builds an immediate finished/failed download notification for `dl`, if terminal.
pub fn download_notification(dl: &DownloadItem) -> Option<ImmediateNotification> {
    let title = match dl.state {
        DownloadState::Done => "Download finished",
        DownloadState::Failed => "Download failed",
        _ => return None,
    };
    let what = match (dl.season, dl.episode) {
        (Some(s), Some(e)) => format!("{} · {}", dl.name, ep_code(s, e)),
        _ => dl.name.clone(),
    };
    let route = if dl.state == DownloadState::Done {
        NotificationRoute::Detail { kind: dl.ty.clone(), id: dl.meta_id.clone() }
    } else {
        NotificationRoute::Downloads
    };
    Some(ImmediateNotification {
        id: format!("download:{}", dl.id),
        title: clip_text(title),
        body: clip_text(&what),
        payload: encode_notification_route(&route),
    })
}

impl AppCore {
    /// Plans up to [`MAX_PLANNED`] upcoming episode release notifications from the user's
    /// Library and Continue Watching series.
    pub async fn plan_episode_notifications(&self, now_ms: i64) -> Vec<PlannedNotification> {
        let entries = self.calendar_episodes(false).await;
        let mut planned = Vec::new();
        for ep in entries {
            let Some(date) = parse_air_date(&ep.air_date) else {
                continue;
            };
            // Schedule at 09:00 UTC on the release date.
            let fire_dt = date.and_hms_opt(9, 0, 0).map(|dt| dt.and_utc().timestamp_millis());
            let Some(fire_at_ms) = fire_dt else { continue };
            if fire_at_ms <= now_ms + 5_000 {
                continue;
            }
            let code = ep_code(ep.season, ep.episode);
            let title_clean = ep.episode_title.as_deref().unwrap_or("").trim();
            let body =
                if !title_clean.is_empty() && !title_clean.eq_ignore_ascii_case(&format!("episode {}", ep.episode)) {
                    format!("{code} · {title_clean} is out")
                } else {
                    format!("{code} is out")
                };
            let route = NotificationRoute::Detail { kind: "series".into(), id: ep.show_id.clone() };
            planned.push(PlannedNotification {
                id: format!("ep:{}", ep.video_id),
                title: clip_text(&ep.show_name),
                body: clip_text(&body),
                payload: encode_notification_route(&route),
                fire_at_ms,
            });
            if planned.len() >= MAX_PLANNED {
                break;
            }
        }
        planned
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clips_text_and_validates_routes_strictly() {
        assert_eq!(clip_text("a\x00b\nc"), "abc");
        let long = "é".repeat(400);
        assert_eq!(clip_text(&long).chars().count(), MAX_TEXT + 1);

        let detail =
            encode_notification_route(&NotificationRoute::Detail { kind: "series".into(), id: "tt0000155".into() });
        assert_eq!(
            validate_notification_route(&detail),
            Some(NotificationRoute::Detail { kind: "series".into(), id: "tt0000155".into() })
        );

        assert_eq!(validate_notification_route(r#"{"name":"detail","type":"evil","id":"tt1"}"#), None);
        assert_eq!(validate_notification_route(r#"{"name":"detail","type":"movie","id":"bad id"}"#), None);
        assert_eq!(
            validate_notification_route(r#"{"name":"party","code":"ABCDEF"}"#),
            Some(NotificationRoute::Party { code: "ABCDEF".into() })
        );
        assert_eq!(validate_notification_route(r#"{"name":"party","code":"bad"}"#), None);
    }
}
