//! Signing in to where the user keeps what they watched, and bringing it here.

use crate::credits::ACCOUNTS;
use crate::design::{button, heading};
use crate::form::{Note, Piece, icon, marked_row, section, small};
use crate::home;
use crate::qr;
use crate::settings::Settings;
use crate::steer::reach;
use crate::store::Store;
use crate::symbols;
use gpui::{ClipboardItem, Context, Entity, SharedString, Task, Window, div, prelude::*, px};
use polarity_backend::accounts::{Code, Service};
use polarity_backend::library::day_of;
use polarity_backend::many;
use polarity_backend::say;
use polarity_backend::sync::Brought;
use polarity_backend::whole::{Gone, Missing};
use polarity_backend::words::{self, t};
use uiui::colors::DynamicColor;
use uiui::text::TextStyle;
use uiui::{Dialog, DialogAction, GlassButton, GlassButtonSize, PresentationResult, Symbol};

pub struct Account {
    service: Service,
    user: Option<String>,
    is_over: bool,
    /// When its list was asked for last, as one says it.
    synced: Option<String>,
    sign_in: Entity<GlassButton>,
    sign_out: Entity<GlassButton>,
    bring: Entity<GlassButton>,
    send: Entity<GlassButton>,
    /// What came of the last button, and what is still waited for.
    told: Option<Note>,
    work: Option<Task<()>>,
    /// What has to be typed at the service, while that is waited for.
    code: Option<Code>,
    /// Cached URL encoded into the QR code and stable flow key for this service.
    code_link: Option<String>,
    code_key: SharedString,
    /// Somebody is about to sign in, somewhere else.
    is_away: bool,
    page: Entity<GlassButton>,
    copy: Entity<GlassButton>,
    cancel: Entity<GlassButton>,
}

const QR: f32 = 132.0;
const CODE: TextStyle = TextStyle::new(34.0, 42.0).weight(gpui::FontWeight::SEMIBOLD);

/// The services this app can sign in to.
pub fn list(store: &Entity<Store>, window: &mut Window, cx: &mut Context<Settings>) -> Vec<Account> {
    let known = store.read(cx).backend.accounts();
    let small_button = |title: &'static str| {
        move |cx: &mut Context<GlassButton>| GlassButton::title(title, cx).size(GlassButtonSize::Small)
    };
    let accounts = known.into_iter().map(|account| {
        let service = account.service;
        Account {
            sign_in: button(small_button(t("Sign In")), window, cx, move |settings: &mut Settings, _, cx| {
                sign_in(settings, service, cx)
            }),
            sign_out: button(small_button(t("Sign Out")), window, cx, move |settings: &mut Settings, _, cx| {
                sign_out(settings, service, cx)
            }),
            bring: button(
                small_button(if account.synced.is_some() { t("Sync Now") } else { t("Import") }),
                window,
                cx,
                move |settings: &mut Settings, window, cx| bring(settings, service, window, cx),
            ),
            send: button(small_button(t("Send All…")), window, cx, move |settings: &mut Settings, window, cx| {
                compare(settings, service, window, cx)
            }),
            service,
            user: account.user,
            is_over: account.is_over,
            synced: account.synced.and_then(day_of),
            told: None,
            work: None,
            code: None,
            code_link: None,
            code_key: SharedString::from(format!("code of {}", service.display_name())),
            is_away: false,
            page: button(small_button(t("Open Page")), window, cx, move |settings: &mut Settings, _, cx| {
                if let Some(link) = of(settings, service).and_then(|account| account.code_link.clone()) {
                    cx.open_url(&link);
                }
            }),
            copy: button(small_button(t("Copy Code")), window, cx, move |settings: &mut Settings, _, cx| {
                if let Some(code) = of(settings, service).and_then(|account| account.code.clone()) {
                    cx.write_to_clipboard(ClipboardItem::new_string(code.user_code));
                }
                if let Some(copy) = of(settings, service).map(|account| account.copy.clone()) {
                    copy.update(cx, |copy, cx| copy.tell(t("Copied"), cx));
                }
            }),
            cancel: button(small_button(t("Cancel")), window, cx, move |settings: &mut Settings, _, cx| {
                if let Some(account) = of(settings, service) {
                    (account.code, account.code_link, account.told, account.work, account.is_away) =
                        (None, None, None, None, false);
                    account.sign_in.clone().update(cx, |sign_in, cx| sign_in.set_busy(false, cx));
                }
                cx.notify();
            }),
        }
    });
    accounts.collect()
}

fn of(settings: &mut Settings, service: Service) -> Option<&mut Account> {
    settings.accounts.iter_mut().find(|account| account.service == service)
}

/// Asks again how it stands with the accounts.
fn look(settings: &mut Settings, cx: &mut Context<Settings>) {
    for known in settings.store.read(cx).backend.accounts() {
        if let Some(account) = of(settings, known.service) {
            (account.user, account.is_over, account.synced) =
                (known.user, known.is_over, known.synced.and_then(day_of));
            let words = if account.synced.is_some() { t("Sync Now") } else { t("Import") };
            account.bring.update(cx, |bring, cx| bring.set_title(words, cx));
        }
    }
    cx.notify();
}

/// Says `words` for as long as `work` takes, which `by` shows too, and what came of it afterwards.
fn wait(
    settings: &mut Settings,
    service: Service,
    by: Option<fn(&Account) -> &Entity<GlassButton>>,
    words: &'static str,
    work: impl Future<Output = Option<Note>> + 'static,
    cx: &mut Context<Settings>,
) {
    let Some(account) = of(settings, service) else { return };
    account.told = Some(words.into());
    let by = by.map(|by| by(account).clone());
    let turn = move |is_busy: bool, cx: &mut Context<Settings>| {
        if let Some(by) = &by {
            by.update(cx, |by, cx| by.set_busy(is_busy, cx));
        }
    };
    turn(true, cx);
    let Some(account) = of(settings, service) else { return };
    account.work = Some(cx.spawn(async move |settings, cx| {
        let told = work.await;
        settings
            .update(cx, |settings, cx| {
                turn(false, cx);
                if let Some(account) = of(settings, service) {
                    (account.told, account.work, account.code, account.code_link, account.is_away) =
                        (told, None, None, None, false);
                }
                look(settings, cx);
                settings.store.update(cx, |store, cx| store.refresh_own(cx));
            })
            .ok();
    }));
    cx.notify();
}

/// Where a code is typed, with the code in it already if the service takes it that way.
fn link(code: &Code) -> String {
    match &code.complete_url {
        Some(link) => link.clone(),
        None if code.service == Service::Trakt => {
            format!("{}/{}", code.verification_url.trim_end_matches('/'), code.user_code)
        }
        None => code.verification_url.clone(),
    }
}

fn sign_in_with_code(settings: &mut Settings, service: Service, cx: &mut Context<Settings>) {
    let backend = settings.store.read(cx).backend.clone();
    let asked = backend.spawn(backend.clone().ask_for_code(service));
    let view = cx.weak_entity();
    let mut later = cx.to_async();
    let work = async move {
        let code = match asked.await.ok()? {
            Ok(code) => code,
            Err(words) => return Some(Note::problem(words)),
        };
        let shown_link = link(&code);
        let shown = code.clone();
        view.update(&mut later, |settings, cx| {
            if let Some(account) = of(settings, service) {
                (account.code, account.code_link, account.told) = (Some(shown), Some(shown_link), None);
            }
            cx.notify();
        })
        .ok()?;
        // Nobody waits any longer once this is dropped.
        let waiting = Waiting(backend.spawn(backend.clone().wait_for_code(code)));
        waiting.await?.err().map(Note::problem)
    };
    wait(settings, service, Some(|account| &account.sign_in), t("One moment…"), work, cx);
}

/// Work that ends with whoever waits for it.
struct Waiting<T>(tokio::task::JoinHandle<T>);

impl<T> Drop for Waiting<T> {
    fn drop(&mut self) {
        self.0.abort();
    }
}

impl<T> Future for Waiting<T> {
    type Output = Option<T>;

    fn poll(mut self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context) -> std::task::Poll<Option<T>> {
        std::pin::Pin::new(&mut self.0).poll(cx).map(Result::ok)
    }
}

fn sign_in(settings: &mut Settings, service: Service, cx: &mut Context<Settings>) {
    if matches!(service, Service::Trakt | Service::Simkl) {
        return sign_in_with_code(settings, service, cx);
    }
    match settings.store.read(cx).backend.sign_in(service) {
        Ok((page, work)) => {
            cx.open_url(&page);
            wait(
                settings,
                service,
                None,
                t("Waiting for the browser…"),
                async move { work.await.err().map(Note::problem) },
                cx,
            );
            if let Some(account) = of(settings, service) {
                account.is_away = true;
            }
        }
        Err(error) => tracing::error!("nobody can sign in: {error:#}"),
    }
}

fn sign_out(settings: &mut Settings, service: Service, cx: &mut Context<Settings>) {
    let backend = settings.store.read(cx).backend.clone();
    let work = backend.spawn(backend.clone().sign_out(service));
    wait(
        settings,
        service,
        Some(|account| &account.sign_out),
        t("Signing out…"),
        async move { work.await.err().map(|_| Note::problem(t("Still signed in."))) },
        cx,
    );
}

fn bring(settings: &mut Settings, service: Service, window: &mut Window, cx: &mut Context<Settings>) {
    let backend = settings.store.read(cx).backend.clone();
    let work = backend.spawn(backend.clone().bring_list(service));
    let own = cx.weak_entity();
    let answer = cx.spawn_in(window, async move |_, cx| {
        Some(match work.await.ok()? {
            Ok(brought) => {
                let words = said(&brought);
                if !brought.gone.is_empty() {
                    own.update_in(cx, |settings, window, cx| {
                        settings.ask(about_gone(service, &brought.gone), window, cx);
                        settings.question = Some(Question::Gone(brought.gone));
                    })
                    .ok();
                }
                words.into()
            }
            Err(error) => Note::problem(error),
        })
    });
    wait(settings, service, Some(|account| &account.bring), t("Reading your list…"), answer, cx);
}

/// What somebody was asked.
pub enum Question {
    /// Whether all settings are as they were at first.
    Reset,
    /// Whether it goes to the service.
    Send(Service, Missing),
    /// Whether what is gone there goes here, too.
    Gone(Vec<Gone>),
    /// Whether the app starts again, in another language.
    Restart,
}

const SEND: &str = "send all";
const LET_GO: &str = "let go";
pub const RESTART: &str = "restart";
pub const RESET: &str = "reset";

/// Looks what a service does not know yet, and asks whether it may.
fn compare(settings: &mut Settings, service: Service, window: &mut Window, cx: &mut Context<Settings>) {
    let backend = settings.store.read(cx).backend.clone();
    let work = backend.spawn(backend.clone().missing_at(service));
    let own = cx.weak_entity();
    let answer = cx.spawn_in(window, async move |_, cx| match work.await.ok()? {
        Ok(missing) if missing.is_empty() => {
            Some(say!("{} knows everything that is here.", service.display_name()).into())
        }
        Ok(missing) => {
            own.update_in(cx, |settings, window, cx| {
                settings.ask(about_sending(service, &missing), window, cx);
                settings.question = Some(Question::Send(service, missing));
            })
            .ok();
            None
        }
        Err(error) => Some(Note::problem(error)),
    });
    wait(settings, service, Some(|account| &account.send), t("Comparing the lists…"), answer, cx);
}

pub fn answered(settings: &mut Settings, result: &PresentationResult, cx: &mut Context<Settings>) {
    if !matches!(result, PresentationResult::Action(id) if id == SEND || id == LET_GO || id == RESTART || id == RESET) {
        return;
    }
    let Some(question) = settings.question.take() else { return };
    let backend = settings.store.read(cx).backend.clone();
    match question {
        Question::Restart => cx.emit(crate::settings::Restart),
        Question::Reset => settings.reset(cx),
        Question::Send(service, missing) => {
            backend.send_missing(missing);
            if let Some(account) = of(settings, service) {
                account.told = Some(t("Your list is on its way.").into());
            }
        }
        Question::Gone(gone) => {
            backend.let_go(&gone);
            settings.store.update(cx, |store, cx| store.refresh_own(cx));
        }
    }
    cx.notify();
}

fn about_sending(service: Service, missing: &Missing) -> Dialog {
    let name = service.display_name();
    let new =
        (missing.titles > 0).then(|| many!(missing.titles; "1 title is not there yet", "{} titles are not there yet"));
    let more = (missing.more > 0)
        .then(|| many!(missing.more; "1 title there lacks something", "{} titles there lack something"));
    let what = words::list(&new.into_iter().chain(more).collect::<Vec<_>>());
    // It takes as long as the service wants to have between two messages.
    let time =
        if missing.messages() > 40 { t(" It takes a few minutes, also while you do something else.") } else { "" };
    Dialog {
        title: say!("Send your list to {name}?"; name = name).into(),
        message: say!("{what}. What is there stays as it is.{time}"; what = what, time = time).into(),
        actions: vec![
            DialogAction::new("not now", t("Cancel")).cancels(),
            DialogAction::new(SEND, t("Send")).preferred(),
        ],
        ..Dialog::default()
    }
}

fn about_gone(service: Service, gone: &[Gone]) -> Dialog {
    let names: Vec<_> = gone.iter().take(3).map(|gone| gone.name.as_str()).collect();
    let what = match gone.len() - names.len() {
        0 => words::list(&names),
        more => say!("{} and {more} more", words::joined(&names, words::comma()); more = more),
    };
    Dialog {
        title: say!("Taken off at {}", service.display_name()).into(),
        message: say!("Not there any more: {what}. Take this off here too? What you watched stays in your history."; what = what).into(),
        actions: vec![DialogAction::new("keep", t("Keep Here")).cancels(), DialogAction::new(LET_GO, t("Take Off")).destructive()],
        ..Dialog::default()
    }
}

fn mark(service: Service) -> Symbol {
    match service {
        Service::Anilist => symbols::ANILIST,
        Service::Mal => symbols::MYANIMELIST,
        Service::Trakt => symbols::TRAKT,
        Service::Simkl => symbols::SIMKL,
    }
}

impl Account {
    pub fn name(&self) -> &'static str {
        self.service.display_name()
    }

    fn row(&self, window: &mut Window, cx: &mut Context<Settings>) -> Piece {
        let is_in = self.user.is_some() && !self.is_over;
        let about = self.told.clone().or(match &self.user {
            Some(_) if self.is_over => Some(t("Sign in again, the last time is too long ago.").into()),
            Some(name) => Some(match &self.synced {
                Some(day) => {
                    say!("Signed in as {name} · Last sync {day}"; name = name, day = words::within(day)).into()
                }
                None => say!("Signed in as {name}"; name = name).into(),
            }),
            None => None,
        });
        let buttons = if self.code.is_some() || self.is_away {
            home::buttons(&[&self.cancel], window, cx)
        } else if is_in {
            home::buttons(&[&self.bring, &self.send, &self.sign_out], window, cx)
        } else {
            home::buttons(&[&self.sign_in], window, cx)
        };
        marked_row(icon(mark(self.service)), self.service.display_name(), about, buttons, window, cx)
    }

    /// The code, and where to type it. A phone finds its way there by the square.
    fn code(&self, window: &mut Window, cx: &mut Context<Settings>) -> Option<Piece> {
        let code = self.code.as_ref()?;
        let code_link = self.code_link.as_deref()?;
        let place = code.verification_url.trim_start_matches("https://").trim_start_matches("www.");
        let words = div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(4.0))
            .child(small(say!("Enter this code at {place}"; place = place), window, cx))
            .child(heading(code.user_code.clone(), CODE, DynamicColor::LABEL, window))
            .child(
                div()
                    .pt(px(10.0))
                    .flex()
                    .gap(px(8.0))
                    .child(reach(&self.page, window, cx))
                    .child(reach(&self.copy, window, cx)),
            );
        let view = div()
            .px(px(16.0))
            .py(px(16.0))
            .flex()
            .items_center()
            .gap(px(20.0))
            .children(qr::code(code_link, QR))
            .child(words);
        Some(Piece::new(self.code_key.clone(), view))
    }
}

/// What came with a list, in a few words.
fn said(brought: &Brought) -> String {
    let all = [
        (brought.titles, many!(brought.titles; "1 title", "{} titles")),
        (brought.ratings, many!(brought.ratings; "1 rating", "{} ratings")),
        (brought.playlists, many!(brought.playlists; "1 playlist", "{} playlists")),
    ];
    let new: Vec<_> = all.into_iter().filter(|(count, _)| *count > 0).map(|(_, words)| words).collect();
    if new.is_empty() { t("Everything is up to date.").to_owned() } else { say!("New here: {}", words::list(&new)) }
}

pub fn view(accounts: &[Account], window: &mut Window, cx: &mut Context<Settings>) -> Piece {
    let mut rows = Vec::with_capacity(accounts.len() + 1);
    for account in accounts {
        rows.push(account.row(window, cx));
        rows.extend(account.code(window, cx));
    }
    let note = say!(
        "Import brings what you watched, your ratings and your lists here. From then on changes go both ways. \
         Send All adds what is only here. \
         AniList and MyAnimeList only know anime. {about}";
        about = t(ACCOUNTS)
    );
    section("", rows, Some(note.into()), window, cx).key("accounts")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_came_is_said_in_a_few_words() {
        let words = |titles, ratings, playlists| said(&Brought { titles, ratings, playlists, gone: Vec::new() });
        assert_eq!(words(0, 0, 0), "Everything is up to date.");
        assert_eq!(words(1, 0, 0), "New here: 1 title");
        assert_eq!(words(12, 8, 0), "New here: 12 titles and 8 ratings");
        assert_eq!(words(12, 1, 2), "New here: 12 titles, 1 rating and 2 playlists");
        assert_eq!([words::within("Today"), words::within("3 May")], ["today", "3 May"]);
    }
}
