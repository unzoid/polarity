//! What turns while something is on its way.

use gpui::{Div, Easing, Hsla, Role, Stateful, TimedTransformation, Transformation, div, prelude::*, px, svg};
use std::time::Duration;
use uiui::Drawing;
use uiui::animation::ease_in_out;

/// All of the way as a faint ring, and the third of it that goes along there.
pub struct Spinner {
    /// The square it is drawn in, a little larger than the ring.
    pub side: f32,
    pub way: Drawing,
    pub along: Drawing,
    way_svg: &'static str,
    along_svg: &'static str,
}

macro_rules! spinner {
    ($side:literal, $square:literal, $way:literal, $along:literal) => {
        Spinner {
            side: $side,
            way: Drawing::new($way, [0, 0, $square, $square]),
            along: Drawing::new($along, [0, 0, $square, $square]),
            way_svg: spinner!($square, $way),
            along_svg: spinner!($square, $along),
        }
    };
    ($square:literal, $path:literal) => {
        concat!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 ",
            $square,
            " ",
            $square,
            "\"><path fill-rule=\"evenodd\" d=\"",
            $path,
            "\"/></svg>"
        )
    };
}

pub const SMALL: Spinner = spinner!(
    24.0,
    12800,
    "M712.5 6400a5687.5 5687.5 0 1 1 11375 0a5687.5 5687.5 0 1 1 -11375 0zM2287.5 6400a4112.5 4112.5 0 1 1 8225 0a4112.5 4112.5 0 1 1 -8225 0z",
    "M12087.5 6400.0A5687.5 5687.5 0 0 1 3321.0 11182.0A787.5 787.5 0 0 1 4173.6 9857.7A4112.5 4112.5 0 0 0 10512.5 6400.0A787.5 787.5 0 0 1 12087.5 6400.0z"
);
/// For a whole film. Its line is thinner than that of a small one made larger.
pub const LARGE: Spinner = spinner!(
    44.0,
    4400,
    "M300 2200a1900 1900 0 1 1 3800 0a1900 1900 0 1 1 -3800 0zM650 2200a1550 1550 0 1 1 3100 0a1550 1550 0 1 1 -3100 0z",
    "M4100.0 2200.0A1900 1900 0 0 1 1171.4 3797.5A175 175 0 0 1 1360.9 3503.2A1550 1550 0 0 0 3750.0 2200.0A175 175 0 0 1 4100.0 2200.0z"
);
/// How much of the colour the ring has.
pub const FAINT: f32 = 0.25;

/// How often something that waits has turned after `time`. It turns evenly once a second, and once more
/// with a pause in between. At first it makes half a turn on top.
pub fn turns(time: f64) -> f64 {
    time + time.floor() + ease_in_out(time.fract()) + 0.5 * ease_in_out((time - 0.25).clamp(0.0, 1.0))
}

impl Spinner {
    /// Only the picture turns. What it stands on is not drawn anew for that.
    pub fn element(&self, color: Hsla) -> Stateful<Div> {
        self.sized(self.side, color)
    }

    /// The same in a square of another size.
    pub fn sized(&self, side: f32, color: Hsla) -> Stateful<Div> {
        // Once a second evenly, and once more with a pause in between.
        let turn = TimedTransformation::new(Duration::from_secs(1))
            .to(Transformation::rotate(gpui::turns(2.0)))
            .with_rotation_easing(Easing::Surge)
            .essential();
        let mark = |data: &str| svg().data(data.as_bytes()).absolute().inset_0().size_full();
        div()
            .id("spinner")
            .role(Role::ProgressIndicator)
            .relative()
            .flex_none()
            .size(px(side))
            .child(mark(self.way_svg).text_color(color.opacity(FAINT)))
            .child(mark(self.along_svg).text_color(color).with_timed_transformation(turn))
    }
}
