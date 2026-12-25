//! A window with one control in it, a mouse, and a clock that only tests move.

use crate::control::Control;
use gpui::{
    AppContext as _, Context, Entity, EventEmitter, IntoElement, Modifiers, MouseButton, ParentElement as _, Render,
    Styled as _, TestAppContext, TestBackgroundExecutorExt as _, VisualTestContext, Window, div, px,
};
use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;
use uiui_render::geometry::Size;

struct Table<C> {
    control: Entity<C>,
    place: Size,
}

impl<C: Control + Render> Render for Table<C> {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .w(px(self.place.width as f32))
            .h(px(self.place.height as f32))
            .child(self.control.clone())
    }
}

pub(crate) struct Bench<C> {
    control: Entity<C>,
    cx: VisualTestContext,
}

/// Puts a control into the corner of a window, in a place `place` large.
pub(crate) fn bench<C: Control + Render>(
    cx: &mut TestAppContext,
    place: Size,
    make: impl FnOnce(&mut Context<C>) -> C,
) -> Bench<C> {
    let control = cx.new(make);
    let shown = control.clone();
    let (_, cx) = cx.add_window_view(|_, _| Table { control: shown, place });
    cx.simulate_scale_factor_change(1.0);
    let mut bench = Bench { control, cx };
    bench.wait(0.05);
    bench
}

impl<C: Control + Render> Bench<C> {
    pub fn read<R>(&mut self, read: impl FnOnce(&C) -> R) -> R {
        self.control.read_with(&self.cx, |control, _| read(control))
    }

    pub fn update<R>(&mut self, update: impl FnOnce(&mut C, &mut Context<C>) -> R) -> R {
        let result = self.control.update(&mut self.cx, update);
        self.cx.run_until_parked();
        result
    }

    /// Everything the control emits from now on.
    pub fn told<E: Clone + 'static>(&mut self) -> Rc<RefCell<Vec<E>>>
    where
        C: EventEmitter<E>,
    {
        let told = Rc::new(RefCell::new(Vec::new()));
        let log = told.clone();
        self.cx.update(|_, cx| {
            cx.subscribe(&self.control, move |_, event: &E, _| log.borrow_mut().push(event.clone())).detach()
        });
        told
    }

    /// Lets `seconds` pass at 240 frames per second.
    pub fn wait(&mut self, seconds: f64) {
        for _ in 0..(seconds * 240.0).round() as u32 {
            self.cx.executor().advance_clock(Duration::from_secs_f64(1.0 / 240.0));
            self.cx.run_until_parked_with_frame();
        }
    }

    /// Whether the control asks for another frame.
    pub fn is_moving(&mut self) -> bool {
        self.cx.run_until_parked();
        self.cx.run_frame()
    }

    pub fn press(&mut self, x: f64, y: f64) {
        self.cx.simulate_mouse_move(at(x, y), None, Modifiers::default());
        self.cx.simulate_mouse_down(at(x, y), MouseButton::Left, Modifiers::default());
    }

    pub fn keys(&mut self, keys: &str) {
        self.cx.simulate_keystrokes(keys);
    }

    pub fn accessible_node(&mut self, role: gpui::Role) -> gpui::accesskit::Node {
        self.cx.simulate_accessibility_activation();
        self.cx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
            let tree = window.last_a11y_tree_update().unwrap();
            tree.nodes.iter().find(|(_, node)| node.role() == role).unwrap().1.clone()
        })
    }

    pub fn drag(&mut self, x: f64, y: f64) {
        self.wait(1.0 / 240.0);
        self.cx.simulate_mouse_move(at(x, y), MouseButton::Left, Modifiers::default());
    }

    pub fn release(&mut self, x: f64, y: f64) {
        self.wait(1.0 / 240.0);
        self.release_now(x, y);
    }

    pub fn release_now(&mut self, x: f64, y: f64) {
        self.cx.simulate_mouse_up(at(x, y), MouseButton::Left, Modifiers::default());
    }

    /// Presses, lets go, and waits until everything rests.
    pub fn click(&mut self, x: f64, y: f64) {
        self.press(x, y);
        self.release(x, y);
        self.wait(2.0);
    }
}

fn at(x: f64, y: f64) -> gpui::Point<gpui::Pixels> {
    gpui::point(px(x as f32), px(y as f32))
}
