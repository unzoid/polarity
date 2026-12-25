//! UiUi's floating tab bar (`Source/Views/TabBar`, MIT, Copyright (c) 2026 ktiays): a platter of glass
//! with a lens over the selected item, which lifts while it is dragged.

use crate::animation::{Animated, Spring};
use crate::control::{Control, Environment, Extent, Host, Moment, Phase, Touch, ValueChanged, along, control_view};
use crate::glass::{GlassGroup, GlassMaterial, GlassShape, GlassVariant};
use crate::ink;
use crate::lens::{LensStyle, LiquidLens};
use crate::press::{Press, PressKind};
use crate::symbol::{Symbol, SymbolWeight, center_on_pixels};
use crate::text::{Alignment, Paragraph, TextStyle, fine_text_layer};
use gpui::{Context, EventEmitter, FontWeight, Role, SharedString, Window, div, prelude::*, relative};
use uiui_render::color::Color;
use uiui_render::geometry::{Affine, Rect, Size, point, rect, size};
use uiui_render::layer::Layer;

const HEIGHT: f64 = 62.0;
const ITEM_WIDTH: f64 = 86.0;
const SIDE: f64 = 8.0;
/// Around the lens at rest.
const PADDING: f64 = 4.0;
/// How far a press may begin beside the bar.
const REACH: f64 = 8.0;
/// How close the lens has to be to where it goes before it comes down.
const NEAR: f64 = 8.0;
/// Moving this far and back again selects nothing.
const RESELECT: f64 = 4.0;
/// As large as a symbol of 18 points in UIKit's large scale.
const SYMBOL_SIZE: f64 = 19.8;
const SYMBOL_CENTER: f64 = 20.0;
const TITLE_TOP: f64 = 35.0;
const LONE_TITLE_TOP: f64 = 18.0;

#[derive(Clone, Debug, PartialEq)]
pub struct TabBarItem {
    pub title: SharedString,
    pub symbol: Option<Symbol>,
    pub enabled: bool,
}

impl TabBarItem {
    pub fn new(title: impl Into<SharedString>) -> Self {
        Self { title: title.into(), symbol: None, enabled: true }
    }

    pub fn symbol(mut self, symbol: Symbol) -> Self {
        self.symbol = Some(symbol);
        self
    }

    pub fn disabled(mut self) -> Self {
        self.enabled = false;
        self
    }
}

struct Drag {
    start: f64,
    /// From the middle of the item to the pointer.
    grip: f64,
    highlighted: usize,
    moved: bool,
    reselects: bool,
}

struct ItemLayers {
    root: Layer,
    symbol: Option<Layer>,
    title: Layer,
}

/// Emits [`ValueChanged`] with the index of the tab the user selects.
pub struct TabBar {
    host: Host,
    items: Vec<TabBarItem>,
    selected: usize,
    drag: Option<Drag>,
    layer: Layer,
    glass: GlassGroup,
    /// What moves with a press.
    platter: Layer,
    normal: Layer,
    tinted: Layer,
    normal_items: Vec<ItemLayers>,
    tinted_items: Vec<ItemLayers>,
    lens: LiquidLens,
    press: Press,
    right_to_left: bool,
    /// The middle of the lens.
    position: Animated,
    /// The lens comes down once it is near its target.
    comes_down: bool,
    minimized: bool,
    /// 0 for the whole bar, 1 for the circle with the selected tab.
    fold: Animated,
    /// A press on the circle goes on.
    unfolds: bool,
    drawn: Option<(Size, Environment, gpui::Font)>,
    last_fold: Option<(f64, usize, f64)>,
    last_lens_scale: Option<f64>,
    last_glass_rect: Option<Rect>,
    advanced_at: Option<f64>,
}

control_view!(TabBar);
impl EventEmitter<ValueChanged<usize>> for TabBar {}

impl TabBar {
    /// `selected` has to be the index of an enabled item.
    pub fn new(items: Vec<TabBarItem>, selected: usize, _: &mut Context<Self>) -> Self {
        assert!(items.get(selected).is_some_and(|item| item.enabled), "select an enabled tab");
        let [layer, platter, normal, tinted] = std::array::from_fn(|_| Layer::new());
        let glass = GlassGroup::new(1.0);
        glass.set_smoothness(6.0);
        let mut press = Press::new(PressKind::Glass);
        press.set_corner_radius(HEIGHT / 2.0);
        let mut lens = LiquidLens::new(LensStyle::Large);
        // The lens shows the tinted row in place of the plain one.
        tinted.set_draws_in_parent(false);
        lens.set_content(Some(&tinted));
        lens.cut_out_of(&normal);
        layer.add_sublayer(glass.layer());
        layer.add_sublayer(&platter);
        for sublayer in [&normal, &tinted, lens.layer(), press.layer()] {
            platter.add_sublayer(sublayer);
        }
        Self {
            host: Host::default(),
            items,
            selected,
            drag: None,
            layer,
            glass,
            platter,
            normal,
            tinted,
            normal_items: Vec::new(),
            tinted_items: Vec::new(),
            lens,
            press,
            right_to_left: false,
            position: Animated::default(),
            comes_down: false,
            minimized: false,
            fold: Animated::default(),
            unfolds: false,
            drawn: None,
            last_fold: None,
            last_lens_scale: None,
            last_glass_rect: None,
            advanced_at: None,
        }
    }

    pub fn selected_index(&self) -> usize {
        self.selected
    }

    /// Does nothing for an item that is disabled or not there.
    pub fn set_selected_index(&mut self, index: usize, animated: bool, cx: &mut Context<Self>) {
        if !self.items.get(index).is_some_and(|item| item.enabled) {
            return;
        }
        self.selected = index;
        self.drag = None;
        self.press.cancel();
        self.go_to_selected(animated);
        cx.notify();
    }

    pub fn is_minimized(&self) -> bool {
        self.minimized
    }

    /// Folds the bar into a circle with the symbol of the selected tab, in its middle. A click on the
    /// circle unfolds it.
    pub fn set_minimized(&mut self, minimized: bool, animated: bool, cx: &mut Context<Self>) {
        if self.minimized != minimized {
            self.drag = None;
            self.unfolds = false;
            self.press.cancel();
            self.go_to_selected(true);
        }
        self.minimized = minimized;
        self.fold.target = if minimized { 1.0 } else { 0.0 };
        if !animated {
            self.fold.set(self.fold.target);
        }
        cx.notify();
    }

    /// The glass, before a press moves it.
    fn body(&self) -> Rect {
        let width = self.width() + (HEIGHT - self.width()) * self.fold.value;
        rect((self.width() - width) / 2.0, 0.0, width.max(HEIGHT), HEIGHT)
    }

    fn folded(&self, x: f64) -> f64 {
        x + (self.width() / 2.0 - x) * self.fold.value
    }

    /// Gathers the tabs in the middle. Only the symbol of the selected one stays.
    fn fold_items(&mut self) {
        let fold = self.fold.value.max(0.0);
        let state = (fold, self.selected, self.width());
        if self.last_fold == Some(state) {
            return;
        }
        self.last_fold = Some(state);
        let fades = (1.0 - 2.0 * fold).clamp(0.0, 1.0);
        let width = self.width();
        for row in [&self.normal_items, &self.tinted_items] {
            for (index, layers) in row.iter().enumerate() {
                let center = self.center(index);
                let x = center + (width / 2.0 - center) * fold;
                layers.root.set_position(point(x, HEIGHT / 2.0));
                let stays = index == self.selected;
                layers.title.set_opacity(fades);
                if let Some(symbol) = &layers.symbol {
                    let sinks = if stays { (HEIGHT / 2.0 - PADDING - SYMBOL_CENTER) * fold } else { 0.0 };
                    let scale = if stays { 1.0 } else { 1.0 - 0.3 * fold };
                    symbol.set_transform(Affine::translation(0.0, sinks).after(Affine::scale(scale, scale)));
                    symbol.set_opacity(if stays { 1.0 } else { fades });
                }
            }
        }
    }

    fn go_to_selected(&mut self, animated: bool) {
        self.position.target = self.center(self.selected);
        if animated {
            self.comes_down = true;
        } else {
            self.position.set(self.position.target);
            self.comes_down = false;
            self.lens.jump(false);
        }
    }

    fn select(&mut self, index: usize, cx: &mut Context<Self>) {
        let changed = index != self.selected;
        self.set_selected_index(index, true, cx);
        if changed && self.selected == index {
            cx.emit(ValueChanged(index));
        }
    }

    fn width(&self) -> f64 {
        self.platter.bounds().size.width
    }

    fn step(&self) -> f64 {
        ((self.width() - 2.0 * SIDE) / self.items.len() as f64).max(0.0)
    }

    /// Items overlap a little.
    fn item_width(&self) -> f64 {
        self.step() + SIDE
    }

    fn center(&self, index: usize) -> f64 {
        let slot = if self.right_to_left { self.items.len() - 1 - index } else { index };
        SIDE + self.step() * (slot as f64 + 0.5)
    }

    fn item_at(&self, x: f64) -> Option<usize> {
        let half = self.item_width() / 2.0;
        let holds = |index: usize| (self.center(index) - half..self.center(index) + half).contains(&x);
        if holds(self.selected) { Some(self.selected) } else { (0..self.items.len()).find(|&index| holds(index)) }
    }

    fn touch_circle(&mut self, touch: Touch, cx: &mut Context<Self>) {
        let body = self.body();
        let at = touch.location - body.origin;
        let inside = body.outset(REACH).contains(touch.location);
        match touch.phase {
            Phase::Began => {
                if let Some((_, environment, _)) = &self.drawn {
                    self.press.begin(at, body.size, environment.appearance);
                }
                self.unfolds = true;
            }
            Phase::Moved => self.press.move_to(at, body.size),
            Phase::Ended | Phase::Cancelled => {
                self.press.end();
                if std::mem::take(&mut self.unfolds) && inside && touch.phase == Phase::Ended {
                    self.set_minimized(false, true, cx);
                }
            }
        }
    }

    fn draw_items(&mut self, environment: &Environment, window: &Window) {
        self.normal_items.clear();
        self.tinted_items.clear();
        self.last_fold = None;
        self.last_lens_scale = None;
        let extent = size(self.item_width(), HEIGHT - 2.0 * PADDING);
        for tinted in [false, true] {
            let row = if tinted { &self.tinted } else { &self.normal };
            let kept = if tinted { 0 } else { 1 };
            // The lens cuts itself out of the plain row, and that comes last.
            let old = row.sublayers();
            old.iter().take(old.len().saturating_sub(kept)).for_each(Layer::remove_from_superlayer);
            let cutout = if tinted { None } else { row.sublayers().first().cloned() };
            for (index, item) in self.items.iter().enumerate() {
                let layer = Layer::new();
                layer.set_frame(rect(self.center(index) - extent.width / 2.0, PADDING, extent.width, extent.height));
                layer.set_opacity(if item.enabled { 1.0 } else { 0.35 });
                let symbol_layer = item.symbol.map(|symbol| {
                    let icon = symbol.layer(SYMBOL_SIZE, SymbolWeight::Medium, Color::BLACK, environment.display_scale);
                    center_on_pixels(&icon, point(extent.width / 2.0, SYMBOL_CENTER), environment);
                    layer.add_sublayer(&icon);
                    icon
                });
                let weight = if tinted { FontWeight::SEMIBOLD } else { FontWeight::MEDIUM };
                let style = TextStyle::new(10.0, 12.0).weight(weight);
                let title = Paragraph::new(&item.title, style, extent.width, 1, window);
                let top = if item.symbol.is_some() { TITLE_TOP } else { LONE_TITLE_TOP };
                let baseline = environment.to_pixel(top + title.ascent());
                let glyphs = title.glyphs(0.0, baseline, extent.width, Alignment::Center);
                let title_layer = fine_text_layer(glyphs, Color::WHITE);
                layer.add_sublayer(&title_layer);
                row.add_sublayer(&layer);
                let entry = ItemLayers { root: layer, symbol: symbol_layer, title: title_layer };
                if tinted {
                    self.tinted_items.push(entry);
                } else {
                    self.normal_items.push(entry);
                }
            }
            if let Some(cutout) = cutout {
                cutout.remove_from_superlayer();
                row.add_sublayer(&cutout);
            }
        }
        self.normal.set_filters(vec![ink::tab_title(environment.appearance)]);
        let tint = environment.tint.resolve(environment.appearance);
        self.tinted.set_filters(vec![ink::tinted(tint, environment.appearance)]);
    }
}

impl Control for TabBar {
    fn host(&mut self) -> &mut Host {
        &mut self.host
    }

    fn layer(&self) -> &Layer {
        &self.layer
    }

    fn overlay(&self) -> Option<Layer> {
        self.lens.overlay()
    }

    fn semantics(&self, view: gpui::Stateful<gpui::Div>, cx: &Context<Self>) -> gpui::Stateful<gpui::Div> {
        if self.minimized {
            let bar = cx.entity();
            let name = self.items[self.selected].title.clone();
            return view
                .role(Role::Button)
                .aria_label(name)
                .aria_expanded(false)
                .on_a11y_action(gpui::AccessibleAction::Click, move |_, _, cx| {
                    bar.update(cx, |bar, cx| bar.set_minimized(false, true, cx))
                });
        }
        let share = 1.0 / self.items.len() as f32;
        view.relative().role(Role::TabList).children(self.items.iter().enumerate().map(|(index, item)| {
            let bar = cx.entity();
            div()
                .id(("tab", index))
                .absolute()
                .top_0()
                .h_full()
                .left(relative(index as f32 * share))
                .w(relative(share))
                .role(Role::Tab)
                .aria_label(item.title.clone())
                .aria_selected(self.selected == index)
                .aria_disabled(!item.enabled)
                .when(item.enabled, |tab| {
                    tab.on_a11y_action(gpui::AccessibleAction::Click, move |_, _, cx| {
                        bar.update(cx, |bar, cx| bar.select(index, cx));
                    })
                })
        }))
    }

    fn extent(&mut self, _: &Environment, _: &Window) -> Extent {
        Extent::Stretching(size(2.0 * SIDE + ITEM_WIDTH * self.items.len() as f64, HEIGHT))
    }

    fn touch_area(&self, _: Size) -> Rect {
        self.body().outset(REACH)
    }

    fn ring(&self) -> Option<Rect> {
        Some(self.platter.placement().bounding_box(self.body()))
    }

    fn layout(&mut self, extent: Size, environment: &Environment, window: &Window) {
        self.right_to_left = environment.right_to_left;
        let drawn = Some((extent, *environment, window.text_style().font()));
        if self.drawn == drawn {
            return;
        }
        let resized = self.drawn.as_ref().is_none_or(|(before, ..)| *before != extent);
        self.drawn = drawn;
        let bounds = Rect::from_size(extent);
        for layer in [&self.layer, &self.platter, &self.normal, &self.tinted] {
            layer.set_bounds(bounds);
            layer.set_position(bounds.center());
        }
        self.draw_items(environment, window);
        self.lens.set_environment(*environment);
        self.glass.set_display_scale(environment.display_scale);
        self.glass.set_material(GlassMaterial::resolve(
            GlassVariant::Regular,
            extent,
            environment.appearance,
            environment.display_scale,
        ));
        if resized {
            self.last_glass_rect = None;
            self.drag = None;
            self.go_to_selected(false);
        }
    }

    fn advance(&mut self, moment: Moment) -> bool {
        let time = self.advanced_at.replace(moment.time).map_or(0.0, |last| (moment.time - last).max(0.0));
        let response = if self.drag.as_ref().is_some_and(|drag| drag.moved) { 0.2 } else { 0.4 };
        self.position.advance(Spring::from_response(response, 0.85), time);
        if self.comes_down && (self.position.value - self.position.target).abs() < NEAR {
            self.comes_down = false;
            self.lens.set_lifted(false, moment.time);
        }
        let mut moves = self.drag.is_some() || self.position.settle(0.001, 0.001);
        // It bounces open, and closes without.
        let spring = if self.minimized { Spring::from_response(0.38, 0.9) } else { Spring::from_response(0.42, 0.8) };
        self.fold.advance(spring, time);
        if self.minimized && self.fold.value > 1.0 {
            self.fold.set(1.0);
        }
        moves |= self.fold.settle(0.0005, 0.005);
        self.fold_items();

        let height = HEIGHT - 2.0 * PADDING;
        let width = self.item_width() + (height - self.item_width()) * self.fold.value;
        self.lens.set_geometry(
            point(self.folded(self.position.value), HEIGHT / 2.0),
            size(width, height),
            size(width + 16.0, height + 16.0),
        );
        moves |= self.lens.advance(moment);
        let scale = 1.0 + 0.16 * self.lens.expansion().clamp(0.0, 1.0);
        if self.last_lens_scale != Some(scale) {
            self.last_lens_scale = Some(scale);
            for item in &self.tinted_items {
                item.root.set_transform(Affine::scale(scale, scale));
            }
        }

        let bounds = self.platter.bounds();
        let body = self.body();
        moves |= self.press.advance(body.size, bounds.center() + moment.origin, 0.0, moment.time, time);
        self.press.layer().set_position(bounds.center());
        self.platter.set_transform(self.press.transform());
        let shape_rect = self.platter.placement().bounding_box(body);
        if self.last_glass_rect != Some(shape_rect) {
            self.last_glass_rect = Some(shape_rect);
            self.glass.set_shapes([GlassShape::capsule(shape_rect)]);
        }
        if !moves {
            self.advanced_at = None;
        }
        moves
    }

    fn touch(&mut self, touch: Touch, cx: &mut Context<Self>) {
        let (x, extent) = (touch.location.x, self.platter.bounds().size);
        if self.minimized {
            return self.touch_circle(touch, cx);
        }
        if touch.phase == Phase::Began {
            let Some(index) = self.item_at(x).filter(|&index| self.items[index].enabled) else { return };
            if let Some((_, environment, _)) = &self.drawn {
                self.press.begin(touch.location, extent, environment.appearance);
            }
            let grip = x - self.center(index);
            self.drag = Some(Drag { start: x, grip, highlighted: index, moved: false, reselects: true });
            self.comes_down = false;
            self.lens.set_lifted(true, touch.time);
        }
        let under = self.item_at(x);
        let half = self.item_width() / 2.0;
        let Some(drag) = &mut self.drag else { return };
        self.press.move_to(touch.location, extent);
        // Past the last item that one stays highlighted.
        drag.highlighted = under.unwrap_or(drag.highlighted);
        drag.moved |= touch.phase == Phase::Moved;
        drag.reselects &= (x - drag.start).abs() < RESELECT;
        self.position.target = (x - drag.grip).min(extent.width - half).max(half);
        if matches!(touch.phase, Phase::Began | Phase::Moved) {
            return;
        }
        self.press.end();
        let index = drag.highlighted;
        self.drag = None;
        if touch.phase == Phase::Ended && self.items[index].enabled {
            // Ending the press keeps its light for a moment, which selecting would cut off.
            let changed = std::mem::replace(&mut self.selected, index) != index;
            if changed {
                cx.emit(ValueChanged(index));
            }
        }
        self.go_to_selected(true);
    }

    fn key(&mut self, event: &gpui::KeyDownEvent, cx: &mut Context<Self>) -> bool {
        if self.minimized && matches!(event.keystroke.key.as_str(), "enter" | "space") {
            self.set_minimized(false, true, cx);
            return true;
        }
        let count = self.items.len();
        let enabled = |index: &usize| self.items[*index].enabled;
        let next = match along(&event.keystroke.key, self.right_to_left) {
            "home" => (0..count).find(enabled),
            "end" => (0..count).rev().find(enabled),
            "right" => (1..=count).map(|step| (self.selected + step) % count).find(enabled),
            "left" => (1..=count).map(|step| (self.selected + count - step) % count).find(enabled),
            _ => return false,
        };
        if let Some(index) = next {
            self.select(index, cx);
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::bench;

    const WIDE: Size = size(274.0, HEIGHT);

    fn tabs() -> Vec<TabBarItem> {
        ["One", "Two", "Three"].map(TabBarItem::new).into()
    }

    #[gpui::test]
    fn a_click_selects_and_only_a_change_is_told(cx: &mut gpui::TestAppContext) {
        let mut b = bench(cx, WIDE, |cx| TabBar::new(tabs(), 0, cx));
        let events = b.told::<ValueChanged<usize>>();
        b.press(220.0, 30.0);
        b.release(220.0, 30.0);
        b.press(220.0, 30.0);
        b.release(220.0, 30.0);
        assert_eq!(*events.borrow(), [ValueChanged(2)]);
    }

    #[gpui::test]
    fn a_minimized_bar_opens_with_a_click_and_keeps_its_tab(cx: &mut gpui::TestAppContext) {
        let mut b = bench(cx, WIDE, |cx| TabBar::new(tabs(), 2, cx));
        let events = b.told::<ValueChanged<usize>>();
        b.update(|bar, cx| bar.set_minimized(true, true, cx));
        b.wait(2.0);
        b.click(20.0, 30.0);
        assert!(b.read(|bar| bar.is_minimized()), "there is nothing of the bar any more");
        b.click(137.0, 30.0);
        b.wait(2.0);
        assert!(b.read(|bar| !bar.is_minimized() && bar.selected_index() == 2));
        assert!(events.borrow().is_empty());
        b.click(50.0, 30.0);
        assert_eq!(*events.borrow(), [ValueChanged(0)]);
    }

    #[gpui::test]
    fn a_disabled_tab_is_skipped_by_keys_and_ignores_clicks(cx: &mut gpui::TestAppContext) {
        let mut items = tabs();
        items[1] = items[1].clone().disabled();
        let mut b = bench(cx, WIDE, |cx| TabBar::new(items, 0, cx));
        let events = b.told::<ValueChanged<usize>>();
        b.press(137.0, 30.0);
        b.release(137.0, 30.0);
        assert!(events.borrow().is_empty());
        b.press(50.0, 30.0);
        b.release(50.0, 30.0);
        b.keys("right");
        b.keys("right");
        assert_eq!(*events.borrow(), [ValueChanged(2), ValueChanged(0)]);
    }
}
