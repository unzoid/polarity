//! What the system says to the user for this app: that an episode is out, or what a friend sends.

use crate::backend::Backend;
use crate::calendar::Due;
use crate::link::Link;
use crate::say;
use chrono::{DateTime, Local, NaiveTime, Utc};
use std::sync::{Mutex, PoisonError};

#[cfg(windows)]
#[path = "notices/windows.rs"]
mod system;
#[cfg(not(windows))]
#[path = "notices/here.rs"]
mod system;

pub use system::forget;
#[cfg(not(windows))]
pub use system::heard;

const MOST: usize = 60;
/// When an episode is announced of which only the day is known.
const MORNING: NaiveTime = NaiveTime::from_hms_opt(9, 0, 0).expect("nine o'clock");

/// One notice, before the system gets it.
#[derive(Clone, Debug, PartialEq)]
pub struct Notice {
    pub at: DateTime<Utc>,
    pub title: String,
    pub words: String,
    pub link: Link,
}

/// What the system has now.
static PLANNED: Mutex<Option<Vec<Notice>>> = Mutex::new(None);

fn notice(due: &Due) -> Option<Notice> {
    let morning = || due.day.and_time(MORNING).and_local_timezone(Local).earliest().map(|at| at.to_utc());
    let words = if due.at.is_some() { say!("{} is out", due.code()) } else { say!("{} comes out today", due.code()) };
    Some(Notice {
        at: due.at.or_else(morning)?,
        title: due.title.name.clone(),
        words,
        link: Link::Title(due.title.kind, due.title.id.clone()),
    })
}

/// The next notices, the first one first.
fn notices(all: &[Due], now: DateTime<Utc>) -> Vec<Notice> {
    let mut notices: Vec<_> =
        all.iter().filter(|due| !due.is_seen).filter_map(notice).filter(|notice| notice.at > now).collect();
    notices.sort_by_key(|notice| notice.at);
    notices.truncate(MOST);
    notices
}

impl Backend {
    /// Lets the system announce what comes out, or nothing any more if the user does not want that. Takes a moment.
    pub fn announce(&self, all: &[Due]) {
        if !self.folders.is_real {
            return;
        }
        let next = if self.memory().tells_episodes { notices(all, Utc::now()) } else { Vec::new() };
        self.runtime.spawn_blocking(move || {
            if PLANNED.lock().unwrap_or_else(PoisonError::into_inner).as_ref() == Some(&next) {
                return;
            }
            match system::plan(&next) {
                Ok(()) => *PLANNED.lock().unwrap_or_else(PoisonError::into_inner) = Some(next),
                Err(error) => tracing::warn!("nothing is announced: {error}"),
            }
        });
    }

    /// Says something at once.
    pub fn say(&self, title: &str, words: &str, link: &Link) {
        if !self.folders.is_real {
            return;
        }
        let (title, words, link) = (title.to_owned(), words.to_owned(), link.clone());
        self.runtime.spawn_blocking(move || {
            if let Err(error) = system::show(&title, &words, &link) {
                tracing::warn!("nothing was said: {error:#}");
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::title::{Kind, Title};

    fn due(name: &str, day: &str, at: Option<&str>) -> Due {
        let title = Title {
            kind: Kind::Series,
            id: format!("tt{name}"),
            name: name.into(),
            ..Title::of_file("a.mkv".as_ref())
        };
        let at = at.map(|at| at.parse().unwrap());
        Due { title, video: name.into(), day: day.parse().unwrap(), at, season: 1, episodes: [2, 2], is_seen: false }
    }

    #[test]
    fn what_comes_next_is_announced_first() {
        let all = [
            due("Old", "2026-12-20", None),
            due("B", "2026-12-26", None),
            due("A", "2026-12-25", Some("2026-12-25T20:00:00Z")),
        ];
        let notices = notices(&all, "2026-12-23T12:00:00Z".parse().unwrap());
        let said: Vec<_> = notices.iter().map(|notice| (notice.title.as_str(), notice.words.as_str())).collect();
        assert_eq!(said, [("A", "S1 E2 is out"), ("B", "S1 E2 comes out today")]);
        assert_eq!(notices[1].at.with_timezone(&Local).time(), MORNING);
        assert_eq!(notices[0].link, Link::Title(Kind::Series, "ttA".into()));
    }
}
