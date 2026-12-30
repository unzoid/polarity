//! A view on glass that opens like a menu, out of a glass button or at the pointer, or beside a button.

use super::beside::{Beside, Placement};
use super::body::Body;
use super::opening::{Opening, Origin, RADIUS, shape_glass};
use super::{Container, Popover, glass_ground};
use crate::control::Environment;
use crate::glass::GlassGroup;
use uiui_render::color::Color;
use uiui_render::geometry::{Point, Rect, Size, point, size};
use uiui_render::layer::{CornerCurve, Layer};

enum Way {
    /// It takes the place of what it comes out of.
    Grows {
        opening: Opening,
        glass: GlassGroup,
        opened: bool,
        reopened: bool,
    },
    Beside(Beside),
}

pub(super) struct PopoverStage {
    wanted: Size,
    way: Way,
    clip: Layer,
    pub body: Body,
    /// A press began beside it.
    leaving: bool,
}

fn extent(popover: &Popover) -> Size {
    size(f32::from(popover.size.width).into(), f32::from(popover.size.height).into())
}

impl PopoverStage {
    pub fn new(popover: &Popover, origin: Origin) -> Self {
        let opening = Opening::new(origin);
        let glass = GlassGroup::new(1.0);
        opening.stage().add_sublayer(glass.layer());
        opening.stage().add_sublayer(opening.host());
        Self::with(popover, Way::Grows { opening, glass, opened: false, reopened: false })
    }

    pub fn beside(popover: &Popover, button: Rect, placement: Placement) -> Self {
        Self::with(popover, Way::Beside(Beside::new(button, placement)))
    }

    fn with(popover: &Popover, way: Way) -> Self {
        let (body, clip) = (Body::new(popover.content.clone()), Layer::new());
        clip.set_corner_curve(CornerCurve::Continuous);
        clip.set_masks_to_bounds(true);
        clip.add_sublayer(body.layer());
        match &way {
            Way::Grows { opening, .. } => opening.host().add_sublayer(&clip),
            Way::Beside(beside) => beside.host().add_sublayer(&clip),
        }
        Self { wanted: extent(popover), way, clip, body, leaving: false }
    }

    /// Opens again while it is still on its way out. Returns whether it can, which it can't when it opened
    /// another way.
    pub fn reopen(&mut self, popover: &Popover, origin: &Origin) -> bool {
        match (&mut self.way, popover.placement, origin) {
            (Way::Grows { opening, reopened, .. }, None, _) => {
                opening.reopen(origin.clone());
                *reopened = true;
            }
            (Way::Beside(beside), Some(placement), Origin::Button { frame, .. }) => beside.reopen(*frame, placement),
            _ => return false,
        }
        self.wanted = extent(popover);
        self.body.show(popover.content.clone());
        true
    }

    /// Moves one that is beside a button to where `popover` wants it.
    pub fn move_to(&mut self, popover: &Popover) {
        if let (Way::Beside(beside), Some(placement)) = (&mut self.way, popover.placement) {
            self.wanted = extent(popover);
            beside.move_to(placement);
        }
    }

    pub fn follow(&mut self, button: Rect, tint: Option<Color>) {
        match &mut self.way {
            Way::Grows { opening, .. } => {
                opening.follow(button, tint);
            }
            Way::Beside(beside) => beside.follow(button),
        }
    }

    pub fn layer(&self) -> &Layer {
        match &self.way {
            Way::Grows { opening, .. } => opening.layer(),
            Way::Beside(beside) => beside.layer(),
        }
    }

    pub fn frame(&self) -> Rect {
        match &self.way {
            Way::Grows { opening, .. } => opening.frame(),
            Way::Beside(beside) => beside.frame(),
        }
    }

    pub fn close(&mut self) {
        match &mut self.way {
            Way::Grows { opening, .. } => opening.close(),
            Way::Beside(beside) => beside.close(),
        }
    }

    /// Returns whether the press is its own and not one of the view.
    pub fn press(&mut self, at: Point) -> bool {
        self.leaving = !self.frame().contains(at);
        self.leaving
    }

    /// Returns whether that closes it.
    pub fn release(&mut self, at: Point) -> bool {
        std::mem::take(&mut self.leaving) && !self.frame().contains(at)
    }

    pub fn advance(&mut self, environment: Environment, container: Container, time: f64, still: bool) -> bool {
        let (frame, list_y, moves) = match &mut self.way {
            Way::Beside(beside) => {
                let moves = beside.advance(self.wanted, environment, container, time, still);
                (beside.frame(), 0.0, moves)
            }
            Way::Grows { opening, opened, reopened, .. } => {
                let reopened = std::mem::take(reopened);
                opening.set_still(still);
                let (env_changed, container_changed) = opening.enter(environment, container);
                if env_changed || container_changed || reopened {
                    opening.place(self.wanted);
                }
                if reopened {
                    opening.go_on_opening();
                }
                if !std::mem::replace(opened, true) {
                    opening.open();
                }
                let (moves, _) = opening.advance(time);
                let (frame, list_y) = opening.lay_out();
                opening.host().set_bounds(Rect::from_size(frame.size));
                opening.host().set_position(frame.center());
                (frame, list_y, moves)
            }
        };
        let rest = self.frame();
        self.clip.set_frame(Rect::from_size(frame.size));
        self.clip.set_corner_radius(RADIUS.min(frame.size.shorter_side() / 2.0));
        self.body.ground = glass_ground(environment.appearance);
        self.body.place(rest, Rect { origin: rest.origin, ..frame }, container.size, environment.display_scale);
        let body = self.body.layer();
        body.set_position(point(body.position().x, body.position().y + list_y));
        if let Way::Grows { opening, glass, .. } = &self.way {
            let morphing = opening.is_morphing();
            glass.layer().set_hidden(morphing);
            if !morphing {
                shape_glass(glass, opening.host(), opening.glass(), environment.display_scale);
            }
        }
        moves
    }
}
