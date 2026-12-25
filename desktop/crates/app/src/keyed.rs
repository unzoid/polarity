//! Services that want a key of the user's own, and whose scores are shown.

use crate::design::button;
use crate::form::{Note, Piece, controls, icon, marked_row, section, switch};
use crate::logos;
use crate::settings::{Settings, field};
use crate::steer::reach;
use crate::store::Store;
use crate::symbols;
use gpui::{Context, Entity, SharedString, Task, Window, div, prelude::*, px};
use polarity_backend::say;
use polarity_backend::scores::{Judge, Keyed};
use polarity_backend::words::t;
use uiui::{GlassButton, GlassButtonSize, Switch, Symbol, TextField, TextFieldEvent, ValueChanged};

pub struct Key {
    of: Keyed,
    is_set: bool,
    /// Whether the field for it is seen.
    is_open: bool,
    field: Entity<TextField>,
    save: Entity<GlassButton>,
    can_save: bool,
    add: Entity<GlassButton>,
    page: Entity<GlassButton>,
    remove: Entity<GlassButton>,
    told: Option<Note>,
    work: Option<Task<()>>,
}

pub struct Keys {
    all: Vec<Key>,
    judges: Vec<(Judge, Entity<Switch>)>,
}

fn mark(of: Keyed) -> Symbol {
    match of {
        Keyed::MdbList => symbols::STAR,
        Keyed::Omdb => symbols::TROPHY,
        Keyed::Seekr => symbols::FILM,
    }
}

fn about(of: Keyed) -> &'static str {
    match of {
        Keyed::MdbList => t("Scores from Rotten Tomatoes, Metacritic, Letterboxd and others"),
        Keyed::Omdb => t("Scores from Rotten Tomatoes and Metacritic, and prizes"),
        Keyed::Seekr => t("Pictures of the film as you point at the timeline"),
    }
}

pub fn list(store: &Entity<Store>, window: &mut Window, cx: &mut Context<Settings>) -> Keys {
    let values = store.read(cx).backend.core.settings();
    let small = |title: &'static str| {
        move |cx: &mut Context<GlassButton>| GlassButton::title(title, cx).size(GlassButtonSize::Small)
    };
    let all = Keyed::ALL.map(|of| {
        let field = cx.new(|cx| TextField::new(t("Your key"), cx).secret());
        cx.subscribe(&field, move |settings: &mut Settings, field, event: &TextFieldEvent, cx| match event {
            TextFieldEvent::Submitted => save(settings, of, cx),
            TextFieldEvent::Cancelled => open(settings, of, false, cx),
            TextFieldEvent::Changed => {
                let has_words = !field.read(cx).text().trim().is_empty();
                let Some(key) = get(settings, of) else { return };
                if std::mem::replace(&mut key.can_save, has_words) != has_words {
                    key.save.update(cx, |save, cx| save.set_enabled(has_words, cx));
                }
            }
        })
        .detach();
        let keep = button(small(t("Save")), window, cx, move |settings: &mut Settings, _, cx| save(settings, of, cx));
        keep.update(cx, |keep, cx| keep.set_enabled(false, cx));
        Key {
            of,
            is_set: of.is_set(&values),
            is_open: false,
            field,
            save: keep,
            can_save: false,
            add: button(small(t("Add Key")), window, cx, move |settings: &mut Settings, window, cx| {
                let is_open = get(settings, of).is_some_and(|key| key.is_open);
                open(settings, of, !is_open, cx);
                if let Some(key) = get(settings, of).filter(|key| key.is_open) {
                    let field = gpui::Focusable::focus_handle(&key.field, cx);
                    window.focus(&field, cx);
                }
            }),
            page: button(small(t("Get a Key")), window, cx, move |_: &mut Settings, _, cx| cx.open_url(of.page())),
            remove: button(small(t("Remove Key")), window, cx, move |settings: &mut Settings, _, cx| {
                keep_key(settings, of, String::new(), cx);
            }),
            told: None,
            work: None,
        }
    });
    let judges = Judge::ALL.map(|judge| {
        let on = switch(judge.is_shown(&values), judge.name(), cx);
        cx.subscribe(&on, move |settings, _, ValueChanged(on): &ValueChanged<bool>, cx| {
            if let Err(error) = settings.store.read(cx).backend.change_settings(|values| judge.show(*on, values)) {
                tracing::error!("whose scores are shown was not saved: {error:#}");
            }
        })
        .detach();
        (judge, on)
    });
    Keys { all: all.into(), judges: judges.into() }
}

fn get(settings: &mut Settings, of: Keyed) -> Option<&mut Key> {
    settings.keys.all.iter_mut().find(|key| key.of == of)
}

fn open(settings: &mut Settings, of: Keyed, is_open: bool, cx: &mut Context<Settings>) {
    let Some(key) = get(settings, of) else { return };
    (key.is_open, key.told) = (is_open, None);
    key.add.update(cx, |add, cx| add.set_title(if is_open { t("Cancel") } else { t("Add Key") }, cx));
    key.field.update(cx, |field, cx| field.set_text("", cx));
    cx.notify();
}

fn save(settings: &mut Settings, of: Keyed, cx: &mut Context<Settings>) {
    let Some(key) = get(settings, of).filter(|key| key.work.is_none()) else { return };
    let text = key.field.read(cx).text().trim().to_owned();
    if !text.is_empty() {
        keep_key(settings, of, text, cx);
    }
}

fn keep_key(settings: &mut Settings, of: Keyed, text: String, cx: &mut Context<Settings>) {
    let backend = settings.store.read(cx).backend.clone();
    let is_new = !text.is_empty();
    let work = backend.spawn(backend.clone().keep_key(of, text));
    let Some(key) = get(settings, of) else { return };
    let by = if is_new { key.save.clone() } else { key.remove.clone() };
    by.update(cx, |by, cx| by.set_busy(true, cx));
    key.told = None;
    key.work = Some(cx.spawn(async move |settings, cx| {
        let answer = work.await;
        settings
            .update(cx, |settings, cx| {
                by.update(cx, |by, cx| by.set_busy(false, cx));
                let is_kept = matches!(answer, Ok(Ok(true)));
                if is_kept {
                    open(settings, of, false, cx);
                }
                let Some(key) = get(settings, of) else { return };
                key.work = None;
                match answer {
                    Ok(Ok(true)) => key.is_set = is_new,
                    Ok(Ok(false)) => key.told = Some(Note::problem(say!("{} did not answer to this key.", of.name()))),
                    Ok(Err(error)) => {
                        tracing::info!("a key could not be tried: {error:#}");
                        key.told = Some(Note::problem(t("No connection. The key was not saved.")));
                    }
                    Err(_) => {}
                }
                cx.notify();
            })
            .ok();
    }));
    cx.notify();
}

/// The names of all that is here, for the search.
pub fn names() -> impl Iterator<Item = (SharedString, &'static str)> {
    let keys = Keyed::ALL
        .map(|of| (SharedString::from(of.name()), "key api scores ratings critics thumbnails timeline previews"));
    keys.into_iter().chain([(t("Shown scores").into(), "ratings critics rotten tomatoes metacritic imdb letterboxd")])
}

pub fn view(settings: &Settings, window: &mut Window, cx: &mut Context<Settings>) -> Vec<Piece> {
    let mut rows = Vec::new();
    for key in &settings.keys.all {
        let name = key.of.name();
        let told = key.told.clone().unwrap_or_else(|| about(key.of).into());
        let page = (!key.is_set && key.is_open).then(|| ("page", reach(&key.page, window, cx)));
        let last =
            if key.is_set { ("remove", reach(&key.remove, window, cx)) } else { ("add", reach(&key.add, window, cx)) };
        let all = controls(page.into_iter().chain([last]));
        rows.push(marked_row(icon(mark(key.of)), name, Some(told), Some(all), window, cx));
        if key.is_open {
            rows.push(Piece::new(format!("key of {name}"), field(&key.field, &key.save, window, cx)));
        }
    }
    let mut all = vec![section(t("With your own key"), rows, None, window, cx)];
    let values = settings.store.read(cx).backend.core.settings();
    let judges: Vec<_> = settings.keys.judges.iter().filter(|(judge, _)| judge.is_known(&values)).cloned().collect();
    if !judges.is_empty() {
        let rows: Vec<_> = judges
            .into_iter()
            .map(|(judge, on)| {
                let control = reach(&on, window, cx).into_any_element();
                // As wide as the icons of the rows above.
                let mark = div().w(px(24.0)).flex_none().flex().justify_center().child(logos::mark(judge, None, 20.0));
                marked_row(mark, judge.name(), None, Some(control), window, cx)
            })
            .collect();
        all.push(section(t("Shown scores"), rows, Some(t("On the pages of films and shows.").into()), window, cx));
    }
    all
}
