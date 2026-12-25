//! Pictures for the timeline that were made here, for films nobody else has any of.

use super::hint::Still;
use polarity_backend::stills::{Still as Made, Stills};
use std::rc::Rc;
use uiui::layer::ImageData;

/// So many are kept, of a third of a megabyte each.
const KEPT: usize = 48;

pub struct Own {
    asks: Stills,
    /// The time between two of them, in seconds.
    step: f64,
    /// With their number. The one that was shown last is at the end.
    made: Vec<(u32, Rc<ImageData>)>,
}

impl Own {
    pub fn new(asks: Stills, length: f64) -> Self {
        Self { asks, step: step(length), made: Vec::new() }
    }

    pub fn take(&mut self, made: Made) {
        let number = (made.at / self.step).round() as u32;
        let picture = made.picture;
        let data = ImageData { width: picture.width, height: picture.height, pixels: picture.pixels };
        self.made.retain(|(other, _)| *other != number);
        self.made.push((number, Rc::new(data)));
        if self.made.len() > KEPT {
            self.made.remove(0);
        }
    }

    /// What is seen at `second`. Until that is there, it is the nearest that is.
    pub fn at(&mut self, second: f64) -> Option<Still> {
        let number = (second / self.step).round() as u32;
        let place = nearest(self.made.iter().map(|(other, _)| *other), number);
        if place.is_none_or(|place| self.made[place].0 != number) {
            self.asks.want(f64::from(number) * self.step);
        }
        let shown = self.made.remove(place?);
        let data = shown.1.clone();
        self.made.push(shown);
        let whole = [0, 0, data.width, data.height];
        Some((data, whole))
    }
}

/// A picture for every few pixels of the timeline, but not nearer than films have pictures that are quick to get.
fn step(length: f64) -> f64 {
    (length / 300.0).max(2.0)
}

fn nearest(numbers: impl Iterator<Item = u32>, number: u32) -> Option<usize> {
    numbers.enumerate().min_by_key(|(_, other)| other.abs_diff(number)).map(|(place, _)| place)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_nearest_picture_stands_in() {
        assert_eq!(nearest([4, 90, 40].into_iter(), 50), Some(2));
        assert_eq!(nearest([4, 90, 40].into_iter(), 90), Some(1));
        assert_eq!(nearest([].into_iter(), 90), None);
        assert_eq!((step(60.0), step(7200.0)), (2.0, 24.0));
    }
}
