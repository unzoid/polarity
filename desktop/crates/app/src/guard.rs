//! The part of the account settings that keeps others out: authenticators for a second step, and passkeys.

use crate::design::button;
use crate::form::{Piece, row, section};
use crate::home::{Act, Home, Of, buttons, note, wait};
use crate::settings::Settings;
use crate::trust::{Told, Trust, Why};
use gpui::{Context, Entity, SharedString, Task, Window, prelude::*};
use polarity_backend::household::Refused;
use polarity_backend::say;
use polarity_backend::security::{Factor, Passkey, has_passkeys};
use polarity_backend::words::t;
use uiui::{Dialog, DialogAction, GlassButton, GlassButtonSize};

type Kept = (Vec<Factor>, Vec<Passkey>);

/// What a dialog tells when a passkey is to go.
pub const DROP: &str = "drop passkey";

pub struct Guard {
    /// Of whom the account server was asked last, and what it said.
    asked: Option<String>,
    kept: Option<Result<Kept, SharedString>>,
    asking: Option<Task<()>>,
    again: Entity<GlassButton>,
    add: Entity<GlassButton>,
    add_passkey: Entity<GlassButton>,
    /// One for each authenticator and passkey.
    drops: Vec<(String, Entity<GlassButton>)>,
    /// The passkey somebody was asked about.
    leaves: Option<String>,
    /// The account changed while a card is over the page, which is seen once that is gone.
    is_stale: bool,
    /// Last button state pushed to `add` / `add_passkey` to skip redundant notifies.
    shown_buttons: Option<(bool, bool)>,
}

impl Guard {
    pub fn new(window: &mut Window, cx: &mut Context<Settings>) -> Self {
        let small = |title: &'static str| {
            move |cx: &mut Context<GlassButton>| GlassButton::title(title, cx).size(GlassButtonSize::Small)
        };
        let again: Act = |settings, cx| {
            settings.home.guard.asked = None;
            cx.notify();
        };
        Self {
            asked: None,
            kept: None,
            asking: None,
            again: button(small(t("Try Again")), window, cx, move |settings: &mut Settings, _, cx| again(settings, cx)),
            add: button(small(t("Set Up")), window, cx, |settings: &mut Settings, window, cx| {
                open(settings, Why::Add, window, cx)
            }),
            add_passkey: button(small(t("Add")), window, cx, |settings: &mut Settings, window, cx| {
                open(settings, Why::Passkey, window, cx)
            }),
            drops: Vec::new(),
            leaves: None,
            is_stale: false,
            shown_buttons: None,
        }
    }
}

/// Shows the card for `why`, which comes out of the button for it.
fn open(settings: &mut Settings, why: Why, window: &mut Window, cx: &mut Context<Settings>) {
    let guard = &settings.home.guard;
    let button = match &why {
        Why::Add => Some(&guard.add),
        Why::Passkey => Some(&guard.add_passkey),
        Why::Drop(id) => guard.drops.iter().find(|(known, _)| known == id).map(|(_, drop)| drop),
    };
    let (button, factors) = (button.cloned(), kept(settings).0.to_vec());
    let trust = cx.new(|cx| Trust::new(why, factors, settings.store.clone(), window, cx));
    cx.subscribe(&trust, |settings, _, told: &Told, cx| match told {
        Told::Changed => settings.home.guard.is_stale = true,
        Told::Over => settings.host.clone().update(cx, |host, cx| host.dismiss(cx)),
    })
    .detach();
    let tray = Trust::tray(trust, cx);
    settings.host.clone().update(cx, |host, cx| host.present_tray(tray, button, window, cx));
}

/// Something that lay over the page is gone, and what came of it is seen.
pub fn closed(settings: &mut Settings, cx: &mut Context<Settings>) {
    if std::mem::take(&mut settings.home.guard.is_stale) {
        ask(settings, cx);
    }
}

fn kept(settings: &Settings) -> (&[Factor], &[Passkey]) {
    match &settings.home.guard.kept {
        Some(Ok((factors, passkeys))) => (factors.as_slice(), passkeys.as_slice()),
        _ => (&[], &[]),
    }
}

/// Asks the account server again. What it said last is seen until then.
fn ask(settings: &mut Settings, cx: &mut Context<Settings>) {
    let backend = settings.store.read(cx).backend.clone();
    let asking = backend.spawn({
        let backend = backend.clone();
        async move {
            let passkeys = async { if has_passkeys() { backend.clone().passkeys().await } else { Ok(Vec::new()) } };
            // A server that knows no passkeys still has the other step.
            let (factors, passkeys) = tokio::join!(backend.clone().factors(), passkeys);
            factors.map(|factors| (factors, passkeys.unwrap_or_default()))
        }
    });
    settings.home.guard.asking = Some(cx.spawn(async move |settings, cx| {
        let Ok(answer) = asking.await else { return };
        settings
            .update(cx, |settings, cx| {
                settings.home.guard.asking = None;
                settings.home.guard.kept = Some(answer.map_err(|refused| refused.words().into()));
                cx.notify();
            })
            .ok();
    }));
}

/// Asks whether a passkey is to go.
fn ask_about(settings: &mut Settings, id: String, window: &mut Window, cx: &mut Context<Settings>) {
    let name = kept(settings).1.iter().find(|key| key.id == id).map(|key| key.name.clone()).unwrap_or_default();
    let dialog = Dialog {
        title: say!("Remove {name}?"; name = name).into(),
        message: t("Nobody can sign in with it after that.").into(),
        actions: vec![
            DialogAction::new("keep", t("Cancel")).cancels(),
            DialogAction::new(DROP, t("Remove")).destructive(),
        ],
        ..Dialog::default()
    };
    settings.home.guard.leaves = Some(id);
    settings.ask(dialog, window, cx);
}

pub fn drop_passkey(settings: &mut Settings, cx: &mut Context<Settings>) {
    let Some(id) = settings.home.guard.leaves.take() else { return };
    let button = settings.home.guard.drops.iter().find(|(known, _)| *known == id).map(|(_, drop)| drop.clone());
    let dropping = settings.store.read(cx).backend.clone().drop_passkey(id);
    wait(
        settings,
        Of::Passkeys,
        button,
        async move { dropping.await.map_err(Refused::words) },
        |settings, (), cx| {
            ask(settings, cx);
            None
        },
        cx,
    );
}

/// Asks for what the account has when the page is there, and has a button for each of it.
pub fn prepare(settings: &mut Settings, window: &mut Window, cx: &mut Context<Settings>) {
    let new_email = if settings.is_at_account() {
        let email = settings
            .store
            .read(cx)
            .household
            .as_ref()
            .filter(|household| household.may_manage())
            .and_then(|household| household.email.as_deref());
        (email != settings.home.guard.asked.as_deref()).then(|| email.map(str::to_owned))
    } else {
        None
    };
    if let Some(email) = new_email {
        let guard = &mut settings.home.guard;
        (guard.kept, guard.asking, guard.leaves, guard.is_stale, guard.shown_buttons) = (None, None, None, false, None);
        guard.asked = email.clone();
        if email.is_some() {
            ask(settings, cx);
        }
    }
    let needs_rebuild = {
        let (factors, passkeys) = kept(settings);
        let all = factors.iter().map(|factor| factor.id.as_str()).chain(passkeys.iter().map(|key| key.id.as_str()));
        !all.eq(settings.home.guard.drops.iter().map(|(id, _)| id.as_str()))
    };
    if needs_rebuild {
        let ids: Vec<(String, bool)> = {
            let (factors, passkeys) = kept(settings);
            factors
                .iter()
                .map(|factor| (factor.id.clone(), true))
                .chain(passkeys.iter().map(|key| (key.id.clone(), false)))
                .collect()
        };
        let before = std::mem::take(&mut settings.home.guard.drops);
        let drops = ids.into_iter().map(|(id, is_factor)| {
            if let Some(known) = before.iter().find(|(known, _)| known == &id) {
                return known.clone();
            }
            let own = id.clone();
            let drop = button(
                |cx| GlassButton::title(t("Remove"), cx).size(GlassButtonSize::Small),
                window,
                cx,
                move |settings: &mut Settings, window, cx| {
                    if is_factor {
                        open(settings, Why::Drop(own.clone()), window, cx)
                    } else {
                        ask_about(settings, own.clone(), window, cx)
                    }
                },
            );
            (id, drop)
        });
        settings.home.guard.drops = drops.collect();
    }
    let (factors_empty, is_known) = (kept(settings).0.is_empty(), matches!(settings.home.guard.kept, Some(Ok(_))));
    let state = (factors_empty, is_known);
    if settings.home.guard.shown_buttons != Some(state) {
        let previous = settings.home.guard.shown_buttons.replace(state);
        let guard = &settings.home.guard;
        let (add, add_passkey) = (guard.add.clone(), guard.add_passkey.clone());
        if previous.map(|(was_empty, _)| was_empty) != Some(factors_empty) {
            let title = if factors_empty { t("Set Up") } else { t("Add") };
            add.update(cx, |add, cx| add.set_title(title, cx));
        }
        if previous.map(|(_, was_known)| was_known) != Some(is_known) {
            for button in [add, add_passkey] {
                button.update(cx, |button, cx| button.set_enabled(is_known, cx));
            }
        }
    }
}

pub fn view(home: &Home, window: &mut Window, cx: &mut Context<Settings>) -> Vec<Piece> {
    let guard = &home.guard;
    let drop_of = |id: &str| guard.drops.iter().find(|(known, _)| known == id).map(|(_, drop)| drop);
    let title = t("Two-step sign-in");
    let nothing = (Vec::new(), Vec::new());
    let (factors, passkeys) = match &guard.kept {
        // Most have none, so this is what is seen until the server has said it.
        None => &nothing,
        Some(Err(words)) => {
            return vec![section(
                title,
                [row(words.clone(), None, buttons(&[&guard.again], window, cx), window, cx).key("add")],
                None,
                window,
                cx,
            )];
        }
        Some(Ok(kept)) => kept,
    };
    let mut rows = Vec::new();
    for factor in factors {
        let drop = drop_of(&factor.id).and_then(|drop| buttons(&[drop], window, cx));
        rows.push(row(factor.name.clone(), None, drop, window, cx).key(factor.id.clone()));
    }
    let label = if factors.is_empty() { t("Authenticator app") } else { t("Another authenticator") };
    rows.push(row(label, None, buttons(&[&guard.add], window, cx), window, cx).key("add"));
    let about = t(
        "Whoever signs in with a code from an email then also needs a code from an app on your phone. A device you let in yourself does not.",
    );
    let mut all = vec![section(title, rows, Some(about.into()), window, cx)];
    if has_passkeys() {
        let mut rows = Vec::new();
        for key in passkeys {
            let made =
                key.made.as_ref().map(|day| say!("Made {day}"; day = polarity_backend::words::within(day)).into());
            let drop = drop_of(&key.id).and_then(|drop| buttons(&[drop], window, cx));
            rows.push(row(key.name.clone(), made, drop, window, cx).key(key.id.clone()));
        }
        let label = if passkeys.is_empty() { t("Add a passkey") } else { t("Another passkey") };
        rows.push(row(label, None, buttons(&[&guard.add_passkey], window, cx), window, cx).key("add"));
        let about = t(
            "Sign in with your face, finger or the PIN of this computer in place of a code. Your browser opens to make one.",
        );
        all.push(section(t("Passkeys"), rows, note(home, Of::Passkeys, about), window, cx));
    }
    all
}
