//! The page of the settings where the user's own things are saved to a file, and brought from files.

use crate::addons;
use crate::design::button;
use crate::form::{Note, Piece, icon, marked_row, row, section};
use crate::logos::letterboxd;
use crate::settings::{Settings, field};
use crate::steer::reach;
use crate::store::Store;
use crate::symbols;
use futures::StreamExt as _;
use futures::channel::mpsc;
use gpui::{AnyElement, Context, Entity, PathPromptOptions, SharedString, Task, Window, prelude::*};
use polarity_backend::import::{Brought, Problem};
use polarity_backend::words::{self, t};
use polarity_backend::{many, older, say};
use std::path::{Path, PathBuf};
use uiui::{GlassButton, GlassButtonSize, TextField, TextFieldEvent};

/// The Polarity before this one.
// In every language.
const OLDER: &str = "Polarity desktop";
/// How many titles that were not found are named.
const NAMED: usize = 4;

/// Where something comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum From {
    Backup,
    Letterboxd,
    Stremio,
    Older,
    /// A list on Letterboxd, by its link.
    List,
}

struct Way {
    from: From,
    button: Entity<GlassButton>,
    told: Option<Note>,
    work: Option<Task<()>>,
}

pub struct Bring {
    ways: Vec<Way>,
    save: Entity<GlassButton>,
    saved: Option<Note>,
    link: Entity<TextField>,
    can_add: bool,
    older: Option<PathBuf>,
}

impl From {
    const FILES: [Self; 3] = [Self::Backup, Self::Letterboxd, Self::Stremio];

    fn name(self) -> &'static str {
        match self {
            Self::Backup => t("Backup"),
            Self::Letterboxd | Self::List => "Letterboxd",
            Self::Stremio => "Stremio",
            Self::Older => t(OLDER),
        }
    }

    fn mark(self) -> AnyElement {
        match self {
            Self::Backup => icon(symbols::DISK).into_any_element(),
            // As wide as the others.
            Self::Letterboxd | Self::List => letterboxd(9.0).into_any_element(),
            Self::Stremio => icon(symbols::PLAY_CIRCLE).into_any_element(),
            Self::Older => icon(symbols::TV).into_any_element(),
        }
    }

    fn about(self) -> &'static str {
        match self {
            Self::Backup => t("A file that was saved here."),
            Self::Letterboxd => t("The file from Export Your Data in its settings."),
            Self::Stremio => t("The file from Export User Data in its settings."),
            Self::Older => t("Copies your list, progress, add-ons and settings. Nothing changes in the other app."),
            Self::List => t("The link to a list that everybody can see. It becomes a playlist."),
        }
    }
}

pub fn list(store: &Entity<Store>, window: &mut Window, cx: &mut Context<Settings>) -> Bring {
    let small = |title: &'static str| {
        move |cx: &mut Context<GlassButton>| GlassButton::title(title, cx).size(GlassButtonSize::Small)
    };
    let mut ways = Vec::new();
    for from in From::FILES {
        ways.push((
            from,
            button(small(t("Choose…")), window, cx, move |settings: &mut Settings, window, cx| {
                choose(settings, from, window, cx)
            }),
        ));
    }
    ways.push((
        From::Older,
        button(small(t("Import")), window, cx, |settings: &mut Settings, window, cx| take_older(settings, window, cx)),
    ));
    let add =
        button(small(t("Add")), window, cx, |settings: &mut Settings, window, cx| take_list(settings, window, cx));
    add.update(cx, |add, cx| add.set_enabled(false, cx));
    ways.push((From::List, add));
    let link = cx.new(|cx| TextField::new("letterboxd.com/…/list/…", cx));
    cx.subscribe_in(&link, window, |settings, link, event: &TextFieldEvent, window, cx| match event {
        TextFieldEvent::Submitted => take_list(settings, window, cx),
        TextFieldEvent::Cancelled => link.update(cx, |link, cx| link.set_text("", cx)),
        TextFieldEvent::Changed => {
            let has_words = !link.read(cx).text().trim().is_empty();
            if std::mem::replace(&mut settings.bring.can_add, has_words) != has_words
                && let Some(way) = get(settings, From::List)
            {
                way.button.update(cx, |add, cx| add.set_enabled(has_words, cx));
            }
        }
    })
    .detach();
    Bring {
        ways: ways.into_iter().map(|(from, button)| Way { from, button, told: None, work: None }).collect(),
        save: button(small(t("Save…")), window, cx, |settings: &mut Settings, _, cx| save(settings, cx)),
        saved: None,
        link,
        can_add: false,
        older: store.read(cx).backend.older(),
    }
}

fn get(settings: &mut Settings, from: From) -> Option<&mut Way> {
    settings.bring.ways.iter_mut().find(|way| way.from == from)
}

fn save(_: &Settings, cx: &mut Context<Settings>) {
    let day = chrono::Local::now().format("%Y-%m-%d");
    // Without a folder it opens where the last file was saved.
    let chosen = cx.prompt_for_new_path(Path::new(""), Some(&format!("Polarity {day}.json")));
    cx.spawn(async move |settings, cx| {
        let Ok(Ok(Some(file))) = chosen.await else { return };
        settings
            .update(cx, |settings, cx| {
                settings.bring.saved = match settings.store.read(cx).backend.back_up(&file) {
                    Ok(()) => {
                        settings.bring.save.update(cx, |save, cx| save.tell(t("Saved"), cx));
                        None
                    }
                    Err(error) => {
                        tracing::error!("the backup was not saved: {error:#}");
                        Some(Note::problem(t("The file could not be saved there.")))
                    }
                };
                cx.notify();
            })
            .ok();
    })
    .detach();
}

fn choose(settings: &mut Settings, from: From, window: &mut Window, cx: &mut Context<Settings>) {
    if get(settings, from).is_none_or(|way| way.work.is_some()) {
        return;
    }
    // Letterboxd's file can be unpacked already.
    let chosen = cx.prompt_for_paths(PathPromptOptions {
        files: true,
        directories: false,
        multiple: from == From::Letterboxd,
        prompt: None,
    });
    cx.spawn_in(window, async move |settings, cx| {
        let Ok(Ok(Some(files))) = chosen.await else { return };
        settings.update_in(cx, |settings, window, cx| take_files(settings, from, files, window, cx)).ok();
    })
    .detach();
}

/// Brings what is in files.
fn take_files(
    settings: &mut Settings,
    from: From,
    files: Vec<PathBuf>,
    window: &mut Window,
    cx: &mut Context<Settings>,
) {
    let backend = settings.store.read(cx).backend.clone();
    let (tells, told) = mpsc::unbounded();
    let work = backend.spawn(backend.clone().import(files, move |done, all| drop(tells.unbounded_send((done, all)))));
    follow(settings, from, work, told, window, cx);
}

fn take_list(settings: &mut Settings, window: &mut Window, cx: &mut Context<Settings>) {
    let link = settings.bring.link.read(cx).text().trim().to_owned();
    if link.is_empty() || get(settings, From::List).is_none_or(|way| way.work.is_some()) {
        return;
    }
    let backend = settings.store.read(cx).backend.clone();
    let (tells, told) = mpsc::unbounded();
    let work =
        backend.spawn(backend.clone().import_list(link, move |done, all| drop(tells.unbounded_send((done, all)))));
    follow(settings, From::List, work, told, window, cx);
}

/// Says how far it is, and at the end what came along.
fn follow<E: 'static>(
    settings: &mut Settings,
    from: From,
    work: impl Future<Output = Result<Result<Brought, Problem>, E>> + 'static,
    mut told: mpsc::UnboundedReceiver<(usize, usize)>,
    window: &mut Window,
    cx: &mut Context<Settings>,
) {
    let Some(way) = get(settings, from) else { return };
    way.button.update(cx, |button, cx| button.set_busy(true, cx));
    way.told = None;
    way.work = Some(cx.spawn_in(window, async move |settings, cx| {
        while let Some((done, all)) = told.next().await {
            let told = settings.update(cx, |settings, cx| {
                if let Some(way) = get(settings, from) {
                    way.told = Some(say!("{done} of {all} looked up"; done = done, all = all).into());
                    cx.notify();
                }
            });
            if told.is_err() {
                return;
            }
        }
        let answer = work.await;
        settings
            .update_in(cx, |settings, window, cx| {
                let Some(way) = get(settings, from) else { return };
                way.work = None;
                let button = way.button.clone();
                button.update(cx, |button, cx| button.set_busy(false, cx));
                way.told = match answer {
                    Ok(Ok(brought)) => {
                        button.update(cx, |button, cx| button.tell(t("Done"), cx));
                        Some(outcome(&brought).into())
                    }
                    Ok(Err(problem)) => Some(Note::problem(explain(problem))),
                    Err(_) => None,
                };
                if from == From::List && way.told.is_some() {
                    settings.bring.link.update(cx, |link, cx| link.set_text("", cx));
                }
                settings.store.update(cx, |store, cx| store.refresh_own(cx));
                addons::list(settings, window, cx);
                cx.notify();
            })
            .ok();
    }));
    cx.notify();
}

fn take_older(settings: &mut Settings, window: &mut Window, cx: &mut Context<Settings>) {
    let Some(file) = settings.bring.older.clone() else { return };
    let backend = settings.store.read(cx).backend.clone();
    let brought = backend.bring(&file);
    let Some(way) = get(settings, From::Older) else { return };
    way.told = Some(match brought {
        Ok(older::Brought { titles, watched, addons }) => {
            way.button.update(cx, |button, cx| button.tell(t("Done"), cx));
            outcome(&Brought { titles, watched, addons, ..Brought::default() }).into()
        }
        Err(error) => {
            tracing::warn!("nothing came along: {error:#}");
            Note::problem(t("The other app's data could not be read."))
        }
    });
    settings.store.update(cx, |store, cx| store.refresh_own(cx));
    addons::list(settings, window, cx);
    cx.notify();
}

pub fn outcome(brought: &Brought) -> String {
    let parts = [
        (brought.titles, many!(brought.titles; "1 title", "{} titles")),
        (brought.watched, many!(brought.watched; "1 watched title", "{} watched titles")),
        (brought.playlists, many!(brought.playlists; "1 playlist", "{} playlists")),
        (brought.addons, many!(brought.addons; "1 add-on", "{} add-ons")),
    ];
    let parts: Vec<_> = parts.into_iter().filter(|(count, _)| *count > 0).map(|(_, words)| words).collect();
    let came = if parts.is_empty() {
        t("Everything is here already.").to_owned()
    } else {
        say!("Imported {}.", words::list(&parts))
    };
    let missing = &brought.missing;
    if missing.is_empty() {
        return came;
    }
    let mut names: Vec<_> = missing.iter().take(NAMED).cloned().collect();
    let more = missing.len() - names.len();
    if more > 0 {
        names.push(many!(more; "1 other", "{} others"));
    }
    let lost = say!("Not found: {}.", words::list(&names));
    if parts.is_empty() { lost } else { format!("{came} {lost}") }
}

pub fn explain(problem: Problem) -> SharedString {
    match problem {
        Problem::Unknown => t("This is not a file that can be imported."),
        Problem::Newer => t("A newer version saved this file. Update the app first."),
        Problem::NoList => t("There is no list at this link that everybody can see."),
        Problem::Silent => t("No connection. Nothing was imported."),
        Problem::NotSaved => t("It could not be saved on this computer."),
    }
    .into()
}

/// The names of all that is here, for the search.
pub fn names() -> impl Iterator<Item = (SharedString, &'static str)> {
    [
        (t("Backup").into(), "backup export save restore file history playlists"),
        ("Letterboxd".into(), "import watchlist films ratings csv zip list"),
        ("Stremio".into(), "import library add-ons json"),
    ]
    .into_iter()
}

pub fn view(settings: &Settings, window: &mut Window, cx: &mut Context<Settings>) -> Vec<Piece> {
    let bring = &settings.bring;
    let save = Some(reach(&bring.save, window, cx).into_any_element());
    let kept = row(t("Your list, history and playlists"), bring.saved.clone(), save, window, cx);
    let note = t("The file has no keys and no links of add-ons in it.").into();
    let mut all = vec![section(t("Backup"), [kept], Some(note), window, cx)];
    let mut rows = Vec::new();
    for way in &bring.ways {
        if way.from == From::List || (way.from == From::Older && bring.older.is_none()) {
            continue;
        }
        let told = way.told.clone().unwrap_or_else(|| way.from.about().into());
        let choose = Some(reach(&way.button, window, cx).into_any_element());
        rows.push(marked_row(way.from.mark(), way.from.name(), Some(told), choose, window, cx));
    }
    let note = t("What is here already stays. What is newer here counts.").into();
    all.push(section(t("Import"), rows, Some(note), window, cx));
    if let Some(way) = bring.ways.iter().find(|way| way.from == From::List) {
        let told = way.told.clone().unwrap_or_else(|| way.from.about().into());
        let link = Piece::new("list", field(&bring.link, &way.button, window, cx));
        all.push(section(t("Letterboxd list"), [link], Some(told), window, cx));
    }
    all
}
