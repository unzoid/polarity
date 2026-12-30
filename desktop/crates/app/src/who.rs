//! Asks who is watching, and for the PIN of whoever has one.

use crate::avatar::face;
use crate::brand::WORDMARK;
use crate::design::{DISPLAY, TITLE, appearance, color, focus as ring, heading};
use crate::faces::{Carried, Faces};
use crate::scroll::Scroll;
use crate::spinner::SMALL;
use crate::steer::{spot, steer, step};
use crate::store::Store;
use gpui::{
    App, Bounds, Context, Div, Entity, EventEmitter, FocusHandle, Focusable, FontWeight, KeyDownEvent, MouseButton,
    Pixels, Role, SharedString, Stateful, Task, Window, WindowControlArea, canvas, div, prelude::*, px,
};
use polarity_backend::household::{Household, No, Viewer};
use polarity_backend::say;
use polarity_backend::words::t;
use std::cell::RefCell;
use std::rc::Rc;
use std::time::Instant;
use uiui::Symbol;
use uiui::animation::{Animated, Spring, ease};
use uiui::color::Color;
use uiui::colors::DynamicColor;
use uiui::flow::{Flow, flow, opens, travels};
use uiui::geometry::{Affine, point, rect};
use uiui::layer::{Layer, Shadow, ShadowPlacement};

const FACE: f32 = 128.0;
/// The same above the digits of a PIN.
const ASKED: f32 = 84.0;
/// Between that face and the words below it.
const ABOVE: f32 = 18.0;
const TILE: f32 = 156.0;
const GAP: f32 = 22.0;
/// What is seen around a tile, as the shadow of a face and the ring are.
const AROUND: f32 = 32.0;
/// How much larger a face is below the mouse, and while it is pressed.
const GROWN: f64 = 0.09;
const PRESSED: f64 = -0.04;
const KEY: f32 = 66.0;
const DIGITS: usize = 4;
const ADD: &str = "add a viewer";
/// How long the dots shake after a wrong PIN, how far, and how often.
const SHAKE: f64 = 0.36;
const FAR: f64 = 11.0;
const TIMES: f64 = 3.0;
const DOT: f64 = 14.0;
/// How far a step moves aside for the other one.
const RISE: f32 = 14.0;

pub enum Said {
    /// Somebody was let in.
    Opened,
    /// Whoever watched before goes on.
    Never,
    Add,
    SignOut,
}

enum Step {
    Pick,
    Pin { viewer: Viewer, digits: String },
}

/// The way of one face from its place among the others to the one above the digits, and back.
#[derive(Default)]
struct Asked {
    viewer: Option<Viewer>,
    /// From 0, among the others, to 1.
    way: Animated,
    at: Option<Instant>,
    places: Rc<RefCell<[Option<Bounds<Pixels>>; 2]>>,
}

/// How much of something is seen `way` along, when it comes between two points of the way.
fn ramp(way: f64, from: f64, to: f64) -> f32 {
    ease(((way - from) / (to - from)).clamp(0.0, 1.0)) as f32
}

pub struct Who {
    store: Entity<Store>,
    household: Option<Rc<Household>>,
    /// The sheet for somebody new comes out of one of them.
    faces: Entity<Faces>,
    focus: FocusHandle,
    step: Step,
    /// Whether somebody is let in already, and only wants to change that.
    is_in: bool,
    told: Option<SharedString>,
    shaken: Option<Instant>,
    work: Option<Task<()>>,
    /// What the arrow keys begin at once it is drawn.
    first: Option<SharedString>,
    asked: Asked,
    /// How full each dot of the PIN is.
    dots: [Animated; DIGITS],
    dotted: Option<Instant>,
    /// Who was chosen, and whether their face goes on without this page.
    chosen: Option<String>,
    is_given: bool,
}

impl EventEmitter<Said> for Who {}

impl Focusable for Who {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

/// How a face answers to the mouse.
#[derive(Default)]
struct Feel {
    is_over: bool,
    is_down: bool,
    size: Animated,
    /// How bright its name is, from 0 to 1.
    light: Animated,
    at: Option<Instant>,
}

impl Feel {
    /// Goes on to `now`, and returns whether it still moves.
    fn advance(&mut self, is_at: bool, still: bool, now: Instant) -> bool {
        let time = self.at.map_or(0.0, |at| now.saturating_duration_since(at).as_secs_f64().min(0.05));
        let is_lit = self.is_over || is_at;
        self.light.target = if is_lit { 1.0 } else { 0.0 };
        self.size.target = if self.is_down {
            PRESSED
        } else if is_lit {
            GROWN
        } else {
            0.0
        };
        if still {
            (self.size, self.light) = (Animated::at(0.0), Animated::at(self.light.target));
        }
        self.size.advance(Spring::from_response(0.34, 0.68), time);
        self.light.advance(Spring::from_response(0.24, 1.0), time);
        let moves = self.size.settle(0.0004, 0.004) | self.light.settle(0.004, 0.04);
        self.at = moves.then_some(now);
        moves
    }
}

fn tile_of(id: &str) -> SharedString {
    format!("viewer {id}").into()
}

/// The place of a new one: a plate with a plus, as bright as `light` says.
fn add(light: f64, scale: f64, window: &Window, cx: &App) -> Layer {
    let appearance = appearance(window, cx);
    let side = f64::from(FACE);
    let whole = Layer::new();
    whole.set_frame(rect(0.0, 0.0, side, side));
    for (fill, seen) in [(DynamicColor::TERTIARY_SYSTEM_FILL, 1.0), (DynamicColor::SYSTEM_FILL, light)] {
        let plate = Layer::new();
        plate.set_frame(rect(0.0, 0.0, side, side));
        plate.set_corner_radius(side / 2.0);
        plate.set_background(fill.resolve(appearance));
        plate.set_opacity(seen);
        whole.add_sublayer(&plate);
    }
    let ink = DynamicColor::LABEL.resolve(appearance);
    let plus = Symbol::PLUS.mark(34.0, ink.with_alpha(0.55 + 0.4 * light as f32), window.scale_factor().into());
    plus.set_position(point(side / 2.0, side / 2.0));
    whole.add_sublayer(&plus);
    whole.set_transform(Affine::scale(scale, scale));
    whole
}

fn left(seconds: u64) -> SharedString {
    match seconds {
        0 => t("That is not the PIN.").into(),
        1..60 => say!("Too many tries. Wait {seconds} seconds."; seconds = seconds).into(),
        _ => say!("Too many tries. Wait {} minutes.", seconds.div_ceil(60)).into(),
    }
}

impl Who {
    pub fn new(store: Entity<Store>, is_in: bool, cx: &mut Context<Self>) -> Self {
        cx.observe(&store, |who, store, cx| {
            let changed = {
                let next = &store.read(cx).household;
                if who.household.as_deref() == next.as_ref() {
                    false
                } else {
                    let before = std::mem::replace(&mut who.household, next.as_ref().cloned().map(Rc::new));
                    let is_new = |viewer: &&Viewer| {
                        before.iter().all(|before| before.viewers.iter().all(|known| known.id != viewer.id))
                    };
                    let new = who.household.iter().flat_map(|now| &now.viewers).rfind(is_new);
                    if let Some(new) = new.map(|viewer| tile_of(&viewer.id)) {
                        who.faces.update(cx, |faces, _| faces.welcome(ADD.into(), new));
                    }
                    true
                }
            };
            if changed {
                cx.notify();
            }
        })
        .detach();
        let backend = store.read(cx).backend.clone();
        backend.spawn(backend.clone().refresh_viewers());
        let household = store.read(cx).household.as_ref().cloned().map(Rc::new);
        let first = household
            .as_ref()
            .and_then(|household| household.viewer().or(household.viewers.first()))
            .map_or(ADD.into(), |viewer| tile_of(&viewer.id));
        Self {
            store,
            household,
            faces: cx.new(|_| Faces::default()),
            focus: cx.focus_handle(),
            step: Step::Pick,
            is_in,
            told: None,
            shaken: None,
            work: None,
            first: Some(first),
            asked: Asked::default(),
            dots: Default::default(),
            dotted: None,
            chosen: None,
            is_given: false,
        }
    }

    fn pick(&mut self, viewer: &Viewer, cx: &mut Context<Self>) {
        if self.work.is_some() || !matches!(self.step, Step::Pick) {
            return;
        }
        self.told = None;
        if viewer.has_pin {
            self.asked.viewer = Some(viewer.clone());
            self.step = Step::Pin { viewer: viewer.clone(), digits: String::new() };
            self.first = Some("digit 1".into());
            cx.notify();
        } else {
            self.open(viewer.id.clone(), None, cx);
        }
    }

    fn open(&mut self, id: String, pin: Option<String>, cx: &mut Context<Self>) {
        let backend = self.store.read(cx).backend.clone();
        self.chosen = Some(id.clone());
        let work = backend.spawn(backend.clone().open_viewer(id, pin));
        self.work = Some(cx.spawn(async move |who, cx| {
            let answer = work.await;
            who.update(cx, |who, cx| {
                who.work = None;
                match answer {
                    Ok(Ok(())) => cx.emit(Said::Opened),
                    Ok(Err(No::Pin(seconds))) => {
                        who.told = Some(left(seconds));
                        who.shaken = Some(cx.background_executor().now());
                    }
                    Ok(Err(No::Said(words))) => who.told = Some(words.into()),
                    Err(_) => {}
                }
                if let Step::Pin { digits, .. } = &mut who.step {
                    digits.clear();
                }
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    /// Gives away the face of whoever was chosen, with where it is. It is not seen here any more.
    pub fn give_face(&mut self, cx: &mut Context<Self>) -> Option<(&'static str, Bounds<Pixels>)> {
        let chosen = self.chosen.as_ref()?;
        let household = self.store.read(cx).household.as_ref()?;
        let avatar = household.viewers.iter().find(|viewer| viewer.id == *chosen)?.avatar;
        let place = self.asked.places.borrow()[usize::from(matches!(self.step, Step::Pin { .. }))]?;
        self.is_given = true;
        cx.notify();
        Some((avatar, place))
    }

    /// A digit, or `None` to take the last one back.
    fn digit(&mut self, digit: Option<char>, cx: &mut Context<Self>) {
        let Step::Pin { viewer, digits } = &mut self.step else { return };
        if self.work.is_some() {
            return;
        }
        match digit {
            Some(digit) if digits.len() < DIGITS => digits.push(digit),
            Some(_) => {}
            None => drop(digits.pop()),
        }
        self.told = None;
        if digits.len() == DIGITS {
            let (id, pin) = (viewer.id.clone(), digits.clone());
            // The answer can be there with the next frame, and this one was pressed as well.
            let last = &mut self.dots[DIGITS - 1];
            last.value = last.value.max(0.7);
            self.open(id, Some(pin), cx);
        }
        cx.notify();
    }

    /// Goes one step back. Returns whether there was one.
    pub fn back(&mut self, cx: &mut Context<Self>) -> bool {
        match &self.step {
            Step::Pin { viewer, .. } => {
                self.first = Some(tile_of(&viewer.id));
                (self.step, self.told, self.work) = (Step::Pick, None, None);
                cx.notify();
            }
            Step::Pick if self.is_in => cx.emit(Said::Never),
            Step::Pick => return false,
        }
        true
    }

    pub fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let key = event.keystroke.key.as_str();
        match key {
            "escape" => self.back(cx),
            "backspace" => {
                self.digit(None, cx);
                true
            }
            "left" | "right" | "up" | "down" => {
                let focus = self.focus.clone();
                step(key, &focus, window, cx).is_some() || steer(&mut Scroll::default(), "down", &focus, window, cx)
            }
            _ => match key.parse::<u8>() {
                Ok(digit @ 0..=9) => {
                    self.digit(Some(char::from(b'0' + digit)), cx);
                    true
                }
                _ => false,
            },
        }
    }

    /// Has the plus go along to a sheet, where it is a face.
    pub fn carry(&self, window: &Window, cx: &mut App) -> Option<Carried> {
        let looks = [0.0, 1.0].map(|light| add(light, 1.0, window, cx));
        Carried::new(&self.faces, ADD.into(), Some((looks, FACE.into())), crate::viewer::HEAD, window, cx)
    }

    /// Something round to press, with a ring around it when the arrow keys are at it.
    fn round(
        &mut self,
        id: SharedString,
        label: SharedString,
        side: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (Stateful<Div>, bool) {
        let (focus, place) = spot(&id, window, cx);
        if self.first.as_ref() == Some(&id) {
            self.first = None;
            window.focus(&focus, cx);
        }
        let ring = ring(window, cx);
        // The ring stands off, so that it is seen beside every colour.
        // A face grows below it.
        let off = if side == FACE { 6.0 + FACE * GROWN as f32 / 2.0 } else { 6.0 };
        let is_at = focus.is_focused(window) && window.is_focus_visible();
        let around = div().absolute().inset(px(-off)).rounded_full().border_3();
        let around = around.when(is_at, |view| view.border_color(ring));
        let button = div()
            .id(id)
            .role(Role::Button)
            .aria_label(label)
            .track_focus(&focus)
            .relative()
            .flex_none()
            .size(px(side))
            .rounded_full()
            .flex()
            .items_center()
            .justify_center()
            .child(place)
            .child(around);
        (button, is_at)
    }

    /// A face with a name below it. `viewer` is nobody for a new one.
    fn tile(
        &mut self,
        id: SharedString,
        name: SharedString,
        viewer: Option<&Viewer>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (Stateful<Div>, Div) {
        let feel = window.use_keyed_state((gpui::ElementId::from(id.clone()), "feel"), cx, |_, _| Feel::default());
        let label = match viewer {
            Some(viewer) if viewer.has_pin => say!("{name}, has a PIN"; name = name).into(),
            _ => name.clone(),
        };
        let (button, is_at) = self.round(id.clone(), label, FACE, window, cx);
        let (now, still) = (cx.background_executor().now(), cx.reduce_motion());
        let (grown, light) = feel.update(cx, |feel, _| {
            if feel.advance(is_at, still, now) {
                window.request_animation_frame();
            }
            (feel.size.value, feel.light.value.clamp(0.0, 1.0))
        });
        let own = viewer.map(|viewer| viewer.avatar);
        // The one that is asked for a PIN is drawn on its way.
        let is_asked = self.asked.way.value > 0.0
            && viewer.map(|viewer| &viewer.id) == self.asked.viewer.as_ref().map(|viewer| &viewer.id);
        let is_chosen = viewer.is_some_and(|viewer| self.chosen.as_ref() == Some(&viewer.id));
        let is_elsewhere = is_asked || is_chosen && self.is_given || self.faces.read(cx).hides(&id);
        let faces = self.faces.clone();
        let places = (is_asked || is_chosen).then(|| self.asked.places.clone());
        let paint = canvas(
            move |bounds, _, _| {
                if let Some(places) = places {
                    places.borrow_mut()[0] = Some(bounds.dilate(px((f64::from(FACE) * grown / 2.0) as f32)));
                }
            },
            move |bounds, (), window, cx| {
                let at = bounds.dilate(px((f64::from(FACE) * grown / 2.0) as f32));
                faces.update(cx, |faces, _| faces.note(&id, at, light, now));
                if is_elsewhere {
                    return;
                }
                let layer = match own {
                    Some(avatar) => face(avatar, FACE.into(), 1.0 + grown, window, cx),
                    None => add(light, 1.0 + grown, window, cx),
                };
                let shadow = Layer::new();
                shadow.set_frame(rect(0.0, 0.0, FACE.into(), FACE.into()));
                shadow.set_corner_radius(f64::from(FACE) / 2.0);
                shadow.set_shadow(Shadow {
                    color: Color::BLACK,
                    opacity: 0.4 * light,
                    radius: 18.0,
                    offset: point(0.0, 10.0),
                    placement: ShadowPlacement::Around,
                });
                let all = Layer::new();
                all.add_sublayer(&shadow);
                all.add_sublayer(&layer);
                uiui::paint(&all, bounds.origin, window.content_mask().bounds, window);
            },
        );
        let press = |feel: &Entity<Feel>, is_down: bool| {
            let feel = feel.clone();
            move |cx: &mut App| {
                feel.update(cx, |feel, cx| {
                    if feel.is_down != is_down {
                        feel.is_down = is_down;
                        cx.notify();
                    }
                })
            }
        };
        let (down, up, out) = (press(&feel, true), press(&feel, false), press(&feel, false));
        let button = button
            .child(paint.absolute().inset_0())
            .on_hover(move |is_over, _, cx| {
                feel.update(cx, |feel, cx| {
                    feel.is_over = *is_over;
                    cx.notify();
                })
            })
            .on_mouse_down(MouseButton::Left, move |_, _, cx| down(cx))
            .on_mouse_up(MouseButton::Left, move |_, _, cx| up(cx))
            .on_mouse_up_out(MouseButton::Left, move |_, _, cx| out(cx));
        let ink = color(DynamicColor::LABEL, window, cx);
        let words = div()
            .max_w_full()
            .truncate()
            .text_size(px(17.0))
            .font_weight(FontWeight::MEDIUM)
            .text_color(ink.opacity(0.6 + 0.4 * light as f32))
            .child(name);
        (button, words)
    }

    fn below(face: Stateful<Div>, words: Div) -> Div {
        div().w(px(TILE)).flex().flex_col().items_center().gap(px(14.0)).child(face).child(words)
    }

    fn faces(&mut self, household: &Household, window: &mut Window, cx: &mut Context<Self>) -> Flow {
        let wide = px(6.0 * TILE + 5.0 * GAP).min(window.viewport_size().width);
        let mut row = flow("faces").flex_row().flex_wrap().justify_center().gap(px(GAP)).w(wide).draws_beyond(AROUND);
        for viewer in &household.viewers {
            let (own, name) = (viewer.clone(), SharedString::from(viewer.name.clone()));
            let (face, words) = self.tile(tile_of(&viewer.id), name, Some(viewer), window, cx);
            let face = face.on_click(cx.listener(move |who, _, _, cx| who.pick(&own, cx)));
            let mut tile = Self::below(face, words);
            if viewer.has_pin {
                tile = tile
                    .child(div().mt(px(-8.0)).child(crate::symbols::LOCK.icon(12.0, DynamicColor::SECONDARY_LABEL)));
            }
            row = row.item(tile_of(&viewer.id), tile);
        }
        if household.is_open_to_all() {
            let (face, words) = self.tile(ADD.into(), t("Add Profile").into(), None, window, cx);
            row = row.item(ADD, Self::below(face.on_click(cx.listener(|_, _, _, cx| cx.emit(Said::Add))), words));
        }
        row
    }

    fn dots(&mut self, count: usize, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let (now, still) = (cx.background_executor().now(), cx.reduce_motion());
        let part = self.shaken.map_or(1.0, |since| now.saturating_duration_since(since).as_secs_f64() / SHAKE);
        let aside = if part < 1.0 && !still {
            window.request_animation_frame();
            (part * TIMES * std::f64::consts::TAU).sin() * FAR * (1.0 - part)
        } else {
            self.shaken = None;
            0.0
        };
        let time = self.dotted.map_or(0.0, |at| now.saturating_duration_since(at).as_secs_f64().min(0.05));
        let mut moves = false;
        for (index, dot) in self.dots.iter_mut().enumerate() {
            dot.target = if index < count { 1.0 } else { 0.0 };
            if still {
                dot.set(dot.target);
            }
            dot.advance(opens(), time);
            moves |= dot.settle(0.002, 0.02);
        }
        self.dotted = moves.then_some(now);
        if moves {
            window.request_animation_frame();
        }
        let ink = DynamicColor::LABEL.resolve(appearance(window, cx));
        let line = color(DynamicColor::TERTIARY_LABEL, window, cx);
        let dots = self.dots.map(|dot| {
            let full = dot.value.max(0.0);
            let paint = canvas(
                |_, _, _| {},
                move |bounds, (), window, _| {
                    // It fills from its middle.
                    let dot = Layer::new();
                    dot.set_frame(rect(0.0, 0.0, DOT, DOT));
                    dot.set_corner_radius(DOT / 2.0);
                    dot.set_background(ink);
                    dot.set_transform(Affine::scale(full, full));
                    uiui::paint(&dot, bounds.origin, window.content_mask().bounds, window);
                },
            );
            div()
                .relative()
                .size(px(DOT as f32))
                .rounded_full()
                .border_2()
                .border_color(line)
                .child(paint.absolute().inset(px(-2.0)))
        });
        div().relative().left(px(aside as f32)).flex().gap(px(18.0)).children(dots)
    }

    fn pad(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        const LABELS: [&str; 10] = ["0", "1", "2", "3", "4", "5", "6", "7", "8", "9"];
        const IDS: [&str; 10] = [
            "digit 0", "digit 1", "digit 2", "digit 3", "digit 4", "digit 5", "digit 6", "digit 7", "digit 8",
            "digit 9",
        ];
        let [ground, hover] =
            [DynamicColor::TERTIARY_SYSTEM_FILL, DynamicColor::SYSTEM_FILL].map(|fill| color(fill, window, cx));
        let press = color(DynamicColor::QUATERNARY_LABEL, window, cx);
        let mut pad = div().flex().flex_col().gap(px(14.0));
        for row in ["123", "456", "789", " 0<"] {
            let mut line = div().flex().gap(px(18.0));
            for letter in row.chars() {
                line = match letter {
                    ' ' => line.child(div().size(px(KEY))),
                    '<' => {
                        let (key, _) = self.round("digit back".into(), t("Delete").into(), KEY, window, cx);
                        let key = key
                            .hover(move |style| style.bg(ground))
                            .active(move |style| style.bg(press))
                            .child(crate::symbols::BACK.icon(17.0, DynamicColor::LABEL));
                        line.child(key.on_click(cx.listener(|who, _, _, cx| who.digit(None, cx))))
                    }
                    _ => {
                        let index = (letter as u8 - b'0') as usize;
                        let label = SharedString::new_static(LABELS[index]);
                        let (key, _) = self.round(SharedString::new_static(IDS[index]), label.clone(), KEY, window, cx);
                        let key = key
                            .bg(ground)
                            .hover(move |style| style.bg(hover))
                            .active(move |style| style.bg(press))
                            .text_size(px(26.0))
                            .font_weight(FontWeight::MEDIUM)
                            .child(label);
                        line.child(key.on_click(cx.listener(move |who, _, _, cx| who.digit(Some(letter), cx))))
                    }
                };
            }
            pad = pad.child(line);
        }
        pad
    }
}

/// Words at the edge of the page that can be pressed.
pub fn quiet(id: &'static str, words: &'static str, window: &mut Window, cx: &mut App) -> Stateful<Div> {
    quiet_plate(id, words, window, cx).child(words)
}

/// The same with nothing in it yet.
pub fn quiet_plate(
    id: &'static str,
    words: impl Into<SharedString>,
    window: &mut Window,
    cx: &mut App,
) -> Stateful<Div> {
    let [secondary, label] = [DynamicColor::SECONDARY_LABEL, DynamicColor::LABEL].map(|ink| color(ink, window, cx));
    let (focus, place) = spot(&id.into(), window, cx);
    let ring = ring(window, cx);
    div()
        .id(id)
        .role(Role::Button)
        .aria_label(words)
        .track_focus(&focus)
        .relative()
        .px(px(14.0))
        .py(px(6.0))
        .rounded_full()
        .border_2()
        .focus_visible(move |style| style.border_color(ring))
        .text_size(px(15.0))
        .line_height(px(20.0))
        .font_weight(FontWeight::MEDIUM)
        .text_color(secondary)
        .hover(move |style| style.text_color(label))
        .child(place)
}

impl Who {
    /// Goes on with the way of the face, and returns how far it is.
    fn go_on(&mut self, window: &Window, cx: &App) -> f64 {
        let now = cx.background_executor().now();
        let asked = &mut self.asked;
        asked.way.target = if matches!(self.step, Step::Pin { .. }) { 1.0 } else { 0.0 };
        if cx.reduce_motion() {
            asked.way.set(asked.way.target);
        }
        let time = asked.at.map_or(0.0, |at| now.saturating_duration_since(at).as_secs_f64().min(0.05));
        asked.way.advance(travels(), time);
        let moves = asked.way.settle(0.0005, 0.005);
        asked.at = moves.then_some(now);
        if moves {
            window.request_animation_frame();
        }
        asked.way.value
    }

    /// What went wrong, or that something is on its way.
    fn told(&self, window: &Window, cx: &App) -> Div {
        let secondary = color(DynamicColor::SECONDARY_LABEL, window, cx);
        let words = self.told.clone().map(|told| (told.clone(), div().child(told).into_any_element()));
        let waits = self.work.is_some().then(|| ("waits".into(), SMALL.sized(20.0, secondary).into_any_element()));
        let told = flow("told").size_full().items_center().justify_center().keeps_size().items(words.or(waits));
        div().h(px(22.0)).w(px(420.0)).text_size(px(15.0)).text_color(secondary).child(told)
    }

    fn pick_page(&mut self, household: &Household, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let words = if household.viewers.is_empty() { t("Who Will Watch Here?") } else { t("Who’s Watching?") };
        let is_in = self.is_in;
        // Nobody leaves their own limit by signing out.
        let last = if is_in { Some(t("Go Back")) } else { household.may_all_leave().then(|| t("Sign Out")) };
        let told = if matches!(self.step, Step::Pick) { self.told(window, cx) } else { div().h(px(22.0)) };
        div()
            .flex()
            .flex_col()
            .items_center()
            .child(heading(words, DISPLAY, DynamicColor::LABEL, window))
            .child(div().pt(px(48.0)).child(self.faces(household, window, cx)))
            .child(div().pt(px(30.0)).child(told))
            .children(last.map(|last| {
                div().pt(px(26.0)).child(quiet("leave", last, window, cx).on_click(cx.listener(
                    move |who, _, _, cx| {
                        if matches!(who.step, Step::Pick) {
                            cx.emit(if is_in { Said::Never } else { Said::SignOut });
                        }
                    },
                )))
            }))
    }

    fn pin_page(&mut self, viewer: &Viewer, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let count = if let Step::Pin { digits, .. } = &self.step { digits.len() } else { 0 };
        let words = heading(say!("PIN of {}", viewer.name), TITLE, DynamicColor::LABEL, window);
        // The words are seen once the face is above them, so that it never flies over them.
        let left = 1.0 - self.asked.way.value as f32;
        let below = match *self.asked.places.borrow() {
            [Some(first), Some(last)] => f32::from(first.bottom() - last.bottom()) * left,
            _ => 0.0,
        };
        let words = div().opacity((1.0 - below / ABOVE).clamp(0.0, 1.0)).child(words);
        let places = self.asked.places.clone();
        let place = canvas(move |bounds, _, _| places.borrow_mut()[1] = Some(bounds), |_, (), _, _| {});
        let told = if matches!(self.step, Step::Pin { .. }) { self.told(window, cx) } else { div().h(px(22.0)) };
        div()
            .flex()
            .flex_col()
            .items_center()
            .child(div().size(px(ASKED)).child(place.size_full()))
            .child(div().pt(px(ABOVE)).child(words))
            .child(div().pt(px(24.0)).child(self.dots(count, window, cx)))
            .child(div().pt(px(14.0)).child(told))
            .child(div().pt(px(18.0)).child(self.pad(window, cx)))
            .child(div().pt(px(22.0)).child(quiet("other viewer", t("Someone Else"), window, cx).on_click(
                cx.listener(|who, _, _, cx| {
                    who.back(cx);
                }),
            )))
    }

    /// The face that is asked for a PIN, between its two places or at the second one.
    fn asked_face(&self, way: f64) -> Option<impl IntoElement + use<>> {
        let avatar = self.asked.viewer.as_ref().filter(|_| way > 0.0 && !self.is_given)?.avatar;
        let places = self.asked.places.clone();
        let paint = canvas(
            |_, _, _| {},
            move |_, (), window, cx| {
                let [Some(first), Some(last)] = *places.borrow() else { return };
                let middle = first.center() + (last.center() - first.center()) * way as f32;
                let side = first.size.width + (last.size.width - first.size.width) * way as f32;
                crate::avatar::paint(avatar, middle, side, window, cx);
            },
        );
        Some(paint.absolute().inset_0())
    }
}

impl Render for Who {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let way = self.go_on(window, cx);
        let household = self.household.clone();
        let asked = self.asked.viewer.clone();
        let page = |light: f32, rise: f32, view: Div| {
            div().absolute().inset_0().top(px(rise)).flex().items_center().justify_center().opacity(light).child(view)
        };
        let gone = way as f32;
        let pick = household
            .filter(|_| way < 1.0)
            .map(|household| page(1.0 - ramp(way, 0.0, 0.45), -RISE * gone, self.pick_page(&household, window, cx)));
        let pin = asked
            .filter(|_| way > 0.0)
            .map(|viewer| page(ramp(way, 0.25, 0.85), RISE * (1.0 - gone), self.pin_page(&viewer, window, cx)));
        div()
            .size_full()
            .relative()
            .track_focus(&self.focus)
            .bg(color(DynamicColor::SYSTEM_BACKGROUND, window, cx))
            .child(
                div()
                    .id("drag")
                    .absolute()
                    .top_0()
                    .left_0()
                    .w_full()
                    .h(px(crate::design::BAR))
                    .window_control_area(WindowControlArea::Drag),
            )
            .child(
                div()
                    .absolute()
                    .top(px(18.0))
                    .w_full()
                    .flex()
                    .justify_center()
                    .child(WORDMARK.element(20.0, DynamicColor::LABEL)),
            )
            .children(pick)
            .children(pin)
            .children(self.asked_face(way))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn waiting_is_said_in_minutes_when_it_is_long() {
        assert_eq!(left(0), "That is not the PIN.");
        assert_eq!(left(30), "Too many tries. Wait 30 seconds.");
        assert_eq!(left(61), "Too many tries. Wait 2 minutes.");
    }
}
