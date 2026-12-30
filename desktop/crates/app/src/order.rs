//! Rows that open to tell more, in an order one can change by dragging them.

use crate::card::ring;
use crate::design::{appearance, glide};
use crate::form::{self, CARD_RADIUS, INSET, LINE, Note, Piece, small};
use crate::rows::HomeRows;
use crate::settings::Settings;
use crate::steer::spot;
use gpui::{
    AnyElement, Bounds, Context, DispatchPhase, Div, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels,
    Role, SharedString, Window, canvas, div, prelude::*, px,
};
use polarity_backend::say;
use std::cell::Cell;
use std::rc::Rc;
use uiui::Symbol;
use uiui::color::Color;
use uiui::colors::DynamicColor;
use uiui::flow::flow;
use uiui::geometry::{Affine, point, rect};
use uiui::layer::{CornerCurve, Layer, Shadow};

pub const GRIP: f32 = 14.0;
pub const GAP: f32 = 12.0;
/// How far the mouse goes before it drags a row and does not press it any more.
const PULL: f32 = 5.0;

/// How much of the grips is there. One row alone has nowhere to go, so it takes their room.
pub fn grips(which: Which, count: usize, window: &mut Window, cx: &mut Context<Settings>) -> f32 {
    glide(("grips", which as usize), if count > 1 { 1.0 } else { 0.0 }, window, cx).clamp(0.0, 1.0) as f32
}

/// Where a row is seen.
pub type Spot = Rc<Cell<Bounds<Pixels>>>;

/// Something with a row.
pub trait Own {
    fn key(&self) -> &str;
    fn spot(&self) -> &Spot;
}

/// A row that is pressed or dragged, or that the arrow keys move.
struct Held {
    key: String,
    /// Where the mouse went down, and where the upper edge of the row was then and is now. The arrow keys have none.
    mouse: Option<(gpui::Point<Pixels>, Pixels, Pixels)>,
    is_moving: bool,
}

pub struct Ordered<T> {
    pub all: Vec<T>,
    open: Option<String>,
    held: Option<Held>,
}

impl<T> Default for Ordered<T> {
    fn default() -> Self {
        Self { all: Vec::new(), open: None, held: None }
    }
}

/// The same without what is in the rows.
trait Order {
    fn held(&mut self) -> &mut Option<Held>;
    fn top(&self, key: &str) -> Option<Pixels>;
    fn turn(&mut self, key: &str);
    fn dragged(&self) -> Option<(SharedString, Pixels)>;
    fn drag(&mut self, to: gpui::Point<Pixels>);
    fn step(&mut self, down: bool);
}

impl<T: Own> Ordered<T> {
    pub fn of(all: Vec<T>) -> Self {
        Self { all, ..Self::default() }
    }

    fn at(&self, key: &str) -> Option<usize> {
        self.all.iter().position(|own| own.key() == key)
    }

    /// The next one that is seen, for there may be some that have no use now.
    fn beside(&self, at: usize, down: bool) -> Option<usize> {
        let is_seen = |at: &usize| self.all[*at].spot().get().size.height > px(0.0);
        if down { (at + 1..self.all.len()).find(is_seen) } else { (0..at).rfind(is_seen) }
    }

    fn put(&mut self, from: usize, to: usize) {
        let own = self.all.remove(from);
        self.all.insert(to, own);
    }
}

impl<T: Own> Order for Ordered<T> {
    fn held(&mut self) -> &mut Option<Held> {
        &mut self.held
    }

    fn top(&self, key: &str) -> Option<Pixels> {
        Some(self.all[self.at(key)?].spot().get().top())
    }

    fn turn(&mut self, key: &str) {
        self.open = if self.open.as_deref() == Some(key) { None } else { Some(key.to_owned()) };
    }

    /// Where the row that is dragged is, if there is one.
    fn dragged(&self) -> Option<(SharedString, Pixels)> {
        let held = self.held.as_ref().filter(|held| held.is_moving)?;
        held.mouse.map(|(.., top)| (held.key.clone().into(), top))
    }

    /// The mouse is at `to`. The row takes the place of each one whose middle its own middle passes.
    fn drag(&mut self, to: gpui::Point<Pixels>) {
        let is_alone = self.all.len() < 2;
        let Some(held) = &mut self.held else { return };
        let Some((from, first, top)) = &mut held.mouse else { return };
        held.is_moving |= !is_alone && (to.y - from.y).abs() > px(PULL);
        if !held.is_moving {
            return;
        }
        *top = *first + to.y - from.y;
        let top = *top;
        let key = held.key.clone();
        let Some(mut at) = self.at(&key) else { return };
        let middle = top + self.all[at].spot().get().size.height / 2.0;
        let center = |all: &[T], at: usize| all[at].spot().get().center().y;
        while let Some(next) = self.beside(at, true).filter(|next| middle > center(&self.all, *next)) {
            self.put(at, next);
            at = next;
        }
        while let Some(next) = self.beside(at, false).filter(|next| middle < center(&self.all, *next)) {
            self.put(at, next);
            at = next;
        }
    }

    fn step(&mut self, down: bool) {
        let Some(at) = self.held.as_ref().and_then(|held| self.at(&held.key)) else { return };
        if let Some(to) = self.beside(at, down) {
            self.put(at, to);
        }
    }
}

/// Whose rows they are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Which {
    Addons,
    Home,
}

impl Which {
    fn of(self, settings: &mut Settings) -> &mut dyn Order {
        match self {
            Self::Addons => &mut settings.addons,
            Self::Home => &mut settings.home_rows,
        }
    }

    /// Lets go of the row. Returns whether one was held that had been moved.
    fn let_go(self, settings: &mut Settings, cx: &mut Context<Settings>) -> bool {
        let Some(held) = self.of(settings).held().take() else { return false };
        if held.is_moving {
            match self {
                Self::Addons => crate::addons::keep(settings, cx),
                Self::Home => HomeRows::keep(settings, cx),
            }
        }
        cx.notify();
        held.is_moving
    }
}

/// Puts down whatever row is picked up. Returns whether one had been moved.
pub fn let_go(settings: &mut Settings, cx: &mut Context<Settings>) -> bool {
    [Which::Addons, Which::Home].into_iter().fold(false, |moved, which| which.let_go(settings, cx) | moved)
}

/// While a row is picked up, the arrow keys move it and all others put it down.
pub fn key(settings: &mut Settings, key: &str, cx: &mut Context<Settings>) -> bool {
    let is_held = |which: &Which, settings: &mut Settings| {
        which.of(settings).held().as_ref().is_some_and(|held| held.mouse.is_none())
    };
    let Some(which) = [Which::Addons, Which::Home].into_iter().find(|which| is_held(which, settings)) else {
        return false;
    };
    match key {
        "up" | "down" => which.of(settings).step(key == "down"),
        "enter" | "space" => return false,
        _ => _ = which.let_go(settings, cx),
    }
    cx.notify();
    true
}

/// Points to the right, and down when `open` is 1.
pub fn arrow(open: f64) -> impl IntoElement {
    const SIDE: f32 = 16.0;
    canvas(
        |_, _, _| {},
        move |bounds, (), window, cx| {
            let ink = DynamicColor::SECONDARY_LABEL.resolve(appearance(window, cx));
            let mark = Symbol::CHEVRON.mark(11.0, ink, f64::from(window.scale_factor()) * 2.0);
            mark.set_position(point(f64::from(SIDE) / 2.0, f64::from(SIDE) / 2.0));
            mark.set_transform(Affine::rotation(open * std::f64::consts::FRAC_PI_2));
            let whole = Layer::new();
            whole.set_frame(rect(0.0, 0.0, SIDE.into(), SIDE.into()));
            whole.add_sublayer(&mark);
            uiui::paint(&whole, bounds.origin, window.content_mask().bounds, window);
        },
    )
    .flex_none()
    .size(px(SIDE))
}

/// Two columns of dots, to take hold of.
fn grip(ink: DynamicColor) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |bounds, (), window, cx| {
            let ink = ink.resolve(appearance(window, cx));
            let whole = Layer::new();
            whole.set_frame(rect(0.0, 0.0, 8.0, 14.0));
            for (column, row) in (0..6).map(|dot| (dot % 2, dot / 2)) {
                let dot = Layer::new();
                dot.set_frame(rect(f64::from(column) * 5.0, f64::from(row) * 5.0 + 0.5, 3.0, 3.0));
                dot.set_corner_radius(1.5);
                dot.set_background(ink);
                whole.add_sublayer(&dot);
            }
            uiui::paint(&whole, bounds.origin, window.content_mask().bounds, window);
        },
    )
    .w(px(8.0))
    .h(px(14.0))
}

/// What lies below a row that is picked up, so that it hides the ones it passes.
fn lift(up: f64) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |bounds, (), window, cx| {
            let side = |side: Pixels| f64::from(f32::from(side));
            let sheet = Layer::new();
            sheet.set_frame(rect(0.0, 0.0, side(bounds.size.width), side(bounds.size.height)));
            sheet.set_corner_radius(CARD_RADIUS);
            sheet.set_corner_curve(CornerCurve::Continuous);
            let light = DynamicColor::ELEVATED_SYSTEM_BACKGROUND.resolve(appearance(window, cx));
            sheet.set_background(form::ground(window, cx).mix(light, up * 0.5));
            sheet.set_shadow(Shadow {
                color: Color::BLACK,
                opacity: 0.28 * up,
                radius: 7.0,
                offset: point(0.0, 3.0),
                ..Shadow::default()
            });
            uiui::paint(&sheet, bounds.origin, window.content_mask().bounds, window);
        },
    )
    .absolute()
    .inset_0()
}

/// What a row says and has.
pub struct Row {
    pub name: SharedString,
    pub about: Option<SharedString>,
    /// Before its words.
    pub mark: Option<AnyElement>,
    /// It is pressed for itself.
    pub control: AnyElement,
    pub high: f32,
}

/// `more` is what is below it once it is open.
pub fn row<T: Own>(
    which: Which,
    order: &Ordered<T>,
    own: &T,
    Row { name, about, mark, control, high }: Row,
    more: impl FnOnce(&mut Window, &mut Context<Settings>) -> Div,
    window: &mut Window,
    cx: &mut Context<Settings>,
) -> Piece {
    let key = SharedString::from(own.key().to_owned());
    let is_open = order.open.as_deref() == Some(own.key());
    let held = order.held.as_ref().filter(|held| held.key == own.key() && held.is_moving);
    let can_move = order.all.len() > 1;
    let grips = grips(which, order.all.len(), window, cx);
    let open = glide((gpui::ElementId::from(key.clone()), "open"), f64::from(u8::from(is_open)), window, cx);
    let up = glide((gpui::ElementId::from(key.clone()), "up"), f64::from(u8::from(held.is_some())), window, cx);

    let grip = can_move.then(|| {
        let id = SharedString::from(format!("grip {key}"));
        let (focus, place) = spot(&id, window, cx);
        let own = key.to_string();
        let by_keys = held.is_some_and(|held| held.mouse.is_none());
        let light = crate::design::focus(window, cx);
        div()
            .id(id)
            .role(Role::Button)
            .aria_label(say!("Move {name}"; name = name))
            .track_focus(&focus)
            .relative()
            .flex_none()
            .w(px(GRIP))
            .h(px(28.0))
            .rounded(px(6.0))
            .flex()
            .items_center()
            .justify_center()
            .cursor_grab()
            .focus_visible(move |style| style.bg(light.opacity(0.25)))
            .on_click(cx.listener(move |settings, event: &gpui::ClickEvent, _, cx| {
                cx.stop_propagation();
                if event.is_keyboard() && !which.let_go(settings, cx) {
                    *which.of(settings).held() = Some(Held { key: own.clone(), mouse: None, is_moving: true });
                    cx.notify();
                }
            }))
            .child(place)
            .child(grip(if by_keys { DynamicColor::LABEL } else { DynamicColor::TERTIARY_LABEL }))
    });

    let id = SharedString::from(format!("row {key}"));
    let (focus, place) = spot(&id, window, cx);
    let (press, turn) = (key.to_string(), key.to_string());
    let own_place = own.spot().clone();
    let is_lit = focus.is_focused(window) && window.is_focus_visible();
    let about = about.filter(|words| !words.is_empty());
    let head = div()
        .id(id)
        .role(Role::Button)
        .aria_label(name.clone())
        .aria_expanded(is_open)
        .track_focus(&focus)
        .relative()
        .w_full()
        .min_h(px(high))
        .px(px(INSET))
        .flex()
        .items_center()
        .gap(px(GAP))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |settings, event: &MouseDownEvent, _, cx| {
                let order = which.of(settings);
                let Some(top) = order.top(&press) else { return };
                *order.held() =
                    Some(Held { key: press.clone(), mouse: Some((event.position, top, top)), is_moving: false });
                cx.notify();
            }),
        )
        .on_click(cx.listener(move |settings, event: &gpui::ClickEvent, _, cx| {
            // The mouse is heard as it lets go, because it may have dragged the row.
            if event.is_keyboard() {
                which.of(settings).turn(&turn);
                cx.notify();
            }
        }))
        .child(place)
        .when(is_lit, |view| {
            view.child(
                canvas(|_, _, _| {}, |bounds, (), window, cx| ring(bounds.dilate(px(-6.0)), 10.0, window, cx))
                    .absolute()
                    .inset_0(),
            )
        })
        .when(grips > 0.0, |view| {
            let slot = div().flex_none().w(px(GRIP * grips)).mr(px(GAP * (grips - 1.0))).opacity(grips);
            view.child(slot.flex().justify_end().overflow_hidden().children(grip))
        })
        .children(mark)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(div().w_full().truncate().line_height(px(LINE)).child(name.clone()))
                .children(about.map(|words| small(words, window, cx).w_full().truncate())),
        )
        .child(div().id("on").on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()).child(control))
        .child(arrow(open));
    let more = is_open.then(|| ("more", more(window, cx)));
    let view = div()
        .relative()
        .children(crate::found::light(&name, 12.0, 0.0, window, cx))
        .when(up > 0.0, |view| view.child(lift(up)))
        .child(canvas(move |bounds, _, _| own_place.set(bounds), |_, (), _, _| {}).absolute().inset_0())
        .child(flow("row").w_full().item("head", head).items(more));
    Piece::new(key, view)
}

/// Hears the mouse wherever it goes while it holds a row.
fn hand(which: Which, cx: &mut Context<Settings>) -> AnyElement {
    let own = cx.entity().downgrade();
    canvas(
        |_, _, _| {},
        move |_, (), window, _| {
            let (moves, ends) = (own.clone(), own.clone());
            window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                if phase != DispatchPhase::Capture {
                    return;
                }
                let is_moving = moves.update(cx, |settings, cx| {
                    let order = which.of(settings);
                    order.drag(event.position);
                    cx.notify();
                    order.dragged().is_some()
                });
                if is_moving.unwrap_or(false) {
                    cx.stop_propagation();
                }
            });
            window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
                if phase == DispatchPhase::Capture && event.button == MouseButton::Left {
                    ends.update(cx, |settings, cx| {
                        let key = which.of(settings).held().as_ref().map(|held| held.key.clone());
                        if !which.let_go(settings, cx)
                            && let Some(key) = key
                        {
                            which.of(settings).turn(&key);
                        }
                    })
                    .ok();
                }
            });
        },
    )
    .absolute()
    .inset_0()
    .into_any_element()
}

/// The card with all of them.
pub fn card<T: Own>(
    which: Which,
    heading: &'static str,
    order: &Ordered<T>,
    rows: Vec<Piece>,
    note: Option<Note>,
    window: &mut Window,
    cx: &mut Context<Settings>,
) -> Piece {
    let is_pressed = order.held.as_ref().is_some_and(|held| held.mouse.is_some());
    let card = form::section_held(heading, rows, note, order.dragged(), window, cx);
    card.with(|view| view.when(is_pressed, |view| view.child(hand(which, cx))))
}
