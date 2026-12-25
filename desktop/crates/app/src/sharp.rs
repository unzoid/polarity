//! A picture that is shown in another size until the right one is there, and then becomes that one.

use std::rc::Rc;
use std::time::Instant;
use uiui::animation::ease;
use uiui::geometry::{Rect, rect};
use uiui::layer::ImageData;

/// How long it takes to become the other one.
const TAKES: f64 = 0.2;

#[derive(Default)]
pub struct Sharp {
    now: Option<(String, Rc<ImageData>)>,
    before: Option<(Rc<ImageData>, Instant)>,
}

impl Sharp {
    /// Hears what is shown of `id`. Gives what is still seen below that, and how far it is covered.
    pub fn over(&mut self, id: &str, data: &Rc<ImageData>, now: Instant) -> Option<(Rc<ImageData>, f64)> {
        match &self.now {
            Some((own, old)) if own == id && Rc::ptr_eq(old, data) => {}
            Some((own, old)) if own == id => {
                self.before = Some((old.clone(), now));
                self.now = Some((id.to_owned(), data.clone()));
            }
            _ => {
                self.before = None;
                self.now = Some((id.to_owned(), data.clone()));
            }
        }
        let (before, since) = self.before.as_ref()?;
        let part = now.saturating_duration_since(*since).as_secs_f64() / TAKES;
        if part >= 1.0 {
            self.before = None;
            return None;
        }
        Some((before.clone(), ease(part)))
    }
}

/// Where a picture is for `frame` to be full of it. One of another shape is cut as the right one will be.
pub fn covering(data: &ImageData, frame: Rect) -> Rect {
    let own = f64::from(data.width) / f64::from(data.height.max(1));
    let (width, height) = (frame.size.width, frame.size.height);
    // That is no more than rounding.
    if (own * height / width - 1.0).abs() < 0.015 {
        return frame;
    }
    let (wide, high) = if own > width / height { (height * own, height) } else { (width, width / own) };
    let above = if own < 1.0 { 0.22 } else { 0.3 };
    rect(frame.origin.x - (wide - width) / 2.0, frame.origin.y - (high - height) * above, wide, high)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn picture(width: u32, height: u32) -> Rc<ImageData> {
        Rc::new(ImageData { width, height, pixels: Vec::new() })
    }

    #[test]
    fn another_size_goes_over_the_one_before() {
        let (mut sharp, start) = (Sharp::default(), Instant::now());
        let (small, large) = (picture(320, 180), picture(1280, 560));
        assert!(sharp.over("a", &small, start).is_none());
        let (below, part) = sharp.over("a", &large, start).unwrap();
        assert!(Rc::ptr_eq(&below, &small) && part < 1e-6);
        let (_, part) = sharp.over("a", &large, start + Duration::from_millis(100)).unwrap();
        assert!(part > 0.0 && part < 1.0);
        assert!(sharp.over("a", &large, start + Duration::from_millis(300)).is_none());
        // Another title has nothing to do with it.
        assert!(sharp.over("b", &small, start + Duration::from_millis(400)).is_none());
    }

    #[test]
    fn a_picture_of_another_shape_is_cut_and_not_stretched() {
        let frame = rect(0.0, 0.0, 1200.0, 500.0);
        assert_eq!(covering(&picture(1200, 500), frame), frame);
        assert_eq!(covering(&picture(1199, 500), frame), frame);
        let there = covering(&picture(320, 180), frame);
        assert!((there.size.width / there.size.height - 320.0 / 180.0).abs() < 1e-9);
        assert!(there.origin.y < 0.0 && there.origin.y + there.size.height >= 500.0);
    }
}
