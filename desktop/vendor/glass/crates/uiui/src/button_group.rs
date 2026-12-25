//! Glass buttons that share one piece of glass: side by side, or folded into the first of them.

use crate::animation::{Animated, Spring};
use crate::control::{Host, ValueChanged};
use crate::glass::{GlassGroup, GlassMaterial, GlassShape};
use crate::glass_button::{Gather, GlassButton, GlassButtonEvent};
use gpui::{Bounds, Context, Entity, EventEmitter, IntoElement, Pixels, Render, Window, canvas, div, prelude::*, px};
use std::cell::RefCell;
use std::rc::Rc;
use uiui_render::geometry::{Point, Rect, point};
use uiui_render::paint;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Axis {
    #[default]
    Horizontal,
    Vertical,
}

#[derive(Default)]
struct SharedGlassCache {
    scale: Option<f64>,
    material: Option<GlassMaterial>,
    smoothness: Option<f64>,
    shapes: Vec<GlassShape>,
    scratch: Vec<GlassShape>,
}

/// The glass below a row of buttons.
#[derive(Clone)]
struct SharedGlass {
    glass: Rc<GlassGroup>,
    buttons: Rc<[Entity<GlassButton>]>,
    cache: Rc<RefCell<SharedGlassCache>>,
}

impl SharedGlass {
    /// Buttons with a tint keep their own glass, which has another colour.
    fn new<T: 'static>(buttons: Vec<Entity<GlassButton>>, cx: &mut Context<T>) -> Self {
        for button in &buttons {
            button.update(cx, |button, _| {
                if !button.is_prominent() {
                    button.join();
                }
            });
        }
        Self { glass: Rc::new(GlassGroup::new(1.0)), buttons: buttons.into(), cache: Rc::default() }
    }

    /// Goes before the buttons, which are `gap` apart at rest. `place` hears of the bounds of all before
    /// the buttons are placed.
    fn element<F: FnOnce(Bounds<Pixels>, &mut Window, &mut gpui::App) + 'static>(
        &self,
        gap: f64,
        place: F,
    ) -> impl IntoElement + use<F> {
        let Self { glass, buttons, cache } = self.clone();
        canvas(place, move |bounds, (), window, cx| {
            let corner = point(f32::from(bounds.origin.x).into(), f32::from(bounds.origin.y).into());
            let Some(first) = buttons.first() else { return };
            let scale: f64 = window.scale_factor().into();
            let material = first.read(cx).glass_material();
            let mut cache = cache.borrow_mut();
            cache.scratch.clear();
            cache.scratch.extend(
                buttons
                    .iter()
                    .filter_map(|button| button.read(cx).grouped_shape())
                    .map(|shape| GlassShape { rect: shape.rect.offset(point(-corner.x, -corner.y)), ..shape }),
            );
            let smooth = smoothness(&cache.scratch, gap);
            if cache.scale != Some(scale) {
                cache.scale = Some(scale);
                glass.set_display_scale(scale);
            }
            if cache.material != Some(material) {
                cache.material = Some(material);
                glass.set_material(material);
            }
            if cache.smoothness != Some(smooth) {
                cache.smoothness = Some(smooth);
                glass.set_smoothness(smooth);
            }
            if cache.shapes != cache.scratch {
                let SharedGlassCache { shapes, scratch, .. } = &mut *cache;
                std::mem::swap(shapes, scratch);
                glass.set_shapes(shapes.iter().copied());
            }
            paint(glass.layer(), bounds.origin, Bounds::new(Default::default(), window.viewport_size()), window);
        })
        .absolute()
        .inset_0()
    }

    fn row(&self, axis: Axis, gap: f64) -> gpui::Div {
        div()
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .when(axis == Axis::Vertical, |row| row.flex_col())
            .gap(px(gap as f32))
    }
}

/// Outlines that face each other melt once they are closer than half the smoothness, and bulge from the
/// whole of it on. At rest that is the gap, so every outline is its own. The closer two come, the further
/// they reach for each other.
fn smoothness(shapes: &[GlassShape], gap: f64) -> f64 {
    let between = |a: Rect, b: Rect| {
        let across = (a.min_x().max(b.min_x()) - a.max_x().min(b.max_x())).max(0.0);
        let down = (a.min_y().max(b.min_y()) - a.max_y().min(b.max_y())).max(0.0);
        across.max(down)
    };
    let closest = shapes.windows(2).map(|pair| between(pair[0].rect, pair[1].rect)).fold(gap, f64::min);
    2.0 * gap - closest
}

/// Buttons side by side. One that is pressed grows and its glass flows into that of its neighbour.
pub struct GlassButtonGroup {
    shared: SharedGlass,
    axis: Axis,
    gap: f64,
}

impl GlassButtonGroup {
    pub fn new(buttons: Vec<Entity<GlassButton>>, cx: &mut Context<Self>) -> Self {
        Self { shared: SharedGlass::new(buttons, cx), axis: Axis::Horizontal, gap: 10.0 }
    }

    pub fn axis(mut self, axis: Axis) -> Self {
        self.axis = axis;
        self
    }

    pub fn gap(mut self, gap: Pixels) -> Self {
        self.gap = f32::from(gap).into();
        self
    }
}

impl Render for GlassButtonGroup {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.shared
            .row(self.axis, self.gap)
            .child(self.shared.element(self.gap, |_, _, _| {}))
            .children(self.shared.buttons.iter().cloned())
    }
}

/// One button that splits into several, and takes them back. The first is the one that stays, and a
/// press on it does both. It takes up the room of all of them. Emits [`ValueChanged`] when the user
/// opens or closes it.
pub struct GlassMorph {
    host: Host,
    shared: SharedGlass,
    axis: Axis,
    gap: f64,
    turn: f64,
    expanded: bool,
    progress: Animated,
    advanced_at: Option<f64>,
    last_gather: Option<(Point, u64, bool, u64)>,
}

impl EventEmitter<ValueChanged<bool>> for GlassMorph {}

impl GlassMorph {
    pub fn new(buttons: Vec<Entity<GlassButton>>, cx: &mut Context<Self>) -> Self {
        if let Some(first) = buttons.first() {
            cx.subscribe(first, |morph, _, event: &GlassButtonEvent, cx| {
                if *event == GlassButtonEvent::Pressed {
                    let expanded = !morph.expanded;
                    morph.set_expanded(expanded, true, cx);
                    cx.emit(ValueChanged(expanded));
                }
            })
            .detach();
        }
        Self {
            host: Host::default(),
            shared: SharedGlass::new(buttons, cx),
            axis: Axis::Horizontal,
            gap: 16.0,
            turn: 0.0,
            expanded: false,
            progress: Animated::default(),
            advanced_at: None,
            last_gather: None,
        }
    }

    pub fn axis(mut self, axis: Axis) -> Self {
        self.axis = axis;
        self
    }

    pub fn gap(mut self, gap: Pixels) -> Self {
        self.gap = f32::from(gap).into();
        self
    }

    /// Turns what is on the first button by this many degrees while it opens. A plus turned by 45 is
    /// a cross.
    pub fn turns(mut self, degrees: f64) -> Self {
        self.turn = degrees.to_radians();
        self
    }

    pub fn is_expanded(&self) -> bool {
        self.expanded
    }

    pub fn set_expanded(&mut self, expanded: bool, animated: bool, cx: &mut Context<Self>) {
        self.expanded = expanded;
        self.last_gather = None;
        self.progress.target = if expanded { 1.0 } else { 0.0 };
        if !animated {
            self.progress.set(self.progress.target);
        }
        cx.notify();
    }

    fn place(&mut self, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let now = self.host.now(cx);
        let interval = self.advanced_at.replace(now).map_or(0.0, |last| (now - last).clamp(0.0, 0.1));
        let response = if self.expanded { 0.46 } else { 0.42 };
        self.progress.advance(Spring::from_response(response, 0.91), interval);
        let moving = self.progress.settle(0.0005, 0.005);
        if moving {
            window.request_animation_frame();
        } else {
            self.advanced_at = None;
        }
        let middle = bounds.center();
        let center = point(f32::from(middle.x).into(), f32::from(middle.y).into());
        let gather_key = (center, self.progress.value.to_bits(), self.expanded, self.turn.to_bits());
        if !moving && self.last_gather == Some(gather_key) {
            return;
        }
        self.last_gather = Some(gather_key);
        let gather = Gather { center, progress: self.progress.value, leads: false, turn: 0.0, opens: self.expanded };
        for (index, button) in self.shared.buttons.iter().enumerate() {
            let leads = index == 0;
            let turn = if leads { self.turn * self.progress.value } else { 0.0 };
            button.update(cx, |button, _| button.gather(Gather { leads, turn, ..gather }));
        }
    }
}

impl Render for GlassMorph {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let morph = cx.entity();
        let place = move |bounds, window: &mut Window, cx: &mut gpui::App| {
            morph.update(cx, |morph, cx| morph.place(bounds, window, cx));
        };
        self.shared
            .row(self.axis, self.gap)
            .child(self.shared.element(self.gap, place))
            .children(self.shared.buttons.iter().cloned())
    }
}
