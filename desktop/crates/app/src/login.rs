//! Signing in: an address, the code that was mailed to it, a passkey, or a yes from another device.

use crate::about::{PRIVACY, TERMS};
use crate::brand::WORDMARK;
use crate::code::{Code, Typed};
use crate::design::{BAR, PAGE_TITLE, appearance, color, focus as ring, heading, paragraph, snap};
use crate::quiet;
use crate::spinner::{FAINT, SMALL, turns};
use crate::steer::{reach, spot, step};
use crate::store::Store;
use crate::who;
use crate::{symbols, title_bar};
use gpui::{
    App, Context, Div, Entity, EventEmitter, FocusHandle, Focusable, FontWeight, KeyDownEvent, MouseButton,
    NavigationDirection, Role, SharedString, Task, Window, canvas, div, prelude::*, px,
};
use polarity_backend::household::{Refused, Request};
use polarity_backend::say;
use polarity_backend::security::{Factor, has_passkeys};
use polarity_backend::words::t;
use std::f64::consts::TAU;
use std::time::{Duration, Instant};
use uiui::animation::{Animated, Spring, ease, ease_in_out};
use uiui::color::Color;
use uiui::colors::DynamicColor;
use uiui::flow::flow;
use uiui::geometry::{Affine, point, rect};
use uiui::layer::Layer;
use uiui::letters::morph;
use uiui::text::{Alignment, TextStyle, fine_text_layer};
use uiui::{TextField, TextFieldEvent, TextFieldStyle, Theme};

const COLUMN: f32 = 376.0;
/// As high as the highest step, so that the badge stays where it is.
const STAGE: f32 = 348.0;
const BADGE: f32 = 56.0;
const LINE: f32 = 50.0;
const RADIUS: f32 = 14.0;
const HEAD: TextStyle = TextStyle::new(20.0, 26.0).weight(FontWeight::SEMIBOLD).tracking(-0.02);
/// How long a step takes to go, and how long the next one takes to come.
const GOES: f64 = 0.13;
const COMES: f64 = 0.3;
const RISE: f64 = 7.0;
const HINT: TextStyle = TextStyle::new(14.0, 20.0);
/// What there is to press in a line of that.
const PRESSED: TextStyle = TextStyle::new(14.0, 20.0).weight(FontWeight::MEDIUM);
const LABEL: TextStyle = TextStyle::new(16.0, 22.0).weight(FontWeight::SEMIBOLD);
/// Between the address and what is below it.
const GAP: f32 = 24.0;
/// How long the label of the button and its spinner take to swap, and how far they move.
const SWAP: f64 = 0.2;
const ASIDE: f64 = 8.0;
/// How long there is no other code for the same address.
const AGAIN: Duration = Duration::from_secs(60);

/// Somebody does not want to sign in after all.
pub struct Left;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Step {
    Email,
    Code,
    Device,
    /// The browser asks for a passkey.
    Passkey,
    /// Whoever has an authenticator shows a code of it too.
    Second,
}

impl Step {
    fn asks_code(self) -> bool {
        matches!(self, Self::Code | Self::Second)
    }
}

/// How one step takes the place of another. What was only seen in part goes on from there.
#[derive(Clone, Copy, Debug)]
enum Turn {
    /// The page opens with its first one.
    Opens,
    From {
        step: Step,
        light: f64,
        rise: f64,
    },
    /// The one that had begun to go comes back.
    Back {
        light: f64,
        rise: f64,
    },
}

pub struct Login {
    store: Entity<Store>,
    focus: FocusHandle,
    step: Step,
    /// What is on its way, and since when.
    turned: Option<(Turn, Instant)>,
    email: Entity<TextField>,
    code: Entity<Code>,
    /// Where the last code went, and when.
    sent: Option<(String, Instant)>,
    request: Option<Request>,
    /// The authenticators that can be asked, and which one is.
    factors: Vec<Factor>,
    asked: usize,
    told: Option<SharedString>,
    /// What was told last, while it still fades.
    words: SharedString,
    /// The step that is seen has not had the focus yet.
    is_fresh: bool,
    /// Whoever is let in sees something else in a moment.
    is_in: bool,
    /// Whether the step that is seen waits for something. A step on its way out keeps what it said.
    waited: bool,
    /// The button, and what is there without it.
    offer: Pop,
    hint: Pop,
    /// Whether something is on its way, how far the spinner is there, and since when it turns.
    waits: bool,
    spin: f64,
    epoch: Instant,
    tells: Animated,
    /// The ring around the address, and how far the button is pressed and lit by the pointer.
    lit: Animated,
    push: Animated,
    over: Animated,
    is_down: bool,
    is_over: bool,
    badge: Animated,
    back: Animated,
    at: Option<Instant>,
    work: Option<Work>,
    tick: Option<Task<()>>,
}

/// Something that comes up and goes down again, a little smaller while it is not there. The spring
/// is a loose one and sets out at once, so that it swells before it rests.
struct Pop {
    light: Animated,
    size: Animated,
}

impl Pop {
    const SMALL: f64 = 0.96;
    const BELOW: f64 = 10.0;

    fn at(is_there: bool) -> Self {
        Self {
            light: Animated::at(if is_there { 1.0 } else { 0.0 }),
            size: Animated::at(if is_there { 1.0 } else { Self::SMALL }),
        }
    }

    fn turn(&mut self, is_there: bool) {
        let target = Self::at(is_there);
        if self.light.target != target.light.target {
            (self.light.target, self.light.velocity) = (target.light.target, 1.0);
            (self.size.target, self.size.velocity) = (target.size.target, 1.0);
        }
    }

    fn advance(&mut self, time: f64, still: bool) -> bool {
        if still {
            *self = Self::at(self.light.target > 0.0);
            return false;
        }
        let spring = Spring::from_response(TAU / 500_f64.sqrt(), 0.559);
        self.light.advance(spring, time);
        self.size.advance(spring, time);
        self.light.settle(0.002, 0.02) | self.size.settle(0.0002, 0.002)
    }

    fn light(&self) -> f64 {
        self.light.value.clamp(0.0, 1.0)
    }

    /// Gives a layer that is `wide` and `high` its place, light and size.
    fn hold(&self, layer: &Layer, wide: f64, high: f64) {
        layer.set_bounds(rect(0.0, 0.0, wide, high));
        layer.set_position(point(wide / 2.0, high / 2.0 + Self::BELOW * (1.0 - self.light.value)));
        layer.set_transform(Affine::scale(self.size.value, self.size.value));
        layer.set_opacity(self.light());
    }
}

/// Something that is asked of the server. It ends when nobody waits for it any more.
struct Work {
    _task: Task<()>,
    asking: tokio::task::AbortHandle,
}

impl Drop for Work {
    fn drop(&mut self) {
        self.asking.abort();
    }
}

impl EventEmitter<Left> for Login {}

impl Focusable for Login {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

/// Whether a code can be sent there, as far as one can tell.
fn is_address(text: &str) -> bool {
    let Some((name, place)) = text.split_once('@') else { return false };
    let Some((host, land)) = place.rsplit_once('.') else { return false };
    let is_clean = !place.contains('@') && !text.contains(char::is_whitespace);
    is_clean && !name.is_empty() && !host.is_empty() && land.chars().count() >= 2
}

/// Which step is seen `time` after a turn, how much of it, and how far below its place it is.
fn pose(turn: Turn, to: Step, time: f64) -> (Step, f64, f64) {
    let (time, all, from) = match turn {
        Turn::From { step, light, rise } if time < GOES * light => {
            let gone = time / (GOES * light);
            return (step, light * (1.0 - gone), rise + (-RISE * 0.6 - rise) * gone);
        }
        Turn::From { light, .. } => (time - GOES * light, 1.0, RISE),
        Turn::Opens => (time, 1.0, RISE),
        Turn::Back { light, rise } => (time, 1.0 - light, rise),
    };
    // What is left of the whole way.
    let left = (f64::cbrt(all) - time / COMES).clamp(0.0, 1.0).powi(3);
    (to, 1.0 - left, if all > 0.0 { from * left / all } else { 0.0 })
}

impl Login {
    pub fn new(store: Entity<Store>, cx: &mut Context<Self>) -> Self {
        let email = cx.new(|cx| TextField::new(t("Email address"), cx).style(TextFieldStyle::Bare));
        cx.subscribe(&email, |login, _, event: &TextFieldEvent, cx| match event {
            TextFieldEvent::Changed => {
                login.told = None;
                cx.notify();
            }
            TextFieldEvent::Submitted => login.send(cx),
            TextFieldEvent::Cancelled => login.back(cx),
        })
        .detach();
        let code = cx.new(|cx| Code::new(t("Verification code"), cx));
        cx.subscribe(&code, |login, _, typed: &Typed, cx| match typed {
            Typed::Changed => {
                login.told = None;
                cx.notify();
            }
            Typed::Full(code) => login.enter(code.clone(), cx),
            Typed::Cancelled => login.back(cx),
        })
        .detach();
        let now = cx.background_executor().now();
        Self {
            store,
            focus: cx.focus_handle(),
            step: Step::Email,
            turned: Some((Turn::Opens, now)),
            email,
            code,
            sent: None,
            request: None,
            factors: Vec::new(),
            asked: 0,
            told: None,
            words: SharedString::default(),
            is_fresh: true,
            is_in: false,
            waited: false,
            offer: Pop::at(false),
            hint: Pop::at(true),
            waits: false,
            spin: 0.0,
            epoch: now,
            tells: Animated::default(),
            lit: Animated::default(),
            push: Animated::default(),
            over: Animated::default(),
            is_down: false,
            is_over: false,
            badge: Animated::at(1.0),
            back: Animated::default(),
            at: None,
            work: None,
            tick: None,
        }
    }

    fn address(&self, cx: &App) -> String {
        self.email.read(cx).text().trim().to_owned()
    }

    fn needs_tick(&self, cx: &App) -> bool {
        if self.is_in {
            return false;
        }
        match self.step {
            Step::Code => self
                .sent
                .as_ref()
                .is_some_and(|(_, at)| cx.background_executor().now().saturating_duration_since(*at) < AGAIN),
            Step::Device => self.request.as_ref().is_some_and(|request| !request.left().is_zero()),
            Step::Email | Step::Passkey | Step::Second => false,
        }
    }

    fn sync_tick(&mut self, cx: &mut Context<Self>) {
        let needs = self.needs_tick(cx);
        if needs && self.tick.is_none() {
            self.tick = Some(cx.spawn(async move |login, cx| {
                loop {
                    cx.background_executor().timer(Duration::from_secs(1)).await;
                    let keep = login.update(cx, |login, cx| {
                        let keep = login.needs_tick(cx);
                        if !keep {
                            login.tick = None;
                        }
                        cx.notify();
                        keep
                    });
                    if !matches!(keep, Ok(true)) {
                        return;
                    }
                }
            }));
        } else if !needs {
            self.tick = None;
        }
    }

    fn go(&mut self, step: Step, cx: &mut Context<Self>) {
        let now = cx.background_executor().now();
        let (seen, light, rise) = match self.turned {
            Some((turn, at)) => pose(turn, self.step, now.saturating_duration_since(at).as_secs_f64()),
            None => (self.step, 1.0, 0.0),
        };
        let comes_back = seen == step && self.step != step;
        let turn = if comes_back { Turn::Back { light, rise } } else { Turn::From { step: seen, light, rise } };
        self.turned = Some((turn, now));
        (self.step, self.told, self.is_fresh) = (step, None, true);
        if !comes_back {
            // The badge springs out of a flat one.
            self.badge = Animated { value: 0.0, velocity: 0.0, target: 1.0 };
        }
        self.sync_tick(cx);
        cx.notify();
    }

    /// Goes one step back, and at the first one leaves.
    pub fn back(&mut self, cx: &mut Context<Self>) {
        if self.is_in {
            return;
        }
        // The code of another device stays on its page while that goes.
        self.work = None;
        self.give_up(cx);
        match self.step {
            Step::Email => cx.emit(Left),
            _ => self.go(Step::Email, cx),
        }
    }

    fn leave(&mut self, cx: &mut Context<Self>) {
        self.work = None;
        self.give_up(cx);
        cx.emit(Left);
    }

    /// Nobody stays half signed in.
    fn give_up(&mut self, cx: &mut Context<Self>) {
        if self.step == Step::Second && !self.is_in {
            let backend = self.store.read(cx).backend.clone();
            backend.spawn({
                let backend = backend.clone();
                async move { backend.end_owed_step().await }
            });
        }
    }

    /// Does `work`, and has `then` see what came of it.
    fn ask<T: Send + 'static, E: Send + 'static>(
        &mut self,
        work: impl Future<Output = Result<T, E>> + Send + 'static,
        then: impl FnOnce(&mut Self, Result<T, E>, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) {
        let asking = self.store.read(cx).backend.spawn(work);
        let handle = asking.abort_handle();
        self.told = None;
        let task = cx.spawn(async move |login, cx| {
            let Ok(answer) = asking.await else { return };
            login
                .update(cx, |login, cx| {
                    // It is done, and `then` may ask for something else.
                    let done = login.work.take();
                    then(login, answer, cx);
                    cx.notify();
                    drop(done);
                })
                .ok();
        });
        self.work = Some(Work { _task: task, asking: handle });
        cx.notify();
    }

    fn send(&mut self, cx: &mut Context<Self>) {
        let email = self.address(cx);
        if self.work.is_some() || !matches!(self.step, Step::Email | Step::Code) {
            return;
        }
        if !is_address(&email) {
            self.told = Some(t("Enter a valid email address.").into());
            return cx.notify();
        }
        let sending = self.store.read(cx).backend.clone().send_code(email.clone());
        self.ask(
            sending,
            |login, answer, cx| match answer {
                Ok(()) => {
                    login.sent = Some((email, cx.background_executor().now()));
                    login.code.update(cx, |code, cx| code.clear(cx));
                    if login.step == Step::Email {
                        login.go(Step::Code, cx);
                    } else {
                        login.sync_tick(cx);
                    }
                }
                Err(words) => {
                    login.told = Some(words.into());
                    login.is_fresh = true;
                }
            },
            cx,
        );
    }

    fn enter(&mut self, code: String, cx: &mut Context<Self>) {
        if self.work.is_some() {
            return;
        }
        let backend = self.store.read(cx).backend.clone();
        let (step, sent, factor) = (self.step, self.sent.clone(), self.factors.get(self.asked).cloned());
        let entering = async move {
            match (step, sent, factor) {
                (Step::Code, Some((email, _)), _) => backend.enter_code(email, code).await,
                (Step::Second, _, Some(factor)) => backend.enter_step(factor.id, code).await.map(|()| Vec::new()),
                _ => Err(Refused::Code),
            }
        };
        self.code.update(cx, |code, cx| code.set_busy(true, cx));
        self.ask(
            entering,
            |login, answer, cx| match answer {
                Ok(owed) => login.entered(owed, cx),
                Err(Refused::Code) => {
                    login.told = Some(t("Oops! That’s incorrect.").into());
                    login.code.update(cx, |code, cx| code.refuse(cx));
                }
                // The code may well be the right one.
                Err(Refused::Said(words)) => {
                    login.told = Some(words.into());
                    login.code.update(cx, |code, cx| code.set_busy(false, cx));
                }
            },
            cx,
        );
    }

    /// Somebody is in, unless one of `owed` is still asked for a code.
    fn entered(&mut self, owed: Vec<Factor>, cx: &mut Context<Self>) {
        if owed.is_empty() {
            self.is_in = true;
            self.tick = None;
            return;
        }
        (self.factors, self.asked) = (owed, 0);
        self.code.update(cx, |code, cx| code.clear(cx));
        self.go(Step::Second, cx);
    }

    /// Leads to the page that asks for a passkey, and waits until somebody comes back from there.
    fn ask_passkey(&mut self, cx: &mut Context<Self>) {
        let asking = self.store.read(cx).backend.clone().ask_passkey();
        self.ask(
            asking,
            |login, answer, cx| match answer {
                Ok(ceremony) => {
                    cx.open_url(&ceremony.page);
                    let entering = login.store.read(cx).backend.clone().enter_passkey(ceremony);
                    login.ask(
                        entering,
                        |login, answer, cx| match answer {
                            Ok(owed) => login.entered(owed, cx),
                            Err(refused) => login.told = Some(refused.words().into()),
                        },
                        cx,
                    );
                }
                Err(refused) => login.told = Some(refused.words().into()),
            },
            cx,
        );
    }

    /// Asks for a code to type on a device that is signed in, and waits until somebody did.
    fn ask_device(&mut self, cx: &mut Context<Self>) {
        self.request = None;
        let asking = self.store.read(cx).backend.clone().ask_other_device();
        self.ask(
            asking,
            |login, answer, cx| match answer {
                Ok(request) => {
                    login.request = Some(request.clone());
                    login.sync_tick(cx);
                    let waiting = login.store.read(cx).backend.clone().wait_for_other_device(request);
                    login.ask(
                        waiting,
                        |login, answer, cx| {
                            match answer {
                                Ok(()) => login.is_in = true,
                                Err(words) => (login.told, login.request) = (Some(words.into()), None),
                            }
                            login.sync_tick(cx);
                        },
                        cx,
                    );
                }
                Err(words) => login.told = Some(words.into()),
            },
            cx,
        );
    }

    pub fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) -> bool {
        match event.keystroke.key.as_str() {
            "escape" => {
                self.back(cx);
                true
            }
            key @ ("left" | "right" | "up" | "down") => step(key, &self.focus.clone(), window, cx).is_some(),
            _ => false,
        }
    }

    /// Goes on to `now`. Returns whether anything moves, and the step that is seen as [`pose`] says it.
    fn advance(&mut self, writes: bool, still: bool, now: Instant, cx: &App) -> (bool, (Step, f64, f64)) {
        let since = |at: Instant| now.saturating_duration_since(at).as_secs_f64();
        let pose = match self.turned {
            Some((turn, at)) if !still => pose(turn, self.step, since(at)),
            _ => (self.step, 1.0, 0.0),
        };
        self.turned = self.turned.filter(|(_, at)| !still && since(*at) < GOES + COMES);
        let time = self.at.map_or(0.0, |at| since(at).min(0.05));
        let on = |is: bool| if is { 1.0 } else { 0.0 };
        let is_going = pose.0 != self.step;
        if self.step == Step::Email || pose.0 == Step::Email {
            let is_good = is_address(self.email.read(cx).text().trim());
            self.offer.turn(is_good);
            self.hint.turn(!is_good);
        }
        // While the address goes, the button stays as it was.
        if pose.0 == Step::Email {
            let waits = self.work.is_some() || self.is_in || is_going;
            if waits && !self.waits {
                self.epoch = now;
            }
            self.waits = waits;
        } else {
            // The button of another step is only there when nothing is on its way.
            (self.waits, self.spin) = (false, 0.0);
        }
        let far = if still { 1.0 } else { time / SWAP };
        self.spin = if self.waits { (self.spin + far).min(1.0) } else { (self.spin - far).max(0.0) };
        self.lit.target = on(writes);
        self.push.target = on(self.is_down && !self.waits);
        self.over.target = on(self.is_over && !self.waits);
        self.tells.target = on(self.told.is_some());
        self.back.target = on(self.step != Step::Email && !self.is_in);
        if let Some(told) = &self.told {
            self.words = told.clone();
        }
        // The spinner turns as long as it is there.
        let mut moves = self.turned.is_some() || (self.waits || self.spin > 0.0) && pose.0 == Step::Email;
        moves |= self.offer.advance(time, still) | self.hint.advance(time, still);
        let springs = [
            (&mut self.lit, Spring::new(0.2, 0.0)),
            (&mut self.push, Spring::new(0.14, 0.0)),
            (&mut self.over, Spring::new(0.2, 0.0)),
            (&mut self.tells, Spring::new(0.36, 0.2)),
            (&mut self.back, Spring::new(0.24, 0.0)),
            (&mut self.badge, Spring::from_response(0.4, 0.58)),
        ];
        for (value, spring) in springs {
            if still {
                value.set(value.target);
            }
            value.advance(spring, time);
            moves |= value.settle(0.002, 0.02);
        }
        self.at = moves.then_some(now);
        (moves, pose)
    }

    /// The name of the app, or in a circle what the step is about.
    fn badge(&self, step: Step, light: f64, window: &Window, cx: &App) -> Div {
        let part = 1.0 - light;
        // It is pressed flat as it goes, and the next one springs up from there.
        let (wide, high, light) = if step != self.step || matches!(self.turned, Some((Turn::Back { .. }, _))) {
            (1.0 + 0.16 * part, 1.0 - 0.5 * part, 1.0 - part)
        } else {
            let left = 1.0 - self.badge.value;
            (1.0 + 0.16 * left, 1.0 - 0.5 * left, (self.badge.value * 3.0).clamp(0.0, 1.0))
        };
        let appearance = appearance(window, cx);
        let tint = cx.try_global::<Theme>().copied().unwrap_or_default().tint.resolve(appearance);
        let ink = DynamicColor::LABEL.resolve(appearance);
        let scale = f64::from(window.scale_factor());
        let paint = canvas(
            |_, _, _| {},
            move |bounds, (), window, _| {
                let side = f64::from(f32::from(bounds.size.width));
                let middle = point(side / 2.0, f64::from(BADGE) / 2.0);
                let all = Layer::new();
                all.set_bounds(rect(0.0, 0.0, side, BADGE.into()));
                all.set_position(middle);
                let symbol = match step {
                    Step::Email => None,
                    Step::Code => Some(symbols::MAIL),
                    Step::Device => Some(symbols::TV),
                    Step::Passkey => Some(symbols::KEY),
                    Step::Second => Some(symbols::LOCK),
                };
                if let Some(symbol) = symbol {
                    let circle = Layer::new();
                    circle.set_frame(rect(middle.x - middle.y, 0.0, BADGE.into(), BADGE.into()));
                    circle.set_corner_radius(middle.y);
                    circle.set_background(tint.with_alpha(0.16));
                    all.add_sublayer(&circle);
                    let icon = symbol.line(18.0, tint, scale);
                    icon.set_position(middle);
                    all.add_sublayer(&icon);
                } else {
                    let name = WORDMARK.mark(32.0, ink, scale);
                    name.set_position(middle);
                    all.add_sublayer(&name);
                }
                all.set_transform(Affine::scale(wide, high));
                all.set_opacity(light);
                uiui::paint(&all, bounds.origin, window.content_mask().bounds, window);
            },
        );
        div().flex_none().w_full().h(px(BADGE)).child(paint.size_full())
    }

    /// The large button, whose label makes room for the spinner. It is drawn as one piece, so that
    /// it can move by less than a pixel.
    fn button(
        &self,
        label: &'static str,
        act: fn(&mut Self, &mut Context<Self>),
        pop: Option<&Pop>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let (focus, place) = spot(&"go on".into(), window, cx);
        let tint = cx.try_global::<Theme>().copied().unwrap_or_default().tint.resolve(appearance(window, cx));
        let is_at = focus.is_focused(window) && window.is_focus_visible();
        let around = ring(window, cx);
        let (spin, push, over) = (self.spin, self.push.value, self.over.value);
        let turn = turns(cx.background_executor().now().saturating_duration_since(self.epoch).as_secs_f64()) * TAU;
        let whole = Layer::new();
        let (wide, high) = (f64::from(COLUMN), f64::from(LINE));
        match pop {
            Some(pop) => pop.hold(&whole, wide, high),
            None => whole.set_frame(rect(0.0, 0.0, wide, high)),
        }
        let hold = |is_down: bool| {
            cx.listener(move |login: &mut Self, _: &gpui::MouseDownEvent, _, cx| {
                login.is_down = is_down;
                cx.notify();
            })
        };
        let let_go = || {
            cx.listener(|login: &mut Self, _: &gpui::MouseUpEvent, _, cx| {
                login.is_down = false;
                cx.notify();
            })
        };
        let paint = canvas(
            |_, _, _| {},
            move |bounds, (), window, _| {
                let scale = f64::from(window.scale_factor());
                let middle = point(wide / 2.0, high / 2.0);
                let layer = |light: f64| {
                    let layer = Layer::new();
                    layer.set_bounds(rect(0.0, 0.0, wide, high));
                    layer.set_position(middle);
                    layer.set_opacity(light);
                    layer
                };
                let plate = layer(1.0);
                plate.set_corner_radius(RADIUS.into());
                plate.set_background(tint);
                // It gives way a little.
                plate.set_transform(Affine::scale(1.0 - 0.02 * push, 1.0 - 0.02 * push));
                let shade = layer(1.0);
                shade.set_corner_radius(RADIUS.into());
                shade.set_background(Color::BLACK.with_alpha((0.1 * over + 0.09 * push).clamp(0.0, 1.0) as f32));
                plate.add_sublayer(&shade);
                if spin < 1.0 {
                    let gone = ease(spin);
                    let words = layer(1.0 - gone);
                    let text = paragraph(&label.into(), LABEL, wide, 1, window);
                    let baseline = snap((high - LABEL.line_height) / 2.0 + text.baseline_in_line(), window);
                    words.add_sublayer(&fine_text_layer(
                        text.glyphs(0.0, baseline, wide, Alignment::Center),
                        Color::WHITE,
                    ));
                    if spin > 0.0 {
                        // Text that is only moved would go from pixel to pixel.
                        words.set_transform(
                            Affine::translation(0.0, ASIDE * gone).after(Affine::scale(0.99999, 0.99999)),
                        );
                    }
                    plate.add_sublayer(&words);
                }
                if spin > 0.0 {
                    let come = ease_in_out(spin);
                    let spinner = layer(come);
                    spinner.set_position(point(middle.x, middle.y - ASIDE * (1.0 - come)));
                    for (mark, light, turn) in [(SMALL.way, FAINT, 0.0), (SMALL.along, 1.0, turn)] {
                        // Twice as fine as the display, as it is turned.
                        let mark = mark.mark(SMALL.side.into(), Color::WHITE.with_alpha(light), scale * 2.0);
                        mark.set_position(middle);
                        mark.set_transform(Affine::rotation(turn));
                        spinner.add_sublayer(&mark);
                    }
                    plate.add_sublayer(&spinner);
                }
                whole.add_sublayer(&plate);
                uiui::paint(&whole, bounds.origin, window.content_mask().bounds, window);
            },
        );
        let area = div()
            .id("go on")
            .role(Role::Button)
            .aria_label(label)
            .track_focus(&focus)
            .relative()
            .size_full()
            .on_hover(cx.listener(|login, is_over: &bool, _, cx| {
                login.is_over = *is_over;
                cx.notify();
            }))
            .on_mouse_down(MouseButton::Left, hold(true))
            .on_mouse_up(MouseButton::Left, let_go())
            .on_mouse_up_out(MouseButton::Left, let_go())
            .on_click(cx.listener(move |login, _, _, cx| act(login, cx)))
            .child(place)
            .child(paint.size_full());
        div().relative().w_full().h(px(LINE)).child(area).when(is_at, |view| {
            view.child(div().absolute().inset(px(-5.0)).rounded(px(RADIUS + 5.0)).border_3().border_color(around))
        })
    }

    /// What went wrong. It pushes down what is below it.
    fn told(&self, window: &Window, cx: &App) -> Div {
        const HEIGHT: f32 = 30.0;
        let part = self.tells.value.max(0.0) as f32;
        let red = color(DynamicColor::RED, window, cx);
        div().w_full().h(px(HEIGHT * part)).flex_none().when(part > 0.0, |view| {
            view.child(
                div()
                    .pt(px(12.0))
                    .opacity(part.min(1.0))
                    .text_color(red)
                    .text_size(px(14.0))
                    .line_height(px(18.0))
                    .font_weight(FontWeight::MEDIUM)
                    .child(self.words.clone()),
            )
        })
    }

    fn write_address(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let [ground, label] =
            [DynamicColor::TERTIARY_SYSTEM_FILL, DynamicColor::LABEL].map(|own| color(own, window, cx));
        let tint = color(cx.try_global::<Theme>().copied().unwrap_or_default().tint, window, cx);
        let waits = self.waits;
        // It fades twice as fast as the label of the button.
        let field = div()
            .opacity(1.0 - 0.6 * ease((self.spin * 2.0).min(1.0)) as f32)
            .relative()
            .w_full()
            .h(px(LINE))
            .rounded(px(RADIUS))
            .bg(ground)
            .when(!waits, |view| view.child(reach(&self.email, window, cx).size_full()))
            // Nobody can write in it while the code is on its way.
            .when(waits, |view| {
                let words = div()
                    .size_full()
                    .pl(px(14.0))
                    .flex()
                    .items_center()
                    .text_left()
                    .text_size(px(15.0))
                    .text_color(label);
                view.child(words.child(div().truncate().child(self.address(cx))))
            })
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .rounded(px(RADIUS))
                    .border_2()
                    .border_color(tint)
                    .opacity(self.lit.value.clamp(0.0, 1.0) as f32),
            );
        let hint = (self.hint.light() > 0.0).then(|| {
            let ink = DynamicColor::SECONDARY_LABEL.resolve(appearance(window, cx));
            let whole = Layer::new();
            let wide = f64::from(COLUMN);
            self.hint.hold(&whole, wide, HINT.line_height);
            let paint = canvas(
                |_, _, _| {},
                move |bounds, (), window, _| {
                    let text = paragraph(
                        &t("We’ll create an account if you don’t have one yet.").into(),
                        HINT,
                        wide,
                        2,
                        window,
                    );
                    let baseline = snap(text.baseline_in_line(), window);
                    whole.add_sublayer(&fine_text_layer(text.glyphs(0.0, baseline, wide, Alignment::Center), ink));
                    uiui::paint(&whole, bounds.origin, window.content_mask().bounds, window);
                },
            );
            div().absolute().top_0().w_full().h(px(HINT.line_height as f32)).child(paint.size_full())
        });
        let button = (self.offer.light() > 0.0).then(|| {
            let button = self.button(t("Continue"), Self::send, Some(&self.offer), window, cx);
            div().absolute().top_0().w_full().child(button)
        });
        let below = div().relative().w_full().h(px(LINE)).children(hint).children(button);
        div()
            .w_full()
            .child(div().pt(px(28.0)).child(field))
            .child(div().pt(px(GAP)).child(below))
            .child(self.told(window, cx))
    }

    /// The cells, which stay where they are from one step that asks for a code to the next.
    fn cells(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        div().w_full().pt(px(28.0)).flex().justify_center().child(reach(&self.code, window, cx))
    }

    fn write_code(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let now = cx.background_executor().now();
        let left = self
            .sent
            .as_ref()
            .map_or(Duration::ZERO, |(_, at)| AGAIN.saturating_sub(now.saturating_duration_since(*at)));
        let secondary = color(DynamicColor::SECONDARY_LABEL, window, cx);
        // The word stays while the time beside it runs out.
        let (words, ink) = match left.as_secs_f64().ceil() as u64 {
            0 => (t("Resend").into(), DynamicColor::LABEL),
            seconds => (say!("Resend in {seconds}s"; seconds = seconds), DynamicColor::SECONDARY_LABEL),
        };
        let line = morph("words", words.clone()).style(PRESSED).color(ink.resolve(appearance(window, cx)));
        let again = who::quiet_plate("again", words, window, cx).px(px(6.0)).child(line).on_click(cx.listener(
            move |login, _, _, cx| {
                if left.is_zero() {
                    login.send(cx);
                }
            },
        ));
        let again = div()
            .w_full()
            .h(px(32.0))
            .flex()
            .items_center()
            .justify_center()
            .text_size(px(14.0))
            .line_height(px(20.0))
            .text_color(secondary)
            .child(t("Didn’t receive a code?"))
            .child(again);
        div().w_full().pt(px(18.0)).child(again)
    }

    fn write_second(&self, window: &mut Window, cx: &mut Context<Self>) -> Option<Div> {
        (self.factors.len() > 1).then(|| {
            let other = who::quiet("other factor", t("Use Another Authenticator"), window, cx).text_size(px(14.0));
            div().pt(px(18.0)).flex().justify_center().child(other.on_click(cx.listener(|login, _, _, cx| {
                if login.work.is_none() {
                    login.asked = (login.asked + 1) % login.factors.len();
                    login.told = None;
                    login.code.update(cx, |code, cx| code.clear(cx));
                    login.is_fresh = true;
                    cx.notify();
                }
            })))
        })
    }

    fn show_passkey(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let part = if !self.waits_on(Step::Passkey) {
            ("again", self.button(t("Try Again"), Self::ask_passkey, None, window, cx))
        } else {
            ("waits", Self::waits(t("Waiting for your browser…"), window, cx))
        };
        div().w_full().pt(px(28.0)).child(flow("passkey").w_full().items([part])).child(self.told(window, cx))
    }

    /// Whether `step` waits for something, or did so when it began to go.
    fn waits_on(&self, step: Step) -> bool {
        if step == self.step { self.work.is_some() || self.is_in } else { self.waited }
    }

    /// A line that says what this waits for.
    fn waits(words: impl Into<SharedString>, window: &Window, cx: &App) -> Div {
        let ink = DynamicColor::SECONDARY_LABEL;
        div()
            .w_full()
            .h(px(LINE))
            .flex()
            .items_center()
            .justify_center()
            .gap(px(8.0))
            .child(SMALL.sized(16.0, color(ink, window, cx)))
            .child(morph("waits", words).style(HINT).color(ink.resolve(appearance(window, cx))))
    }

    fn show_device(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let (code, ink, about) = match &self.request {
            Some(request) => {
                let left = request.left().as_secs();
                let time = format!("{}:{:02}", left / 60, left % 60);
                (
                    request.code.clone(),
                    DynamicColor::LABEL,
                    say!("Waiting for approval · the code expires in {time}"; time = time),
                )
            }
            None => ("····-····".into(), DynamicColor::TERTIARY_LABEL, t("One moment…").into()),
        };
        // Without a code and without a question there was an answer nobody wants.
        let is_over = self.request.is_none() && !self.waits_on(Step::Device);
        let part = if is_over {
            ("again", self.button(t("Get a New Code"), Self::ask_device, None, window, cx))
        } else {
            let code = heading(code, PAGE_TITLE.tabular().tracking(0.04), ink, window);
            let code = flow("code")
                .items_center()
                .w_full()
                .items([(SharedString::from(if self.request.is_some() { "code" } else { "none" }), code)]);
            ("waits", div().w_full().child(code).child(Self::waits(about, window, cx)))
        };
        div().w_full().pt(px(28.0)).child(flow("device").w_full().items([part])).child(self.told(window, cx))
    }
}

impl Render for Login {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (now, still) = (cx.background_executor().now(), cx.reduce_motion());
        let writes = self.email.focus_handle(cx).is_focused(window) && self.work.is_none() && self.step == Step::Email;
        let (moves, (step, light, rise)) = self.advance(writes, still, now, cx);
        if moves {
            window.request_animation_frame();
        }
        if step == self.step {
            self.waited = self.waits_on(step);
        }
        if self.is_fresh && step == self.step {
            self.is_fresh = false;
            let focus = match step {
                Step::Email => self.email.focus_handle(cx),
                Step::Code | Step::Second => self.code.focus_handle(cx),
                Step::Device | Step::Passkey => self.focus.clone(),
            };
            window.focus(&focus, cx);
        }
        let (title, about) = match step {
            Step::Email => (t("Welcome to Polarity"), t("Sign in or sign up to get started.").to_owned()),
            Step::Code => {
                let email = self.sent.as_ref().map(|(email, _)| email.as_str()).unwrap_or_default();
                (
                    t("We’ve emailed you a verification code"),
                    say!("Please enter the code we sent to {email}."; email = email),
                )
            }
            Step::Device => (
                t("Sign in with another device"),
                t("On a device that is signed in, open the account settings and enter this code.").to_owned(),
            ),
            Step::Passkey => (
                t("Sign in with a passkey"),
                t("Your browser opens a page that asks for it. Come back here after that.").to_owned(),
            ),
            Step::Second => {
                let about = match self.factors.get(self.asked).filter(|_| self.factors.len() > 1) {
                    Some(factor) => say!("Enter the code that {name} shows."; name = factor.name),
                    None => t("Enter the code that your authenticator app shows.").to_owned(),
                };
                (t("One more code"), about)
            }
        };
        let keeps_cells =
            matches!(self.turned, Some((Turn::From { step, .. }, _)) if step.asks_code() && self.step.asks_code());
        let secondary = color(DynamicColor::SECONDARY_LABEL, window, cx);
        let words = div()
            .w_full()
            .flex()
            .flex_col()
            .items_center()
            .child(div().pt(px(20.0)).child(heading(title, HEAD, DynamicColor::LABEL, window)))
            .child(
                div().pt(px(6.0)).w_full().text_size(px(15.0)).line_height(px(22.0)).text_color(secondary).child(about),
            );
        let content = match step {
            Step::Email => div().w_full().child(words).child(self.write_address(window, cx)).into_any_element(),
            Step::Device => div().w_full().child(words).child(self.show_device(window, cx)).into_any_element(),
            Step::Passkey => div().w_full().child(words).child(self.show_passkey(window, cx)).into_any_element(),
            Step::Code | Step::Second => {
                let below = match step {
                    Step::Code => Some(self.write_code(window, cx)),
                    _ => self.write_second(window, cx),
                };
                // From one step that asks for a code to the next, the cells stay and only what is around them
                // goes and comes. The step is an empty item of its own, so that they glide to their new place
                // as it changes.
                let goes = |part: Div| {
                    part.relative().when(keeps_cells, |part| part.top(px(rise as f32)).opacity(light as f32))
                };
                flow("asks for a code")
                    .w_full()
                    .keeps_size()
                    .item("words", goes(words))
                    .item("cells", self.cells(window, cx))
                    .item("told", self.told(window, cx))
                    .item("below", goes(below.unwrap_or_else(div)))
                    .item(SharedString::from(format!("{step:?}")), div())
                    .into_any_element()
            }
        };
        let body = div().w_full().child(content);
        let body = if keeps_cells { body } else { body.relative().top(px(rise as f32)).opacity(light as f32) };
        let opening = if matches!(self.turned, Some((Turn::Opens, _))) { light as f32 } else { 1.0 };
        let badge = self.badge(step, light, window, cx).opacity(opening);
        let quiet = |id: &'static str, words: &'static str, window: &mut Window, cx: &mut Context<Self>| {
            who::quiet(id, words, window, cx).text_size(px(13.0))
        };
        // They go and come with the step they belong to.
        let device = (step == Step::Email).then(|| {
            quiet("device", t("Sign In with Another Device"), window, cx).opacity(light as f32).on_click(cx.listener(
                |login, _, _, cx| {
                    if login.work.is_none() && login.step == Step::Email {
                        login.go(Step::Device, cx);
                        login.ask_device(cx);
                    }
                },
            ))
        });
        let passkey = (step == Step::Email && has_passkeys()).then(|| {
            quiet("passkey", t("Sign In with a Passkey"), window, cx).opacity(light as f32).on_click(cx.listener(
                |login, _, _, cx| {
                    if login.work.is_none() && login.step == Step::Email {
                        login.go(Step::Passkey, cx);
                        login.ask_passkey(cx);
                    }
                },
            ))
        });
        let others = div().flex().items_center().children(passkey).children(device);
        let links = div()
            .flex()
            .items_center()
            .child(quiet("not now", t("Not Now"), window, cx).on_click(cx.listener(|login, _, _, cx| login.leave(cx))))
            .child(quiet("privacy", t("Privacy"), window, cx).on_click(|_, _, cx| cx.open_url(PRIVACY)))
            .child(quiet("terms", t("Terms"), window, cx).on_click(|_, _, cx| cx.open_url(TERMS)));
        let back = self.back.value.clamp(0.0, 1.0) as f32;
        let back = (back > 0.0).then(|| {
            quiet::tool("login back", symbols::BACK, t("Back"), window, cx)
                .absolute()
                .top(px((BAR - quiet::TOOL) / 2.0))
                .left(px(title_bar::before().max(16.0)))
                // The window is dragged at what is below.
                .occlude()
                .opacity(back)
                .on_click(cx.listener(|login, _, _, cx| login.back(cx)))
        });
        div()
            .size_full()
            .relative()
            .track_focus(&self.focus)
            .bg(color(DynamicColor::SYSTEM_BACKGROUND, window, cx))
            .on_mouse_down(
                MouseButton::Navigate(NavigationDirection::Back),
                cx.listener(|login, _, _, cx| login.back(cx)),
            )
            .child(title_bar::drags("drag").absolute().top_0().left_0().w_full().h(px(BAR)))
            .child(
                div().size_full().pb(px(40.0)).flex().items_center().justify_center().child(
                    div()
                        .w(px(COLUMN))
                        .h(px(STAGE))
                        .flex()
                        .flex_col()
                        .items_center()
                        .text_center()
                        .child(badge)
                        .child(body),
                ),
            )
            .child(
                div()
                    .absolute()
                    .bottom(px(22.0))
                    .w_full()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(4.0))
                    .child(others)
                    .child(links),
            )
            .children(back)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_address_has_a_name_and_a_place() {
        for good in ["ada@example.com", "a.b+c@mail.example.co"] {
            assert!(is_address(good), "{good}");
        }
        for bad in [
            "",
            "ada",
            "ada@example",
            "ada@example.c",
            "@example.com",
            "ada@.com",
            "a da@example.com",
            "ada@b@example.com",
        ] {
            assert!(!is_address(bad), "{bad}");
        }
    }

    #[test]
    fn the_button_comes_up_quickly_and_swells_before_it_rests() {
        let mut pop = Pop::at(false);
        pop.turn(true);
        let (mut most, mut time, mut full) = (0.0_f64, 0.0, 0.0);
        while pop.advance(1.0 / 480.0, false) {
            time += 1.0 / 480.0;
            most = most.max(pop.size.value);
            if full == 0.0 && pop.light() == 1.0 {
                full = time;
            }
            assert!(time < 1.0, "it rests");
        }
        assert!((0.06..0.12).contains(&full), "{full}");
        assert!((1.005..1.025).contains(&most), "{most}");
        assert_eq!((pop.light.value, pop.size.value), (1.0, 1.0));
    }

    #[test]
    fn the_spinner_never_jumps_or_turns_back() {
        let mut before = turns(0.0);
        for step in 1..=4 * 480 {
            let now = turns(f64::from(step) / 480.0);
            assert!((0.0..0.02).contains(&(now - before)), "at {step}");
            before = now;
        }
        assert!((turns(3.0) - turns(2.0) - 2.0).abs() < 1e-9);
    }

    #[test]
    fn one_step_goes_before_the_next_one_comes() {
        let seen = |time| pose(Turn::From { step: Step::Email, light: 1.0, rise: 0.0 }, Step::Code, time);
        assert_eq!(seen(0.0), (Step::Email, 1.0, 0.0));
        assert_eq!((seen(GOES * 0.99).0, seen(GOES).0, seen(GOES).1), (Step::Email, Step::Code, 0.0));
        assert_eq!(seen(GOES + COMES), (Step::Code, 1.0, 0.0));
        let first = pose(Turn::Opens, Step::Email, 0.0);
        assert_eq!(first, (Step::Email, 0.0, RISE), "there is nothing before the first one");
    }

    #[test]
    fn a_step_that_only_began_to_go_comes_back_from_there() {
        let (step, light, rise) =
            pose(Turn::From { step: Step::Email, light: 1.0, rise: 0.0 }, Step::Device, GOES / 2.0);
        let (back, again, lower) = pose(Turn::Back { light, rise }, Step::Email, 0.0);
        assert_eq!((step, back), (Step::Email, Step::Email));
        assert!((light - again).abs() < 1e-9 && (rise - lower).abs() < 1e-9, "{light} {again}, {rise} {lower}");
        assert_eq!(pose(Turn::Back { light, rise }, Step::Email, COMES), (Step::Email, 1.0, 0.0));
    }
}
