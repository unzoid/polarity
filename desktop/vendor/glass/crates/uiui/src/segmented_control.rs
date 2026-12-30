//! A few choices side by side, one of them under a lens. A port of UiUi's `SegmentedControl` (MIT,
//! Copyright (c) 2026 ktiays), and one on glass.

use crate::animation::{Animated, Spring};
use crate::colors::DynamicColor;
use crate::control::{Control, Environment, Extent, Host, Moment, Phase, Touch, ValueChanged, along, control_view};
use crate::glass::{Appearance, GlassGroup, GlassMaterial, GlassShape, GlassVariant};
use crate::ink;
use crate::lens::{LensStyle, LiquidLens};
use crate::press::{Press, PressKind};
use crate::symbol::{Symbol, SymbolWeight, center_on_pixels};
use crate::text::{Alignment, Paragraph, TextStyle, fine_text_layer};
use gpui::{Context, EventEmitter, FontWeight, Role, SharedString, Window, div, prelude::*, relative};
use uiui_render::color::{Color, rgba};
use uiui_render::geometry::{Point, Rect, Size, point, rect, size};
use uiui_render::layer::Layer;

/// How far past the control a press may go and still choose.
const REACH: f64 = 70.0;
/// How far the lens can be pulled past the first and the last segment.
const STRETCH: f64 = 12.0;
const SYMBOL_GAP: f64 = 4.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SegmentedControlStyle {
    /// UIKit's, for settings and forms.
    #[default]
    Plain,
    /// A capsule of glass with the selection in the tint, for above content.
    Glass,
}

impl SegmentedControlStyle {
    fn height(self) -> f64 {
        match self {
            Self::Plain => 32.0,
            Self::Glass => 36.0,
        }
    }

    /// Between the edge and the lens.
    fn inset(self) -> f64 {
        match self {
            Self::Plain => 2.0,
            Self::Glass => 3.0,
        }
    }

    /// Beside a title, on both sides together.
    fn padding(self) -> f64 {
        match self {
            Self::Plain => 18.0,
            Self::Glass => 32.0,
        }
    }

    fn text(self, selected: bool) -> TextStyle {
        match self {
            Self::Plain => TextStyle::FOOTNOTE.weight(if selected { FontWeight::MEDIUM } else { FontWeight::NORMAL }),
            Self::Glass => TextStyle::SUBHEADLINE.weight(FontWeight::MEDIUM),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Segment {
    /// Told to assistive tools, and shown unless there is only a symbol.
    pub title: SharedString,
    pub symbol: Option<Symbol>,
    pub shows_title: bool,
    pub enabled: bool,
}

impl Segment {
    pub fn new(title: impl Into<SharedString>) -> Self {
        Self { title: title.into(), symbol: None, shows_title: true, enabled: true }
    }

    pub fn symbol(mut self, symbol: Symbol) -> Self {
        self.symbol = Some(symbol);
        self
    }

    /// Shows only the symbol.
    pub fn hides_title(mut self) -> Self {
        self.shows_title = false;
        self
    }

    pub fn disabled(mut self) -> Self {
        self.enabled = false;
        self
    }
}

impl From<&'static str> for Segment {
    fn from(title: &'static str) -> Self {
        Self::new(title)
    }
}

struct Drag {
    start: f64,
    /// The press began on the selected segment, whose lens goes along.
    lens: bool,
    highlighted: Option<usize>,
}

/// Emits [`ValueChanged`] with the index of the segment the user selects.
pub struct SegmentedControl {
    host: Host,
    style: SegmentedControlStyle,
    segments: Vec<Segment>,
    selected: usize,
    enabled: bool,
    /// Where one segment ends and the next begins, from left to right.
    edges: Vec<f64>,
    right_to_left: bool,
    drag: Option<Drag>,
    layer: Layer,
    glass: GlassGroup,
    /// What moves with a press.
    platter: Layer,
    track: Layer,
    normal: Layer,
    /// What the lens shows in place of the plain row.
    chosen: Layer,
    lens: LiquidLens,
    press: Press,
    center: Animated,
    width: Animated,
    /// How strongly each plain segment is drawn.
    shades: Vec<Animated>,
    normal_items: Vec<Layer>,
    chosen_items: Vec<Layer>,
    last_shades: Vec<f64>,
    measured: Option<(gpui::Font, f64)>,
    drawn: Option<(Size, Environment, gpui::Font, bool)>,
    last_glass_rect: Option<Rect>,
    advanced_at: Option<f64>,
}

control_view!(SegmentedControl);
impl EventEmitter<ValueChanged<usize>> for SegmentedControl {}

impl SegmentedControl {
    /// `selected` has to be the index of an enabled segment.
    pub fn new(segments: impl IntoIterator<Item = impl Into<Segment>>, selected: usize, _: &mut Context<Self>) -> Self {
        let segments: Vec<Segment> = segments.into_iter().map(Into::into).collect();
        assert!(segments.get(selected).is_some_and(|segment| segment.enabled), "select an enabled segment");
        let [layer, platter, track, normal, chosen] = std::array::from_fn(|_| Layer::new());
        let glass = GlassGroup::new(1.0);
        let press = Press::new(PressKind::Glass);
        let mut lens = LiquidLens::new(LensStyle::Large);
        chosen.set_draws_in_parent(false);
        // The lens cuts itself out of a picture of the row, not out of the window.
        normal.set_isolates(true);
        lens.set_content(Some(&chosen));
        lens.cut_out_of(&normal);
        layer.add_sublayer(glass.layer());
        layer.add_sublayer(&platter);
        for sublayer in [&track, &normal, &chosen, lens.layer(), press.layer()] {
            platter.add_sublayer(sublayer);
        }
        Self {
            host: Host::default(),
            style: SegmentedControlStyle::Plain,
            shades: vec![Animated::at(1.0); segments.len()],
            segments,
            selected,
            enabled: true,
            edges: Vec::new(),
            right_to_left: false,
            drag: None,
            layer,
            glass,
            platter,
            track,
            normal,
            chosen,
            lens,
            press,
            center: Animated::default(),
            width: Animated::default(),
            drawn: None,
            normal_items: Vec::new(),
            chosen_items: Vec::new(),
            last_shades: Vec::new(),
            measured: None,
            last_glass_rect: None,
            advanced_at: None,
        }
    }

    pub fn style(mut self, style: SegmentedControlStyle) -> Self {
        self.style = style;
        self.measured = None;
        self.drawn = None;
        self.last_glass_rect = None;
        self
    }

    pub fn selected_index(&self) -> usize {
        self.selected
    }

    /// Does nothing for a segment that is disabled or not there.
    pub fn set_selected_index(&mut self, index: usize, animated: bool, cx: &mut Context<Self>) {
        if !self.can_select(index) {
            return;
        }
        self.selected = index;
        self.let_go();
        self.go_to_selected(animated);
        cx.notify();
    }

    pub fn set_enabled(&mut self, enabled: bool, cx: &mut Context<Self>) {
        self.enabled = enabled;
        if !enabled {
            self.let_go();
            self.go_to_selected(false);
        }
        cx.notify();
    }

    fn can_select(&self, index: usize) -> bool {
        self.segments.get(index).is_some_and(|segment| segment.enabled)
    }

    fn let_go(&mut self) {
        self.drag = None;
        self.press.cancel();
        self.shades.iter_mut().for_each(|shade| shade.target = 1.0);
    }

    fn select(&mut self, index: usize, cx: &mut Context<Self>) {
        let changes = index != self.selected && self.can_select(index);
        self.set_selected_index(index, true, cx);
        if changes {
            cx.emit(ValueChanged(index));
        }
    }

    /// The place from the left that a segment has, and the other way round.
    fn slot(&self, index: usize) -> usize {
        if self.right_to_left { self.segments.len() - 1 - index } else { index }
    }

    fn frame(&self, index: usize) -> Rect {
        let index = self.slot(index);
        let edge = |at: usize| self.edges.get(at).copied().unwrap_or(0.0);
        rect(edge(index), 0.0, edge(index + 1) - edge(index), self.style.height())
    }

    fn go_to_selected(&mut self, animated: bool) {
        let frame = self.frame(self.selected);
        self.center.target = frame.center().x;
        self.width.target = (frame.size.width - 2.0 * self.style.inset()).max(0.0);
        if !animated {
            self.center.set(self.center.target);
            self.width.set(self.width.target);
            self.lens.jump(false);
        }
    }

    fn nearest(&self, x: f64) -> usize {
        let last = self.segments.len() - 1;
        self.slot((0..last).find(|&index| x < self.edges[index + 1]).unwrap_or(last))
    }

    /// Where a lens dragged to `x` is. It resists past the ends.
    fn held_back(&self, x: f64) -> f64 {
        let pulled = |by: f64| (1.0 - 1.0 / (by / STRETCH * 0.55 + 1.0)) * STRETCH;
        let (first, last) =
            (self.frame(self.slot(0)).center().x, self.frame(self.slot(self.segments.len() - 1)).center().x);
        if x < first {
            first - pulled(first - x)
        } else if x > last {
            last + pulled(x - last)
        } else {
            x
        }
    }

    /// The text and the symbol of a segment, and how wide both are.
    fn content(&self, segment: &Segment, selected: bool, window: &Window) -> (Option<Paragraph>, f64, f64) {
        let style = self.style.text(selected);
        let title = segment.shows_title.then(|| Paragraph::new(&segment.title, style, 1e6, 1, window));
        let symbol = if segment.symbol.is_some() { (style.size * 1.2).round() } else { 0.0 };
        let gap = if title.is_some() && symbol > 0.0 { SYMBOL_GAP } else { 0.0 };
        let width = symbol + gap + title.as_ref().map_or(0.0, |title| title.width().ceil());
        (title, symbol, width)
    }

    fn draw(&mut self, environment: &Environment, window: &Window) {
        self.normal_items.clear();
        self.chosen_items.clear();
        self.last_shades.clear();
        for index in 0..self.segments.len() {
            self.last_shades.push(self.shade(index));
        }
        for selected in [false, true] {
            let row = if selected { &self.chosen } else { &self.normal };
            // The lens cuts itself out of the plain row, and that comes last.
            let mut old = row.sublayers();
            let cutout = if selected { None } else { old.pop() };
            old.iter().chain(&cutout).for_each(Layer::remove_from_superlayer);
            let color = match self.style {
                SegmentedControlStyle::Plain => DynamicColor::LABEL.resolve(environment.appearance),
                SegmentedControlStyle::Glass => Color::BLACK,
            };
            for (index, segment) in self.segments.iter().enumerate() {
                let frame = self.frame(index);
                let layer = Layer::new();
                layer.set_frame(frame);
                layer.set_opacity(self.last_shades[index]);
                let (title, side, width) = self.content(segment, selected, window);
                let start = environment.to_pixel((frame.size.width - width) / 2.0);
                let style = self.style.text(selected);
                if let Some(symbol) = segment.symbol {
                    let icon = symbol.layer(style.size, SymbolWeight::Medium, color, environment.display_scale);
                    let middle = if self.right_to_left { start + width - side / 2.0 } else { start + side / 2.0 };
                    center_on_pixels(&icon, point(middle, frame.size.height / 2.0), environment);
                    layer.add_sublayer(&icon);
                }
                if let Some(title) = title {
                    let top = (frame.size.height - style.line_height) / 2.0;
                    let baseline = environment.to_pixel(top + title.baseline_in_line());
                    let wide = title.width().ceil();
                    let glyphs = title.glyphs(
                        if self.right_to_left { start } else { start + width - wide },
                        baseline,
                        wide,
                        Alignment::Center,
                    );
                    layer.add_sublayer(&fine_text_layer(glyphs, color));
                }
                row.add_sublayer(&layer);
                if selected {
                    self.chosen_items.push(layer);
                } else {
                    self.normal_items.push(layer);
                }
            }
            if let Some(cutout) = cutout {
                row.add_sublayer(&cutout);
            }
        }
        if self.style == SegmentedControlStyle::Glass {
            self.normal.set_filters(vec![ink::tab_title(environment.appearance)]);
            let tint = environment.tint.resolve(environment.appearance);
            self.chosen.set_filters(vec![ink::tinted(tint, environment.appearance)]);
        }
    }

    fn shade(&self, index: usize) -> f64 {
        self.shades[index].value.clamp(0.0, 1.0) * if self.segments[index].enabled { 1.0 } else { 0.35 }
    }
}

impl Control for SegmentedControl {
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
        let share = 1.0 / self.segments.len() as f32;
        view.relative().role(Role::RadioGroup).children(self.segments.iter().enumerate().map(|(index, segment)| {
            let control = cx.entity();
            let enabled = self.enabled && segment.enabled;
            div()
                .id(("segment", index))
                .absolute()
                .top_0()
                .h_full()
                .left(relative(index as f32 * share))
                .w(relative(share))
                .role(Role::RadioButton)
                .aria_label(segment.title.clone())
                .aria_selected(self.selected == index)
                .aria_disabled(!enabled)
                .when(enabled, |segment| {
                    segment.on_a11y_action(gpui::AccessibleAction::Click, move |_, _, cx| {
                        control.update(cx, |control, cx| control.select(index, cx));
                    })
                })
        }))
    }

    fn extent(&mut self, _: &Environment, window: &Window) -> Extent {
        let font = window.text_style().font();
        let height = self.style.height();
        if let Some((cached_font, width)) = &self.measured
            && *cached_font == font
        {
            return Extent::Stretching(size(*width, height));
        }
        let widest = self
            .segments
            .iter()
            .map(|segment| self.content(segment, true, window).2.max(self.content(segment, false, window).2))
            .fold(0.0, f64::max);
        let each = (widest + self.style.padding()).max(height);
        let width = each * self.segments.len() as f64;
        self.measured = Some((font, width));
        Extent::Stretching(size(width, height))
    }

    fn layout(&mut self, extent: Size, environment: &Environment, window: &Window) {
        let drawn = Some((extent, *environment, window.text_style().font(), self.enabled));
        if self.drawn == drawn {
            return;
        }
        let resized = self.drawn.as_ref().is_none_or(|(before, ..)| *before != extent);
        self.drawn = drawn;
        let bounds = Rect::from_size(extent);
        for layer in [&self.layer, &self.platter, &self.track, &self.normal, &self.chosen] {
            layer.set_bounds(bounds);
            layer.set_position(bounds.center());
        }
        self.right_to_left = environment.right_to_left;
        let each = extent.width / self.segments.len() as f64;
        self.edges = (0..=self.segments.len()).map(|edge| environment.to_pixel(each * edge as f64)).collect();
        self.layer.set_opacity(if self.enabled { 1.0 } else { 0.5 });
        self.draw(environment, window);
        self.lens.set_environment(*environment);
        let radius = extent.height / 2.0;
        self.press.set_corner_radius(radius);
        match self.style {
            SegmentedControlStyle::Plain => {
                self.track.set_corner_radius(radius);
                self.track.set_background(DynamicColor::TERTIARY_SYSTEM_FILL.resolve(environment.appearance));
                let fill =
                    DynamicColor { light: Color::WHITE, dark: rgba(235.0 / 255.0, 235.0 / 255.0, 245.0 / 255.0, 0.3) };
                self.lens.fill = Some(fill.resolve(environment.appearance));
            }
            SegmentedControlStyle::Glass => {
                self.glass.set_display_scale(environment.display_scale);
                self.glass.set_material(GlassMaterial::resolve(
                    GlassVariant::Regular,
                    extent,
                    environment.appearance,
                    environment.display_scale,
                ));
            }
        }
        if resized {
            self.last_glass_rect = None;
            self.let_go();
            self.go_to_selected(false);
        }
    }

    fn advance(&mut self, moment: Moment) -> bool {
        let time = self.advanced_at.replace(moment.time).map_or(0.0, |last| (moment.time - last).max(0.0));
        let dragged = self.drag.as_ref().is_some_and(|drag| drag.lens);
        // With reduced motion it is at the chosen one at once. What a finger holds still follows it.
        if self.host.is_still && self.drag.is_none() {
            self.center.set(self.center.target);
            self.width.set(self.width.target);
        }
        self.center.advance(Spring::from_response(if dragged { 0.2 } else { 0.4 }, 0.85), time);
        self.width.advance(Spring::from_response(0.25, 1.0), time);
        let mut moves = self.drag.is_some();
        moves |= self.center.settle(0.001, 0.001);
        moves |= self.width.settle(0.001, 0.001);
        for shade in &mut self.shades {
            shade.advance(Spring::from_response(0.25, 1.0), time);
            moves |= shade.settle(0.001, 0.01);
        }
        for index in 0..self.segments.len() {
            let shade = self.shade(index);
            if self.last_shades.get(index).copied() != Some(shade) {
                if let Some(slot) = self.last_shades.get_mut(index) {
                    *slot = shade;
                }
                if let Some(layer) = self.normal_items.get(index) {
                    layer.set_opacity(shade);
                }
                if let Some(layer) = self.chosen_items.get(index) {
                    layer.set_opacity(shade);
                }
            }
        }

        let bounds = self.platter.bounds();
        let resting = size(self.width.value.max(0.0), bounds.size.height - 2.0 * self.style.inset());
        self.lens.set_geometry(
            point(self.center.value, bounds.size.height / 2.0),
            resting,
            size(resting.width + 24.0, resting.height + 16.0),
        );
        moves |= self.lens.advance(moment);
        if self.style == SegmentedControlStyle::Glass {
            moves |= self.press.advance(bounds.size, bounds.center() + moment.origin, 0.0, moment.time, time);
            let shape_rect = self.platter.placement().bounding_box(bounds);
            self.platter.set_transform(self.press.transform());
            if self.last_glass_rect != Some(shape_rect) {
                self.last_glass_rect = Some(shape_rect);
                self.glass.set_shapes([GlassShape::capsule(shape_rect)]);
            }
        }
        if !moves {
            self.advanced_at = None;
        }
        moves
    }

    fn is_enabled(&self) -> bool {
        self.enabled
    }

    fn touch(&mut self, touch: Touch, cx: &mut Context<Self>) {
        let (Point { x, .. }, extent) = (touch.location, self.platter.bounds().size);
        let near = Rect::from_size(extent).outset(REACH).contains(touch.location);
        let nearest = Some(self.nearest(x)).filter(|&index| self.can_select(index));
        if touch.phase == Phase::Began {
            let Some(index) = nearest else { return };
            if let Some((_, environment, ..)) = &self.drawn
                && self.style == SegmentedControlStyle::Glass
            {
                self.press.begin(touch.location, extent, environment.appearance);
            }
            let lens = index == self.selected;
            self.drag = Some(Drag { start: x, lens, highlighted: Some(index) });
            if lens {
                self.lens.set_lifted(true, touch.time);
            }
        }
        let dark = matches!(&self.drawn, Some((_, environment, ..)) if environment.appearance == Appearance::Dark);
        let Some(mut drag) = self.drag.take() else { return };
        self.press.move_to(touch.location, extent);
        if drag.lens {
            drag.highlighted = nearest.or(drag.highlighted);
            self.center.target = self.held_back(self.frame(self.selected).center().x + x - drag.start);
        } else {
            drag.highlighted = nearest.filter(|_| near);
        }
        for (index, shade) in self.shades.iter_mut().enumerate() {
            let dims = !drag.lens && drag.highlighted == Some(index) && index != self.selected;
            shade.target = if !dims {
                1.0
            } else if dark {
                0.4
            } else {
                0.2
            };
        }
        if matches!(touch.phase, Phase::Began | Phase::Moved) {
            self.drag = Some(drag);
            return;
        }
        self.press.end();
        self.shades.iter_mut().for_each(|shade| shade.target = 1.0);
        if let Some(index) = drag.highlighted.filter(|_| touch.phase == Phase::Ended)
            && index != self.selected
        {
            self.selected = index;
            // It goes up on its way and comes down again.
            self.lens.set_lifted(true, touch.time);
            cx.emit(ValueChanged(index));
        }
        self.lens.set_lifted(false, touch.time);
        self.go_to_selected(true);
    }

    fn key(&mut self, event: &gpui::KeyDownEvent, cx: &mut Context<Self>) -> bool {
        let count = self.segments.len();
        let enabled = |index: &usize| self.segments[*index].enabled;
        let next = match along(&event.keystroke.key, self.right_to_left) {
            "home" => (0..count).find(enabled),
            "end" => (0..count).rev().find(enabled),
            "right" | "down" => (1..=count).map(|step| (self.selected + step) % count).find(enabled),
            "left" | "up" => (1..=count).map(|step| (self.selected + count - step) % count).find(enabled),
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

    const WIDE: Size = size(300.0, 32.0);

    #[gpui::test]
    fn a_click_selects_and_only_a_change_is_told(cx: &mut gpui::TestAppContext) {
        let mut b = bench(cx, WIDE, |cx| SegmentedControl::new(["Day", "Week", "Month"], 0, cx));
        let events = b.told::<ValueChanged<usize>>();
        for _ in 0..2 {
            b.press(250.0, 16.0);
            b.release(250.0, 16.0);
        }
        assert_eq!(*events.borrow(), [ValueChanged(2)]);
    }

    #[gpui::test]
    fn a_press_that_goes_far_away_selects_nothing(cx: &mut gpui::TestAppContext) {
        let mut b = bench(cx, WIDE, |cx| SegmentedControl::new(["Day", "Week", "Month"], 0, cx));
        let events = b.told::<ValueChanged<usize>>();
        b.press(250.0, 16.0);
        b.drag(250.0, 200.0);
        b.release(250.0, 200.0);
        assert!(events.borrow().is_empty());
    }

    #[gpui::test]
    fn the_lens_is_dragged_to_another_segment_from_anywhere(cx: &mut gpui::TestAppContext) {
        let mut b = bench(cx, WIDE, |cx| SegmentedControl::new(["Day", "Week", "Month"], 0, cx));
        let events = b.told::<ValueChanged<usize>>();
        b.press(50.0, 16.0);
        b.drag(150.0, 200.0);
        b.release(150.0, 200.0);
        assert_eq!(*events.borrow(), [ValueChanged(1)]);
    }

    #[gpui::test]
    fn a_disabled_segment_is_skipped_by_keys_and_ignores_clicks(cx: &mut gpui::TestAppContext) {
        let segments = [Segment::new("Day"), Segment::new("Week").disabled(), Segment::new("Month")];
        let mut b = bench(cx, WIDE, |cx| SegmentedControl::new(segments, 0, cx));
        let events = b.told::<ValueChanged<usize>>();
        b.press(150.0, 16.0);
        b.release(150.0, 16.0);
        assert!(events.borrow().is_empty());
        b.press(50.0, 16.0);
        b.release(50.0, 16.0);
        b.keys("right");
        b.keys("right");
        assert_eq!(*events.borrow(), [ValueChanged(2), ValueChanged(0)]);
    }
}
