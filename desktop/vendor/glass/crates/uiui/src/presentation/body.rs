//! A view of the app on something that scales, fades and morphs.

use gpui::{
    AnyElement, AnyView, App, Bounds, ContentMask, Element, ElementId, GlobalElementId, InspectorElementId, LayoutId,
    Pixels, Role, SharedString, Window, canvas, div, prelude::*, px,
};
use std::cell::Cell;
use std::rc::Rc;
use uiui_render::capture;
use uiui_render::color::Color;
use uiui_render::geometry::{Rect, Size, point, rect, size};
use uiui_render::layer::{Capture, Contents, Layer};

/// The view is laid out where it can be clicked, and drawn by a layer, which can be anywhere.
pub(super) struct Body {
    view: AnyView,
    capture: Rc<Capture>,
    layer: Layer,
    frame: Rect,
    /// What glass on it sees below it.
    pub ground: Color,
    /// How high the view wants to be, when that is up to it.
    height: Option<Rc<Cell<Option<f32>>>>,
    width: f64,
}

fn round(value: f64, scale: f64) -> f64 {
    (value * scale).round() / scale
}

impl Body {
    pub fn new(view: AnyView) -> Self {
        let (capture, layer) = (Rc::new(Capture::default()), Layer::new());
        layer.set_contents(Contents::Capture(capture.clone()));
        Self { view, capture, layer, frame: Rect::default(), ground: Color::CLEAR, height: None, width: 0.0 }
    }

    /// For a view that is as high as it wants to be, which `height` hears of. The window is drawn once more
    /// when that changes.
    pub fn fitting(view: AnyView, height: Rc<Cell<Option<f32>>>) -> Self {
        Self { height: Some(height), ..Self::new(view) }
    }

    pub fn set_width(&mut self, width: f64) {
        self.width = width;
    }

    pub fn show(&mut self, view: AnyView) {
        self.view = view;
    }

    pub fn layer(&self) -> &Layer {
        &self.layer
    }

    /// Lays the view out over `drawn`, in window points, as far as the window reaches. `host` is what
    /// its layer is on, in the same points. Both keep to whole pixels.
    pub fn place(&mut self, drawn: Rect, host: Rect, window: Size, scale: f64) {
        let extent =
            size(round(drawn.size.width, scale).min(window.width), round(drawn.size.height, scale).min(window.height));
        let corner = point(round(drawn.min_x(), scale), round(drawn.min_y(), scale));
        let held = |at: f64, side: f64, room: f64| at.min(room - side).max(0.0);
        self.frame = Rect {
            origin: point(held(corner.x, extent.width, window.width), held(corner.y, extent.height, window.height)),
            size: extent,
        };
        self.layer.set_frame(rect(corner.x - host.min_x(), corner.y - host.min_y(), extent.width, extent.height));
    }

    /// Lays the view out over `resting`, in window points and whole pixels, and draws it `part` times as large
    /// at the corner of what its layer is on.
    pub fn place_scaled(&mut self, resting: Rect, part: f64) {
        self.frame = resting;
        self.layer.set_frame(rect(0.0, 0.0, resting.size.width * part, resting.size.height * part));
    }

    /// The pointer goes through a view that is not `reachable`.
    pub fn element(&self, label: SharedString, reachable: bool) -> AnyElement {
        let view = match self.height.clone() {
            None => div().size_full().child(self.view.clone()),
            Some(height) => {
                let look = move |bounds: Bounds<Pixels>, (), window: &mut Window, _: &mut App| {
                    let now = f32::from(bounds.size.height);
                    if height.replace(Some(now)).is_none_or(|before| (before - now).abs() > 0.01) {
                        window.on_next_frame(|window, _| window.refresh());
                    }
                };
                let measure = canvas(|_, _, _| {}, look).absolute().inset_0();
                div().relative().flex_none().w(px(self.width as f32)).child(self.view.clone()).child(measure)
            }
        };
        super::over(self.frame)
            .id("body")
            .role(Role::Dialog)
            .aria_label(label)
            .child(Captured {
                child: div().size_full().overflow_hidden().child(view).into_any_element(),
                capture: self.capture.clone(),
                ground: self.ground,
                reachable,
            })
            .into_any_element()
    }
}

/// An element that is drawn into a [`Capture`] and not into the window.
struct Captured {
    child: AnyElement,
    capture: Rc<Capture>,
    ground: Color,
    reachable: bool,
}

impl Element for Captured {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let mut style = gpui::Style::default();
        style.size.width = gpui::relative(1.0).into();
        style.size.height = gpui::relative(1.0).into();
        let child = self.child.request_layout(window, cx);
        (window.request_layout(style, [child], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        (): &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        // Nothing outside of the mask gets the pointer.
        let bounds = if self.reachable { bounds } else { Bounds::new(bounds.origin, Default::default()) };
        let mask = ContentMask { bounds };
        window.with_content_mask(Some(mask), |window| self.child.prepaint(window, cx));
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        (): &mut (),
        (): &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        if bounds.size.width > px(0.0) && bounds.size.height > px(0.0) {
            capture(&self.capture, bounds, self.ground, window, |window| self.child.paint(window, cx));
        }
    }
}
