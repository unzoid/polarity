//! Which accounts a build of the dev channel uses. Only those who work on the app see this, so it is in English.

use crate::design::button;
use crate::form::{Note, Piece, controls, row, section};
use crate::settings::Settings;
use crate::steer::reach;
use gpui::{Context, Entity, Task, Window};
use polarity_backend::channel::IS_DEV;
use uiui::{GlassButton, GlassButtonSize};

pub struct Database {
    paste: Entity<GlassButton>,
    leave: Entity<GlassButton>,
    told: Option<Note>,
    work: Option<Task<()>>,
}

/// `None` in all other builds.
pub fn list(window: &mut Window, cx: &mut Context<Settings>) -> Option<Database> {
    let small = |title: &'static str| {
        move |cx: &mut Context<GlassButton>| GlassButton::title(title, cx).size(GlassButtonSize::Small)
    };
    IS_DEV.then(|| Database {
        paste: button(small("Paste Code"), window, cx, |settings: &mut Settings, window, cx| {
            let code = cx.read_from_clipboard().and_then(|item| item.text()).unwrap_or_default();
            connect(settings, Some(code), window, cx);
        }),
        leave: button(small("Remove"), window, cx, |settings: &mut Settings, window, cx| {
            connect(settings, None, window, cx)
        }),
        told: None,
        work: None,
    })
}

fn connect(settings: &mut Settings, code: Option<String>, window: &mut Window, cx: &mut Context<Settings>) {
    let backend = settings.store.read(cx).backend.clone();
    let connecting = backend.spawn(backend.clone().connect_dev_database(code));
    let work = cx.spawn_in(window, async move |settings, cx| {
        let Ok(connected) = connecting.await else { return };
        settings
            .update_in(cx, |settings, window, cx| {
                let Some(database) = &mut settings.database else { return };
                (database.work, database.told) = (None, connected.as_ref().err().map(Note::problem));
                if connected.is_ok() {
                    settings.ask_restart("The other database is there after a restart.", window, cx);
                }
                cx.notify();
            })
            .ok();
    });
    if let Some(database) = &mut settings.database {
        database.work = Some(work);
    }
}

pub fn view(settings: &Settings, window: &mut Window, cx: &mut Context<Settings>) -> Option<Piece> {
    let Database { paste, leave, told, work } = settings.database.as_ref()?;
    let host = settings.store.read(cx).backend.dev_database_host();
    let is_connected = host.is_some();
    let about = host.map_or_else(|| "Not connected".into(), Note::from);
    let buttons = [("leave", leave)].into_iter().filter(|_| is_connected).chain([("paste", paste)]);
    let buttons: Vec<_> = buttons.map(|(key, button)| (key, reach(button, window, cx))).collect();
    let about = if work.is_some() { None } else { Some(told.clone().unwrap_or(about)) };
    let row = row("Accounts", about, Some(controls(buttons)), window, cx);
    let note = "Dev builds have no database built in. Copy a connection code, then press Paste Code. It is kept with the secrets of this computer.";
    Some(section("Database", [row], Some(note.into()), window, cx))
}
