//! A card in the middle of the window that is as high as what is on it. It grows out of the button that
//! asked for it and goes back into it.

use super::body::Body;
use super::opening::follow;
use super::sheet_layout::lerp;
use super::{Container, Tray, dimming, glass_ground};
use crate::animation::{Animated, Spring};
use crate::colors::DynamicColor;
use crate::control::Environment;
use crate::flow::{moves, travels};
use crate::glass::{Appearance, GlassShape};
use std::cell::Cell;
use std::rc::Rc;
use uiui_render::color::Color;
use uiui_render::geometry::{Affine, Point, Rect, point, rect};
use uiui_render::layer::{CornerCurve, Layer, PortalLayer};

const RADIUS: f64 = 32.0;
/// How far from the edges of the window it stays.
const INSET: f64 = 16.0;
/// How large it is at first when it comes out of nothing.
const SMALL: f64 = 0.94;
/// Up to where on the way it still has the glass of the button.
const NEAR: f64 = 0.16;
/// A frame that took longer counts as this long, so that it is late and not a jump.
const LONGEST: f64 = 1.0 / 40.0;

fn closes() -> Spring {
    Spring::from_response(0.32, 1.0)
}

/// How much of something is seen `way` along, when it comes between two points of the way.
fn ramp(way: f64, from: f64, to: f64) -> f64 {
    let part = ((way - from) / (to - from)).clamp(0.0, 1.0);
    part * part * (3.0 - 2.0 * part)
}

/// The button it comes from.
struct Home {
    frame: Rect,
    face: Layer,
    /// Its own tint, if it has one.
    tint: Option<Color>,
    /// The button is not there any more.
    is_lost: bool,
}

/// The sheet it takes the place of.
pub(super) struct Before {
    /// What was on it.
    pub layer: Layer,
    pub frame: Rect,
    pub radius: f64,
    pub dimmed: f64,
    /// Where the card was when it was sent away on its way from there, and how far along. It goes from that spot.
    pub leaves: Option<(Rect, f64)>,
}

pub(super) struct TrayStage {
    width: f64,
    dismissible: bool,
    root: Layer,
    dim: Layer,
    card: Layer,
    /// Shows the face of the button.
    face: PortalLayer,
    pub body: Body,
    /// How high the content is, as it was laid out last. `None` until the first layout pass.
    wanted: Rc<Cell<Option<f32>>>,
    height: Option<Animated>,
    /// The room the content has, which is as high as it was before as long as the height changes.
    room: f64,
    /// From 0, where it came from, to 1.
    way: Animated,
    home: Option<Home>,
    before: Option<Before>,
    frame: Rect,
    /// Where the card is on its way, and how round.
    drawn: Rect,
    radius: f64,
    closing: bool,
    pressed_outside: bool,
}

impl TrayStage {
    /// `before` is how another one went that this one goes on for.
    pub fn new(tray: &Tray, home: Option<(Rect, Layer, Option<Color>)>, before: Option<Animated>) -> Self {
        let wanted = Rc::<Cell<Option<f32>>>::default();
        let (body, face) = (Body::fitting(tray.content.clone(), wanted.clone()), PortalLayer::new());
        let [root, dim, card] = std::array::from_fn(|_| Layer::new());
        card.set_corner_curve(CornerCurve::Continuous);
        card.set_masks_to_bounds(true);
        card.add_sublayer(body.layer());
        card.add_sublayer(&face);
        root.add_sublayer(&dim);
        root.add_sublayer(&card);
        root.set_hidden(true);
        let home = home.map(|(frame, content, tint)| {
            face.set_source(Some(&content));
            Home { frame, face: content, tint, is_lost: false }
        });
        Self {
            width: f32::from(tray.width).into(),
            dismissible: tray.dismissible,
            root,
            dim,
            card,
            face,
            body,
            wanted,
            height: None,
            room: 0.0,
            way: Animated { target: 1.0, ..before.unwrap_or(Animated::at(0.0)) },
            home,
            before: None,
            frame: Rect::default(),
            drawn: Rect::default(),
            radius: 0.0,
            closing: false,
            pressed_outside: false,
        }
    }

    /// One that a sheet becomes where it is.
    pub fn turned(tray: &Tray, before: Before) -> Self {
        let stage = Self::new(tray, None, None);
        stage.card.add_sublayer(&before.layer);
        Self { before: Some(before), ..stage }
    }

    pub fn layer(&self) -> &Layer {
        &self.root
    }

    pub fn way(&self) -> Animated {
        self.way
    }

    /// What it is while it has the glass of the button.
    pub fn almost_home(&self) -> Option<GlassShape> {
        let is_there = self.home.as_ref().is_some_and(|home| !home.is_lost);
        (is_there && self.way.value < NEAR && self.drawn.size.width > 0.0)
            .then(|| GlassShape::new(self.drawn, self.radius))
    }

    /// Where a press is for the view on it.
    pub fn frame(&self) -> Rect {
        self.frame
    }

    /// Whether the view on it can be used, which is a little before it comes to rest.
    pub fn is_steady(&self) -> bool {
        !self.closing && self.way.value > 0.9
    }

    pub fn follow(&mut self, button: Rect) {
        if let Some(home) = self.home.as_mut().filter(|home| !home.is_lost) {
            home.frame = button;
        }
    }

    /// It goes into something else than its button, which is at `frame` by now and is seen as it arrives there.
    pub fn go_into(&mut self, frame: Rect) {
        self.face.set_hidden(true);
        let face = self.home.take().map_or_else(Layer::new, |home| home.face);
        self.home = Some(Home { frame, face, tint: None, is_lost: true });
        self.way.target = 0.0;
    }

    /// Stays where it is on its way, until it knows where it goes.
    pub fn wait(&mut self) {
        self.way.target = self.way.value;
    }

    /// The button it came from left the window. It goes to where that was, and is not seen any more there.
    pub fn lose_home(&mut self) {
        if self.way.value > 0.98 {
            self.home = None;
            self.face.set_hidden(true);
        }
        if let Some(home) = &mut self.home {
            home.is_lost = true;
        }
    }

    pub fn close(&mut self) {
        self.closing = true;
        self.way.target = 0.0;
        if let Some(before) = &mut self.before {
            before.leaves = Some((self.drawn, self.way.value.max(0.01)));
        }
    }

    /// Returns whether it takes the press, which it does everywhere but on its view.
    pub fn press(&mut self, at: Point) -> bool {
        self.pressed_outside = !self.frame.contains(at);
        self.pressed_outside
    }

    /// Returns whether that sends it away.
    pub fn release(&mut self, at: Point) -> bool {
        std::mem::take(&mut self.pressed_outside) && self.dismissible && !self.frame.contains(at)
    }

    /// Moves everything on and returns whether it goes on.
    pub fn advance(&mut self, environment: Environment, container: Container, time: f64, still: bool) -> bool {
        let area = container.inside(INSET);
        let width = self.width.min(area.size.width);
        self.body.set_width(width);
        let Some(measured) = self.wanted.get() else {
            // Nobody knows yet how high it is, which the next frame does. The button is seen until then.
            self.body.place(area, area, container.size, environment.display_scale);
            self.body.layer().set_opacity(0.0);
            if let Some(before) = &self.before {
                (self.drawn, self.radius) = (before.frame, before.radius);
                self.root.set_hidden(false);
                self.show_card(environment.appearance, container, before.dimmed);
                self.card.set_background(DynamicColor::ELEVATED_SYSTEM_BACKGROUND.resolve(environment.appearance));
                self.show_before(0.0, environment.display_scale);
            }
            if let Some(home) = self.home.as_ref().filter(|_| !still) {
                (self.drawn, self.radius) = (home.frame, home.frame.size.shorter_side() / 2.0);
                self.root.set_hidden(false);
                self.root.set_frame(Rect::from_size(container.size));
                self.card.set_frame(home.frame);
                self.card.set_corner_radius(self.radius);
                self.show_face(0.0);
            }
            return true;
        };
        let wanted = f64::from(measured).min(area.size.height);
        let is_new = self.height.is_none();
        let height = self.height.get_or_insert(Animated::at(wanted));
        let time = if is_new { 0.0 } else { time.min(LONGEST) };
        height.target = wanted;
        if still {
            height.set(wanted);
        }
        let mut goes_on = follow(height, moves(), time, 0.05);
        self.room = if goes_on { self.room.max(wanted) } else { wanted };
        let height = height.value;
        let spring = if self.closing { closes() } else { travels() };
        goes_on |= follow(&mut self.way, spring, time, 0.0005) || is_new;

        let way = self.way.value.clamp(0.0, 1.0);
        if (still || (way == 1.0 && !goes_on))
            && let Some(before) = self.before.take()
        {
            before.layer.remove_from_superlayer();
            self.way.set(self.way.target);
        }
        let pixel = |value: f64| environment.to_pixel(value);
        let middle = container.inside(0.0).center();
        let top = (middle.y - height / 2.0).min(area.max_y() - height).max(area.min_y());
        // At rest its edges are between two pixels.
        let top = if goes_on { top } else { pixel(top) };
        self.frame = rect(pixel(middle.x - width / 2.0), top, width, height);
        let resting = self.frame;
        let home = self.home.as_ref().filter(|_| !still);
        let from = |frame: &Rect| {
            let mix = |pick: fn(&Rect) -> f64| lerp(pick(frame), pick(&resting), way);
            rect(
                mix(|frame| frame.origin.x),
                mix(|frame| frame.origin.y),
                mix(|frame| frame.size.width),
                mix(|frame| frame.size.height),
            )
        };
        let goes = |whole: Rect, way: f64| {
            let (center, part) = (whole.center(), if still { 1.0 } else { lerp(SMALL, 1.0, way) });
            let (width, height) = (whole.size.width * part, whole.size.height * part);
            (rect(center.x - width / 2.0, center.y - height / 2.0, width, height), ramp(way, 0.0, 0.7))
        };
        let (mut radius, mut dimmed) = (RADIUS, way);
        let (drawn, seen) = match (home, &self.before) {
            (Some(Home { frame, is_lost, .. }), _) => {
                radius = lerp(frame.size.shorter_side() / 2.0, RADIUS, way);
                (from(frame), if *is_lost { ramp(way, 0.05, 0.5) } else { 1.0 })
            }
            (None, Some(before)) => {
                let along = before.leaves.map_or(way, |(_, along)| along);
                radius = lerp(before.radius, RADIUS, along);
                dimmed = lerp(before.dimmed, 1.0, along);
                match before.leaves {
                    Some((drawn, along)) => {
                        let left = (way / along).min(1.0);
                        dimmed *= left;
                        goes(drawn, left)
                    }
                    None => (from(&before.frame), 1.0),
                }
            }
            (None, None) => goes(resting, way),
        };
        self.root.set_hidden(false);
        (self.drawn, self.radius) = (drawn, radius.min(drawn.size.shorter_side() / 2.0));
        self.show_card(environment.appearance, container, dimmed);
        self.card.set_opacity(seen);
        let ground = DynamicColor::ELEVATED_SYSTEM_BACKGROUND.resolve(environment.appearance);
        let glass = home.map_or(ground, |home| home.tint.unwrap_or_else(|| glass_ground(environment.appearance)));
        let mixed = glass.mix(ground, ramp(way, 0.0, 0.4));
        let thick = if home.is_some() { ramp(way, 0.0, NEAR) } else { 1.0 };
        self.card.set_background(mixed.with_alpha(mixed.alpha * thick as f32));
        self.body.ground = ground;

        let part = drawn.size.width / resting.size.width.max(1.0);
        let room = self.room.min(container.size.height);
        let below = (container.size.height - room).max(0.0);
        let place = rect(resting.min_x(), pixel(resting.min_y().min(below)), width, room);
        let along = self.before.as_ref().map(|before| before.leaves.map_or(way, |(_, along)| along));
        if let Some(along) = along {
            // It is as large as it will be from the start, and the edges come to it.
            self.body.place(place, drawn, container.size, environment.display_scale);
            self.show_before(along, environment.display_scale);
        } else {
            self.body.place_scaled(place, part);
        }
        let comes = along.or(home.map(|_| way));
        self.body.layer().set_opacity(comes.map_or(1.0, |way| ramp(way, 0.12, 0.6)));
        if home.is_some() {
            self.show_face(way);
        }
        goes_on
    }

    fn show_card(&self, appearance: Appearance, container: Container, dimmed: f64) {
        self.root.set_frame(Rect::from_size(container.size));
        self.dim.set_frame(Rect::from_size(container.size));
        let dim = dimming(appearance);
        self.dim.set_background(dim.with_alpha(dim.alpha * dimmed as f32));
        self.card.set_frame(self.drawn);
        self.card.set_corner_radius(self.radius);
    }

    /// Shows what was on the sheet where it was in the window, while the edges come closer.
    fn show_before(&self, way: f64, scale: f64) {
        let Some(before) = &self.before else { return };
        let round = |value: f64| (value * scale).round() / scale;
        let corner = point(
            round(before.frame.min_x()) - self.drawn.min_x(),
            round(before.frame.min_y()) - self.drawn.min_y(),
        );
        before.layer.set_frame(Rect { origin: corner, size: before.layer.bounds().size });
        before.layer.set_opacity(1.0 - ramp(way, 0.0, 0.4));
    }

    /// Shows what is on the button in the middle of the card.
    fn show_face(&self, way: f64) {
        let Some(home) = &self.home else { return };
        self.face.set_bounds(Rect::from_size(home.face.bounds().size));
        self.face.set_position(point(self.drawn.size.width / 2.0, self.drawn.size.height / 2.0));
        let larger = 1.0 + 0.25 * way;
        self.face.set_transform(Affine::scale(larger, larger));
        self.face.set_opacity(1.0 - ramp(way, 0.0, 0.3));
    }
}
