//! What shows which one of several things is chosen. It glides from one to the next.

use crate::animation::Animated;
use crate::flow::moves;
use gpui::{App, Bounds, IntoElement, Pixels, Styled, Window, canvas, point, px, size};
use std::cell::RefCell;
use std::rc::Rc;
use std::time::Instant;

#[derive(Default)]
struct State {
    /// The place around all of them, and the chosen one in it.
    around: Bounds<Pixels>,
    chosen: Option<Bounds<Pixels>>,
    sides: Option<[Animated; 4]>,
    light: Animated,
    last: Option<Instant>,
}

/// Belongs to a view. [`Self::place`] goes into the chosen thing and [`Self::view`] below all of them.
#[derive(Clone, Default)]
pub struct Mark(Rc<RefCell<State>>);

impl Mark {
    /// Tells where the chosen one is, which is around this element.
    pub fn place(&self) -> impl IntoElement + use<> {
        let state = self.0.clone();
        canvas(move |bounds, _, _| state.borrow_mut().chosen = Some(bounds), |_, (), _, _| {}).absolute().inset_0()
    }

    /// Draws the mark, as `draw` does it at some place and with some light from 0 to 1. The parent has to be a `relative`
    /// one that all of the things are in, and that scrolls with them.
    pub fn view<D: FnOnce(Bounds<Pixels>, f32, &mut Window, &mut App) + 'static>(
        &self,
        draw: D,
    ) -> impl IntoElement + use<D> {
        let (before, state) = (self.0.clone(), self.0.clone());
        let begin = move |bounds, _: &mut Window, _: &mut App| {
            let mut state = before.borrow_mut();
            (state.around, state.chosen) = (bounds, None);
        };
        let paint = move |_, (), window: &mut Window, cx: &mut App| {
            let shown = state.borrow_mut().advance(cx.background_executor().now(), cx.reduce_motion());
            let Some((place, light, moves)) = shown else { return };
            if moves {
                window.request_animation_frame();
            }
            draw(place, light, window, cx);
        };
        canvas(begin, paint).absolute().inset_0()
    }
}

impl State {
    /// Where it is now, how much of it is seen, and whether it moves.
    fn advance(&mut self, now: Instant, still: bool) -> Option<(Bounds<Pixels>, f32, bool)> {
        let time = self.last.map_or(0.0, |last| now.saturating_duration_since(last).as_secs_f64().min(0.05));
        let (corner, is_first) = (self.around.origin, self.sides.is_none());
        if let Some(chosen) = self.chosen {
            let at = [chosen.left() - corner.x, chosen.top() - corner.y, chosen.size.width, chosen.size.height];
            let at = at.map(|side| f64::from(f32::from(side)));
            // One that was not seen a moment ago comes where it is.
            let sides = self.sides.get_or_insert(at.map(Animated::at));
            if still || self.light.value <= 0.0 {
                *sides = at.map(Animated::at);
            }
            sides.iter_mut().zip(at).for_each(|(side, at)| side.target = at);
        }
        self.light.target = if self.chosen.is_some() { 1.0 } else { 0.0 };
        if still || is_first {
            self.light.set(self.light.target);
        }
        self.light.advance(moves(), time);
        let mut goes_on = self.light.settle(0.004, 0.05);
        for side in self.sides.iter_mut().flatten() {
            side.advance(moves(), time);
            goes_on |= side.settle(0.05, 1.0);
        }
        self.last = goes_on.then_some(now);
        let [x, y, width, height] = self.sides?.map(|side| px(side.value as f32));
        let light = self.light.value.clamp(0.0, 1.0) as f32;
        (light > 0.0)
            .then(|| (Bounds::new(corner + point(x, y), size(width.max(px(0.0)), height.max(px(0.0)))), light, goes_on))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn at(y: f32) -> Bounds<Pixels> {
        Bounds::new(point(px(10.0), px(y)), size(px(100.0), px(30.0)))
    }

    #[test]
    fn it_is_there_at_once_and_glides_to_the_next_one() {
        let mut state =
            State { around: Bounds::new(point(px(10.0), px(100.0)), size(px(100.0), px(300.0))), ..State::default() };
        let mut now = Instant::now();
        state.chosen = Some(at(100.0));
        assert_eq!(state.advance(now, false), Some((at(100.0), 1.0, false)));
        state.chosen = Some(at(200.0));
        let (mut tops, mut goes_on) = (vec![100.0], true);
        while goes_on {
            let (place, light, moves) = state.advance(now, false).unwrap();
            assert_eq!(light, 1.0);
            tops.push(f32::from(place.top()));
            goes_on = moves;
            now += Duration::from_millis(4);
            assert!(tops.len() < 200);
        }
        assert_eq!(tops.last(), Some(&200.0));
        assert!(tops.windows(2).all(|pair| (pair[1] - pair[0]).abs() < 8.0), "{tops:?}");
        // All of it is scrolled, and it goes along.
        (state.around.origin.y, state.chosen) = (px(50.0), Some(at(150.0)));
        assert_eq!(state.advance(now, false), Some((at(150.0), 1.0, false)));
    }

    #[test]
    fn without_a_chosen_one_it_fades() {
        let (mut state, mut now) = (State::default(), Instant::now());
        state.chosen = Some(at(0.0));
        state.advance(now, false);
        state.chosen = None;
        let mut lights = Vec::new();
        while let Some((_, light, _)) = state.advance(now, false) {
            lights.push(light);
            now += Duration::from_millis(4);
            assert!(lights.len() < 300);
        }
        assert!(lights.len() > 10 && lights.windows(2).all(|pair| pair[0] >= pair[1]), "{lights:?}");
    }
}
