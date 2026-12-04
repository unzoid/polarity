//! Upcoming & recently aired episode calendar planner (`src/lib/catalog/calendar.ts`).

use std::collections::HashSet;

use chrono::{Days, Local, NaiveDate};
use futures::stream::{self, StreamExt};
use polar_addon::Meta;

use crate::core::AppCore;
use crate::locks::Locked;

pub const PAST_DAYS: u64 = 7;
pub const FUTURE_DAYS: u64 = 90;
pub const MAX_CALENDAR_SHOWS: usize = 60;
const CALENDAR_CONCURRENCY: usize = 6;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CalendarEpisode {
    /// ISO date string `"YYYY-MM-DD"`.
    pub air_date: String,
    /// Offset in days from today (`-1` = yesterday, `0` = today, `1` = tomorrow).
    pub day_offset: i32,
    pub show_id: String,
    pub show_name: String,
    pub show_poster: Option<String>,
    pub show_background: Option<String>,
    pub video_id: String,
    pub season: u32,
    pub episode: u32,
    pub episode_title: Option<String>,
    pub thumbnail: Option<String>,
}

/// Parses the leading `"YYYY-MM-DD"` date prefix from an episode's `released` timestamp.
pub fn parse_air_date(released: &str) -> Option<NaiveDate> {
    let prefix = released.get(..10)?;
    NaiveDate::parse_from_str(prefix, "%Y-%m-%d").ok()
}

/// Builds a sorted list of calendar episodes across `shows` relative to `today`.
pub fn build_calendar_entries(shows: &[Meta], today: NaiveDate, include_all: bool) -> Vec<CalendarEpisode> {
    let from = today.checked_sub_days(Days::new(PAST_DAYS)).unwrap_or(today);
    let to = today.checked_add_days(Days::new(FUTURE_DAYS)).unwrap_or(today);
    let mut out = Vec::new();

    for show in shows {
        for v in &show.videos {
            let season = v.season;
            let episode = v.episode;
            if season == 0 {
                continue;
            }
            let Some(date) = v.released.as_deref().and_then(parse_air_date) else { continue };
            if !include_all && (date < from || date > to) {
                continue;
            }
            let diff = date.signed_duration_since(today).num_days().clamp(i32::MIN as i64, i32::MAX as i64) as i32;
            let episode_title = (!v.title.trim().is_empty()).then(|| v.title.clone());
            out.push(CalendarEpisode {
                air_date: date.format("%Y-%m-%d").to_string(),
                day_offset: diff,
                show_id: show.preview.id.clone(),
                show_name: show.preview.name.clone(),
                show_poster: show.preview.poster.clone(),
                show_background: show.preview.background.clone(),
                video_id: v.id.clone(),
                season,
                episode,
                episode_title,
                thumbnail: v.thumbnail.clone(),
            });
        }
    }

    out.sort_by(|a, b| {
        a.air_date
            .cmp(&b.air_date)
            .then_with(|| a.show_name.to_lowercase().cmp(&b.show_name.to_lowercase()))
            .then_with(|| a.season.cmp(&b.season))
            .then_with(|| a.episode.cmp(&b.episode))
    });
    out
}

impl AppCore {
    /// Collects upcoming & recently aired episodes for series in Continue Watching, Library, and
    /// Watch History (matching `src/lib/catalog/calendar.ts`).
    pub async fn calendar_episodes(&self, include_all: bool) -> Vec<CalendarEpisode> {
        let ids = {
            let store = self.store.locked();
            let Some(space) = store.data.space() else {
                return Vec::new();
            };
            let watched_frac = store.data.settings.watched_fraction();
            let mut seen = HashSet::new();
            let mut ids = Vec::new();
            let mut push_series = |id: &str, ty: &str| {
                if ty == "series" && ids.len() < MAX_CALENDAR_SHOWS && seen.insert(id.to_owned()) {
                    ids.push(id.to_owned());
                }
            };
            for p in space.continue_watching(watched_frac) {
                push_series(&p.meta_id, &p.ty);
            }
            for l in space.library.values() {
                push_series(&l.id, &l.ty);
            }
            for p in space.watch_history(watched_frac) {
                push_series(&p.meta_id, &p.ty);
            }
            ids
        };

        if ids.is_empty() {
            return Vec::new();
        }

        let metas: Vec<Meta> = stream::iter(ids)
            .map(|id| async move { self.meta("series", &id).await.ok() })
            .buffer_unordered(CALENDAR_CONCURRENCY)
            .filter_map(|m| async move { m })
            .collect()
            .await;

        let today = Local::now().date_naive();
        build_calendar_entries(&metas, today, include_all)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_and_sorts_calendar_entries_skipping_specials_and_out_of_window() {
        let show: Meta = serde_json::from_value(serde_json::json!({
            "id": "tt0000105",
            "type": "series",
            "name": "Sample Series",
            "videos": [
                { "id": "tt0000105:0:1", "season": 0, "episode": 1, "title": "Special", "released": "2026-12-03T00:00:00Z" },
                { "id": "tt0000105:1:1", "season": 1, "episode": 1, "title": "Too Old", "released": "2026-10-01T00:00:00Z" },
                { "id": "tt0000105:1:2", "season": 1, "episode": 2, "title": "Tomorrow", "released": "2026-12-03T00:00:00Z" },
                { "id": "tt0000105:1:3", "season": 1, "episode": 3, "title": "Yesterday", "released": "2026-12-01T00:00:00Z" }
            ]
        }))
        .unwrap();

        let today = NaiveDate::from_ymd_opt(2026, 12, 2).unwrap();
        let entries = build_calendar_entries(&[show], today, false);
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].air_date, "2026-12-01");
        assert_eq!(entries[0].day_offset, -1);
        assert_eq!(entries[1].air_date, "2026-12-03");
        assert_eq!(entries[1].day_offset, 1);
    }
}
