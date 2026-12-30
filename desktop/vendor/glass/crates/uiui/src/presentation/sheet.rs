//! A view that comes up from the bottom, stops at its detents and can be dragged. A port of UiUi's
//! `SheetPresentationController` (MIT, Copyright (c) 2026 ktiays).

use super::body::Body;
use super::sheet_layout::{Look, SheetLayout, lerp, preferred_size};
use super::tray::Before;
use super::{Container, Sheet, dimming, glass_ground};
use crate::animation::{Animated, Spring, ease};
use crate::colors::DynamicColor;
use crate::control::Environment;
use crate::flow::{COMES, GOES, moves};
use crate::glass::{GlassGroup, GlassMaterial, GlassShape, GlassVariant};
use uiui_render::color::Color;
use uiui_render::geometry::{Point, Rect, Size, point, rect, size};
use uiui_render::layer::{CornerCurve, Layer};

/// How long it takes to come and to go.
const DURATION: f64 = 0.5;
const GRABBER: Size = size(60.0, 4.0);
const GRABBER_TOP: f64 = 6.0;
const TOUCHABLE: f64 = 44.0;
/// How far a press moves before it drags.
const HYSTERESIS: f64 = 10.0;
const SLOW: f64 = 250.0;
const FLICK: f64 = 1000.0;

fn pace() -> f64 {
    (1000.0_f64 / 3.0).sqrt()
}

fn spring(damping: f64) -> Spring {
    Spring::from_response(std::f64::consts::TAU / pace(), damping)
}

/// The curve it comes and goes on.
fn curve(time: f64) -> f64 {
    if time >= DURATION {
        return 1.0;
    }
    let way = pace() * time.max(0.0);
    1.0 - (-way).exp() * (1.0 + way)
}

/// What moves the sheet.
enum Motion {
    Rest,
    /// Everything about it changes in step, from one look to another.
    Change {
        from: Look,
        along: Along,
    },
    Drag {
        offset: f64,
    },
    Settle {
        offset: Animated,
        spring: Spring,
        stop: usize,
    },
}

enum Along {
    Curve(f64),
    Spring(Animated, Spring),
}

struct Hold {
    start: Point,
    on: Part,
    /// The offset less the pointer's place, once it drags.
    grip: Option<f64>,
    at: Point,
    time: f64,
    /// Ways and times of the last two moves.
    moves: [(f64, f64); 2],
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Part {
    Outside,
    Grabber,
    Body,
}

/// How one sheet becomes another.
struct Turn {
    /// What was on it, as large as it was, and how far that has gone.
    before: Layer,
    size: Size,
    gone: f64,
    here: f64,
}

pub(super) struct SheetStage {
    sheet: Sheet,
    root: Layer,
    dim: Layer,
    glass: GlassGroup,
    clip: Layer,
    grabber: Layer,
    pub body: Body,
    layout: Option<SheetLayout>,
    environment: Option<(Environment, Container)>,
    look: Look,
    comes_from: Option<Look>,
    /// The detent it rests at, as an index into the layout's.
    stop: usize,
    motion: Motion,
    turn: Option<Turn>,
    hold: Option<Hold>,
    closing: bool,
}

/// What a pointer did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Felt {
    /// It is for the view on the sheet.
    Nothing,
    Taken,
    Dismissed,
}

impl SheetStage {
    pub fn new(sheet: &Sheet) -> Self {
        let [root, dim, clip, grabber] = std::array::from_fn(|_| Layer::new());
        let (glass, body) = (GlassGroup::new(1.0), Body::new(sheet.content.clone()));
        clip.set_corner_curve(CornerCurve::Continuous);
        clip.set_masks_to_bounds(true);
        clip.add_sublayer(body.layer());
        for layer in [&dim, glass.layer(), &clip, &grabber] {
            root.add_sublayer(layer);
        }
        grabber.set_hidden(!sheet.grabber);
        Self {
            sheet: sheet.clone(),
            root,
            dim,
            glass,
            clip,
            grabber,
            body,
            layout: None,
            environment: None,
            look: Look::default(),
            comes_from: None,
            stop: 0,
            motion: Motion::Rest,
            turn: None,
            hold: None,
            closing: false,
        }
    }

    /// Goes on from where one is that is the same and was on its way out.
    pub fn take_over(&mut self, before: &Self) -> bool {
        let is_same = before.closing && before.sheet.label == self.sheet.label;
        if is_same {
            self.comes_from = Some(before.look);
        }
        is_same
    }

    /// Becomes another one where it is.
    pub fn turn(&mut self, sheet: &Sheet) {
        let before = std::mem::replace(&mut self.body, Body::new(sheet.content.clone())).layer().clone();
        self.clip.add_sublayer(self.body.layer());
        self.body.layer().set_opacity(0.0);
        if let Some(turn) = self.turn.replace(Turn { size: before.bounds().size, before, gone: 0.0, here: 0.0 }) {
            turn.before.remove_from_superlayer();
        }
        self.grabber.set_hidden(!sheet.grabber);
        self.sheet = sheet.clone();
        (self.environment, self.hold) = (None, None);
        self.change(Along::Spring(Animated { target: 1.0, ..Animated::at(0.0) }, moves()));
    }

    /// What a tray that takes its place goes on from. Glass can't become one.
    pub fn hand_over(&self) -> Option<Before> {
        let look = self.look;
        let radius = look.radii.map(|radius| radius * look.scale).top_left;
        let layer = self.body.layer().clone();
        look.opaque.then(|| Before { layer, frame: look.drawn(), radius, dimmed: look.dimmed, leaves: None })
    }

    pub fn layer(&self) -> &Layer {
        &self.root
    }

    pub fn frame(&self) -> Rect {
        self.look.drawn()
    }

    /// Whether the view on it can be used.
    pub fn is_steady(&self) -> bool {
        matches!(self.motion, Motion::Rest)
    }

    pub fn is_held(&self) -> bool {
        self.hold.is_some()
    }

    fn change(&mut self, along: Along) {
        self.motion = Motion::Change { from: self.look, along };
    }

    pub fn close(&mut self) {
        if !self.closing {
            self.closing = true;
            self.hold = None;
            self.change(Along::Curve(0.0));
        }
    }

    fn grabber_area(&self) -> Rect {
        let drawn = self.frame();
        let height = TOUCHABLE.max(GRABBER.height);
        let middle = drawn.min_y() + GRABBER_TOP + GRABBER.height / 2.0;
        rect(drawn.center().x - GRABBER.width / 2.0, middle - height / 2.0, GRABBER.width, height)
    }

    /// A press before the view hears of it.
    pub fn press(&mut self, at: Point, time: f64) -> Felt {
        let on = if self.sheet.grabber && self.grabber_area().contains(at) {
            Part::Grabber
        } else if !self.frame().contains(at) {
            Part::Outside
        } else {
            return Felt::Nothing;
        };
        self.hold(at, on, time);
        Felt::Taken
    }

    /// A press that nothing in the view wanted.
    pub fn press_body(&mut self, at: Point, time: f64) {
        self.hold(at, Part::Body, time);
    }

    fn hold(&mut self, start: Point, on: Part, time: f64) {
        self.hold = Some(Hold { start, on, grip: None, at: start, time, moves: [(0.0, 0.0); 2] });
    }

    fn offset(&self) -> f64 {
        match &self.motion {
            Motion::Drag { offset } => *offset,
            Motion::Settle { offset, .. } => offset.value,
            Motion::Rest | Motion::Change { .. } => {
                self.layout.as_ref().map_or(0.0, |layout| layout.offsets[self.stop].0)
            }
        }
    }

    pub fn move_to(&mut self, at: Point, pressed: bool, time: f64) {
        if !pressed {
            self.hold = None;
            return;
        }
        let offset = self.offset();
        let changes = matches!(self.motion, Motion::Change { .. });
        let (Some(hold), Some(layout)) = (&mut self.hold, &self.layout) else { return };
        if hold.on == Part::Outside {
            return;
        }
        if time > hold.time {
            hold.moves = [(at.y - hold.at.y, time - hold.time), hold.moves[0]];
            hold.time = time;
        }
        hold.at = at;
        let way = at - hold.start;
        if hold.grip.is_none() && !changes && way.x.abs().max(way.y.abs()) >= HYSTERESIS {
            hold.grip = Some(offset - at.y);
        }
        if let Some(grip) = hold.grip {
            self.motion = Motion::Drag { offset: layout.dragged(grip + at.y).0 };
        }
    }

    pub fn release(&mut self, at: Point) -> Felt {
        let Some(hold) = self.hold.take() else { return Felt::Nothing };
        let Some(grip) = hold.grip else {
            return match hold.on {
                Part::Outside if self.sheet.dismissible && !self.frame().contains(at) => Felt::Dismissed,
                Part::Grabber if self.grabber_area().contains(at) => self.tap_grabber(),
                _ => Felt::Nothing,
            };
        };
        let speed = |(way, time): (f64, f64)| if time < 0.001 { 0.0 } else { way / time };
        let [last, before] = hold.moves;
        let velocity = if before.1 > 0.0 { 0.2 * speed(last) + 0.8 * speed(before) } else { speed(last) };
        self.let_go(grip + at.y, velocity)
    }

    /// Goes on to the next larger detent, and from the largest to the smallest.
    fn tap_grabber(&mut self) -> Felt {
        let count = self.layout.as_ref().map_or(1, |layout| layout.offsets.len());
        if count > 1 {
            self.stop = (self.stop + count - 1) % count;
            self.change(Along::Spring(Animated { target: 1.0, ..Animated::at(0.0) }, spring(1.0)));
            return Felt::Taken;
        }
        if self.sheet.dismissible { Felt::Dismissed } else { Felt::Taken }
    }

    fn let_go(&mut self, offset: f64, velocity: f64) -> Felt {
        let Some(layout) = &self.layout else { return Felt::Taken };
        let stops = layout.stops();
        let nearest = |at: f64| {
            (0..stops.len()).min_by(|&a, &b| (stops[a] - at).abs().total_cmp(&(stops[b] - at).abs())).unwrap_or(0)
        };
        let speed = velocity.abs();
        let velocity = if speed >= SLOW { velocity } else { 0.0 };
        let closest = nearest(offset);
        let mut stop = nearest(offset + 0.099 * velocity);
        let away = (offset >= stops[closest]) != (velocity < 0.0);
        if speed >= FLICK && closest == stop && away {
            stop = if velocity >= 0.0 { (stop + 1).min(stops.len() - 1) } else { stop.saturating_sub(1) };
        }
        let spring = spring(if speed >= FLICK { 0.8 } else { 1.0 });
        let (start, kept) = layout.dragged(offset);
        let velocity = velocity * kept;
        if stop == layout.offsets.len() {
            self.closing = true;
            let way = stops[stop] - start;
            let velocity = if way.abs() > 1e-6 { velocity / way } else { 0.0 };
            self.change(Along::Spring(Animated { value: 0.0, velocity, target: 1.0 }, spring));
            return Felt::Dismissed;
        }
        self.motion = Motion::Settle { offset: Animated { value: start, velocity, target: stops[stop] }, spring, stop };
        Felt::Taken
    }

    pub fn advance(&mut self, environment: Environment, container: Container, screen: Size, time: f64) -> bool {
        let known = self.environment.replace((environment, container));
        if known != self.environment || self.layout.is_none() {
            let preferred = self.sheet.size.map_or_else(
                || preferred_size(screen),
                |wanted| size(f32::from(wanted.width).into(), f32::from(wanted.height).into()),
            );
            let Sheet { detents, dismissible, .. } = &self.sheet;
            let layout = SheetLayout::new(container, detents, preferred, *dismissible, environment.display_scale);
            let is_new = self.layout.is_none();
            if is_new || known.is_none() {
                self.stop = match self.sheet.selected {
                    Some(selected) => layout.offsets.iter().position(|&(_, index)| detents[index] == selected),
                    None => None,
                }
                .unwrap_or(layout.offsets.len() - 1);
            }
            if is_new {
                let along = match self.comes_from {
                    Some(_) => Along::Spring(Animated { target: 1.0, ..Animated::at(0.0) }, moves()),
                    None => Along::Curve(0.0),
                };
                self.look = self.comes_from.take().unwrap_or_else(|| layout.look(layout.gone, false));
                self.change(along);
            }
            self.layout = Some(layout);
        }
        let Some(layout) = &self.layout else { return false };
        let mut target = layout.look(layout.offsets[self.stop].0, true);
        if self.closing {
            // UiUi's turns into glass as it begins to leave, which is seen as a jump.
            target = Look { opaque: self.look.opaque, ..layout.look(layout.gone, false) };
        }
        let moves = match &mut self.motion {
            Motion::Rest => {
                self.look = target;
                false
            }
            Motion::Change { from, along } => {
                let (part, goes_on) = match along {
                    Along::Curve(elapsed) => {
                        *elapsed += time;
                        (curve(*elapsed), *elapsed < DURATION)
                    }
                    Along::Spring(value, spring) => {
                        value.advance(*spring, time);
                        let goes_on = value.settle(0.001, 0.01);
                        (value.value, goes_on)
                    }
                };
                self.look = Look::between(from, &target, part);
                goes_on
            }
            Motion::Drag { offset } => {
                self.look = layout.look(*offset, true);
                false
            }
            Motion::Settle { offset, spring, stop } => {
                offset.advance(*spring, time);
                let goes_on = offset.settle(0.05, 0.5);
                self.stop = *stop;
                self.look = layout.look(offset.value, true);
                goes_on
            }
        };
        if !moves && !matches!(self.motion, Motion::Drag { .. }) {
            self.motion = Motion::Rest;
        }
        // The view has its last size from the start, and the edges make room for it.
        let extent = self.turn.is_some().then(|| target.drawn().size);
        if let Some(turn) = &mut self.turn {
            (turn.gone, turn.here) = (turn.gone + time / GOES, turn.here + time / COMES);
            turn.before.set_opacity(1.0 - ease(turn.gone.min(1.0)));
            self.body.layer().set_opacity(ease(turn.here.min(1.0)));
            if turn.here >= 1.0 && turn.gone >= 1.0 && !moves {
                turn.before.remove_from_superlayer();
                self.turn = None;
            }
        }
        self.lay_out(&environment, container, extent);
        moves || self.turn.is_some()
    }

    fn lay_out(&mut self, environment: &Environment, container: Container, extent: Option<Size>) {
        let (look, scale) = (self.look, environment.display_scale);
        let drawn = look.drawn();
        self.root.set_frame(Rect::from_size(container.size));
        self.dim.set_frame(Rect::from_size(container.size));
        let dim = dimming(environment.appearance);
        self.dim.set_background(dim.with_alpha(dim.alpha * look.dimmed.clamp(0.0, 1.0) as f32));
        let radii = look.radii.map(|radius| radius * look.scale);
        self.clip.set_frame(drawn);
        self.clip.set_corner_radii(radii);
        let ground = DynamicColor::ELEVATED_SYSTEM_BACKGROUND.resolve(environment.appearance);
        self.clip.set_background(if look.opaque { ground } else { Color::CLEAR });
        self.glass.layer().set_hidden(look.opaque);
        if !look.opaque {
            let mut material =
                GlassMaterial::resolve(GlassVariant::Regular, look.frame.size, environment.appearance, scale);
            material.outer_refraction_amount = 0.0;
            material.outer_refraction_opacity = 0.0;
            material.bleed_opacity = 0.0;
            self.glass.set_display_scale(scale);
            self.glass.set_material(material);
            self.glass.set_shapes([GlassShape { corner_radii: radii, ..GlassShape::new(drawn, 0.0) }]);
        }
        self.body.ground = if look.opaque { ground } else { glass_ground(environment.appearance) };
        let in_the_middle = |extent: Size| {
            let middle = drawn.center();
            rect(middle.x - extent.width / 2.0, middle.y - extent.height / 2.0, extent.width, extent.height)
        };
        self.body.place(extent.map_or(drawn, in_the_middle), drawn, container.size, scale);
        if let Some(turn) = &self.turn {
            let place = in_the_middle(turn.size);
            let round = |v: f64| (v * scale).round() / scale;
            turn.before.set_position(point(
                round(place.min_x()) - drawn.min_x() + turn.size.width / 2.0,
                round(place.min_y()) - drawn.min_y() + turn.size.height / 2.0,
            ));
        }
        let bar = size(GRABBER.width * look.scale, GRABBER.height * look.scale);
        self.grabber.set_bounds(Rect::from_size(bar));
        self.grabber.set_position(point(
            drawn.center().x,
            drawn.min_y() + lerp(0.0, GRABBER_TOP + GRABBER.height / 2.0, look.scale),
        ));
        self.grabber.set_corner_radius(bar.height / 2.0);
        self.grabber.set_background(DynamicColor::TERTIARY_LABEL.resolve(environment.appearance));
    }
}
