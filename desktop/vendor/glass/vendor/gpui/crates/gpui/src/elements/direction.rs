use crate::{
    AnyElement, App, Bounds, Element, ElementId, GlobalElementId, InspectorElementId, IntoElement,
    LayoutId, Pixels, Window,
};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

static RIGHT_TO_LEFT: AtomicBool = AtomicBool::new(false);

/// Lays out every window from right to left, for languages that are read that way: rows begin
/// at the right, and `left` and `right` of insets, margins, paddings, borders and text trade places.
/// Call it before opening windows.
pub fn set_right_to_left(on: bool) {
    RIGHT_TO_LEFT.store(on, Relaxed);
}

/// Whether windows are laid out from right to left, apart from what is within [`left_to_right`].
pub fn is_right_to_left() -> bool {
    RIGHT_TO_LEFT.load(Relaxed)
}

/// Lays out its child from left to right in every language, for what is placed by where something
/// was measured, and for what has no direction, such as the controls of a player.
pub fn left_to_right(child: impl IntoElement) -> Directed {
    Directed {
        child: child.into_any_element(),
        right_to_left: false,
    }
}

/// Lays out its child as windows are, for what is within [`left_to_right`] and still goes with the language.
pub fn as_windows_are(child: impl IntoElement) -> Directed {
    Directed {
        child: child.into_any_element(),
        right_to_left: is_right_to_left(),
    }
}

/// See [`left_to_right`] and [`as_windows_are`].
pub struct Directed {
    child: AnyElement,
    right_to_left: bool,
}

impl Element for Directed {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let right_to_left = self.right_to_left;
        let layout_id = window.with_direction(right_to_left, |window| {
            self.child.request_layout(window, cx)
        });
        (layout_id, ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _request_layout: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let right_to_left = self.right_to_left;
        window.with_direction(right_to_left, |window| {
            self.child.prepaint(window, cx);
        });
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _request_layout: &mut (),
        _prepaint: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let right_to_left = self.right_to_left;
        window.with_direction(right_to_left, |window| self.child.paint(window, cx));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{TestAppContext, canvas, div, point, prelude::*, px, size};
    use std::{cell::RefCell, rc::Rc};

    #[crate::test]
    fn rows_and_edges_trade_sides_except_where_asked(cx: &mut TestAppContext) {
        let mut cx = cx.add_empty_window().clone();
        let seen = Rc::new(RefCell::new(Vec::new()));
        let mut draw = |right_to_left: bool| {
            cx.update(|window, _| {
                window.right_to_left = right_to_left;
                window.layout_engine.as_mut().unwrap().right_to_left = right_to_left;
            });
            seen.borrow_mut().clear();
            let part = |width: f32| {
                let seen = seen.clone();
                let mark = move |bounds: Bounds<Pixels>, _: &mut Window, _: &mut App| {
                    seen.borrow_mut().push(f32::from(bounds.origin.x))
                };
                div()
                    .w(px(width))
                    .h(px(10.))
                    .flex_none()
                    .child(canvas(mark, |_, _, _, _| {}).size_full())
            };
            let row = || {
                div()
                    .flex()
                    .w(px(100.))
                    .pl(px(5.))
                    .child(part(20.))
                    .child(part(30.))
            };
            let space = size(px(100.), px(100.)).map(crate::AvailableSpace::Definite);
            let placed = div().absolute().left(px(10.)).child(part(10.));
            let kept = div()
                .absolute()
                .physical()
                .left(px(10.))
                .w(px(50.))
                .child(part(10.));
            let all = div()
                .relative()
                .size(px(100.))
                .child(row())
                .child(left_to_right(row()))
                .child(placed)
                .child(kept);
            cx.draw(point(px(0.), px(0.)), space, |_, _| all);
            seen.borrow().clone()
        };
        assert_eq!(draw(false), [5., 25., 5., 25., 10., 10.]);
        assert_eq!(draw(true), [75., 45., 5., 25., 80., 50.]);
    }
}
