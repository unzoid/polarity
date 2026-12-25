//! The page of the settings about the app itself: its version, where to write about it, and whom it thanks.

use crate::brand::WORDMARK;
use crate::credits::{NOTICE, credits};
use crate::design::{button, color, glass};
use crate::dev_database;
use crate::form::{Note, Piece, controls, row, section};
use crate::logos;
use crate::settings::{Newer, News, Restart, Settings};
use crate::steer::reach;
use crate::store::{Arrival, Store};
use crate::tv;
use gpui::{App, Context, Entity, Task, Window, div, prelude::*, px};
use polarity_backend::channel::VERSION;
use polarity_backend::words::t;
use polarity_backend::{say, updates};
use uiui::colors::DynamicColor;
use uiui::{GlassButton, GlassButtonEvent, GlassButtonSize, Menu, MenuItem};

/// In the branch that people get their versions from, so these are always the newest words.
pub const PRIVACY: &str = "https://github.com/unzoid/polarity/blob/master/PRIVACY.md";
pub const TERMS: &str = "https://github.com/unzoid/polarity/blob/master/TERMS.md";
const FORMS: &str = "https://github.com/unzoid/polarity/issues/new?template=";
const MAIL: &str = "support@getpolar.app";

/// What somebody can write about, each on a form of its own.
fn subjects() -> [(&'static str, &'static str); 4] {
    [
        ("1-bug.yml", t("Something doesn't work")),
        ("2-playback.yml", t("Playback or a source doesn't work")),
        ("5-look-and-feel.yml", t("Looks or feels off")),
        ("6-feature.yml", t("Idea or feature request")),
    ]
}

/// How far a newer version is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    Offered,
    Coming,
    Here,
}

type Newest = Option<(String, Stage)>;

fn newest(store: &Store) -> Newest {
    let (release, arrival) = store.newer.as_ref()?;
    let stage = match arrival {
        Arrival::Offered | Arrival::Failed => Stage::Offered,
        Arrival::Coming(_) => Stage::Coming,
        Arrival::Here(_) => Stage::Here,
    };
    Some((release.version.to_string(), stage))
}

pub struct About {
    look: Entity<GlassButton>,
    newer: Entity<GlassButton>,
    restart: Entity<GlassButton>,
    news: Entity<GlassButton>,
    log: Entity<GlassButton>,
    reset: Entity<GlassButton>,
    write: Entity<GlassButton>,
    privacy: Entity<GlassButton>,
    terms: Entity<GlassButton>,
    /// The newer version as it was drawn last.
    newest: Newest,
    /// What came of looking for one.
    told: Option<Note>,
    looking: Option<Task<()>>,
}

impl About {
    /// Whether there is something else to say about a newer version than before.
    pub fn turns(&mut self, store: &Store) -> bool {
        let now = newest(store);
        let turns = now != self.newest;
        self.newest = now;
        turns
    }
}

pub fn list(store: &Entity<Store>, window: &mut Window, cx: &mut Context<Settings>) -> About {
    let small = |title: &'static str| {
        move |cx: &mut Context<GlassButton>| GlassButton::title(title, cx).size(GlassButtonSize::Small)
    };
    let show = t("Show|open");
    let write = cx.new(|cx| small(t("Open"))(cx).opens_menu());
    cx.subscribe_in(&write, window, |settings, write, event: &GlassButtonEvent, window, cx| {
        if *event == GlassButtonEvent::MenuWanted {
            let subjects = subjects().map(|(form, subject)| MenuItem::new(form, subject));
            let (menu, write) = (Menu::new().section(subjects), write.clone());
            settings.host.update(cx, |host, cx| host.present_menu(menu, write, window, cx));
        }
    })
    .detach();
    About {
        look: button(small(t("Check for updates")), window, cx, |settings: &mut Settings, _, cx| look(settings, cx)),
        newer: button(small(t("Details")), window, cx, |_: &mut Settings, _, cx| cx.emit(Newer)),
        restart: button(small(t("Restart")), window, cx, |_: &mut Settings, _, cx| cx.emit(Restart)),
        news: button(small(show), window, cx, |_: &mut Settings, _, cx| cx.emit(News)),
        log: button(small(show), window, cx, |settings: &mut Settings, _, cx| {
            cx.reveal_path(&settings.store.read(cx).backend.log_file())
        }),
        reset: button(small(t("Reset")), window, cx, |settings: &mut Settings, window, cx| {
            settings.ask_reset(window, cx)
        }),
        write,
        privacy: button(small(show), window, cx, |_: &mut Settings, _, cx| cx.open_url(PRIVACY)),
        terms: button(small(show), window, cx, |_: &mut Settings, _, cx| cx.open_url(TERMS)),
        newest: newest(store.read(cx)),
        told: None,
        looking: None,
    }
}

fn look(settings: &mut Settings, cx: &mut Context<Settings>) {
    let looking = settings.store.update(cx, |store, cx| store.look_for_update(cx));
    let about = &mut settings.about;
    about.told = None;
    about.look.update(cx, |look, cx| look.set_busy(true, cx));
    about.looking = Some(cx.spawn(async move |settings, cx| {
        let is_newer = looking.await;
        settings
            .update(cx, |settings, cx| {
                let about = &mut settings.about;
                about.look.update(cx, |look, cx| look.set_busy(false, cx));
                about.told = match is_newer {
                    Ok(true) => None,
                    Ok(false) => Some(t("You're on the latest version").into()),
                    Err(error) => {
                        tracing::warn!("no update: {error:#}");
                        Some(Note::problem(t("Something went wrong. Try again.")))
                    }
                };
                cx.notify();
            })
            .ok();
    }));
    cx.notify();
}

/// The page of a form, which already knows what the app can tell it.
fn page(form: &str, is_tv: bool) -> String {
    let system = match (cfg!(windows), cfg!(target_os = "macos")) {
        (true, _) => "Windows",
        (_, true) => "macOS",
        _ => "Linux",
    };
    let mode = if is_tv { "TV%20mode" } else { "Desktop" };
    let device = if is_tv { "TV" } else { "Desktop%20(Windows%2C%20macOS%2C%20Linux)" };
    let known = match form {
        "1-bug.yml" => format!("&platform={system}&mode={mode}&version={VERSION}"),
        "2-playback.yml" => format!("&platform={system}&version={VERSION}"),
        "5-look-and-feel.yml" => format!("&mode={mode}"),
        _ => format!("&platform={device}"),
    };
    format!("{FORMS}{form}{known}")
}

/// Opens the form that was chosen in the menu. False when something else was.
pub fn write(chosen: &str, cx: &App) -> bool {
    let is_form = subjects().iter().any(|(form, _)| *form == chosen);
    if is_form {
        cx.open_url(&page(chosen, tv::is_on(cx)));
    }
    is_form
}

/// What can be found here, each with other words for it.
pub fn names() -> [(&'static str, &'static str); 7] {
    [
        (t("Version"), "update"),
        (t("What’s new"), "changes news update"),
        (t("Send feedback"), "report bug problem idea help support"),
        (t("Log"), "errors"),
        (t("All settings"), "reset default"),
        (t("Privacy policy"), "data"),
        (t("Terms of use"), "rules"),
    ]
}

pub fn view(settings: &Settings, window: &mut Window, cx: &mut Context<Settings>) -> Vec<Piece> {
    let about = &settings.about;
    let secondary = color(DynamicColor::SECONDARY_LABEL, window, cx);
    let words = |words: &'static str| div().text_color(secondary).child(words);
    let version = match newest(settings.store.read(cx)) {
        Some((version, stage)) => {
            let words = match stage {
                Stage::Here => say!("{} is ready, this is {}", version, VERSION),
                Stage::Coming => say!("{} is on its way, this is {}", version, VERSION),
                Stage::Offered => say!("{} is out, this is {}", version, VERSION),
            };
            let button = if stage == Stage::Here { &about.restart } else { &about.newer };
            let button = controls([("newer", reach(button, window, cx))]);
            row(t("Version"), Some(words.into()), Some(button), window, cx)
        }
        None => {
            let look = updates::are_there().then(|| ("look", glass(&about.look, window, cx).into_any_element()));
            let version = ("version", words(VERSION).into_any_element());
            row(t("Version"), about.told.clone(), Some(controls([version].into_iter().chain(look))), window, cx)
        }
    };
    let mut press = |button| Some(reach(button, window, cx).into_any_element());
    let (news, write, log) = (press(&about.news), press(&about.write), press(&about.log));
    let (reset, privacy, terms) = (press(&about.reset), press(&about.privacy), press(&about.terms));
    let app = [
        version,
        row(t("What’s new"), None, news, window, cx),
        row(t("Interface"), None, Some(words("GPUI and UiUi").into_any_element()), window, cx),
        row(t("Video"), None, Some(words("mpv").into_any_element()), window, cx),
        row(t("Log"), Some(t("What went wrong, without links and keys").into()), log, window, cx),
        row(t("All settings"), Some(t("As they were at first").into()), reset, window, cx),
    ];
    let logo =
        div().h(px(150.0)).flex().items_center().justify_center().child(WORDMARK.element(56.0, DynamicColor::LABEL));
    let app = section("", app, None, window, cx).with(|view| div().w_full().flex().flex_col().child(logo).child(view));
    let project = [
        row(t("Send feedback"), None, write, window, cx),
        row(t("Privacy policy"), None, privacy, window, cx),
        row(t("Terms of use"), None, terms, window, cx),
    ];
    let mail = say!("No GitHub account? Write to {email}."; email = MAIL);
    let project = section("", project, Some(mail.into()), window, cx).key("project");
    let credits = credits().map(|(name, about)| {
        let logo = (name == "TMDB").then(|| logos::tmdb(12.0).into_any_element());
        row(name, Some(about.into()), logo, window, cx)
    });
    let credits = section(t("Credits"), credits, Some(NOTICE.into()), window, cx);
    let database = dev_database::view(settings, window, cx);
    [app, project].into_iter().chain(database).chain([credits]).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_form_is_told_is_one_of_its_choices() {
        let forms = [
            include_str!("../../../../.github/ISSUE_TEMPLATE/1-bug.yml"),
            include_str!("../../../../.github/ISSUE_TEMPLATE/2-playback.yml"),
            include_str!("../../../../.github/ISSUE_TEMPLATE/5-look-and-feel.yml"),
            include_str!("../../../../.github/ISSUE_TEMPLATE/6-feature.yml"),
        ];
        for ((form, _), text) in subjects().iter().zip(forms) {
            for is_tv in [false, true] {
                let page = page(form, is_tv);
                let known =
                    page.strip_prefix(FORMS).and_then(|page| page.strip_prefix(form)).expect("it names its form");
                for (field, value) in known.split('&').skip(1).filter_map(|pair| pair.split_once('=')) {
                    let field = text.split("  - type: ").find(|part| part.contains(&format!("id: {field}")));
                    let field = field.unwrap_or_else(|| panic!("{form} does not ask for that"));
                    let value = value.replace("%20", " ").replace("%2C", ",");
                    let is_choice = field.lines().any(|line| line.trim() == format!("- {value}"));
                    assert!(is_choice || value == VERSION, "{form} does not know {value}");
                }
            }
        }
    }
}
