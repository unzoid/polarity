//! The categories of a page. They rise over all of it, and one of them makes the page its own.

use crate::card::ring;
use crate::design::{appearance, button, glide, heading};
use crate::scroll::{Scroll, Scrolls, scroll_bar, ways};
use crate::steer::{reach, spot, steer};
use gpui::{
    Bounds, Context, EventEmitter, FocusHandle, FontWeight, KeyDownEvent, Pixels, Role, SharedString, Window, canvas,
    div, prelude::*, px,
};
use polarity_backend::words::t;
use std::time::Instant;
use uiui::animation::Animated;
use uiui::colors::DynamicColor;
use uiui::filter::Filter;
use uiui::flow::travels;
use uiui::geometry::rect;
use uiui::layer::{BackdropLayer, Layer};
use uiui::text::TextStyle;
use uiui::{GlassButton, Symbol};

const ROW: f32 = 46.0;
const WIDE: f32 = 340.0;
/// What is above the first row, with the words that say what all this is.
const HEAD: f32 = 44.0;
/// How far the rows stay away from the upper edge, and from the lower one with the button.
const ABOVE: f32 = 56.0;
const BELOW: f32 = 116.0;
/// How far the rows are out of sight at the edges of the list.
const FADE: f32 = 44.0;
/// How far they come up.
const RISE: f64 = 90.0;
const NAME: TextStyle = TextStyle::new(21.0, 27.0).weight(FontWeight::MEDIUM).tracking(-0.012);
const CHOSEN: TextStyle = TextStyle::new(21.0, 27.0).weight(FontWeight::BOLD).tracking(-0.016);

pub enum Told {
    /// One was chosen, or all of them.
    Chosen(Option<&'static str>),
    /// There is nothing left of it to see.
    Gone,
}

pub struct Categories {
    /// All of them are the first.
    names: Vec<Option<&'static str>>,
    chosen: Option<&'static str>,
    scroll: Scroll,
    focus: FocusHandle,
    close: gpui::Entity<GlassButton>,
    /// How far it has come.
    shown: Animated,
    drawn: Option<Instant>,
    /// The chosen one is to be in the middle.
    is_new: bool,
}

impl EventEmitter<Told> for Categories {}

impl Categories {
    pub fn new(
        names: impl IntoIterator<Item = &'static str>,
        chosen: Option<&'static str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let close = button(
            |cx| GlassButton::symbol(Symbol::XMARK, t("Close"), cx),
            window,
            cx,
            |categories: &mut Self, _, cx| categories.leave(cx),
        );
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        Self {
            names: std::iter::once(None).chain(names.into_iter().map(Some)).collect(),
            chosen,
            scroll: Scroll::default(),
            focus,
            close,
            shown: Animated { target: 1.0, ..Animated::at(0.0) },
            drawn: None,
            is_new: true,
        }
    }

    fn leaves(&self) -> bool {
        self.shown.target == 0.0
    }

    pub fn leave(&mut self, cx: &mut Context<Self>) {
        self.shown.target = 0.0;
        cx.notify();
    }

    fn choose(&mut self, name: Option<&'static str>, cx: &mut Context<Self>) {
        if !self.leaves() {
            self.chosen = name;
            cx.emit(Told::Chosen(name));
            self.leave(cx);
        }
    }

    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if event.keystroke.modifiers.modified() {
            return;
        }
        let key = event.keystroke.key.as_str();
        let is_done = match key {
            "escape" => {
                self.leave(cx);
                true
            }
            "enter" => false,
            _ => steer(&mut self.scroll, key, &self.focus, window, cx),
        };
        if is_done {
            cx.notify();
            cx.stop_propagation();
        }
    }

    fn advance(&mut self, window: &Window, cx: &mut Context<Self>) {
        let now = cx.background_executor().now();
        let time = self.drawn.map_or(0.0, |drawn| now.saturating_duration_since(drawn).as_secs_f64().min(0.05));
        if cx.reduce_motion() {
            self.shown = Animated::at(self.shown.target);
        } else {
            self.shown.advance(travels(), time);
        }
        let moves = self.shown.settle(0.002, 0.02) | self.scroll.advance(now);
        self.drawn = Some(now);
        if moves {
            window.request_animation_frame();
        }
        if self.leaves() && self.shown.value <= 0.002 {
            cx.emit(Told::Gone);
        }
    }
}

impl Scrolls for Categories {
    fn scroll(&mut self) -> &mut Scroll {
        &mut self.scroll
    }
}

/// What was below is still there, but has no shapes any more.
fn paint_ground(shown: f64, bounds: Bounds<Pixels>, window: &mut Window, cx: &gpui::App) {
    let whole = rect(0.0, 0.0, f32::from(bounds.size.width).into(), f32::from(bounds.size.height).into());
    let ground = Layer::new();
    ground.set_frame(whole);
    let blur = BackdropLayer::new();
    blur.set_frame(whole);
    let radius = 36.0 * shown;
    blur.set_scale(if radius < 4.0 { 0.5 } else { 0.25 });
    blur.set_filters(vec![Filter::Blur { radius }]);
    ground.add_sublayer(&blur);
    let dark = Layer::new();
    dark.set_frame(whole);
    dark.set_background(
        DynamicColor::SYSTEM_BACKGROUND.resolve(appearance(window, cx)).with_alpha(0.68 * shown as f32),
    );
    ground.add_sublayer(&dark);
    uiui::paint(&ground, bounds.origin, bounds, window);
}

impl Render for Categories {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let extent = window.viewport_size().map(f32::from);
        let room = extent.height - ABOVE - BELOW;
        let all = HEAD + self.names.len() as f32 * ROW;
        self.scroll.set_limit(f64::from((all - room).max(0.0)));
        if std::mem::take(&mut self.is_new)
            && let Some(at) = self.names.iter().position(|name| *name == self.chosen)
        {
            self.scroll.jump(f64::from(HEAD + (at as f32 + 0.5) * ROW - room / 2.0));
        }
        self.advance(window, cx);
        let shown = self.shown.value.clamp(0.0, 1.0);
        let lift = ((1.0 - self.shown.value) * RISE) as f32;
        let scale = window.scale_factor();
        let offset = self.scroll.offset(scale);
        let first = ABOVE + ((room - all) / 2.0).max(0.0) - offset;
        // Rows get fainter towards the edges they go out of sight at.
        let seen = |top: f32, high: f32| {
            let above = (top + high - ABOVE + 8.0) / FADE;
            let below = (extent.height - BELOW - top) / FADE;
            (above.min(below).clamp(0.0, 1.0) * shown as f32).clamp(0.0, 1.0)
        };
        let snap = |y: f32| (y * scale).round() / scale;
        let left = (extent.width - WIDE) / 2.0;
        let head = div()
            .absolute()
            .left_0()
            .w_full()
            .top(px(snap(first + lift)))
            .h(px(HEAD))
            .flex()
            .justify_center()
            .opacity(seen(first, 20.0))
            .child(heading(
                t("Categories"),
                TextStyle::FOOTNOTE.weight(FontWeight::SEMIBOLD),
                DynamicColor::SECONDARY_LABEL,
                window,
            ));
        let rows: Vec<_> = self
            .names
            .iter()
            .enumerate()
            .filter_map(|(index, &name)| {
                let top = first + HEAD + index as f32 * ROW;
                let part = seen(top, ROW);
                // Those that are not seen can still be gone to.
                if top > extent.height + ROW || top < -2.0 * ROW {
                    return None;
                }
                let is_chosen = name == self.chosen;
                let on = glide(("chosen", index), f64::from(u8::from(is_chosen)), window, cx).clamp(0.0, 1.0);
                let title = name.map_or(t("All categories"), t);
                let id = SharedString::from(format!("category {index}"));
                let (focus, place) = spot(&id, window, cx);
                let is_lit = focus.is_focused(window) && window.is_focus_visible();
                let style = if is_chosen { CHOSEN } else { NAME };
                let row = div()
                    .id(id)
                    .absolute()
                    .left(px(left))
                    .w(px(WIDE))
                    .h(px(ROW))
                    .top(px(snap(top + lift)))
                    .flex()
                    .items_center()
                    .justify_center()
                    .role(Role::MenuItemRadio)
                    .aria_label(title)
                    .aria_selected(is_chosen)
                    .track_focus(&focus)
                    .opacity(part * if is_lit { 1.0 } else { 0.62 + 0.38 * on as f32 })
                    .hover(|style| style.opacity(part))
                    .on_click(cx.listener(move |categories, _, _, cx| {
                        cx.stop_propagation();
                        categories.choose(name, cx);
                    }))
                    .child(place)
                    .when(is_lit, |row| {
                        row.child(
                            canvas(
                                |_, _, _| {},
                                |bounds, (), window, cx| ring(bounds.dilate(px(-6.0)), 14.0, window, cx),
                            )
                            .absolute()
                            .inset_0(),
                        )
                    })
                    .child(div().relative().child(heading(title, style, DynamicColor::LABEL, window)).when(
                        on > 0.0,
                        |view| {
                            let mark = Symbol::CHECKMARK.icon(15.0, DynamicColor::LABEL);
                            let mark = div().ml(px(4.0 + 6.0 * on as f32)).opacity(on as f32).child(mark);
                            view.child(div().absolute().top(px(6.0)).left_full().child(mark))
                        },
                    ));
                Some(row)
            })
            .collect();
        self.close.update(cx, |close, cx| close.set_opacity(shown, cx));
        let ground = canvas(|_, _, _| {}, move |bounds, (), window, cx| paint_ground(shown, bounds, window, cx));
        div()
            .id("categories")
            .role(Role::Menu)
            .aria_label(t("Categories"))
            .size_full()
            .relative()
            .overflow_hidden()
            .when(!self.leaves(), |view| view.occlude())
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .on_click(cx.listener(|categories, _, _, cx| categories.leave(cx)))
            .on_scroll(cx.listener(|categories, event: &gpui::ScrollEvent, _, cx| {
                let ([_, down], exact) = ways(&event.delta);
                if categories.scroll.wheel(down, exact, cx.background_executor().now()) {
                    cx.notify();
                }
                cx.stop_propagation();
            }))
            .child(ground.absolute().inset_0())
            .child(head)
            .children(rows)
            .child(div().absolute().left_0().w_full().bottom(px(32.0 - lift * 0.5)).flex().justify_center().child(
                div().id("close").on_click(|_, _, cx| cx.stop_propagation()).child(reach(&self.close, window, cx)),
            ))
            .child(scroll_bar(&mut self.scroll, [ABOVE, BELOW], window, cx))
    }
}
