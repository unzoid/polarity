//! The line that fills up with time.

use uiui::color::Color;
use uiui::geometry::{CornerRadii, rect};
use uiui::layer::Layer;

/// As thick as it is at rest, and below the mouse.
const THIN: f64 = 5.0;
const THICK: f64 = 10.0;
/// Between two chapters.
const GAP: f64 = 2.0;

pub struct Bar {
    /// From its left end, and where its middle is.
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub part: f64,
    /// How much of it is there already.
    pub loaded: f64,
    /// Where the mouse is, and how much that shows.
    pub pointed: Option<(f64, f64)>,
    /// 0 at rest, 1 while the mouse is over it.
    pub lifted: f64,
}

impl Bar {
    /// It is cut in two at each of the `gaps`.
    pub fn layer(&self, gaps: &[f64]) -> Layer {
        let high = THIN + (THICK - THIN) * self.lifted;
        let all = Layer::new();
        let ends = gaps.iter().map(|gap| gap - GAP / 2.0).chain([self.x + self.width]);
        let starts = [self.x].into_iter().chain(gaps.iter().map(|gap| gap + GAP / 2.0));
        let to = |part: f64| self.x + self.width * part.clamp(0.0, 1.0);
        for (from, end) in starts.zip(ends).filter(|(from, end)| end > from) {
            let piece = Layer::new();
            piece.set_frame(rect(from, self.y - high / 2.0, end - from, high));
            // Its two ends are round. Between chapters it is only not sharp.
            let round = |is_end: bool| if is_end { high / 2.0 } else { 1.5 }.min((end - from) / 2.0);
            let (first, last) = (round(from == self.x), round(end == self.x + self.width));
            piece.set_corner_radii(CornerRadii {
                top_left: first,
                bottom_left: first,
                top_right: last,
                bottom_right: last,
            });
            piece.set_masks_to_bounds(true);
            piece.set_background(Color::WHITE.with_alpha(0.2));
            let pointed = self.pointed.map(|(part, seen)| (to(part), 0.24 * seen));
            for (until, alpha) in
                [Some((to(self.loaded), 0.16)), pointed, Some((to(self.part), 1.0))].into_iter().flatten()
            {
                if until > from && alpha > 0.0 {
                    let fill = Layer::new();
                    fill.set_frame(rect(0.0, 0.0, until.min(end) - from, high));
                    fill.set_background(Color::WHITE.with_alpha(alpha as f32));
                    piece.add_sublayer(&fill);
                }
            }
            all.add_sublayer(&piece);
        }
        all
    }
}
