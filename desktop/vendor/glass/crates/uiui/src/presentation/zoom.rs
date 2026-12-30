//! A sheet that grows out of something on the page and goes back into it.

use super::body::Body;
use super::opening::follow;
use super::sheet_layout::{SheetLayout, lerp, preferred_size};
use super::{Container, Sheet, dimming};
use crate::animation::{Animated, Spring};
use crate::colors::DynamicColor;
use crate::control::Environment;
use gpui::{App, Bounds, Pixels};
use std::cell::Cell;
use std::fmt;
use std::rc::Rc;
use uiui_render::filter::Filter;
use uiui_render::geometry::{Affine, CornerRadii, Point, Rect, Size, point, rect, size};
use uiui_render::layer::{BackdropLayer, CornerCurve, Layer};

/// How far the page behind it is blurred.
const BLUR: f64 = 18.0;
/// How large it is at first when it comes out of nothing.
const SMALL: f64 = 0.94;
/// A frame that took longer counts as this long, so that it is late and not a jump.
const LONGEST: f64 = 1.0 / 40.0;
/// So near to what it came out of, on the way back, it is that again, before the spring has come to rest.
const HOME: f64 = 0.004;

fn spring(closing: bool) -> Spring {
    Spring::from_response(if closing { 0.34 } else { 0.38 }, 1.0)
}

type Place = Rc<dyn Fn(&App) -> Option<Bounds<Pixels>>>;
type Lend = Rc<dyn Fn(bool, &mut App)>;
type Follow = Rc<dyn Fn(f64, f64, f64)>;

/// What a sheet grows out of.
#[derive(Clone)]
pub struct Zoom {
    picture: Layer,
    corner_radius: f64,
    place: Place,
    lend: Lend,
    follow: Option<Follow>,
    /// What the sheet has at its top as well.
    carried: Option<Layer>,
    has_top: Rc<Cell<bool>>,
    /// How much of what takes the place of the picture is there.
    covered: Rc<Cell<f64>>,
    seen: Rc<Cell<bool>>,
    /// What `follow` heard last.
    heard: Rc<Cell<[f64; 3]>>,
}

impl fmt::Debug for Zoom {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Zoom({:?})", self.picture.bounds().size)
    }
}

impl Zoom {
    /// `picture` looks like it. `place` is where it is in the window now, or `None` when it is not there
    /// any more. `lend` tells it to hide while the sheet stands for it, and to show itself again.
    pub fn new(
        picture: Layer,
        corner_radius: f64,
        place: impl Fn(&App) -> Option<Bounds<Pixels>> + 'static,
        lend: impl Fn(bool, &mut App) + 'static,
    ) -> Self {
        Self {
            picture,
            corner_radius,
            place: Rc::new(place),
            lend: Rc::new(lend),
            follow: None,
            carried: None,
            has_top: Rc::new(Cell::new(true)),
            covered: Rc::new(Cell::new(1.0)),
            seen: Rc::default(),
            heard: Rc::default(),
        }
    }

    /// Hears before each frame how far the sheet has come and how much of the picture is to be seen, both
    /// from 0 to 1, and how far the sheet is scrolled. What is on the picture and on the sheet can then move
    /// from one place to the other, and stay seen while the rest of the picture fades.
    pub fn following(mut self, follow: impl Fn(f64, f64, f64) + 'static) -> Self {
        self.follow = Some(Rc::new(follow));
        self
    }

    /// A layer of the picture that the sheet has at its top as well, such as a name. It stays seen all the way,
    /// and only fades with the rest when the sheet shows something else, see [`Self::show_top`].
    pub fn carrying(mut self, layer: &Layer) -> Self {
        self.carried = Some(layer.clone());
        self
    }

    /// Tells whether the top of the sheet is what it shows now.
    pub fn show_top(&self, shown: bool) {
        if self.has_top.replace(shown) != shown {
            self.tell(self.heard.get());
        }
    }

    /// Tells how much of what takes the place of the picture is there, from 0 to 1. The picture stays until then,
    /// as long as the sheet grows.
    pub fn cover(&self, part: f64) {
        self.covered.set(part);
    }

    /// Tells how far the view on the sheet is scrolled, in the frame that shows it so.
    pub fn scrolled(&self, by: f64) {
        let [way, shown, before] = self.heard.get();
        if by != before {
            self.tell([way, shown, by]);
        }
    }

    fn tell(&self, heard: [f64; 3]) {
        self.heard.set(heard);
        if let Some(carried) = &self.carried {
            carried.set_opacity(if self.has_top.get() { 1.0 } else { heard[1] });
        }
        if let Some(follow) = self.follow.as_ref().filter(|_| self.is_seen()) {
            let [way, shown, scrolled] = heard;
            follow(way, shown, scrolled);
        }
    }

    /// Whether the picture is over the sheet now.
    pub fn is_seen(&self) -> bool {
        self.seen.get()
    }

    /// For a sheet that nothing on the page stands for. It grows a little where it is.
    pub fn in_place() -> Self {
        Self::new(Layer::new(), 0.0, |_| None, |_, _| {})
    }
}

/// How much of something is seen `way` along, when it comes between two points of the way.
fn ramp(way: f64, from: f64, to: f64) -> f64 {
    let part = ((way - from) / (to - from)).clamp(0.0, 1.0);
    part * part * (3.0 - 2.0 * part)
}

pub(super) struct ZoomStage {
    sheet: Sheet,
    zoom: Zoom,
    root: Layer,
    /// Holds what lies over the page, which is no more than the sheet below when there is one.
    cover: Layer,
    blur: BackdropLayer,
    dim: Layer,
    clip: Layer,
    /// Scales the picture of what it came out of.
    source: Layer,
    pub body: Body,
    /// From 0, where it came from, to 1, where it is a sheet.
    way: Animated,
    from: Option<Rect>,
    resting: Rect,
    radii: CornerRadii,
    known: Option<(Environment, Container)>,
    last_blur: Option<(f64, f64)>,
    /// It opens on another sheet.
    nested: bool,
    lent: bool,
    closing: bool,
    /// How far along it was when the page below it left. It goes from there without a way back.
    left: Option<f64>,
    pressed_outside: bool,
}

impl ZoomStage {
    pub fn new(sheet: &Sheet, zoom: Zoom, nested: bool) -> Self {
        let [root, cover, dim, clip, source] = std::array::from_fn(|_| Layer::new());
        let (blur, body) = (BackdropLayer::new(), Body::new(sheet.content.clone()));
        for layer in [&cover, &clip] {
            layer.set_corner_curve(CornerCurve::Continuous);
            layer.set_masks_to_bounds(true);
        }
        cover.add_sublayer(&blur);
        cover.add_sublayer(&dim);
        source.add_sublayer(&zoom.picture);
        clip.add_sublayer(body.layer());
        clip.add_sublayer(&source);
        root.add_sublayer(&cover);
        root.add_sublayer(&clip);
        Self {
            sheet: sheet.clone(),
            zoom,
            root,
            cover,
            blur,
            dim,
            clip,
            source,
            body,
            way: Animated { target: 1.0, ..Animated::at(0.0) },
            from: None,
            resting: Rect::default(),
            radii: CornerRadii::default(),
            known: None,
            last_blur: None,
            nested,
            lent: false,
            closing: false,
            left: None,
            pressed_outside: false,
        }
    }

    pub fn layer(&self) -> &Layer {
        &self.root
    }

    pub fn frame(&self) -> Rect {
        self.resting
    }

    /// Where it is seen now, also on its way.
    #[cfg(test)]
    pub fn drawn(&self) -> Rect {
        self.clip.placement().bounding_box(self.clip.bounds())
    }

    /// Whether the view on it can be used, which is a little before it comes to rest.
    pub fn is_steady(&self) -> bool {
        !self.closing && self.way.value > 0.9
    }

    pub fn close(&mut self) {
        self.closing = true;
        self.way.target = 0.0;
    }

    /// Goes on from where one is that was on its way back to the same place.
    pub fn take_over(&mut self, before: &mut Self, cx: &mut App) -> bool {
        let place = |stage: &Self, cx: &App| (stage.zoom.place)(cx);
        if !before.closing || before.left.is_some() || place(self, cx).is_none() || place(self, cx) != place(before, cx) {
            return false;
        }
        self.way = Animated { target: 1.0, ..before.way };
        before.lend(false, cx);
        self.lend(true, cx);
        true
    }

    /// Has it go where it is, as what it came out of is not in sight any more.
    pub fn let_go(&mut self, cx: &mut App) {
        if self.left.is_none() {
            self.left = Some(self.way.value.clamp(0.001, 1.0));
            self.close();
            self.lend(false, cx);
        }
    }

    /// Returns whether it takes the press, which it does everywhere but on its view.
    pub fn press(&mut self, at: Point) -> bool {
        self.pressed_outside = !self.resting.contains(at);
        self.pressed_outside
    }

    /// Returns whether that sends it away.
    pub fn release(&mut self, at: Point) -> bool {
        std::mem::take(&mut self.pressed_outside) && self.sheet.dismissible && !self.resting.contains(at)
    }

    fn lend(&mut self, lent: bool, cx: &mut App) {
        if self.lent != lent {
            self.lent = lent;
            (self.zoom.lend)(lent, cx);
            // Views that keep their last picture don't hear of changes made while a frame is drawn.
            let lend = self.zoom.lend.clone();
            cx.defer(move |cx| lend(lent, cx));
        }
    }

    pub fn advance(
        &mut self,
        environment: Environment,
        container: Container,
        screen: Size,
        time: f64,
        cx: &mut App,
    ) -> bool {
        let is_new = self.known.is_none();
        if self.known.replace((environment, container)) != self.known {
            let preferred = self.sheet.size.map_or_else(
                || preferred_size(screen),
                |wanted| size(f32::from(wanted.width).into(), f32::from(wanted.height).into()),
            );
            let Sheet { detents, dismissible, .. } = &self.sheet;
            let layout = SheetLayout::new(container, detents, preferred, *dismissible, environment.display_scale);
            let look = layout.look(layout.offsets[0].0, true);
            let [left, top, right, bottom] = {
                let drawn = look.drawn();
                [drawn.min_x(), drawn.min_y(), drawn.max_x(), drawn.max_y()].map(|edge| environment.to_pixel(edge))
            };
            self.resting = Rect::from_edges(left, top, right, bottom);
            self.radii = look.radii;
        }
        let still = cx.reduce_motion();
        if self.left.is_none() {
            self.from = (self.zoom.place)(cx).filter(|_| !still).map(|place| {
                let [x, y, width, height] = [place.origin.x, place.origin.y, place.size.width, place.size.height]
                    .map(|side| f32::from(side).into());
                rect(x, y, width, height)
            });
        }
        // The first frame shows it where it comes from, however long it took to make it.
        let time = if is_new { 0.0 } else { time.min(LONGEST) };
        let moves = follow(&mut self.way, spring(self.closing), time, 0.0005) || is_new;
        let is_home = self.closing && self.way.value < HOME;
        self.lend(self.left.is_none() && self.from.is_some() && (moves || !self.closing) && !is_home, cx);
        self.lay_out(&environment, container, still);
        moves
    }

    fn lay_out(&mut self, environment: &Environment, container: Container, still: bool) {
        let (way, resting) = (self.way.value.clamp(0.0, 1.0), self.resting);
        self.root.set_frame(Rect::from_size(container.size));
        let covered = if self.nested { resting } else { Rect::from_size(container.size) };
        self.cover.set_frame(covered);
        self.cover.set_corner_radii(if self.nested { self.radii } else { CornerRadii::default() });
        let inside = Rect::from_size(covered.size);
        self.blur.set_frame(inside);
        let hide_blur = way < 0.01;
        self.blur.set_hidden(hide_blur);
        if !hide_blur {
            let radius = BLUR * way;
            let blur_key = (radius, environment.display_scale);
            if self.last_blur != Some(blur_key) {
                self.last_blur = Some(blur_key);
                self.blur.set_filters(vec![Filter::Blur { radius }]);
                // Far enough blurred, a quarter of the pixels look the same and take an eighth of the time.
                self.blur.set_scale(if radius * environment.display_scale > 5.0 { 0.25 } else { 0.5 });
            }
        }
        self.dim.set_frame(inside);
        let dim = dimming(environment.appearance);
        self.dim.set_background(dim.with_alpha(dim.alpha * way as f32));

        // Once it is let go it only fades. The page that leaves has a picture of it, which would be seen beside it.
        let rest = self.left.map_or(1.0, |left| (way / left).min(1.0));
        let way = self.left.unwrap_or(way);
        let (drawn, radii, seen) = match self.from {
            Some(from) => {
                let mix = |pick: fn(&Rect) -> f64| lerp(pick(&from), pick(&resting), way);
                let drawn = rect(
                    mix(|frame| frame.origin.x),
                    mix(|frame| frame.origin.y),
                    mix(|frame| frame.size.width),
                    mix(|frame| frame.size.height),
                );
                let corner = |radius: f64| lerp(self.zoom.corner_radius, radius, way);
                let CornerRadii { top_left, top_right, bottom_left, bottom_right } = self.radii;
                let radii = CornerRadii {
                    top_left: corner(top_left),
                    top_right: corner(top_right),
                    bottom_left: corner(bottom_left),
                    bottom_right: corner(bottom_right),
                };
                (drawn, radii, 1.0)
            }
            None => {
                let part = if still { 1.0 } else { lerp(SMALL, 1.0, way) };
                let center = resting.center();
                let (width, height) = (resting.size.width * part, resting.size.height * part);
                let drawn = rect(center.x - width / 2.0, center.y - height / 2.0, width, height);
                (drawn, self.radii, ramp(way, 0.0, 0.7))
            }
        };
        // What it came out of is seen in its place again.
        let is_back = self.from.is_some() && self.left.is_none() && self.closing && !self.lent;
        let seen = if is_back { 0.0 } else { seen * ramp(rest, 0.0, 0.7) };
        self.clip.set_frame(drawn);
        self.clip.set_corner_radii(radii);
        self.clip.set_opacity(seen);
        let ground = DynamicColor::ELEVATED_SYSTEM_BACKGROUND.resolve(environment.appearance);
        self.clip.set_background(ground);
        self.body.ground = ground;

        // Both are as wide as the sheet is now, and what they have in common lies on top of each other.
        let part = drawn.size.width / resting.size.width.max(1.0);
        self.body.place_scaled(resting, part);
        let picture = &self.zoom.picture;
        let own = picture.bounds().size;
        let has_source = self.from.is_some() && own.width > 0.0;
        self.body.layer().set_opacity(if has_source { ramp(way, 0.0, 0.5) } else { 1.0 });
        let is_seen = has_source && way < 0.999;
        self.zoom.seen.set(is_seen);
        self.source.set_hidden(!is_seen);
        if is_seen {
            let part = drawn.size.width / own.width;
            picture.set_frame(Rect::from_size(own));
            self.source.set_bounds(Rect::from_size(own));
            self.source.set_anchor_point(point(0.0, 0.0));
            self.source.set_position(point(0.0, 0.0));
            self.source.set_transform(Affine::scale(part, part));
            let covered = self.zoom.covered.get().max(ramp(way, 0.9, 0.999));
            let shown = 1.0 - ramp(way, 0.35, 0.9) * covered;
            self.zoom.tell([way, shown, self.zoom.heard.get()[2]]);
            if self.zoom.follow.is_none() {
                self.source.set_opacity(shown);
            }
        }
    }
}
