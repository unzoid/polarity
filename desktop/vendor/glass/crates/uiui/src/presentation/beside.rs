//! Glass next to a button, with an arrow of the same glass that points at it.

use super::opening::{CONTAINER_INSET, RADIUS, follow, material, scale_about};
use super::{Container, PopoverAlign, PopoverSide};
use crate::animation::{Animated, Spring};
use crate::control::Environment;
use crate::glass::{GlassGroup, GlassShape};
use uiui_render::geometry::{Point, Rect, Size, rect, size};
use uiui_render::layer::{CornerCurve, Layer};

/// How far the arrow stands out, and how wide it is before its glass flows into the rest.
const ARROW: (f64, f64) = (11.0, 10.0);
const ARROW_GAP: f64 = 13.0;
pub(super) const GAP: f64 = 6.0;
const SMALLEST: f64 = 0.16;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Placement {
    pub side: PopoverSide,
    pub align: PopoverAlign,
    pub arrow: bool,
    /// How far it is from the button, without an arrow.
    pub gap: f64,
}

pub(super) struct Beside {
    placement: Placement,
    /// The glass it belongs to.
    button: Rect,
    root: Layer,
    stage: Layer,
    host: Layer,
    glass: GlassGroup,
    frame: Rect,
    sides: [Animated; 4],
    presence: Animated,
    closing: bool,
    placed: bool,
    dirty: bool,
    known: Option<(Environment, Container)>,
}

fn place(wanted: Size, button: Rect, container: Container, placement: Placement) -> Rect {
    let room = container.inside(CONTAINER_INSET);
    let gap = if placement.arrow { ARROW_GAP } else { placement.gap };
    let (above, below) = (button.min_y() - gap - room.min_y(), room.max_y() - button.max_y() - gap);
    let (before, after) = (button.min_x() - gap - room.min_x(), room.max_x() - button.max_x() - gap);
    let width = wanted.width.min(room.size.width);
    let vertical = if above > below { PopoverSide::Top } else { PopoverSide::Bottom };
    let side = match placement.side {
        PopoverSide::Auto => vertical,
        PopoverSide::Top if above < wanted.height => vertical,
        PopoverSide::Bottom if below < wanted.height => vertical,
        PopoverSide::Left if before < width => vertical,
        PopoverSide::Right if after < width => vertical,
        side => side,
    };
    let along = |start: f64, end: f64, length: f64| match placement.align {
        PopoverAlign::Start => start,
        PopoverAlign::Center => (start + end - length) / 2.0,
        PopoverAlign::End => end - length,
    };
    let held = |at: f64, from: f64, to: f64| at.min(to).max(from).round();
    if matches!(side, PopoverSide::Left | PopoverSide::Right) {
        let height = wanted.height.min(room.size.height);
        let x = if side == PopoverSide::Left { button.min_x() - gap - width } else { button.max_x() + gap };
        let y = along(button.min_y(), button.max_y(), height);
        return rect(x.round(), held(y, room.min_y(), room.max_y() - height), width, height);
    }
    let top = side == PopoverSide::Top;
    let height = wanted.height.min(if top { above } else { below }).max(0.0);
    let y = if top { button.min_y() - gap - height } else { button.max_y() + gap };
    let x = along(button.min_x(), button.max_x(), width);
    rect(held(x, room.min_x(), room.max_x() - width), y.round(), width, height)
}

/// The arrow on the edge of `frame` that faces `target`. There is none when the target is inside.
fn arrow(frame: Rect, target: Point) -> Option<Rect> {
    let past = [frame.min_y() - target.y, target.x - frame.max_x(), target.y - frame.max_y(), frame.min_x() - target.x];
    let edge = (0..4).max_by(|&a, &b| past[a].total_cmp(&past[b])).filter(|&edge| past[edge] > 0.0)?;
    let (length, width) = ARROW;
    // It stays clear of the corners.
    let along = |at: f64, from: f64, to: f64| {
        let inset = RADIUS.min((to - from) / 2.0);
        at.min(to - inset).max(from + inset) - width / 2.0
    };
    let (x, y) = (along(target.x, frame.min_x(), frame.max_x()), along(target.y, frame.min_y(), frame.max_y()));
    Some(match edge {
        0 => rect(x, frame.min_y() - length, width, length + 1.0),
        1 => rect(frame.max_x() - 1.0, y, length + 1.0, width),
        2 => rect(x, frame.max_y() - 1.0, width, length + 1.0),
        _ => rect(frame.min_x() - length, y, length + 1.0, width),
    })
}

impl Beside {
    pub fn new(button: Rect, placement: Placement) -> Self {
        let [root, stage, host] = std::array::from_fn(|_| Layer::new());
        host.set_corner_curve(CornerCurve::Continuous);
        let glass = GlassGroup::new(1.0);
        glass.set_smoothness(18.0);
        root.add_sublayer(&stage);
        stage.add_sublayer(glass.layer());
        stage.add_sublayer(&host);
        Self {
            placement,
            button,
            root,
            stage,
            host,
            glass,
            frame: Rect::default(),
            sides: Default::default(),
            presence: Animated { target: 1.0, ..Animated::at(0.0) },
            closing: false,
            placed: false,
            dirty: true,
            known: None,
        }
    }

    pub fn layer(&self) -> &Layer {
        &self.root
    }

    pub fn host(&self) -> &Layer {
        &self.host
    }

    /// Where it is now. What is on it is laid out anew while it becomes higher or lower.
    pub fn frame(&self) -> Rect {
        let [x, y, width, height] = self.sides.each_ref().map(|value| value.value);
        rect(x, y, width.max(0.0), height.max(0.0))
    }

    pub fn close(&mut self) {
        self.closing = true;
        self.presence.target = 0.0;
        self.dirty = true;
    }

    pub fn reopen(&mut self, button: Rect, placement: Placement) {
        (self.button, self.placement, self.closing) = (button, placement, false);
        self.presence.target = 1.0;
        self.known = None;
        self.dirty = true;
    }

    /// Stays with the button.
    pub fn follow(&mut self, button: Rect) {
        if self.closing && self.placed && self.button.size == button.size {
            let by = button.origin - self.button.origin;
            (self.button, self.frame) = (button, self.frame.offset(by));
            for (value, by) in self.sides.iter_mut().zip([by.x, by.y]) {
                value.value += by;
                value.target += by;
            }
            if by.x != 0.0 || by.y != 0.0 {
                self.dirty = true;
            }
        } else if self.button != button {
            self.button = button;
            self.known = None;
            self.dirty = true;
        }
    }

    /// Goes to another side of the button.
    pub fn move_to(&mut self, placement: Placement) {
        self.placement = placement;
        self.known = None;
        self.dirty = true;
    }

    /// With reduced motion it fades where it is, and moves to another place at once.
    pub fn advance(
        &mut self,
        wanted: Size,
        environment: Environment,
        container: Container,
        time: f64,
        still: bool,
    ) -> bool {
        let known = Some((environment, container));
        let changed = self.known != known;
        if changed {
            self.known = known;
            self.root.set_frame(Rect::from_size(container.size));
            self.stage.set_frame(self.root.bounds());
            self.frame = place(wanted, self.button, container, self.placement);
            let Rect { origin, size } = self.frame;
            // All four move alike, so an edge that stays does not move at all.
            for (value, to) in self.sides.iter_mut().zip([origin.x, origin.y, size.width, size.height]) {
                value.target = to;
                if !self.placed {
                    value.set(to);
                }
            }
            self.placed = true;
        }
        let spring = if still {
            Spring::from_response(0.2, 1.0)
        } else if self.closing {
            Spring::from_response(0.3, 1.0)
        } else {
            Spring::from_response(0.38, 0.82)
        };
        let mut moves = follow(&mut self.presence, spring, time, 0.001);
        for value in &mut self.sides {
            if still {
                value.set(value.target);
            }
            moves |= follow(value, Spring::from_response(0.34, 0.9), time, 0.01);
        }
        if changed || moves || self.dirty {
            self.dirty = false;
            self.lay_out(&environment, still);
        }
        moves
    }

    fn lay_out(&self, environment: &Environment, still: bool) {
        let presence = self.presence.value;
        let target = self.button.center();
        let scale = if still { 1.0 } else { (SMALLEST + (1.0 - SMALLEST) * presence).max(0.01) };
        self.stage.set_transform(scale_about(scale, target - self.root.bounds().center()));
        self.stage.set_opacity(if still { presence } else { 2.0 * presence }.clamp(0.0, 1.0));
        self.host.set_opacity(if still { 1.0 } else { ((presence - 0.3) * 2.0).clamp(0.0, 1.0) });

        let drawn = self.frame();
        self.host.set_bounds(Rect::from_size(drawn.size));
        self.host.set_position(drawn.center());
        self.glass.set_display_scale(environment.display_scale);
        self.glass.set_material(material(size(drawn.size.width, drawn.size.height), environment));
        let body = GlassShape::new(drawn, RADIUS.min(drawn.size.shorter_side() / 2.0));
        let arrow = arrow(drawn, target).filter(|_| self.placement.arrow);
        self.glass.set_shapes([body].into_iter().chain(arrow.map(GlassShape::capsule)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WINDOW: Container = Container {
        size: size(800.0, 600.0),
        safe: super::super::Edges { top: 0.0, right: 0.0, bottom: 0.0, left: 0.0 },
    };

    fn placed(button: Rect, side: PopoverSide, align: PopoverAlign) -> Rect {
        place(size(300.0, 200.0), button, WINDOW, Placement { side, align, arrow: true, gap: GAP })
    }

    #[test]
    fn it_opens_where_there_is_room() {
        let (high, low) = (rect(380.0, 40.0, 40.0, 40.0), rect(380.0, 500.0, 40.0, 40.0));
        let center = PopoverAlign::Center;
        assert_eq!(placed(high, PopoverSide::Auto, center), rect(250.0, 93.0, 300.0, 200.0));
        assert_eq!(placed(low, PopoverSide::Auto, center), rect(250.0, 287.0, 300.0, 200.0));
        assert_eq!(placed(high, PopoverSide::Top, center), rect(250.0, 93.0, 300.0, 200.0), "there is no room above");
        assert_eq!(placed(high, PopoverSide::Right, PopoverAlign::Start), rect(433.0, 40.0, 300.0, 200.0));
    }

    #[test]
    fn it_stays_in_the_window_and_its_arrow_at_the_button() {
        let button = rect(740.0, 40.0, 40.0, 40.0);
        let frame = placed(button, PopoverSide::Bottom, PopoverAlign::Center);
        assert_eq!(frame, rect(492.0, 93.0, 300.0, 200.0));
        let arrow = arrow(frame, button.center()).expect("an arrow");
        assert_eq!((arrow.center().x, arrow.max_y()), (760.0, 94.0));
        assert!(arrow.min_y() > button.max_y());
    }
}
