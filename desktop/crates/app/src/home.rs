//! The part of the settings about the Polarity account: signing in, who watches with it, and other devices.

use crate::avatar::avatar;
use crate::design::{button, glass};
use crate::form::{Note, Piece, controls, row, section};
use crate::guard::{self, Guard};
use crate::settings::{Settings, field};
use crate::store::Store;
use gpui::{AnyElement, App, Context, Entity, EventEmitter, Focusable as _, Task, Window, div, prelude::*, px};
use polarity_backend::household::{Household, Seal, Viewer};
use polarity_backend::say;
use polarity_backend::words::{self, t};
use std::time::{SystemTime, UNIX_EPOCH};
use uiui::{Dialog, DialogAction, DialogContent, GlassButton, GlassButtonSize, TextField, TextFieldEvent};

/// What a dialog tells when the account is to leave this computer.
pub const LEAVE: &str = "leave account";
/// The same when it is to be deleted.
pub const DELETE: &str = "delete account";

/// What the user wants to do about somebody who watches.
pub enum About {
    SignIn,
    New,
    Known(Viewer),
}

impl EventEmitter<About> for Settings {}

/// Which row something is said below.
#[derive(Clone, Copy, PartialEq)]
pub enum Of {
    Household,
    Device,
    Passkeys,
    Seal,
    Delete,
}

pub struct Home {
    sign_in: Entity<GlassButton>,
    sync: Entity<GlassButton>,
    leave: Entity<GlassButton>,
    take: Entity<GlassButton>,
    not_now: Entity<GlassButton>,
    add: Entity<GlassButton>,
    /// One for each of those who watch.
    edit: Vec<(String, Entity<GlassButton>)>,
    device: Entity<TextField>,
    look: Entity<GlassButton>,
    allow: Entity<GlassButton>,
    refuse: Entity<GlassButton>,
    /// The code of a device that waits, and what it is.
    waiting: Option<(String, String)>,
    words: Entity<TextField>,
    seal: Entity<GlassButton>,
    unseal: Entity<GlassButton>,
    delete: Entity<GlassButton>,
    /// Where somebody types that they mean it.
    sure: Entity<TextField>,
    told: Option<(Of, Note)>,
    last_ready: [Option<bool>; 2],
    last_shut: Option<bool>,
    pub work: Option<Task<()>>,
    /// The button that was pressed for that.
    by: Option<Entity<GlassButton>>,
    pub guard: Guard,
}

pub type Act = fn(&mut Settings, &mut Context<Settings>);

impl Home {
    pub fn new(window: &mut Window, cx: &mut Context<Settings>) -> Self {
        let mut small = |title: &'static str, act: Act| {
            button(
                |cx| GlassButton::title(title, cx).size(GlassButtonSize::Small),
                window,
                cx,
                move |settings: &mut Settings, _, cx| act(settings, cx),
            )
        };
        let sign_in = small(t("Sign In…"), |_, cx| cx.emit(About::SignIn));
        let sync = small(t("Sync Now"), sync);
        let leave = button(
            |cx| GlassButton::title(t("Sign Out"), cx).size(GlassButtonSize::Small),
            window,
            cx,
            |settings: &mut Settings, window, cx| {
                let dialog = Dialog {
                    title: t("Sign out on this computer?").into(),
                    message: t("What the account keeps goes from this computer. Ratings stay for when you are back.")
                        .into(),
                    actions: vec![
                        DialogAction::new("stay", t("Cancel")).cancels(),
                        DialogAction::new(LEAVE, t("Sign Out")).destructive(),
                    ],
                    ..Dialog::default()
                };
                settings.ask(dialog, window, cx);
            },
        );
        let sure = cx.new(|cx| TextField::new(t("delete|word"), cx));
        cx.subscribe_in(&sure, window, |settings, sure, event: &TextFieldEvent, window, cx| {
            if *event == TextFieldEvent::Changed {
                let dialog = farewell(sure, cx);
                settings.host.clone().update(cx, |host, cx| host.turn_dialog(dialog, window, cx));
            }
        })
        .detach();
        let delete = button(
            |cx| GlassButton::title(t("Delete…"), cx).size(GlassButtonSize::Small),
            window,
            cx,
            |settings: &mut Settings, window, cx| {
                let sure = settings.home.sure.clone();
                sure.update(cx, |sure, cx| sure.set_text("", cx));
                settings.ask(farewell(&sure, cx), window, cx);
            },
        );
        let mut small = |title: &'static str, act: Act| {
            button(
                |cx| GlassButton::title(title, cx).size(GlassButtonSize::Small),
                window,
                cx,
                move |settings: &mut Settings, _, cx| act(settings, cx),
            )
        };
        let [take, not_now] = [
            small(t("Add"), take),
            small(t("Not Now"), |settings, cx| {
                settings.store.read(cx).backend.leave_own_things();
                cx.notify();
            }),
        ];
        let add = small(t("Add Profile"), |_, cx| cx.emit(About::New));
        let [look, allow, refuse] = [
            small(t("Look Up"), look),
            small(t("Let It In"), |settings, cx| answer(settings, true, cx)),
            small(t("Refuse"), |settings, cx| answer(settings, false, cx)),
        ];
        let [seal, unseal] = [
            small(t("Set"), seal),
            small(t("Remove"), |settings, cx| {
                let work = settings.store.read(cx).backend.clone().unseal();
                wait(
                    settings,
                    Of::Seal,
                    Some(settings.home.unseal.clone()),
                    work,
                    |_, (), _| Some(t("Every device can read them again.").into()),
                    cx,
                );
            }),
        ];
        let mut write = |placeholder: &'static str, act: Act| {
            let field = cx.new(|cx| TextField::new(placeholder, cx));
            cx.subscribe(&field, move |settings, _, event: &TextFieldEvent, cx| match event {
                TextFieldEvent::Submitted => act(settings, cx),
                TextFieldEvent::Cancelled => cx.emit(crate::settings::Close),
                TextFieldEvent::Changed => cx.notify(),
            })
            .detach();
            field
        };
        let device = write(t("8 letters and digits"), self::look);
        let words = write(t("Passphrase"), self::seal);
        Self {
            sign_in,
            sync,
            leave,
            take,
            not_now,
            add,
            guard: Guard::new(window, cx),
            edit: Vec::new(),
            device,
            look,
            allow,
            refuse,
            waiting: None,
            words,
            seal,
            unseal,
            delete,
            sure,
            told: None,
            last_ready: [None; 2],
            last_shut: None,
            work: None,
            by: None,
        }
    }
}

impl Home {
    fn told(&self, of: Of) -> Option<Note> {
        self.told.as_ref().filter(|(at, _)| *at == of).map(|(_, words)| words.clone())
    }

    /// What takes a while shows so on the button it began with.
    fn rest(&mut self, cx: &mut Context<Settings>) {
        self.work = None;
        if let Some(by) = self.by.take() {
            by.update(cx, |by, cx| by.set_busy(false, cx));
        }
    }
}

/// Does `work`, for which the button `by` was pressed, and has `then` say what came of it. It goes on when the page is
/// left or made anew, as half of a sign-out would keep things of the account here.
pub fn wait<T: Send + 'static>(
    settings: &mut Settings,
    of: Of,
    by: Option<Entity<GlassButton>>,
    work: impl Future<Output = Result<T, String>> + Send + 'static,
    then: impl FnOnce(&mut Settings, T, &mut Context<Settings>) -> Option<Note> + 'static,
    cx: &mut Context<Settings>,
) {
    if settings.home.work.is_some() {
        return;
    }
    let work = settings.store.read(cx).backend.spawn(work);
    if let Some(by) = &by {
        by.update(cx, |by, cx| by.set_busy(true, cx));
    }
    settings.home.by = by;
    settings.home.work = Some(cx.spawn(async move |settings, cx| {
        let Ok(answer) = work.await else { return };
        settings
            .update(cx, move |settings, cx| {
                settings.home.rest(cx);
                let told = match answer {
                    Ok(answer) => then(settings, answer, cx),
                    Err(words) => Some(Note::problem(words)),
                };
                settings.home.told = told.map(|words| (of, words));
                cx.notify();
            })
            .ok();
    }));
    cx.notify();
}

pub fn text(field: &Entity<TextField>, cx: &App) -> String {
    field.read(cx).text().trim().to_owned()
}

fn sync(settings: &mut Settings, cx: &mut Context<Settings>) {
    let work = settings.store.read(cx).backend.clone().sync_account();
    wait(
        settings,
        Of::Household,
        Some(settings.home.sync.clone()),
        async move { Ok(work.await) },
        |settings, _, cx| {
            settings.store.update(cx, |store, cx| store.refresh_own(cx));
            None
        },
        cx,
    );
}

pub fn leave(settings: &mut Settings, cx: &mut Context<Settings>) {
    let work = settings.store.read(cx).backend.clone().leave_household();
    wait(settings, Of::Household, Some(settings.home.leave.clone()), work, |_, (), _| None, cx);
}

/// Asks for a word before the account goes, as nothing brings it back.
fn farewell(sure: &Entity<TextField>, cx: &App) -> Dialog {
    let (word, typed) = (t("delete|word"), text(sure, cx).to_lowercase());
    let delete = DialogAction::new(DELETE, t("Delete Account")).destructive();
    Dialog {
        title: t("Delete your account?").into(),
        message: say!("This can't be undone. Type {word} to confirm."; word = word).into(),
        actions: vec![
            DialogAction::new("keep", t("Cancel")).cancels(),
            if typed == word.to_lowercase() || typed == "delete" { delete } else { delete.disabled() },
        ],
        content: Some(DialogContent::new(sure.clone(), px(36.0)).focus(sure.focus_handle(cx))),
        ..Dialog::default()
    }
}

pub fn delete(settings: &mut Settings, cx: &mut Context<Settings>) {
    let work = settings.store.read(cx).backend.clone().delete_household();
    wait(settings, Of::Delete, Some(settings.home.delete.clone()), work, |_, (), _| None, cx);
}

fn take(settings: &mut Settings, cx: &mut Context<Settings>) {
    let work = settings.store.read(cx).backend.clone().take_along();
    wait(
        settings,
        Of::Household,
        Some(settings.home.take.clone()),
        work,
        |_, (), _| Some(t("It is all in this profile now.").into()),
        cx,
    );
}

/// The same for a code that came with a link.
pub fn look_at(settings: &mut Settings, code: &str, cx: &mut Context<Settings>) {
    settings.home.device.update(cx, |device, cx| device.set_text(code, cx));
    look(settings, cx);
}

fn look(settings: &mut Settings, cx: &mut Context<Settings>) {
    let code = text(&settings.home.device, cx);
    let looking = settings.store.read(cx).backend.clone().look_at_device(code.clone());
    wait(
        settings,
        Of::Device,
        Some(settings.home.look.clone()),
        async move { looking.await.map(|device| (code, device)) },
        |settings, waiting, _| {
            settings.home.waiting = Some(waiting);
            None
        },
        cx,
    );
}

fn answer(settings: &mut Settings, is_welcome: bool, cx: &mut Context<Settings>) {
    let Some((code, _)) = settings.home.waiting.clone() else { return };
    let by = if is_welcome { &settings.home.allow } else { &settings.home.refuse }.clone();
    let answering = settings.store.read(cx).backend.clone().answer_device(code, is_welcome);
    wait(
        settings,
        Of::Device,
        Some(by),
        async move { Ok(answering.await.map(|()| is_welcome)) },
        |settings, answer, cx| {
            settings.home.waiting = None;
            let is_welcome = match answer {
                Ok(is_welcome) => is_welcome,
                Err(words) => return Some(Note::problem(words)),
            };
            settings.home.device.update(cx, |device, cx| device.set_text("", cx));
            if is_welcome {
                settings.home.look.update(cx, |look, cx| look.tell(t("Done"), cx));
            }
            Some(if is_welcome { t("It signs in within a few seconds.") } else { t("It stays out.") }.into())
        },
        cx,
    );
}

fn seal(settings: &mut Settings, cx: &mut Context<Settings>) {
    let words = text(&settings.home.words, cx);
    if words.is_empty() {
        return;
    }
    let store = settings.store.read(cx);
    let is_shut = store.household.as_ref().is_some_and(|household| household.seal == Seal::Shut);
    let backend = store.backend.clone();
    let work = async move { if is_shut { backend.open_seal(words).await } else { backend.seal(words).await } };
    wait(
        settings,
        Of::Seal,
        Some(settings.home.seal.clone()),
        work,
        |settings, (), cx| {
            settings.home.words.update(cx, |words, cx| words.set_text("", cx));
            None
        },
        cx,
    );
}

fn since(at: u64) -> String {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_millis() as u64);
    match now.saturating_sub(at) / 60_000 {
        0 => t("Synced just now").into(),
        1 => t("Synced a minute ago").into(),
        minutes @ 2..60 => say!("Synced {minutes} minutes ago"; minutes = minutes),
        _ => polarity_backend::library::day_of(at)
            .map_or(t("Synced").into(), |day| say!("Last sync {day}"; day = words::within(&day))),
    }
}

/// Buttons that belong to what is in the settings now.
pub fn prepare(settings: &mut Settings, window: &mut Window, cx: &mut Context<Settings>) {
    let rebuild = {
        let store = settings.store.read(cx);
        let viewers = store.household.as_ref().map(|household| household.viewers.as_slice()).unwrap_or(&[]);
        let is_same = viewers.len() == settings.home.edit.len()
            && viewers.iter().zip(&settings.home.edit).all(|(viewer, (id, _))| viewer.id == *id);
        (!is_same).then(|| viewers.iter().map(|viewer| viewer.id.clone()).collect::<Vec<_>>())
    };
    if let Some(ids) = rebuild {
        let edit = ids.into_iter().map(|id| {
            let own = id.clone();
            let edit = button(
                |cx| GlassButton::title(t("Edit"), cx).size(GlassButtonSize::Small),
                window,
                cx,
                move |settings: &mut Settings, _, cx| {
                    let viewer = settings
                        .store
                        .read(cx)
                        .household
                        .as_ref()
                        .and_then(|household| household.viewers.iter().find(|known| known.id == own).cloned());
                    if let Some(viewer) = viewer {
                        cx.emit(About::Known(viewer));
                    }
                },
            );
            (id, edit)
        });
        settings.home.edit = edit.collect();
    }
    let ready = [
        (settings.home.device.read(cx).text().trim().len() >= 8, settings.home.look.clone()),
        (!settings.home.words.read(cx).text().trim().is_empty(), settings.home.seal.clone()),
    ];
    for (index, (is_ready, button)) in ready.into_iter().enumerate() {
        if settings.home.last_ready[index] != Some(is_ready) {
            settings.home.last_ready[index] = Some(is_ready);
            button.update(cx, |button, cx| button.set_enabled(is_ready, cx));
        }
    }
    let is_shut = settings.store.read(cx).household.as_ref().is_some_and(|household| household.seal == Seal::Shut);
    if settings.home.last_shut != Some(is_shut) {
        settings.home.last_shut = Some(is_shut);
        settings.home.seal.update(cx, |seal, cx| seal.set_title(if is_shut { t("Open") } else { t("Set") }, cx));
    }
    guard::prepare(settings, window, cx);
}

pub fn note(home: &Home, of: Of, otherwise: &'static str) -> Option<Note> {
    Some(home.told(of).unwrap_or_else(|| otherwise.into()))
}

pub fn buttons(all: &[&Entity<GlassButton>], window: &mut Window, cx: &mut Context<Settings>) -> Option<AnyElement> {
    let all: Vec<_> = all.iter().map(|button| (("button", button.entity_id()), glass(button, window, cx))).collect();
    Some(controls(all))
}

/// What there is to find in this part.
// In every language.
pub const NAMED: [(&str, &str); 5] = [
    ("Email", "sign in account sync devices"),
    ("Profiles", "who watches pin add age limit"),
    ("Two-step sign-in", "security authenticator code passkey"),
    ("Another device", "code tv phone sign in"),
    ("Delete account", "remove erase"),
];

pub fn view(home: &Home, store: &Entity<Store>, window: &mut Window, cx: &mut Context<Settings>) -> Vec<Piece> {
    let Some(household) = store.read(cx).household.clone() else { return Vec::new() };
    if household.email.is_some() {
        signed_in(home, &household, store, window, cx)
    } else {
        signed_out(home, window, cx)
    }
}

fn signed_out(home: &Home, window: &mut Window, cx: &mut Context<Settings>) -> Vec<Piece> {
    let about = t(
        "Your list, progress, playlists, settings and add-ons are the same on every device then. Ratings and downloads stay on this computer. There is no password, and a new address gets a new account.",
    );
    let enter = row(t("Sign in or create an account"), None, buttons(&[&home.sign_in], window, cx), window, cx);
    vec![section("", [enter], Some(about.into()), window, cx)]
}

fn signed_in(
    home: &Home,
    household: &Household,
    store: &Entity<Store>,
    window: &mut Window,
    cx: &mut Context<Settings>,
) -> Vec<Piece> {
    let email = household.email.clone().unwrap_or_default();
    let stands = match (household.is_syncing, &household.problem, household.synced) {
        (true, ..) => t("Syncing…").into(),
        (_, Some(problem), _) => problem.clone(),
        (_, _, Some(at)) => since(at),
        _ => t("Not synced yet").into(),
    };
    let may_manage = household.may_manage();
    let own: &[_] = if may_manage { &[&home.sync, &home.leave] } else { &[&home.sync] };
    let mut rows = vec![row(email, Some(stands.into()), buttons(own, window, cx), window, cx)];
    if store.read(cx).backend.has_own_things() {
        let about = Some(t("Your list, progress, add-ons and keys from before you signed in").into());
        rows.push(row(
            t("Add what was here before"),
            about,
            buttons(&[&home.take, &home.not_now], window, cx),
            window,
            cx,
        ));
    }
    let mut all = vec![section(
        "",
        rows,
        note(
            home,
            Of::Household,
            t("It syncs by itself while Polarity is open. Ratings and downloads stay on this computer."),
        ),
        window,
        cx,
    )];
    if !may_manage {
        return all;
    }

    let is_only = household.viewers.len() == 1;
    let mut rows = Vec::new();
    for (viewer, (_, edit)) in household.viewers.iter().zip(&home.edit) {
        let is_now = Some(&viewer.id) == household.now.as_ref();
        // Whoever has a PIN is only changed by who knows it, but a child does not decide about its limit.
        let is_open = is_now || !viewer.has_pin || viewer.limit.is_some();
        let limit = viewer.limit.map(|limit| say!("Up to age {age}"; age = limit.age));
        let about = match (is_now && !is_only, viewer.has_pin) {
            (_, true) if !is_open => Some(t("Has a PIN. Switch to it to change it")),
            (true, true) => Some(t("Watching now · Has a PIN")),
            (true, false) => Some(t("Watching now")),
            (_, true) => Some(t("Has a PIN")),
            _ => None,
        };
        let about = about.map(str::to_owned).into_iter().chain(limit).reduce(|first, last| format!("{first} · {last}"));
        let control = if is_open { buttons(&[edit], window, cx) } else { None };
        let words = row(viewer.name.clone(), about.map(Into::into), control, window, cx).key(viewer.id.clone());
        rows.push(words.with(|words| {
            div()
                .pl(px(16.0))
                .flex()
                .items_center()
                .child(avatar(viewer.avatar, 36.0))
                .child(words.flex_1().min_w_0().pl(px(12.0)))
        }));
    }
    rows.push(row(t("Someone else watches here too"), None, buttons(&[&home.add], window, cx), window, cx));
    all.push(section(
        t("Profiles"),
        rows,
        Some(t("Each has a list, progress, settings and add-ons of their own.").into()),
        window,
        cx,
    ));

    all.extend(guard::view(home, window, cx));

    let device = match &home.waiting {
        Some((_, device)) => row(
            say!("{device} wants to sign in"; device = device),
            Some(t("Only let it in if it is yours").into()),
            buttons(&[&home.allow, &home.refuse], window, cx),
            window,
            cx,
        ),
        None => Piece::new("code", field(&home.device, &home.look, window, cx)),
    };
    all.push(section(
        t("Another device"),
        [device],
        note(home, Of::Device, t("Choose to sign in with another device there, and type the code it shows here.")),
        window,
        cx,
    ));

    let (rows, about) = match household.seal {
        Seal::Sealed => (
            row(t("Sealed with your passphrase"), None, buttons(&[&home.unseal], window, cx), window, cx),
            t("Other devices ask for the passphrase before they get your keys and add-ons."),
        ),
        Seal::Open => (
            Piece::new("words", field(&home.words, &home.seal, window, cx)),
            t(
                "Your keys and add-ons are kept with the account. With a passphrase nobody can read them there without it. If you forget it, they have to be set up again.",
            ),
        ),
        Seal::Shut => (
            Piece::new("words", field(&home.words, &home.seal, window, cx)),
            t("Your keys and add-ons are sealed. Type the passphrase you chose on another device."),
        ),
    };
    all.push(section(t("Passphrase for keys and add-ons"), [rows], note(home, Of::Seal, about), window, cx));

    let about = Some(t("Removes all profiles and synced data").into());
    let delete = row(t("Delete account"), about, buttons(&[&home.delete], window, cx), window, cx);
    all.push(section("", [delete], home.told(Of::Delete), window, cx).key("delete"));
    all
}
