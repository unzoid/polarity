//! What every control shares: where it sits in GPUI, its clock and its touches.
//!
//! A control is a GPUI entity. GPUI places it like any other view, the control draws itself with
//! layers of its own.

use crate::colors::DynamicColor;
use crate::glass::Appearance;
use gpui::{
    App, AvailableSpace, Bounds, Context, Element, ElementId, Entity, GlobalElementId, Hitbox, HitboxBehavior,
    InspectorElementId, LayoutId, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Window,
    WindowAppearance, canvas, px,
};
use std::panic;
use std::time::Instant;
use uiui_render::color::Color;
use uiui_render::geometry::{Point, Rect, Size, point, size};
use uiui_render::layer::Layer;
use uiui_render::paint;

/// How controls look, for the whole application. Set it with `cx.set_global`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Theme {
    /// Follows the system without one.
    pub appearance: Option<Appearance>,
    pub tint: DynamicColor,
    /// Buttons with the keyboard's focus are filled with light instead of having a ring around them, which
    /// is seen better from a couch.
    pub lights_focus: bool,
}

impl gpui::Global for Theme {}

impl Default for Theme {
    fn default() -> Self {
        Self { appearance: None, tint: DynamicColor::BLUE, lights_focus: false }
    }
}

/// A control emits this when somebody changes its value. Changes made by the program are not told.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ValueChanged<T>(pub T);

/// What a control's colours and glass depend on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Environment {
    pub appearance: Appearance,
    pub display_scale: f64,
    pub tint: DynamicColor,
    /// As `set_deep` has it. It is here so that what was drawn before is drawn again.
    pub is_deep: bool,
    /// The control has the keyboard's focus, and the theme wants that filled with light.
    pub is_lit: bool,
    /// What is in a row begins at the right.
    pub right_to_left: bool,
}

/// The arrow key as it is meant: right is on, wherever a row begins.
pub(crate) fn along(key: &str, right_to_left: bool) -> &str {
    match key {
        "left" if right_to_left => "right",
        "right" if right_to_left => "left",
        key => key,
    }
}

impl Environment {
    /// What something lit is filled with, and what is drawn on it.
    pub(crate) fn light(self) -> [Color; 2] {
        [DynamicColor::LABEL, DynamicColor::SYSTEM_BACKGROUND].map(|color| color.resolve(self.appearance))
    }

    pub(crate) fn of(window: &Window, cx: &App) -> Self {
        let theme = cx.try_global::<Theme>().copied().unwrap_or_default();
        let system = match window.appearance() {
            WindowAppearance::Light | WindowAppearance::VibrantLight => Appearance::Light,
            WindowAppearance::Dark | WindowAppearance::VibrantDark => Appearance::Dark,
        };
        Self {
            appearance: theme.appearance.unwrap_or(system),
            display_scale: window.scale_factor().into(),
            tint: theme.tint,
            is_deep: crate::is_deep(),
            is_lit: false,
            right_to_left: window.is_right_to_left(),
        }
    }

    /// The nearest place between two pixels.
    pub fn to_pixel(self, value: f64) -> f64 {
        (value * self.display_scale).round() / self.display_scale
    }
}

/// The room a control asks for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Extent {
    Fixed(Size),
    /// As wide as the place it is put in, and this wide where that is open.
    Stretching(Size),
}

/// The moment a control is drawn at.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Moment {
    /// Seconds.
    pub time: f64,
    /// The control's corner in the window.
    pub origin: Point,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Phase {
    Began,
    Moved,
    Ended,
    Cancelled,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Touch {
    pub phase: Phase,
    /// In the control's points.
    pub location: Point,
    pub time: f64,
}

/// What [`ControlElement`] remembers between two frames.
#[derive(Debug, Default)]
pub(crate) struct Host {
    focus: std::cell::OnceCell<gpui::FocusHandle>,
    touched: std::rc::Rc<std::cell::Cell<bool>>,
    epoch: Option<Instant>,
    /// Lives as long as the window shows the control.
    shown: Option<gpui::WeakEntity<()>>,
    /// It is seen for the first time since it was not, so nothing is on its way.
    pub is_fresh: bool,
    pub is_still: bool,
    pub label: Option<gpui::SharedString>,
    /// Takes the place of the application's.
    pub appearance: Option<Appearance>,
}

impl Host {
    /// Seconds since the control was first asked. Tests can move this clock.
    pub fn now(&mut self, cx: &App) -> f64 {
        let now = cx.background_executor().now();
        now.duration_since(*self.epoch.get_or_insert(now)).as_secs_f64()
    }

    pub fn mark_shown(&mut self, mark: &Entity<()>, cx: &App) {
        self.is_fresh |= self.shown.as_ref().is_none_or(|shown| shown.entity_id() != mark.entity_id());
        self.is_still = cx.reduce_motion();
        self.shown = Some(mark.downgrade());
    }

    pub fn shown(&self) -> Option<Entity<()>> {
        self.shown.as_ref()?.upgrade()
    }

    /// Whether the window showed the control before and does not any more.
    pub fn has_left(&self) -> bool {
        self.shown.as_ref().is_some_and(|mark| mark.upgrade().is_none())
    }

    pub fn focus(&self, cx: &App) -> &gpui::FocusHandle {
        self.focus.get_or_init(|| cx.focus_handle().tab_stop(true))
    }

    /// Whether the mouse button that went down on the control is still down.
    pub fn is_touched(&self) -> bool {
        self.touched.get()
    }
}

pub(crate) trait Control: Sized + 'static {
    fn host(&mut self) -> &mut Host;
    fn layer(&self) -> &Layer;
    fn prepare(&mut self, _: &mut Context<Self>) {}

    fn semantics(&self, view: gpui::Stateful<gpui::Div>, cx: &Context<Self>) -> gpui::Stateful<gpui::Div>;

    /// Drawn above everything else in the window.
    fn overlay(&self) -> Option<Layer> {
        None
    }

    fn extent(&mut self, environment: &Environment, window: &Window) -> Extent;
    fn layout(&mut self, size: Size, environment: &Environment, window: &Window);

    /// Moves everything on to `moment`. Returns whether it goes on in the next frame.
    fn advance(&mut self, moment: Moment) -> bool;

    fn is_enabled(&self) -> bool {
        true
    }

    /// What the ring of the keyboard's focus goes around, if there is anything.
    fn ring(&self) -> Option<Rect> {
        Some(Rect::from_size(self.layer().bounds().size))
    }

    /// Whether it can be filled with light in place of that ring.
    fn can_be_lit(&self) -> bool {
        false
    }

    /// Where a touch may begin.
    fn touch_area(&self, size: Size) -> Rect {
        Rect::from_size(size)
    }

    fn touch(&mut self, _: Touch, _: &mut Context<Self>) {}

    fn key(&mut self, _: &gpui::KeyDownEvent, _: &mut Context<Self>) -> bool {
        false
    }
}

/// Shows a control in GPUI's tree.
pub(crate) struct ControlElement<C: Control>(pub Entity<C>);

pub(crate) struct Placed {
    hitbox: Option<Hitbox>,
}

impl<C: Control> ControlElement<C> {
    fn environment(&self, window: &Window, cx: &mut App) -> Environment {
        let wants_light = cx.try_global::<Theme>().is_some_and(|theme| theme.lights_focus) && window.is_focus_visible();
        let (own, is_lit) = self.0.update(cx, |control, _| {
            let is_focused = control.host().focus.get().is_some_and(|focus| focus.is_focused(window));
            (control.host().appearance, wants_light && is_focused && control.can_be_lit())
        });
        let environment = Environment::of(window, cx);
        Environment { appearance: own.unwrap_or(environment.appearance), is_lit, ..environment }
    }
}

fn to_points(position: gpui::Point<Pixels>, origin: gpui::Point<Pixels>) -> Point {
    let offset = position - origin;
    point(f32::from(offset.x).into(), f32::from(offset.y).into())
}

fn to_pixels(value: f64) -> Pixels {
    px(value as f32)
}

impl<C: Control> Element for ControlElement<C> {
    type RequestLayoutState = Environment;
    type PrepaintState = Placed;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Environment) {
        let environment = self.environment(window, cx);
        let extent = self.0.update(cx, |control, _| control.extent(&environment, window));
        let mut style = gpui::Style::default();
        let wanted = match extent {
            Extent::Fixed(wanted) => {
                style.size.width = to_pixels(wanted.width).into();
                style.flex_shrink = 0.0;
                wanted
            }
            Extent::Stretching(wanted) => wanted,
        };
        style.size.height = to_pixels(wanted.height).into();
        let wanted = gpui::size(to_pixels(wanted.width), to_pixels(wanted.height));
        let layout = window.request_measured_layout(style, move |known, available, _, _| {
            let room = match available.width {
                AvailableSpace::Definite(room) => room,
                AvailableSpace::MinContent | AvailableSpace::MaxContent => wanted.width,
            };
            gpui::size(known.width.unwrap_or(wanted.width.min(room)), known.height.unwrap_or(wanted.height))
        });
        (layout, environment)
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        environment: &mut Environment,
        window: &mut Window,
        cx: &mut App,
    ) -> Placed {
        let environment = *environment;
        let own = size(f32::from(bounds.size.width).into(), f32::from(bounds.size.height).into());
        let (goes_on, overlay, area) = self.0.update(cx, |control, cx| {
            control.layout(own, &environment, window);
            let time = control.host().now(cx);
            let goes_on = control.advance(Moment { time, origin: to_points(bounds.origin, Default::default()) });
            (goes_on, control.overlay(), control.is_enabled().then(|| control.touch_area(own)))
        });
        if goes_on {
            window.request_animation_frame();
        }
        if let Some(overlay) = overlay {
            let origin = bounds.origin;
            let mut element =
                canvas(|_, _, _| {}, move |_, (), window, _| paint_everywhere(&overlay, origin, window)).into_any();
            element.layout_as_root(AvailableSpace::min_size(), window, cx);
            window.defer_draw(element, origin, 0, None);
        }
        let hitbox = area.map(|area| {
            let corner = bounds.origin + gpui::point(to_pixels(area.min_x()), to_pixels(area.min_y()));
            let size = gpui::size(to_pixels(area.size.width), to_pixels(area.size.height));
            window.insert_hitbox(Bounds::new(corner, size), HitboxBehavior::Normal)
        });
        Placed { hitbox }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        environment: &mut Environment,
        placed: &mut Placed,
        window: &mut Window,
        cx: &mut App,
    ) {
        let layer = self.0.read(cx).layer().clone();
        // Glass and shadows reach past the control, up to what scrolls or hides it.
        paint_everywhere(&layer, bounds.origin, window);
        let focused = self.0.update(cx, |control, _| {
            let focus = control.host().focus.get().cloned();
            focus.filter(|focus| focus.is_focused(window)).and_then(|_| control.ring())
        });
        let is_lit = environment.is_lit;
        if let Some(ring) = focused.filter(|_| window.is_focus_visible() && !is_lit) {
            paint_ring(ring, layer.opacity(), bounds.origin, window, cx);
        }

        let origin = bounds.origin;
        let touch = move |control: &mut C, phase, position, cx: &mut Context<C>| {
            let time = control.host().now(cx);
            control.host().touched.set(matches!(phase, Phase::Began | Phase::Moved));
            control.touch(Touch { phase, location: to_points(position, origin), time }, cx);
            cx.notify();
        };
        let captured = self.0.update(cx, |control, _| control.host().touched.clone());
        if placed.hitbox.is_none() && !captured.get() {
            return;
        }
        if let Some(hitbox) = placed.hitbox.take() {
            let entity = self.0.clone();
            window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
                if phase.bubble() && event.button == MouseButton::Left && hitbox.is_hovered(window) {
                    entity.update(cx, |control, cx| {
                        if let Some(focus) = control.host().focus.get() {
                            window.focus(focus, cx);
                        }
                        touch(control, Phase::Began, event.position, cx);
                    });
                    cx.stop_propagation();
                }
            });
        }
        // A fast click can end before GPUI repaints the pressed state. Check capture
        // when the event arrives, not when installing the listeners.
        let entity = self.0.clone();
        let dragging = captured.clone();
        window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
            if phase.capture() && dragging.get() {
                // A move without the button means its release never arrived.
                let phase = if event.dragging() { Phase::Moved } else { Phase::Cancelled };
                entity.update(cx, |control, cx| touch(control, phase, event.position, cx));
            }
        });
        let entity = self.0.clone();
        window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
            if phase.capture() && event.button == MouseButton::Left && captured.get() {
                entity.update(cx, |control, cx| touch(control, Phase::Ended, event.position, cx));
            }
        });
    }
}

fn paint_everywhere(layer: &Layer, origin: gpui::Point<Pixels>, window: &mut Window) {
    let whole = Bounds::new(gpui::Point::default(), window.viewport_size());
    paint(layer, origin, whole, window);
}

/// How far the ring stays off the control, and how wide it is.
const RING: (f64, f64) = (2.0, 2.0);

fn paint_ring(around: Rect, seen: f64, origin: gpui::Point<Pixels>, window: &mut Window, cx: &App) {
    let environment = Environment::of(window, cx);
    let lights = cx.try_global::<Theme>().is_some_and(|theme| theme.lights_focus);
    let color = if lights { DynamicColor::LABEL } else { environment.tint };
    let ring = around.outset(RING.0 + RING.1);
    let bounds = Bounds::new(
        origin + gpui::point(to_pixels(ring.min_x()), to_pixels(ring.min_y())),
        gpui::size(to_pixels(ring.size.width), to_pixels(ring.size.height)),
    );
    window.paint_quad(gpui::quad(
        bounds,
        to_pixels((ring.size.shorter_side() / 2.0).min(36.0)),
        gpui::transparent_black(),
        to_pixels(RING.1),
        color.hsla(environment.appearance).opacity(seen as f32),
        gpui::BorderStyle::Solid,
    ));
}

pub(crate) fn keyboard<C: Control>(
    view: gpui::Stateful<gpui::Div>,
    host: &Host,
    cx: &Context<C>,
) -> gpui::Stateful<gpui::Div> {
    use gpui::prelude::*;
    view.track_focus(host.focus(cx)).on_key_down(cx.listener(|control, event: &gpui::KeyDownEvent, _, cx| {
        if !control.is_enabled() || event.keystroke.modifiers != gpui::Modifiers::default() {
            return;
        }
        if control.host().touched.get() {
            if event.keystroke.key == "escape" {
                control.host().touched.set(false);
                let time = control.host().now(cx);
                control.touch(Touch { phase: Phase::Cancelled, location: Default::default(), time }, cx);
                cx.notify();
                cx.stop_propagation();
            }
        } else if control.key(event, cx) {
            cx.stop_propagation();
        }
    }))
}

/// Makes a type with the [`Control`] trait a GPUI view.
macro_rules! control_view {
    ($name:ident) => {
        impl $name {
            pub fn set_accessibility_label(
                &mut self,
                label: impl Into<gpui::SharedString>,
                cx: &mut gpui::Context<Self>,
            ) {
                let label = label.into();
                if self.host.label.as_ref() != Some(&label) {
                    self.host.label = Some(label);
                    cx.notify();
                }
            }
        }
        impl gpui::Focusable for $name {
            fn focus_handle(&self, cx: &gpui::App) -> gpui::FocusHandle {
                self.host.focus(cx).clone()
            }
        }
        impl gpui::Render for $name {
            fn render(&mut self, window: &mut gpui::Window, cx: &mut gpui::Context<Self>) -> impl gpui::IntoElement {
                use gpui::prelude::*;
                self.prepare(cx);
                let mark = window.use_keyed_state(("shown", cx.entity_id()), cx, |_, _| ());
                self.host.mark_shown(&mark, cx);
                let mut view = gpui::div().flex().flex_col().id(("uiui", cx.entity_id()));
                if let Some(label) = self.host.label.clone() {
                    view = view.aria_label(label);
                }
                if self.is_enabled() {
                    view = $crate::control::keyboard(view, &self.host, cx);
                }
                self.semantics(view, cx).child($crate::control::ControlElement(cx.entity()))
            }
        }
    };
}
pub(crate) use control_view;
