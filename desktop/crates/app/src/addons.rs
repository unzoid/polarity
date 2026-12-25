//! The add-ons: each a row that opens to tell more, in an order one can change by dragging them.

use crate::card::{arrived, ring};
use crate::design::{appearance, button, color, glass, glide};
use crate::form::{self, CARD_RADIUS, INSET, LINE, Piece, small, switch};
use crate::settings::Settings;
use crate::steer::{reach, spot};
use crate::store::{Shown, Store};
use crate::symbols;
use gpui::{
    AnyElement, App, Bounds, ClipboardItem, Context, DispatchPhase, Div, Entity, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, Pixels, Role, SharedString, Window, canvas, div, prelude::*, px,
};
use polarity_backend::addons::{self, Brings};
use polarity_backend::pictures::Fit;
use polarity_backend::say;
use polarity_backend::words::{self, t};
use std::cell::Cell;
use std::rc::Rc;
use uiui::color::Color;
use uiui::colors::DynamicColor;
use uiui::flow::flow;
use uiui::geometry::{Affine, point, rect};
use uiui::layer::{Contents, CornerCurve, Layer, Shadow};
use uiui::{GlassButton, GlassButtonSize, Switch, Symbol, ValueChanged};

const ICON: f32 = 32.0;
const GRIP: f32 = 14.0;
const GAP: f32 = 12.0;
/// How far the mouse goes before it drags a row and does not press it any more.
const PULL: f32 = 5.0;

/// An add-on with what turns it on and what takes it away.
pub struct Addon {
    pub link: String,
    pub name: SharedString,
    pub about: Option<SharedString>,
    brings: SharedString,
    facts: Vec<(&'static str, SharedString)>,
    holds_key: bool,
    icons: Vec<String>,
    on: Entity<Switch>,
    copy: Entity<GlassButton>,
    setup: Option<Entity<GlassButton>>,
    remove: Entity<GlassButton>,
    /// Where its row is seen.
    place: Rc<Cell<Bounds<Pixels>>>,
}

/// A row that is pressed or dragged, or that the arrow keys move.
struct Held {
    link: String,
    /// Where the mouse went down, and where the upper edge of the row was then and is now. The arrow keys have none.
    mouse: Option<(gpui::Point<Pixels>, Pixels, Pixels)>,
    is_moving: bool,
}

#[derive(Default)]
pub struct Addons {
    pub all: Vec<Addon>,
    open: Option<String>,
    held: Option<Held>,
}

fn word(brings: Brings) -> &'static str {
    match brings {
        Brings::Sources => t("Sources"),
        Brings::Subtitles => t("Subtitles"),
        Brings::Catalogs => t("Lists"),
        Brings::Details => t("Details"),
    }
}

fn kind(name: &str) -> SharedString {
    match name {
        "movie" => t("Films").into(),
        "series" => t("Shows").into(),
        "anime" => t("Anime").into(),
        other => {
            let mut letters = other.chars();
            letters
                .next()
                .map(|first| first.to_uppercase().chain(letters).collect::<String>())
                .unwrap_or_default()
                .into()
        }
    }
}

/// Reads again which there are.
pub fn list(settings: &mut Settings, window: &mut Window, cx: &mut Context<Settings>) {
    let installed = settings.store.read(cx).backend.core.addons();
    let mut before = std::mem::take(&mut settings.addons.all);
    let all = installed.into_iter().map(|addon| {
        if let Some(at) = before.iter().position(|known| known.link == addon.manifest_url) {
            return before.swap_remove(at);
        }
        let (link, manifest) = (addon.manifest_url, addon.manifest);
        let name = SharedString::from(manifest.name.clone());
        let on = switch(!addon.disabled, name.clone(), cx);
        let own = link.clone();
        cx.subscribe(&on, move |settings, _, ValueChanged(on): &ValueChanged<bool>, cx| {
            if let Err(error) = settings.store.read(cx).backend.core.addon_set_disabled(&own, !on) {
                tracing::error!("the add-on was not changed: {error}");
            }
            cx.notify();
        })
        .detach();
        let own = link.clone();
        let copy = button(
            |cx| GlassButton::title(t("Copy Link"), cx).with_symbol(Symbol::COPY).size(GlassButtonSize::Small),
            window,
            cx,
            move |settings: &mut Settings, _, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(own.clone()));
                if let Some(addon) = settings.addons.all.iter().find(|addon| addon.link == own) {
                    addon.copy.clone().update(cx, |copy, cx| copy.tell(t("Copied"), cx));
                }
            },
        );
        let setup = addons::setup(&link, &manifest).map(|page| {
            let new = |cx: &mut Context<GlassButton>| {
                GlassButton::title(t("Set Up"), cx).with_symbol(symbols::GEAR).size(GlassButtonSize::Small)
            };
            button(new, window, cx, move |_: &mut Settings, _, cx| cx.open_url(&page))
        });
        let own = link.clone();
        let label = say!("Remove {name}"; name = name);
        let remove = button(
            |cx| GlassButton::symbol(Symbol::TRASH, label, cx).size(GlassButtonSize::Small),
            window,
            cx,
            move |settings: &mut Settings, window, cx| {
                if let Err(error) = settings.store.read(cx).backend.core.clone().addon_remove(&own) {
                    tracing::error!("the add-on was not removed: {error}");
                }
                list(settings, window, cx);
            },
        );
        let words = |all: Vec<SharedString>| SharedString::from(words::joined(&all, words::comma()));
        let brings = words(addons::brings(&manifest).into_iter().map(|brings| word(brings).into()).collect());
        let mut shelves: Vec<SharedString> = Vec::new();
        for shelf in &manifest.catalogs {
            let name = SharedString::from(shelf.name.clone().unwrap_or_else(|| shelf.id.clone()));
            if !shelves.contains(&name) {
                shelves.push(name);
            }
        }
        let facts = [
            (t("For"), words(manifest.types.iter().map(|name| kind(name)).collect())),
            (t("Lists"), words(shelves)),
            (t("Address"), addons::host(&link).unwrap_or_default().into()),
            (t("Version"), manifest.version.clone().into()),
        ];
        Addon {
            name,
            about: manifest
                .description
                .as_deref()
                .map(str::trim)
                .filter(|text| !text.is_empty())
                .map(|text| text.to_owned().into()),
            brings,
            facts: facts.into_iter().filter(|(_, fact)| !fact.is_empty()).collect(),
            holds_key: addons::holds_key(&link),
            icons: addons::icons(&link, &manifest),
            on,
            copy,
            setup,
            remove,
            place: Rc::default(),
            link,
        }
    });
    let all: Vec<_> = all.collect();
    settings.addons.all = all;
    cx.notify();
}

impl Addons {
    fn at(&self, link: &str) -> Option<usize> {
        self.all.iter().position(|addon| addon.link == link)
    }

    fn turn(&mut self, link: &str) {
        self.open = if self.open.as_deref() == Some(link) { None } else { Some(link.to_owned()) };
    }

    /// Where the row that is dragged is, if there is one.
    fn dragged(&self) -> Option<(SharedString, Pixels)> {
        let held = self.held.as_ref().filter(|held| held.is_moving)?;
        held.mouse.map(|(.., top)| (held.link.clone().into(), top))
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
        let link = held.link.clone();
        let Some(mut at) = self.at(&link) else { return };
        let middle = top + self.all[at].place.get().size.height / 2.0;
        while at + 1 < self.all.len() && middle > self.all[at + 1].place.get().center().y {
            self.all.swap(at, at + 1);
            at += 1;
        }
        while at > 0 && middle < self.all[at - 1].place.get().center().y {
            self.all.swap(at, at - 1);
            at -= 1;
        }
    }

    fn step(&mut self, down: bool) {
        let Some(at) = self.held.as_ref().and_then(|held| self.at(&held.link)) else { return };
        let to = if down { at + 1 } else { at.wrapping_sub(1) };
        if to < self.all.len() {
            self.all.swap(at, to);
        }
    }
}

/// Lets go of the row. Returns whether one was held that had been moved.
pub fn let_go(settings: &mut Settings, cx: &mut Context<Settings>) -> bool {
    let Some(held) = settings.addons.held.take() else { return false };
    if held.is_moving {
        let links: Vec<_> = settings.addons.all.iter().map(|addon| addon.link.clone()).collect();
        if let Err(error) = addons::order(&settings.store.read(cx).backend.core, &links) {
            tracing::error!("the order was not kept: {error}");
        }
    }
    cx.notify();
    held.is_moving
}

/// While a row is picked up, the arrow keys move it and all others put it down.
pub fn key(settings: &mut Settings, key: &str, cx: &mut Context<Settings>) -> bool {
    if settings.addons.held.as_ref().is_none_or(|held| held.mouse.is_some()) {
        return false;
    }
    match key {
        "up" | "down" => settings.addons.step(key == "down"),
        "enter" | "space" => return false,
        _ => _ = let_go(settings, cx),
    }
    cx.notify();
    true
}

/// The picture of an add-on, or a piece of a puzzle.
fn icon(addon: &Addon, store: &Entity<Store>, window: &mut Window, cx: &mut App) -> impl IntoElement + use<> {
    let side = (ICON * window.scale_factor()).round() as u32;
    let shown = store.update(cx, |store, cx| store.first_picture(&addon.icons, Fit::Icon { side }, cx));
    let is_missing = matches!(shown, Shown::Missing);
    div()
        .relative()
        .flex_none()
        .size(px(ICON))
        .child(
            canvas(
                |_, _, _| {},
                move |bounds, (), window, cx| {
                    let whole = rect(0.0, 0.0, ICON.into(), ICON.into());
                    let tile = Layer::new();
                    tile.set_frame(whole);
                    tile.set_corner_radius(8.0);
                    tile.set_corner_curve(CornerCurve::Continuous);
                    tile.set_masks_to_bounds(true);
                    tile.set_background(DynamicColor::TERTIARY_SYSTEM_FILL.resolve(appearance(window, cx)));
                    if let Shown::Ready { data, since } = shown {
                        let come = arrived(since, cx.background_executor().now());
                        let picture = Layer::new();
                        picture.set_frame(whole);
                        picture.set_contents(Contents::Image { data, tint: None });
                        picture.set_opacity(come);
                        tile.add_sublayer(&picture);
                        if come < 1.0 {
                            window.request_animation_frame();
                        }
                    }
                    uiui::paint(&tile, bounds.origin, window.content_mask().bounds, window);
                },
            )
            .size_full(),
        )
        .when(is_missing, |view| {
            view.child(
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(symbols::PUZZLE.icon(17.0, DynamicColor::SECONDARY_LABEL)),
            )
        })
}

/// Points to the right, and down when `open` is 1.
fn arrow(open: f64) -> impl IntoElement {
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

fn details(addon: &Addon, window: &mut Window, cx: &mut Context<Settings>) -> Div {
    let facts = addon.facts.iter().map(|(label, fact)| {
        let label = small(*label, window, cx).flex_none().w(px(96.0));
        div().flex().child(label).child(small(fact.clone(), window, cx).flex_1().min_w_0().text_color(color(
            DynamicColor::LABEL,
            window,
            cx,
        )))
    });
    let facts: Vec<_> = facts.collect();
    let key = addon
        .holds_key
        .then(|| small(t("The link has a key of yours in it. Whoever gets it can use your account."), window, cx));
    div()
        .pl(px(INSET + GRIP + 2.0 * GAP + ICON))
        .pr(px(INSET))
        .pt(px(2.0))
        .pb(px(14.0))
        .flex()
        .flex_col()
        .gap(px(12.0))
        .children(addon.about.clone().map(|about| small(about, window, cx)))
        .child(div().flex().flex_col().gap(px(4.0)).children(facts))
        .children(key)
        .child(
            div()
                .pt(px(2.0))
                .flex()
                .items_center()
                .gap(px(8.0))
                .child(glass(&addon.copy, window, cx))
                .children(addon.setup.as_ref().map(|setup| glass(setup, window, cx)))
                .child(div().flex_1())
                .child(glass(&addon.remove, window, cx)),
        )
}

fn row(addon: &Addon, settings: &Settings, window: &mut Window, cx: &mut Context<Settings>) -> Piece {
    let link = &addon.link;
    let is_open = settings.addons.open.as_ref() == Some(link);
    let held = settings.addons.held.as_ref().filter(|held| held.link == *link && held.is_moving);
    let can_move = settings.addons.all.len() > 1;
    let key = SharedString::from(link.clone());
    let open = glide((gpui::ElementId::from(key.clone()), "open"), f64::from(u8::from(is_open)), window, cx);
    let up = glide((gpui::ElementId::from(key.clone()), "up"), f64::from(u8::from(held.is_some())), window, cx);

    let grip = can_move.then(|| {
        let id = SharedString::from(format!("grip {link}"));
        let (focus, place) = spot(&id, window, cx);
        let own = link.clone();
        let by_keys = held.is_some_and(|held| held.mouse.is_none());
        let light = crate::design::focus(window, cx);
        div()
            .id(id)
            .role(Role::Button)
            .aria_label(say!("Move {name}"; name = addon.name))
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
                if event.is_keyboard() && !let_go(settings, cx) {
                    settings.addons.held = Some(Held { link: own.clone(), mouse: None, is_moving: true });
                    cx.notify();
                }
            }))
            .child(place)
            .child(grip(if by_keys { DynamicColor::LABEL } else { DynamicColor::TERTIARY_LABEL }))
    });

    let id = SharedString::from(format!("addon {link}"));
    let (focus, place) = spot(&id, window, cx);
    let (press, turn) = (link.clone(), link.clone());
    let own_place = addon.place.clone();
    let is_lit = focus.is_focused(window) && window.is_focus_visible();
    let brings = Some(addon.brings.clone()).filter(|words| !words.is_empty());
    let head = div()
        .id(id)
        .role(Role::Button)
        .aria_label(addon.name.clone())
        .aria_expanded(is_open)
        .track_focus(&focus)
        .relative()
        .w_full()
        .min_h(px(62.0))
        .px(px(INSET))
        .flex()
        .items_center()
        .gap(px(GAP))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |settings, event: &MouseDownEvent, _, cx| {
                let Some(at) = settings.addons.at(&press) else { return };
                let top = settings.addons.all[at].place.get().top();
                settings.addons.held =
                    Some(Held { link: press.clone(), mouse: Some((event.position, top, top)), is_moving: false });
                cx.notify();
            }),
        )
        .on_click(cx.listener(move |settings, event: &gpui::ClickEvent, _, cx| {
            // The mouse is heard as it lets go, because it may have dragged the row.
            if event.is_keyboard() {
                settings.addons.turn(&turn);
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
        .children(grip)
        .child(icon(addon, &settings.store, window, cx))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(div().w_full().truncate().line_height(px(LINE)).child(addon.name.clone()))
                .children(brings.map(|words| small(words, window, cx).w_full().truncate())),
        )
        .child(
            // Its switch is pressed for itself.
            div()
                .id("on")
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(reach(&addon.on, window, cx)),
        )
        .child(arrow(open));
    let more = is_open.then(|| ("more", details(addon, window, cx)));
    let view = div()
        .relative()
        .children(crate::found::light(&addon.name, 12.0, 0.0, window, cx))
        .when(up > 0.0, |view| view.child(lift(up)))
        .child(canvas(move |bounds, _, _| own_place.set(bounds), |_, (), _, _| {}).absolute().inset_0())
        .child(flow("addon").w_full().item("head", head).items(more));
    Piece::new(key, view)
}

/// Hears the mouse wherever it goes while it holds a row.
fn hand(cx: &mut Context<Settings>) -> AnyElement {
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
                    settings.addons.drag(event.position);
                    cx.notify();
                    settings.addons.dragged().is_some()
                });
                if is_moving.unwrap_or(false) {
                    cx.stop_propagation();
                }
            });
            window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
                if phase == DispatchPhase::Capture && event.button == MouseButton::Left {
                    ends.update(cx, |settings, cx| {
                        let link = settings.addons.held.as_ref().map(|held| held.link.clone());
                        if !let_go(settings, cx)
                            && let Some(link) = link
                        {
                            settings.addons.turn(&link);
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
pub fn view(settings: &Settings, window: &mut Window, cx: &mut Context<Settings>) -> Option<Piece> {
    if settings.addons.all.is_empty() {
        return None;
    }
    let rows: Vec<_> = settings.addons.all.iter().map(|addon| row(addon, settings, window, cx)).collect();
    let note = (rows.len() > 1).then(|| t("Drag them to change their order.").into());
    let is_pressed = settings.addons.held.as_ref().is_some_and(|held| held.mouse.is_some());
    let card = form::section_held(t("Installed"), rows, note, settings.addons.dragged(), window, cx);
    Some(card.with(|view| view.when(is_pressed, |view| view.child(hand(cx)))))
}
