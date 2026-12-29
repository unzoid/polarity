//! What is downloaded: the words about it, and what menus can do with it.

use crate::dial::Stand;
use crate::go::{Go, Watch};
use crate::store::Store;
use crate::symbols;
use gpui::{App, Entity, SharedString, Window};
use polarity_backend::downloads::{Download, State, fraction};
use polarity_backend::say;
use polarity_backend::words::t;
use uiui::{Dialog, DialogAction, Menu, MenuItem, PresentationHost, Symbol};

/// Leads to the sources of something, to choose one that is kept.
pub const CHOOSE: &str = "download";
const PAUSE: &str = "download pause";
const RESUME: &str = "download resume";
const SHOW: &str = "download show";
const DROP: &str = "download drop";
/// The answer to the question after [`DROP`].
pub const DROP_FOR_GOOD: &str = "download drop for good";

struct Size(u64);

impl std::fmt::Display for Size {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.0 as f64 / 1e9 {
            gigabytes if gigabytes >= 1.0 => write!(f, "{gigabytes:.1} GB"),
            gigabytes => write!(f, "{:.0} MB", gigabytes * 1e3),
        }
    }
}

pub struct Percent(pub f64);

impl std::fmt::Display for Percent {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:.0}%", self.0)
    }
}

pub fn size(bytes: u64) -> String {
    Size(bytes).to_string()
}

fn percent(download: &Download) -> Percent {
    Percent((fraction(download) * 100.0).floor())
}

/// How it is doing, in one or two words.
pub fn word(download: &Download) -> String {
    match download.state {
        State::Done => t("Downloaded").to_owned(),
        State::Downloading => say!("Downloading {}", percent(download)),
        State::Paused => say!("Download paused at {}", percent(download)),
        State::Failed => t("Download stopped").to_owned(),
    }
}

/// Why it stopped, in a few words. The core has a sentence for each reason.
fn why(download: &Download) -> &'static str {
    let error = download.error.as_deref().unwrap_or_default();
    let known = [
        ("expired", t("Link expired")),
        ("(404)", t("File gone")),
        ("(401)", t("Not allowed")),
        ("(429)", t("Too many requests")),
        ("disk space", t("Disk almost full")),
        ("segmented", t("Not one file")),
        ("web page", t("Not a film")),
        ("placeholder", t("Not ready yet")),
        ("write the file", t("Disk not writable")),
    ];
    let cut_off = ["reach the source", "answer in time", "stopped sending", "interrupted", "ended early"];
    let known = known.iter().find(|(part, _)| error.contains(part)).map(|(_, words)| *words);
    known.unwrap_or_else(|| {
        if error.is_empty() || cut_off.iter().any(|part| error.contains(part)) {
            t("No connection")
        } else {
            t("This source did not open.").trim_end_matches(['.', '。', '।'])
        }
    })
}

/// What stands on its card besides its name.
pub fn line(download: &Download) -> SharedString {
    use std::fmt::Write;
    let mut out = String::with_capacity(40);
    match (download.season, download.episode) {
        (Some(season), Some(episode)) => {
            let _ = write!(out, "S{season} E{episode} · ");
        }
        (None, Some(episode)) => {
            out.push_str(&say!("Episode {episode}"; episode = episode));
            out.push_str(" · ");
        }
        _ => {}
    }
    match download.state {
        State::Done => match download.total {
            Some(total) => {
                let _ = write!(out, "{}", Size(total));
            }
            None => out.push_str(t("Downloaded")),
        },
        State::Downloading => match download.total {
            Some(total) => out.push_str(&say!("{} of {}", percent(download), Size(total))),
            None => {
                let _ = write!(out, "{}", percent(download));
            }
        },
        State::Paused => {
            let of = download.total.map_or_else(
                || percent(download).to_string(),
                |total| say!("{} of {}", percent(download), Size(total)),
            );
            out.push_str(&say!("Paused · {of}"; of = of));
        }
        State::Failed => out.push_str(&say!("Stopped · {}", why(download))),
    }
    out.into()
}

/// How much of it is here, how fast it comes and how long that takes.
pub fn status(download: &Download, speed: Option<f64>) -> String {
    let of = match download.total {
        Some(total) => say!("{} of {}", Size(download.received.min(total)), Size(total)),
        None => size(download.received),
    };
    match download.state {
        State::Done => size(download.total.unwrap_or(download.received)),
        State::Downloading if download.received == 0 => t("Starting…").to_owned(),
        State::Downloading => {
            let speed = speed.filter(|speed| *speed >= 1e4);
            let left = speed.zip(download.total).map(|(speed, total)| {
                let seconds = total.saturating_sub(download.received) as f64 / speed;
                let minutes = (seconds / 60.0).ceil() as u64;
                match minutes {
                    0 | 1 => t("Less than a minute left").to_owned(),
                    2..60 => say!("{left} min left"; left = minutes),
                    _ => say!("{} h {} min left", minutes / 60, minutes % 60),
                }
            });
            let speed = speed.map(|speed| match speed / 1e6 {
                fast if fast >= 1.0 => format!("{fast:.1} MB/s"),
                slow => format!("{:.0} kB/s", slow * 1e3),
            });
            let words: Vec<_> = [Some(of), speed, left].into_iter().flatten().collect();
            polarity_backend::words::joined(&words, " · ")
        }
        State::Paused => say!("Paused · {of}"; of = of),
        State::Failed => say!("Stopped · {}", why(download)),
    }
}

/// What can be done with it.
pub fn items(download: &Download) -> Vec<MenuItem> {
    let show = MenuItem::new(SHOW, t("Show in Folder")).symbol(symbols::FOLDER);
    let drop = |name: &'static str| MenuItem::new(DROP, name).symbol(Symbol::TRASH).destructive();
    match download.state {
        State::Done => vec![show, drop(t("Delete Download…"))],
        State::Downloading => {
            vec![MenuItem::new(PAUSE, t("Pause Download")).symbol(symbols::PAUSE), drop(t("Cancel Download…"))]
        }
        State::Paused => {
            vec![MenuItem::new(RESUME, t("Resume Download")).symbol(symbols::TRAY), drop(t("Cancel Download…"))]
        }
        State::Failed => {
            let again = MenuItem::new(RESUME, t("Try Again")).symbol(Symbol::RESET);
            let other = MenuItem::new(CHOOSE, t("Other Source")).symbol(symbols::STACK);
            vec![again, other, drop(t("Cancel Download…"))]
        }
    }
}

/// The menu item for the download of a film or an episode, whether there is one or not.
pub fn item(download: Option<&Download>) -> MenuItem {
    match download {
        None => MenuItem::new(CHOOSE, t("Download…")).symbol(symbols::TRAY),
        Some(download) => {
            let (title, state) = match download.state {
                State::Done => (t("Downloaded"), download.total.map(size)),
                State::Downloading => (t("Downloading"), Some(percent(download).to_string())),
                State::Paused => (t("Download"), Some(say!("Paused at {}", percent(download)))),
                State::Failed => (t("Download stopped"), Some(why(download).to_owned())),
            };
            let item =
                MenuItem::new("downloaded", title).symbol(symbols::TRAY).submenu(Menu::new().section(items(download)));
            match state {
                Some(state) => item.subtitle(state),
                None => item,
            }
        }
    }
}

/// Does what was chosen among those with the download of `video`. Returns whether `act` was one of them.
pub fn act(act: &str, video: &str, store: &Entity<Store>, cx: &mut App) -> bool {
    let Some(download) = store.read(cx).download(video).cloned() else { return false };
    let backend = store.read(cx).backend.clone();
    match act {
        PAUSE => backend.core.download_pause(video),
        RESUME => backend.go_on_downloading(video),
        SHOW => cx.reveal_path(download.file.as_ref()),
        DROP => store.update(cx, |_, cx| cx.emit(Go::Drop(download))),
        _ => return false,
    }
    store.update(cx, Store::refresh_downloads);
    true
}

/// What a press on its ring does right away. Returns whether that was anything.
pub fn press(stand: Stand, video: &str, store: &Entity<Store>, cx: &mut App) -> bool {
    match stand {
        Stand::Waits | Stand::Going(_) => act(PAUSE, video, store, cx),
        Stand::Paused(_) | Stand::Failed(_) => act(RESUME, video, store, cx),
        Stand::Offered | Stand::Queued | Stand::Done => false,
    }
}

/// Its name, with that of the episode.
pub fn name(download: &Download) -> String {
    match download.season.zip(download.episode) {
        Some((season, episode)) => format!("{} S{season} E{episode}", download.name),
        None => download.name.clone(),
    }
}

/// How it stands with the download of an episode, if there is or was to be one.
pub fn word_of(video: &str, store: &Store) -> Option<String> {
    if let Some(download) = store.download(video) {
        return Some(word(download));
    }
    match () {
        () if store.backend.is_queued(video) => Some(t("Waiting to download").into()),
        () if store.backend.was_missed(video) => Some(t("Nothing to download").into()),
        () => None,
    }
}

/// Asked before a download goes away.
pub fn about_dropping(download: &Download) -> Dialog {
    let (is_done, name) = (download.state == State::Done, name(download));
    Dialog {
        title: if is_done {
            say!("Delete “{name}”?"; name = name)
        } else {
            say!("Cancel the download of “{name}”?"; name = name)
        }
        .into(),
        message: if is_done {
            t("The file is deleted from this computer.")
        } else {
            t("What is here of it is deleted.")
        }
        .into(),
        actions: vec![
            DialogAction::new("keep", t("Keep")).cancels(),
            DialogAction::new(DROP_FOR_GOOD, if is_done { t("Delete") } else { t("Cancel Download") }).destructive(),
        ],
        ..Dialog::default()
    }
}

/// Begins to fetch the source of `watch`. Says so if that can't be done, and returns whether it could.
pub fn start(
    watch: &Watch,
    store: &Entity<Store>,
    host: &Entity<PresentationHost>,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    let begun = store.update(cx, |store, cx| store.save(watch, cx));
    if let Err(why) = &begun {
        let dialog = Dialog {
            title: t("This can't be downloaded").into(),
            message: why.clone().into(),
            actions: vec![DialogAction::new("known", t("OK")).preferred()],
            ..Dialog::default()
        };
        host.update(cx, |host, cx| host.present_dialog(dialog, window, cx));
    }
    begun.is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_card_says_how_far_a_download_is() {
        let download = |state, received, total| Download {
            id: "tt1:1:2".into(),
            meta_id: "tt1".into(),
            ty: "series".into(),
            name: "Test Show".into(),
            poster: None,
            background: None,
            logo: None,
            season: Some(1),
            episode: Some(2),
            episode_title: None,
            thumbnail: None,
            quality: "1080p".into(),
            url: "https://example.org/a.mkv".into(),
            file: "a.mkv".into(),
            received,
            total,
            state,
            error: (state == State::Failed).then(|| "The source sent the wrong part of the file.".into()),
            added_at: 0,
            headers: Default::default(),
        };
        assert_eq!(line(&download(State::Downloading, 999_000_000, Some(2_000_000_000))), "S1 E2 · 49% of 2.0 GB");
        assert_eq!(line(&download(State::Paused, 0, None)), "S1 E2 · Paused · 0%");
        assert_eq!(line(&download(State::Done, 5, Some(700_000_000))), "S1 E2 · 700 MB");
        assert_eq!(word(&download(State::Downloading, 1, Some(3))), "Downloading 33%");
        assert_eq!(status(&download(State::Failed, 0, None), None), "Stopped · This source did not open");
        let half = download(State::Downloading, 1_000_000_000, Some(2_000_000_000));
        assert_eq!(status(&half, None), "1.0 GB of 2.0 GB");
        assert_eq!(status(&half, Some(5e6)), "1.0 GB of 2.0 GB · 5.0 MB/s · 4 min left");
        assert_eq!(status(&half, Some(1e8)), "1.0 GB of 2.0 GB · 100.0 MB/s · Less than a minute left");
        assert_eq!(status(&half, Some(2e5)), "1.0 GB of 2.0 GB · 200 kB/s · 1 h 24 min left");
    }
}
