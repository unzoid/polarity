//! Words on a capsule of glass, one of them under a lens that slides to the next one.

use crate::animation::{Animated, Spring};
use crate::colors::DynamicColor;
use crate::control::{Control, Environment, Extent, Host, Moment, Phase, Touch, ValueChanged, along, control_view};
use crate::glass::{GlassGroup, GlassMaterial, GlassShape, GlassVariant};
use crate::lens::{LensStyle, LiquidLens};
use crate::text::{Alignment, Paragraph, TextStyle, fine_text_layer};
use gpui::{Context, EventEmitter, FontWeight, Role, SharedString, Window, div, prelude::*, px};
use uiui_render::color::rgba;
use uiui_render::geometry::{Rect, Size, point, rect, size};
use uiui_render::layer::{CornerCurve, Layer};

const HEIGHT: f64 = 36.0;
/// Where there is room, and the lens is all that is seen.
const TALL: f64 = 46.0;
/// Between the edge and the lens.
const INSET: f64 = 3.0;
/// How far past an end the mouse has to be for the lens to be at the edge.
const GIVE: f64 = 60.0;
/// Beside each word.
const PADDING: f64 = 15.0;
const TEXT: TextStyle = TextStyle::new(14.0, 18.0).weight(FontWeight::MEDIUM);
/// What makes the lens stand out from the glass below.
const PLATE: DynamicColor =
    DynamicColor { light: DynamicColor::TERTIARY_SYSTEM_FILL.light, dark: rgba(1.0, 1.0, 1.0, 0.15) };
/// How bright a word is that is not chosen, and with the mouse over it.
const DIM: f64 = 0.62;
const HOVERED: f64 = 0.85;

/// Emits [`ValueChanged`] with the index of the word the user chooses.
pub struct GlassTabs {
    host: Host,
    names: Vec<SharedString>,
    chosen: Option<usize>,
    /// Where one word ends and the next begins.
    edges: Vec<f64>,
    right_to_left: bool,
    hovered: Option<usize>,
    /// How far from the middle of its word the lens was taken, and where the mouse is now.
    held: Option<[f64; 2]>,
    /// The word a press began on, unless it took the lens.
    pressed: Option<usize>,
    layer: Layer,
    glass: GlassGroup,
    words: Layer,
    /// The words again, for the lens to bend.
    bent: Layer,
    plate: Layer,
    /// The words once more, on a plate that is filled with light.
    lit: Layer,
    word_layers: [Vec<Layer>; 2],
    lit_layers: Vec<Layer>,
    lit_drawn: bool,
    paragraphs: Vec<Paragraph>,
    paragraphs_font: Option<gpui::Font>,
    is_bare: bool,
    height: f64,
    lens: LiquidLens,
    center: Animated,
    width: Animated,
    seen: Animated,
    shades: Vec<Animated>,
    drawn: Option<(Size, Environment, gpui::Font)>,
    advanced_at: Option<f64>,
}

control_view!(GlassTabs);
impl EventEmitter<ValueChanged<usize>> for GlassTabs {}

impl GlassTabs {
    pub fn new(
        names: impl IntoIterator<Item = impl Into<SharedString>>,
        chosen: Option<usize>,
        _: &mut Context<Self>,
    ) -> Self {
        let names: Vec<SharedString> = names.into_iter().map(Into::into).collect();
        let [layer, words, bent, plate, lit] = std::array::from_fn(|_| Layer::new());
        let glass = GlassGroup::new(1.0);
        let mut lens = LiquidLens::new(LensStyle::Steady);
        bent.set_draws_in_parent(false);
        // The lens cuts itself out of a picture of the words, not out of the window.
        words.set_isolates(true);
        lens.set_content(Some(&bent));
        lens.cut_out_of(&words);
        lens.warps_below = false;
        plate.set_corner_curve(CornerCurve::Continuous);
        plate.set_masks_to_bounds(true);
        plate.add_sublayer(&lit);
        // Below the lens the plate would be bent as well, and its edge would show.
        for sublayer in [glass.layer(), &words, &bent, lens.layer(), &plate] {
            layer.add_sublayer(sublayer);
        }
        Self {
            host: Host::default(),
            shades: vec![Animated::at(DIM); names.len()],
            names,
            chosen,
            edges: Vec::new(),
            right_to_left: false,
            hovered: None,
            held: None,
            pressed: None,
            layer,
            glass,
            words,
            bent,
            plate,
            lit,
            word_layers: [Vec::new(), Vec::new()],
            lit_layers: Vec::new(),
            lit_drawn: false,
            paragraphs: Vec::new(),
            paragraphs_font: None,
            is_bare: false,
            height: HEIGHT,
            lens,
            center: Animated::default(),
            width: Animated::default(),
            seen: Animated::at(if chosen.is_some() { 1.0 } else { 0.0 }),
            drawn: None,
            advanced_at: None,
        }
    }

    pub fn chosen(&self) -> Option<usize> {
        self.chosen
    }

    /// Without one, none of them is chosen.
    pub fn choose(&mut self, chosen: Option<usize>, cx: &mut Context<Self>) {
        let chosen = chosen.filter(|&index| index < self.names.len());
        if self.chosen != chosen {
            self.chosen = chosen;
            cx.notify();
        }
    }

    /// Leaves out the capsule below the words, where they lie on something calm. The lens is higher then.
    pub fn set_bare(&mut self, bare: bool, cx: &mut Context<Self>) {
        if self.is_bare != bare {
            self.is_bare = bare;
            self.height = if bare { TALL } else { HEIGHT };
            self.glass.layer().set_hidden(bare);
            cx.notify();
        }
    }

    fn press(&mut self, index: usize, cx: &mut Context<Self>) {
        if self.chosen != Some(index) {
            self.choose(Some(index), cx);
            cx.emit(ValueChanged(index));
        }
    }

    /// The place from the left that a word has, and the other way round.
    fn slot(&self, index: usize) -> usize {
        if self.right_to_left { self.names.len() - 1 - index } else { index }
    }

    fn frame(&self, index: usize) -> Rect {
        let index = self.slot(index);
        let edge = |at: usize| self.edges.get(at).copied().unwrap_or(0.0);
        rect(edge(index), 0.0, edge(index + 1) - edge(index), self.height)
    }

    fn nearest(&self, x: f64) -> usize {
        let last = self.names.len().saturating_sub(1);
        self.slot((0..last).find(|&index| x < self.edges[index + 1]).unwrap_or(last))
    }

    /// Where a lens as wide as it is now can be. Dragged past the ends it gives way a little, up to the edge of
    /// the glass, and never leaves it.
    fn held_back(&self, x: f64) -> f64 {
        let half = self.width.value / 2.0;
        let (first, last) = (INSET + half, (self.edges.last().copied().unwrap_or(0.0) - half).max(INSET + half));
        let pulled = |by: f64| INSET * (by / GIVE).tanh();
        if x < first {
            first - pulled(first - x)
        } else if x > last {
            last + pulled(x - last)
        } else {
            x
        }
    }

    fn ensure_paragraphs(&mut self, window: &Window) {
        let font = window.text_style().font();
        if self.paragraphs_font.as_ref() != Some(&font) || self.paragraphs.len() != self.names.len() {
            self.paragraphs_font = Some(font);
            self.paragraphs = self.names.iter().map(|name| Paragraph::new(name, TEXT, 1e6, 1, window)).collect();
            self.drawn = None;
            self.lit_drawn = false;
        }
    }

    fn fill_row(
        row: &Layer,
        stored: &mut Vec<Layer>,
        paragraphs: &[Paragraph],
        frames: &[Rect],
        height: f64,
        color: uiui_render::color::Color,
        environment: &Environment,
        keeps_cutout_last: bool,
    ) {
        stored.drain(..).for_each(|layer| layer.remove_from_superlayer());
        stored.reserve(paragraphs.len());
        for (index, (title, &frame)) in paragraphs.iter().zip(frames).enumerate() {
            let wide = title.width().ceil();
            let start = environment.to_pixel((frame.size.width - wide) / 2.0);
            let baseline = environment.to_pixel((height - TEXT.line_height) / 2.0 + title.baseline_in_line());
            let layer = Layer::new();
            layer.set_frame(frame);
            layer.add_sublayer(&fine_text_layer(title.glyphs(start, baseline, wide, Alignment::Center), color));
            if keeps_cutout_last {
                // The lens cuts itself out of the words, and that layer stays last.
                row.insert_sublayer(&layer, index);
            } else {
                row.add_sublayer(&layer);
            }
            stored.push(layer);
        }
    }

    fn draw(&mut self, environment: &Environment, draw_base: bool) {
        let frames: Vec<_> = (0..self.names.len()).map(|index| self.frame(index)).collect();
        if draw_base {
            let color = DynamicColor::LABEL.resolve(environment.appearance);
            let rows = [(&self.words, true), (&self.bent, false)];
            for ((row, keeps_cutout_last), stored) in rows.into_iter().zip(&mut self.word_layers) {
                Self::fill_row(
                    row,
                    stored,
                    &self.paragraphs,
                    &frames,
                    self.height,
                    color,
                    environment,
                    keeps_cutout_last,
                );
            }
            self.lit_drawn = false;
        }
        if environment.is_lit && !self.lit_drawn {
            let color = environment.light()[1];
            Self::fill_row(
                &self.lit,
                &mut self.lit_layers,
                &self.paragraphs,
                &frames,
                self.height,
                color,
                environment,
                false,
            );
            self.lit_drawn = true;
        }
    }

    /// As bright as the lens is near, which it only is at the end of its way.
    fn brightness(&self, index: usize) -> f64 {
        let frame = self.frame(index);
        let far = ((self.center.value - frame.center().x) / (frame.size.width / 2.0).max(1.0)).abs();
        let near = (1.0 - far).clamp(0.0, 1.0) * self.seen.value.clamp(0.0, 1.0);
        let shade = self.shades[index].value;
        shade + (1.0 - shade) * near
    }
}

impl Control for GlassTabs {
    fn host(&mut self) -> &mut Host {
        &mut self.host
    }

    fn layer(&self) -> &Layer {
        &self.layer
    }

    fn can_be_lit(&self) -> bool {
        self.chosen.is_some()
    }

    fn semantics(&self, view: gpui::Stateful<gpui::Div>, cx: &Context<Self>) -> gpui::Stateful<gpui::Div> {
        view.relative().flex_none().role(Role::TabList).children(self.names.iter().enumerate().map(|(index, name)| {
            let (control, frame) = (cx.entity(), self.frame(index));
            div()
                .id(("tab", index))
                .absolute()
                .top_0()
                .h_full()
                .physical()
                .left(px(frame.min_x() as f32))
                .w(px(frame.size.width as f32))
                .role(Role::Tab)
                .aria_label(name.clone())
                .aria_selected(self.chosen == Some(index))
                .on_hover(cx.listener(move |tabs, hovered: &bool, _, cx| {
                    if *hovered {
                        tabs.hovered = Some(index);
                    } else if tabs.hovered == Some(index) {
                        tabs.hovered = None;
                    }
                    cx.notify();
                }))
                .on_a11y_action(gpui::AccessibleAction::Click, move |_, _, cx| {
                    control.update(cx, |control, cx| control.press(index, cx));
                })
        }))
    }

    fn extent(&mut self, environment: &Environment, window: &Window) -> Extent {
        self.ensure_paragraphs(window);
        let mut edge = INSET;
        self.edges.clear();
        self.edges.reserve(self.paragraphs.len() + 1);
        self.edges.push(edge);
        self.right_to_left = environment.right_to_left;
        for index in 0..self.paragraphs.len() {
            let title = &self.paragraphs[self.slot(index)];
            edge += environment.to_pixel(title.width().ceil() + 2.0 * PADDING);
            self.edges.push(edge);
        }
        Extent::Fixed(size(edge + INSET, self.height))
    }

    fn layout(&mut self, extent: Size, environment: &Environment, window: &Window) {
        self.ensure_paragraphs(window);
        let font = window.text_style().font();
        let drawn = Some((extent, *environment, font.clone()));
        if self.drawn == drawn {
            return;
        }
        let is_moved = self.drawn.as_ref().is_none_or(|(before, ..)| *before != extent);
        let draw_base = self.drawn.as_ref().is_none_or(|(before_extent, before_env, before_font)| {
            *before_extent != extent
                || before_env.appearance != environment.appearance
                || before_env.display_scale != environment.display_scale
                || *before_font != font
        });
        self.drawn = drawn;
        let bounds = Rect::from_size(extent);
        for layer in [&self.layer, &self.words, &self.bent, &self.lit] {
            layer.set_frame(bounds);
        }
        self.draw(environment, draw_base);
        self.lens.set_environment(*environment);
        if draw_base {
            let (appearance, scale) = (environment.appearance, environment.display_scale);
            self.glass.set_display_scale(scale);
            self.glass.set_material(GlassMaterial::resolve(GlassVariant::Regular, extent, appearance, scale));
            self.glass.set_shapes([GlassShape::capsule(bounds)]);
        }
        self.plate.set_background(if environment.is_lit {
            environment.light()[0]
        } else {
            PLATE.resolve(environment.appearance)
        });
        self.lit.set_hidden(!environment.is_lit);
        if is_moved {
            // It comes where it belongs.
            self.width.set(0.0);
        }
    }

    fn advance(&mut self, moment: Moment) -> bool {
        let time = self.advanced_at.replace(moment.time).map_or(0.0, |last| (moment.time - last).max(0.0));
        self.seen.target = if self.chosen.is_some() { 1.0 } else { 0.0 };
        if let Some(chosen) = self.chosen {
            let frame = self.frame(chosen);
            // One that was not there comes where it belongs.
            if self.width.value <= 0.0 || self.seen.value < 0.01 {
                self.center.set(frame.center().x);
                self.width.set(frame.size.width);
            }
            if let Some([from, at]) = self.held {
                // It is as wide as the word below it.
                self.width.target = self.frame(self.nearest(at - from)).size.width;
                self.center.target = self.held_back(at - from);
            } else {
                self.width.target = frame.size.width;
                self.center.target = frame.center().x;
                // With reduced motion it is at the chosen one at once.
                if self.host.is_still {
                    self.center.set(self.center.target);
                    self.width.set(self.width.target);
                }
            }
        }
        let slide = Spring::from_response(if self.held.is_some() { 0.12 } else { 0.32 }, 0.9);
        self.center.advance(slide, time);
        self.width.advance(slide, time);
        if self.held.is_some() {
            let half = self.width.value / 2.0;
            let edge = self.edges.last().map_or(0.0, |edge| edge + INSET);
            self.center.value = self.center.value.clamp(half, (edge - half).max(half));
        }
        self.seen.advance(Spring::from_response(0.22, 1.0), time);
        let mut moves = false;
        moves |= self.center.settle(0.01, 0.05);
        moves |= self.width.settle(0.01, 0.05);
        moves |= self.seen.settle(0.002, 0.02);
        for (index, shade) in self.shades.iter_mut().enumerate() {
            shade.target = if self.hovered == Some(index) { HOVERED } else { DIM };
            shade.advance(Spring::from_response(0.2, 1.0), time);
            moves |= shade.settle(0.002, 0.02);
        }
        for layers in &self.word_layers {
            for (index, layer) in layers.iter().enumerate() {
                layer.set_opacity(self.brightness(index));
            }
        }

        let seen = self.seen.value.clamp(0.0, 1.0);
        self.lens.set_opacity(seen);
        self.plate.set_opacity(seen);
        let own = size(self.width.value.max(0.0), self.height - 2.0 * INSET);
        let center = point(self.center.value, self.height / 2.0);
        self.lens.set_geometry(center, own, own);
        self.lens.advance(moment);
        let plate = self.lens.rect();
        self.plate.set_frame(plate);
        self.lit.set_frame(Rect::from_size(self.layer.bounds().size).offset(point(-plate.min_x(), -plate.min_y())));
        self.plate.set_corner_radius(own.height / 2.0);
        if !moves {
            self.advanced_at = None;
        }
        moves
    }

    fn touch(&mut self, touch: Touch, cx: &mut Context<Self>) {
        let x = touch.location.x;
        if self.names.is_empty() {
            return;
        }
        let nearest = self.nearest(x);
        match touch.phase {
            Phase::Began if self.chosen == Some(nearest) => self.held = Some([x - self.center.target, x]),
            Phase::Began => self.pressed = Some(nearest),
            Phase::Moved => {
                if let Some([_, at]) = &mut self.held {
                    *at = x;
                }
            }
            Phase::Ended => {
                let near = Rect::from_size(self.layer.bounds().size).contains(touch.location);
                let index = match (self.held.take(), self.pressed.take()) {
                    (Some([from, _]), _) => Some(self.nearest(x - from)),
                    (None, pressed) => pressed.filter(|&pressed| near && pressed == nearest),
                };
                if let Some(index) = index {
                    self.press(index, cx);
                }
            }
            Phase::Cancelled => (self.held, self.pressed) = (None, None),
        }
    }

    fn key(&mut self, event: &gpui::KeyDownEvent, cx: &mut Context<Self>) -> bool {
        let last = self.names.len().saturating_sub(1);
        let next = match (along(&event.keystroke.key, self.right_to_left), self.chosen) {
            ("home", _) | ("left" | "right", None) => 0,
            ("end", _) => last,
            // Whoever has something beside the tabs can go there.
            ("left", Some(0)) => return false,
            ("right", Some(chosen)) if chosen >= last => return false,
            ("left", Some(chosen)) => chosen - 1,
            ("right", Some(chosen)) => chosen + 1,
            _ => return false,
        };
        self.press(next, cx);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::bench;

    const PLACE: Size = size(500.0, 60.0);

    #[gpui::test]
    fn a_click_chooses_and_the_lens_goes_there(cx: &mut gpui::TestAppContext) {
        let mut b = bench(cx, PLACE, |cx| GlassTabs::new(["Movies", "Shows", "Anime"], Some(0), cx));
        let events = b.told::<ValueChanged<usize>>();
        let middle = b.read(|tabs| tabs.frame(2).center().x);
        for _ in 0..2 {
            b.press(middle, 18.0);
            b.release(middle, 18.0);
        }
        b.wait(1.0);
        assert_eq!(*events.borrow(), [ValueChanged(2)]);
        assert_eq!(b.read(|tabs| tabs.center.value), middle);
    }

    #[gpui::test]
    fn the_lens_is_dragged_to_another_word(cx: &mut gpui::TestAppContext) {
        let mut b = bench(cx, PLACE, |cx| GlassTabs::new(["Movies", "Shows", "Anime"], Some(0), cx));
        let events = b.told::<ValueChanged<usize>>();
        let [first, second] = b.read(|tabs| [0, 1].map(|index| tabs.frame(index).center().x));
        b.press(first, 18.0);
        b.drag(second, 18.0);
        assert!(events.borrow().is_empty());
        b.release(second, 18.0);
        assert_eq!(*events.borrow(), [ValueChanged(1)]);
    }

    #[gpui::test]
    fn the_lens_never_leaves_the_glass(cx: &mut gpui::TestAppContext) {
        let mut b =
            bench(cx, PLACE, |cx| GlassTabs::new(["Episodes", "Ratings", "More Like This", "Art"], Some(2), cx));
        let (middle, end) = b.read(|tabs| (tabs.frame(2).center().x, tabs.layer.bounds().size.width));
        b.press(middle, 18.0);
        for far in [end + 400.0, -400.0] {
            b.drag(far, 18.0);
            for _ in 0..40 {
                b.wait(0.02);
                let [left, right] = b.read(|tabs| [-0.5, 0.5].map(|side| tabs.center.value + side * tabs.width.value));
                assert!(left >= -0.5 && right <= end + 0.5, "{left} to {right} on 0 to {end}");
            }
        }
        b.release(-400.0, 18.0);
        assert_eq!(b.read(|tabs| tabs.chosen), Some(0));
    }

    #[gpui::test]
    fn keys_go_from_word_to_word_and_nothing_can_be_chosen_too(cx: &mut gpui::TestAppContext) {
        let mut b = bench(cx, PLACE, |cx| GlassTabs::new(["Movies", "Shows"], Some(0), cx));
        let events = b.told::<ValueChanged<usize>>();
        b.press(20.0, 18.0);
        b.release(20.0, 18.0);
        b.keys("right");
        b.keys("right");
        b.update(|tabs, cx| tabs.choose(None, cx));
        b.wait(1.0);
        assert_eq!(b.read(|tabs| tabs.seen.value), 0.0);
        assert_eq!(*events.borrow(), [ValueChanged(1)]);
    }
}
