//! The card on which somebody adds an authenticator or a passkey, or takes an authenticator away again.

use crate::code::{Code, Typed};
use crate::design::{HEADLINE, button, color, heading, plate};
use crate::moment::{Kind, Moment};
use crate::qr;
use crate::spinner;
use crate::steer::reach;
use crate::store::Store;
use gpui::{
    App, ClipboardItem, Context, Div, Entity, EventEmitter, FocusHandle, Focusable, FontWeight, SharedString, Task,
    Window, div, prelude::*, px,
};
use polarity_backend::household::Refused;
use polarity_backend::say;
use polarity_backend::security::{Factor, NewFactor};
use polarity_backend::words::t;
use std::time::Duration;
use uiui::colors::DynamicColor;
use uiui::flow::{Flow, flow};
use uiui::letters::morph;
use uiui::text::TextStyle;
use uiui::{GlassButton, GlassButtonSize, Symbol, Tray};

const WIDTH: f32 = 400.0;
const INSET: f32 = 24.0;
const SQUARE: f32 = 184.0;
const DONE: TextStyle = TextStyle::new(20.0, 26.0).weight(FontWeight::SEMIBOLD).tracking(-0.02);
/// How long a button says that something was copied.
const COPIED: Duration = Duration::from_millis(1600);

/// What the card is there for.
#[derive(Clone, PartialEq)]
pub enum Why {
    Add,
    /// The authenticator with this id goes.
    Drop(String),
    Passkey,
}

pub enum Told {
    /// The account has something else now.
    Changed,
    /// Nobody needs the card any more.
    Over,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Step {
    /// A code of an authenticator the account has is asked for first.
    Prove,
    /// The new one is shown.
    Scan,
    /// The browser asks for the passkey.
    Browser,
    Done,
}

/// Ends when nobody waits for it any more.
struct Work {
    _task: Task<()>,
    asking: tokio::task::AbortHandle,
}

impl Drop for Work {
    fn drop(&mut self) {
        self.asking.abort();
    }
}

pub struct Trust {
    store: Entity<Store>,
    focus: FocusHandle,
    why: Why,
    step: Step,
    factors: Vec<Factor>,
    /// Which of them is asked.
    at: usize,
    new: Option<NewFactor>,
    code: Entity<Code>,
    told: Option<SharedString>,
    moment: Option<Entity<Moment>>,
    work: Option<Work>,
    close: Entity<GlassButton>,
    copy: Entity<GlassButton>,
    other: Entity<GlassButton>,
    again: Entity<GlassButton>,
    done: Entity<GlassButton>,
    copied: Option<Task<()>>,
    /// What this step is about has not had the focus yet.
    is_fresh: bool,
}

impl EventEmitter<Told> for Trust {}

impl Focusable for Trust {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Trust {
    pub fn new(
        why: Why,
        factors: Vec<Factor>,
        store: Entity<Store>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let code = cx.new(|cx| Code::new(t("Verification code"), cx));
        cx.subscribe(&code, |trust, _, typed: &Typed, cx| match typed {
            Typed::Changed => {
                trust.told = None;
                cx.notify();
            }
            Typed::Full(code) => trust.enter(code.clone(), cx),
            Typed::Cancelled => cx.emit(Told::Over),
        })
        .detach();
        let small = |title: &'static str| {
            move |cx: &mut Context<GlassButton>| GlassButton::title(title, cx).size(GlassButtonSize::Small)
        };
        let step = match why {
            Why::Add if factors.is_empty() => Step::Scan,
            Why::Passkey => Step::Browser,
            _ => Step::Prove,
        };
        let at = factors.iter().position(|factor| matches!(&why, Why::Drop(id) if *id == factor.id)).unwrap_or(0);
        let mut trust = Self {
            focus: cx.focus_handle(),
            step,
            at,
            new: None,
            code,
            told: None,
            moment: None,
            work: None,
            close: button(
                |cx| GlassButton::symbol(Symbol::XMARK, t("Close"), cx).size(GlassButtonSize::Small),
                window,
                cx,
                |_, _, cx| cx.emit(Told::Over),
            ),
            copy: button(small(t("Copy")), window, cx, |trust: &mut Self, _, cx| trust.copy(cx)),
            other: button(small(t("Use Another")), window, cx, |trust: &mut Self, _, cx| {
                if trust.work.is_none() {
                    trust.at = (trust.at + 1) % trust.factors.len();
                    trust.told = None;
                    trust.is_fresh = true;
                    trust.code.update(cx, |code, cx| code.clear(cx));
                    cx.notify();
                }
            }),
            again: button(
                |cx| GlassButton::title(t("Try Again"), cx).prominent().wide(),
                window,
                cx,
                |trust: &mut Self, _, cx| trust.begin(None, cx),
            ),
            done: button(
                |cx| GlassButton::title(t("Done"), cx).prominent().wide(),
                window,
                cx,
                |_, _, cx| cx.emit(Told::Over),
            ),
            copied: None,
            is_fresh: true,
            why,
            factors,
            store,
        };
        // Whoever leaves in between has no authenticator that nobody knows the codes of.
        cx.on_release(|trust, cx| {
            if let Some(new) = trust.new.take().filter(|_| trust.step == Step::Scan) {
                let backend = trust.store.read(cx).backend.clone();
                backend.spawn(backend.clone().give_up_factor(new.id));
            }
        })
        .detach();
        if step != Step::Prove {
            trust.begin(None, cx);
        }
        trust
    }

    pub fn tray(trust: Entity<Self>, cx: &App) -> Tray {
        let label = if trust.read(cx).why == Why::Passkey { t("Add a passkey") } else { t("Two-step sign-in") };
        let focus = trust.read(cx).focus.clone();
        Tray::new(trust, label, px(WIDTH)).focus(focus)
    }

    /// Does `work`, and has `then` see what came of it.
    fn ask<T: Send + 'static>(
        &mut self,
        work: impl Future<Output = Result<T, Refused>> + Send + 'static,
        then: impl FnOnce(&mut Self, Result<T, Refused>, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) {
        let asking = self.store.read(cx).backend.spawn(work);
        let handle = asking.abort_handle();
        self.told = None;
        let task = cx.spawn(async move |trust, cx| {
            let Ok(answer) = asking.await else { return };
            trust
                .update(cx, |trust, cx| {
                    let over = trust.work.take();
                    let before = trust.step;
                    then(trust, answer, cx);
                    if trust.step == before {
                        cx.notify();
                    }
                    drop(over);
                })
                .ok();
        });
        self.work = Some(Work { _task: task, asking: handle });
        cx.notify();
    }

    fn go(&mut self, step: Step, cx: &mut Context<Self>) {
        (self.step, self.is_fresh) = (step, true);
        self.code.update(cx, |code, cx| code.clear(cx));
        cx.notify();
    }

    /// Asks for a new authenticator, which takes `proof` when there is one already, or for a passkey.
    fn begin(&mut self, proof: Option<(String, String)>, cx: &mut Context<Self>) {
        let backend = self.store.read(cx).backend.clone();
        if self.why != Why::Passkey {
            return self.ask(
                backend.add_factor(proof),
                |trust, answer, cx| match answer {
                    Ok(new) => {
                        trust.new = Some(new);
                        trust.go(Step::Scan, cx);
                    }
                    Err(refused) => trust.refuse(refused, cx),
                },
                cx,
            );
        }
        self.moment = Some(cx.new(|_| Moment::new(Kind::Key)));
        self.ask(
            backend.new_passkey(),
            |trust, answer, cx| match answer {
                Ok(ceremony) => {
                    cx.open_url(&ceremony.page);
                    let keeping = trust.store.read(cx).backend.clone().keep_passkey(ceremony);
                    trust.ask(
                        keeping,
                        |trust, answer, cx| match answer {
                            Ok(()) => trust.finish(cx),
                            Err(refused) => trust.told = Some(refused.words().into()),
                        },
                        cx,
                    );
                }
                Err(refused) => trust.told = Some(refused.words().into()),
            },
            cx,
        );
    }

    fn refuse(&mut self, refused: Refused, cx: &mut Context<Self>) {
        match refused {
            Refused::Code => {
                self.told = Some(t("Oops! That’s incorrect.").into());
                self.code.update(cx, |code, cx| code.refuse(cx));
            }
            // The code may well be the right one.
            Refused::Said(words) => {
                self.told = Some(words.into());
                self.code.update(cx, |code, cx| code.set_busy(false, cx));
            }
        }
    }

    fn enter(&mut self, code: String, cx: &mut Context<Self>) {
        if self.work.is_some() {
            return;
        }
        let backend = self.store.read(cx).backend.clone();
        let then = |trust: &mut Self, answer, cx: &mut Context<Self>| match answer {
            Ok(()) => trust.finish(cx),
            Err(refused) => trust.refuse(refused, cx),
        };
        let proof = self.factors.get(self.at).map(|factor| factor.id.clone());
        match (self.step, &self.why, &self.new, proof) {
            (Step::Prove, Why::Drop(id), _, Some(proof)) => {
                let dropping = backend.drop_factors(vec![id.clone()], (proof, code));
                self.ask(dropping, then, cx);
            }
            (Step::Prove, _, _, Some(proof)) => self.begin(Some((proof, code)), cx),
            (Step::Scan, _, Some(new), _) => {
                let confirming = backend.confirm_factor(new.id.clone(), code);
                self.ask(confirming, then, cx);
            }
            _ => return,
        }
        self.code.update(cx, |code, cx| code.set_busy(true, cx));
    }

    /// It is done, and somebody is told so in the window and not only in a line below a row.
    fn finish(&mut self, cx: &mut Context<Self>) {
        self.new = None;
        match &self.moment {
            Some(moment) => moment.update(cx, |moment, cx| moment.finish(cx)),
            None => {
                let kind = if matches!(self.why, Why::Drop(_)) { Kind::Opens } else { Kind::Locks };
                self.moment = Some(cx.new(|cx| Moment::done(kind, cx)));
            }
        }
        (self.step, self.is_fresh) = (Step::Done, true);
        cx.emit(Told::Changed);
        cx.notify();
    }

    fn copy(&mut self, cx: &mut Context<Self>) {
        let Some(new) = &self.new else { return };
        cx.write_to_clipboard(ClipboardItem::new_string(new.secret.clone()));
        self.copy.update(cx, |copy, cx| copy.set_title(t("Copied"), cx));
        self.copied = Some(cx.spawn(async move |trust, cx| {
            cx.background_executor().timer(COPIED).await;
            trust.update(cx, |trust, cx| trust.copy.update(cx, |copy, cx| copy.set_title(t("Copy"), cx))).ok();
        }));
    }

    fn title(&self) -> SharedString {
        if self.why == Why::Passkey { t("Add a passkey") } else { t("Two-step sign-in") }.into()
    }

    /// What went wrong, below what it is about.
    fn told(&self, window: &Window, cx: &App) -> Option<(SharedString, Div)> {
        let told = self.told.clone()?;
        let red = color(DynamicColor::RED, window, cx);
        let line = div()
            .pt(px(14.0))
            .w_full()
            .text_center()
            .text_color(red)
            .text_size(px(14.0))
            .line_height(px(18.0))
            .font_weight(FontWeight::MEDIUM);
        Some((told.clone(), line.child(told)))
    }

    fn cells(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        div().w_full().flex().justify_center().child(reach(&self.code, window, cx))
    }

    fn prove(&self, window: &mut Window, cx: &mut Context<Self>) -> Flow {
        let name = self.factors.get(self.at).map(|factor| factor.name.clone()).unwrap_or_default();
        let words = say!("Enter the code that {name} shows."; name = name);
        let other = (self.factors.len() > 1)
            .then(|| div().pt(px(18.0)).w_full().flex().justify_center().child(reach(&self.other, window, cx)));
        flow("prove")
            .keeps_size()
            .w_full()
            .item("words", about(words, window, cx).pb(px(20.0)))
            .item("cells", self.cells(window, cx))
            .items(self.told(window, cx))
            .items(other.map(|other| ("other", other)))
    }

    fn scan(&self, window: &mut Window, cx: &mut Context<Self>) -> Flow {
        let all = flow("scan")
            .keeps_size()
            .w_full()
            .item("words", about(t("Scan this with an authenticator app"), window, cx).pb(px(16.0)));
        let secondary = color(DynamicColor::SECONDARY_LABEL, window, cx);
        let square = div().size(px(SQUARE)).rounded(px(SQUARE * 0.08));
        let (square, key) = match &self.new {
            Some(new) => (("square", square.children(qr::code(&new.link, SQUARE))), in_groups(&new.secret)),
            // There is as much room for it already.
            None => {
                let waits = self.work.is_some().then(|| spinner::SMALL.element(secondary));
                (
                    (
                        "no square",
                        square
                            .relative()
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(plate(DynamicColor::QUATERNARY_SYSTEM_FILL, 14.0))
                            .children(waits),
                    ),
                    String::new(),
                )
            }
        };
        let square = flow("square").keeps_size().item(square.0, square.1);
        let all = all.item("square", div().w_full().flex().justify_center().child(square));
        if self.new.is_none() && self.work.is_none() {
            return all
                .items(self.told(window, cx))
                .item("again", div().pt(px(20.0)).w_full().child(reach(&self.again, window, cx)));
        }
        let key = div()
            .mt(px(16.0))
            .relative()
            .w_full()
            .h(px(60.0))
            .pl(px(14.0))
            .pr(px(13.0))
            .flex()
            .items_center()
            .justify_between()
            .gap(px(12.0))
            .child(plate(DynamicColor::QUATERNARY_SYSTEM_FILL, 14.0))
            .child(div().relative().min_w_0().text_size(px(13.0)).line_height(px(18.0)).child(key))
            .child(reach(&self.copy, window, cx));
        all.item("key", key)
            .item(
                "then",
                about(t("Or type this key there. Then enter the 6 digits the app shows."), window, cx)
                    .pt(px(16.0))
                    .pb(px(16.0)),
            )
            .item("cells", self.cells(window, cx))
            .items(self.told(window, cx))
    }

    /// The end of all of them, and with a passkey also what is seen until then.
    fn end(&self, window: &mut Window, cx: &mut Context<Self>) -> Flow {
        let is_only = self.factors.len() <= 1;
        let (title, words) = match (&self.why, self.step) {
            (Why::Passkey, Step::Done) => (t("The passkey is ready"), t("You can sign in with it from now on.")),
            (Why::Passkey, _) => {
                (t("Go on in your browser."), t("It asks for your face, finger or the PIN of this computer."))
            }
            (Why::Drop(_), _) if is_only => (t("Two-step sign-in is off"), t("It is not asked for any more.")),
            (Why::Drop(_), _) => (t("The authenticator is removed"), t("It is not asked for any more.")),
            (Why::Add, _) => (t("Two-step sign-in is on"), t("From now on signing in asks for a code of it.")),
        };
        let has_failed = self.step == Step::Browser && self.work.is_none();
        let control = match (self.step, has_failed) {
            (Step::Done, _) => Some(("done", &self.done)),
            (_, true) => Some(("again", &self.again)),
            _ => None,
        };
        let control = control.map(|(key, button)| (key, div().pt(px(24.0)).w_full().child(reach(button, window, cx))));
        flow("end")
            .keeps_size()
            .w_full()
            .items_center()
            .item("moment", div().pt(px(8.0)).pb(px(18.0)).children(self.moment.clone()))
            .item(title, heading(title, DONE, DynamicColor::LABEL, window))
            .item(words, about(words, window, cx).pt(px(6.0)))
            .items(self.told(window, cx))
            .items(control)
    }
}

/// The secret in groups of four, as people type it.
fn in_groups(secret: &str) -> String {
    let letters: Vec<_> = secret.chars().collect();
    letters.chunks(4).map(|group| group.iter().collect::<String>()).collect::<Vec<_>>().join(" ")
}

fn about(words: impl Into<SharedString>, window: &Window, cx: &App) -> Div {
    let secondary = color(DynamicColor::SECONDARY_LABEL, window, cx);
    div().w_full().text_center().text_size(px(15.0)).line_height(px(21.0)).text_color(secondary).child(words.into())
}

impl Render for Trust {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if std::mem::take(&mut self.is_fresh) {
            let focus = match self.step {
                Step::Prove | Step::Scan => self.code.focus_handle(cx),
                Step::Browser => self.focus.clone(),
                Step::Done => self.done.focus_handle(cx),
            };
            window.focus(&focus, cx);
        }
        // The title is not said twice, so it goes when it is done.
        let title =
            (self.step == Step::Prove || self.step == Step::Scan).then(|| morph("title", self.title()).style(HEADLINE));
        let step = match self.step {
            Step::Prove => ("prove", self.prove(window, cx)),
            Step::Scan => ("scan", self.scan(window, cx)),
            Step::Browser | Step::Done => ("end", self.end(window, cx)),
        };
        let head = div()
            .relative()
            .w_full()
            .h(px(34.0))
            .child(
                flow("head").keeps_size().absolute().left_0().top(px(6.0)).items(title.map(|title| ("title", title))),
            )
            .child(div().absolute().right_0().top_0().child(reach(&self.close, window, cx)));
        div()
            .id("trust")
            .track_focus(&self.focus)
            .w_full()
            .p(px(INSET))
            .flex()
            .flex_col()
            .child(head)
            .child(flow("steps").keeps_size().w_full().pt(px(12.0)).item(step.0, step.1))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_secret_is_easy_to_type() {
        assert_eq!(in_groups("ABCDEFGHIJ"), "ABCD EFGH IJ");
        assert_eq!(in_groups(""), "");
    }
}
