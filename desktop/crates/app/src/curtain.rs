//! What is seen between a card and its film. The picture of the card grows until it fills the window, its logo
//! goes to the middle and fills with light as the film gets nearer. In the end all of it goes back into the card.

use crate::card::Origin;
use crate::design::{CARD_RADIUS, DISPLAY, paragraph, rounded, text_at};
use gpui::{App, Bounds, Pixels, SharedString, Window};
use std::cell::RefCell;
use std::rc::Rc;
use uiui::animation::{Animated, Spring, ease};
use uiui::color::Color;
use uiui::flow::travels;
use uiui::geometry::{Affine, Point, Rect, Size, point, rect, size};
use uiui::layer::{Contents, ImageData, Layer};
use uiui::text::Paragraph;

/// How dark the picture gets behind the logo.
const DARK: f64 = 0.58;
/// How much is seen of the part of the logo that has no light yet.
const DIM: f64 = 0.26;
/// How soft the end of the light is, in points.
const SOFT: f64 = 36.0;
/// How much smaller it is at first when nothing on the page stands for it.
const SMALLER: f64 = 0.06;
/// The logo in the middle, as parts of the window and in points at most.
const MARK: [[f64; 2]; 2] = [[0.4, 0.22], [560.0, 220.0]];
/// A step creeps on for this long, in seconds, and then waits for the next one.
const CREEPS: f64 = 9.0;
/// So many frames a page has to show the card again.
const WAITS: u8 = 5;

/// How near the film is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Near {
    /// Somebody still looks for it.
    Sought,
    /// It is known where it is.
    Found,
    /// The first parts of it come in.
    Coming,
    /// The player has it.
    Starting,
    Here,
    /// It does not come.
    Lost,
}

impl Near {
    /// How much light the logo has when this begins, and how much it gets at most until it ends.
    fn light(self) -> [f64; 2] {
        match self {
            Self::Sought => [0.04, 0.18],
            Self::Found => [0.2, 0.34],
            Self::Coming => [0.46, 0.66],
            Self::Starting => [0.42, 0.92],
            Self::Here => [1.0, 1.0],
            Self::Lost => [0.0, 0.0],
        }
    }
}

/// How much of the logo is lit. It only gets less when a film is lost or another one is sought, and never stands
/// quite still while something goes on.
pub struct Light {
    near: Near,
    since: f64,
    value: Animated,
}

impl Default for Light {
    fn default() -> Self {
        Self { near: Near::Found, since: 0.0, value: Animated::default() }
    }
}

impl Light {
    pub fn go(&mut self, near: Near) {
        if self.near != near {
            (self.near, self.since) = (near, 0.0);
        }
    }

    /// For something else that is to be played. The light goes back to where that begins.
    pub fn restart(&mut self, near: Near) {
        (self.near, self.since, self.value.target) = (near, 0.0, 0.0);
    }

    pub fn seen(&self) -> f64 {
        self.value.value.clamp(0.0, 1.0)
    }

    pub fn is_whole(&self) -> bool {
        self.seen() > 0.985
    }

    /// Returns whether it moves.
    pub fn advance(&mut self, time: f64, is_still: bool) -> bool {
        self.since += time;
        let [from, to] = self.near.light();
        let goal = from + (to - from) * (1.0 - (-self.since.min(CREEPS) / 2.2).exp());
        self.value.target = if self.near == Near::Lost { 0.0 } else { goal.max(self.value.target) };
        if is_still {
            self.value.set(self.value.target);
        }
        self.value.advance(Spring::from_response(if self.near == Near::Here { 0.16 } else { 0.5 }, 1.0), time);
        let moves = self.value.settle(0.0005, 0.001);
        moves || from < to && self.since < CREEPS
    }
}

type ShapedName = (SharedString, u64, u32, Rc<Paragraph>);

/// How far the picture is between its card and the window.
pub struct Curtain {
    origin: Option<Origin>,
    /// 0 is the card and 1 the window.
    pub way: Animated,
    /// How often it was drawn since it was told to go back, for a card that is not on the page again yet.
    waits: Option<u8>,
    /// Memoized shaped fallback title shared by `middle` and both `lit` passes.
    shaped: RefCell<Option<ShapedName>>,
}

/// What is on it.
pub struct Scene {
    pub blurred: Option<Rc<ImageData>>,
    pub logo: Option<Rc<ImageData>>,
    /// Written if there is no logo.
    pub name: Option<SharedString>,
    pub light: f64,
    /// How much of all of it is seen.
    pub seen: f64,
}

/// The blurred picture over a whole window, dark enough for white on it.
fn backdrop(blurred: Option<&Rc<ImageData>>, whole: Rect) -> Layer {
    let all = Layer::new();
    all.set_frame(whole);
    all.set_background(Color::BLACK);
    if let Some(blurred) = blurred {
        all.add_sublayer(&image(blurred, covering(blurred, whole), 1.0));
    }
    all.add_sublayer(&black(whole, DARK));
    all
}

/// The same without a logo, over a film that is seen somewhere else.
pub fn paint_backdrop(blurred: &Rc<ImageData>, seen: f64, bounds: Bounds<Pixels>, window: &mut Window) {
    let [width, height] = [bounds.size.width, bounds.size.height].map(|side| f64::from(f32::from(side)));
    let all = backdrop(Some(blurred), rect(0.0, 0.0, width, height));
    all.set_opacity(seen);
    uiui::paint(&all, bounds.origin, window.content_mask().bounds, window);
}

/// Where the logo or the name is in the middle of a window.
pub fn middle(extent: Size, logo: Option<&ImageData>, name: Option<&SharedString>, window: &Window) -> Rect {
    let own = match (logo, name) {
        (Some(logo), _) => {
            let ([wide, high], room) = ([logo.width, logo.height].map(f64::from), room(extent));
            let part = (room[0] / wide).min(room[1] / high);
            size(wide * part, high * part)
        }
        (None, Some(name)) => {
            let text = paragraph(name, DISPLAY, extent.width * 0.7, 2, window);
            size(text.width(), text.line_count() as f64 * DISPLAY.line_height)
        }
        (None, None) => size(0.0, 0.0),
    };
    rect((extent.width - own.width) / 2.0, extent.height * 0.47 - own.height / 2.0, own.width, own.height)
}

/// The room a logo has in the middle of a window.
pub fn room(extent: Size) -> [f64; 2] {
    [(extent.width * MARK[0][0]).min(MARK[1][0]), (extent.height * MARK[0][1]).min(MARK[1][1])]
}

fn mix(from: f64, to: f64, way: f64) -> f64 {
    from + (to - from) * way
}

fn between(from: Rect, to: Rect, way: f64) -> Rect {
    let [x, y] = [mix(from.min_x(), to.min_x(), way), mix(from.min_y(), to.min_y(), way)];
    rect(x, y, mix(from.size.width, to.size.width, way), mix(from.size.height, to.size.height, way))
}

/// How much of something is seen that comes between two points of the way.
fn ramp(way: f64, from: f64, to: f64) -> f64 {
    ease(((way - from) / (to - from)).clamp(0.0, 1.0))
}

/// A frame of the shape of a picture that covers all of `whole`.
fn covering(data: &ImageData, whole: Rect) -> Rect {
    let (wide, high) = (f64::from(data.width), f64::from(data.height));
    let part = (whole.size.width / wide).max(whole.size.height / high);
    let (wide, high) = (wide * part, high * part);
    rect(whole.center().x - wide / 2.0, whole.center().y - high / 2.0, wide, high)
}

fn image(data: &Rc<ImageData>, frame: Rect, opacity: f64) -> Layer {
    let layer = Layer::new();
    layer.set_frame(frame);
    layer.set_contents(Contents::Image { data: data.clone(), tint: None });
    layer.set_opacity(opacity);
    layer
}

fn black(frame: Rect, opacity: f64) -> Layer {
    let layer = Layer::new();
    layer.set_frame(frame);
    layer.set_background(Color::BLACK);
    layer.set_opacity(opacity);
    layer
}

impl Curtain {
    /// It comes out of `origin`, or out of nothing. `is_there` if it does not have to come any more.
    pub fn new(origin: Option<Origin>, is_there: bool, cx: &mut App) -> Self {
        let way = Animated { value: f64::from(u8::from(is_there)), target: 1.0, ..Animated::default() };
        let origin = origin.filter(|_| !cx.reduce_motion());
        if let Some(origin) = &origin {
            origin.lend(true, cx);
        }
        Self { origin, way, waits: None, shaped: RefCell::new(None) }
    }

    fn shaped_name(&self, name: &SharedString, width: f64, window: &Window) -> Rc<Paragraph> {
        let (width_bits, scale_bits) = (width.to_bits(), crate::design::lettering(window));
        let mut cache = self.shaped.borrow_mut();
        if let Some((text, w, s, shaped)) = cache.as_ref()
            && text == name
            && *w == width_bits
            && *s == scale_bits
        {
            return shaped.clone();
        }
        let shaped = Rc::new(paragraph(name, DISPLAY, width, 2, window));
        *cache = Some((name.clone(), width_bits, scale_bits, shaped.clone()));
        shaped
    }

    /// Goes back, to where the card is by then.
    pub fn leave(&mut self) {
        self.way.target = 0.0;
        self.waits = Some(0);
    }

    /// Goes on by `time`. Returns whether it is still on its way.
    pub fn advance(&mut self, time: f64, is_still: bool, window: &Window, cx: &mut App) -> bool {
        if let (Some(drawn), Some(origin)) = (self.waits, &mut self.origin) {
            // The page is drawn again, and with it the card. It may be another one, at another place.
            if origin.place(cx).is_none() && !origin.find(window, cx) {
                // Times say nothing here. The first frame of a page takes as long as it takes.
                if drawn < WAITS {
                    self.waits = Some(drawn + 1);
                    return true;
                }
                self.origin = None;
            } else {
                origin.lend(true, cx);
            }
        }
        self.waits = None;
        let spring = if is_still || self.origin.is_none() { Spring::from_response(0.26, 1.0) } else { travels() };
        self.way.advance(spring, time);
        self.way.settle(0.0008, 0.02)
    }

    /// The card is itself again.
    pub fn end(&mut self, cx: &mut App) {
        if let Some(origin) = self.origin.take() {
            origin.lend(false, cx);
        }
    }

    /// How much of the corner with the buttons of the window is behind it.
    pub fn covers_corner(&self) -> f32 {
        let [from, to] = if self.origin.is_some() { [0.86, 0.97] } else { [0.2, 0.7] };
        ramp(self.way.value, from, to) as f32
    }

    pub fn paint(&self, scene: &Scene, bounds: Bounds<Pixels>, window: &mut Window, cx: &App) {
        let extent = bounds.size.map(|side| f64::from(f32::from(side)));
        let whole = rect(0.0, 0.0, extent.width, extent.height);
        let way = self.way.value.min(1.0);
        let place = self
            .origin
            .as_ref()
            .filter(|_| way < 1.0 && !cx.reduce_motion())
            .and_then(|origin| Some((origin, origin.place(cx)?)));
        let root = Layer::new();
        root.set_frame(whole);
        root.set_opacity(scene.seen);
        let shaped = match (&scene.logo, &scene.name) {
            (None, Some(name)) => Some(self.shaped_name(name, extent.width * 0.7, window)),
            _ => None,
        };
        let middle = {
            let extent = size(extent.width, extent.height);
            let own = match (&scene.logo, &shaped) {
                (Some(logo), _) => {
                    let ([wide, high], room) = ([logo.width, logo.height].map(f64::from), room(extent));
                    let part = (room[0] / wide).min(room[1] / high);
                    size(wide * part, high * part)
                }
                (None, Some(text)) => size(text.width(), text.line_count() as f64 * DISPLAY.line_height),
                (None, None) => size(0.0, 0.0),
            };
            rect((extent.width - own.width) / 2.0, extent.height * 0.47 - own.height / 2.0, own.width, own.height)
        };
        let shown = way.max(0.0);
        let mut mark = (middle, 1.0);
        match &place {
            Some((origin, from)) => {
                let from = own(*from);
                root.add_sublayer(&black(whole, 0.6 * ramp(shown, 0.0, 1.0)));
                let now = between(from, whole, way);
                // The corners go last, where they leave the window.
                let [clip, inside] = rounded(now, CARD_RADIUS * (1.0 - ramp(shown, 0.5, 1.0)));
                inside.set_background(Color::BLACK);
                let within = Rect::from_size(now.size);
                if let Some(art) = &origin.art {
                    inside.add_sublayer(&image(art, covering(art, within), 1.0));
                }
                if let Some(blurred) = &scene.blurred {
                    inside.add_sublayer(&image(blurred, covering(blurred, within), ramp(shown, 0.08, 0.8)));
                }
                inside.add_sublayer(&black(within, DARK * ramp(shown, 0.0, 0.85)));
                let part = now.size.width / origin.extent.width;
                let face = &origin.face;
                face.set_anchor_point(point(0.0, 0.0));
                face.set_position(point(0.0, now.size.height - origin.extent.height * part));
                face.set_transform(Affine::scale(part, part));
                face.set_opacity(1.0 - ramp(shown, 0.0, 0.32));
                inside.add_sublayer(face);
                root.add_sublayer(&clip);
                if let (Some(own), Some(_)) = (origin.mark, &scene.logo) {
                    let part = from.size.width / origin.extent.width;
                    let own = rect(
                        from.min_x() + own.min_x() * part,
                        from.min_y() + own.min_y() * part,
                        own.size.width * part,
                        own.size.height * part,
                    );
                    mark = (between(own, middle, way), 1.0);
                } else {
                    mark.1 = ramp(shown, 0.35, 0.9);
                }
            }
            None => {
                let all = backdrop(scene.blurred.as_ref(), whole);
                let part = if cx.reduce_motion() { 1.0 } else { 1.0 - SMALLER * (1.0 - shown) };
                // It fades as one, and what is around it as it grows gets as dark.
                root.add_sublayer(&black(whole, shown));
                all.set_transform(Affine::scale(part, part));
                all.set_opacity(shown);
                root.add_sublayer(&all);
                mark = (scaled(middle, whole.center(), part), shown);
            }
        }
        let dim = mix(1.0, DIM, ramp(shown, 0.3, 1.0));
        root.add_sublayer(&lit(scene, shaped.as_deref(), mark.0, middle, dim, mark.1, window));
        uiui::paint(&root, bounds.origin, window.content_mask().bounds, window);
    }
}

fn own(bounds: Bounds<Pixels>) -> Rect {
    let [x, y, width, height] = [bounds.origin.x, bounds.origin.y, bounds.size.width, bounds.size.height]
        .map(|side| f64::from(f32::from(side)));
    rect(x, y, width, height)
}

fn scaled(frame: Rect, around: Point, part: f64) -> Rect {
    let at = |own: f64, middle: f64| middle + (own - middle) * part;
    rect(at(frame.min_x(), around.x), at(frame.min_y(), around.y), frame.size.width * part, frame.size.height * part)
}

/// The logo or the name at `frame`, with light in it from the left. `rest` is where it is made for.
fn lit(
    scene: &Scene,
    shaped: Option<&Paragraph>,
    frame: Rect,
    rest: Rect,
    dim: f64,
    seen: f64,
    window: &Window,
) -> Layer {
    let all = Layer::new();
    all.set_frame(frame);
    all.set_opacity(seen);
    let within = Rect::from_size(frame.size);
    let draw = || {
        let layer = Layer::new();
        layer.set_frame(within);
        if let Some(logo) = &scene.logo {
            layer.set_contents(Contents::Image { data: logo.clone(), tint: None });
        } else if let Some(text) = shaped {
            let words = text_at(text, 0.0, 0.0, Color::WHITE, window);
            let part = frame.size.width / rest.size.width.max(1.0);
            let own = Layer::new();
            own.set_bounds(Rect::from_size(rest.size));
            own.set_anchor_point(point(0.0, 0.0));
            own.set_position(point(0.0, 0.0));
            own.set_transform(Affine::scale(part, part));
            own.add_sublayer(&words);
            layer.add_sublayer(&own);
        }
        layer
    };
    let below = draw();
    below.set_opacity(dim);
    all.add_sublayer(&below);
    if scene.light > 0.0 && dim < 1.0 {
        let bright = draw();
        if scene.light < 1.0 {
            let (wide, soft) = (frame.size.width.max(1.0), SOFT.min(frame.size.width * 0.2));
            // Its soft end is within the light, so that none of it is left out at the end.
            let end = scene.light * (wide + soft);
            let mask = Layer::new();
            mask.set_frame(within);
            mask.set_contents(Contents::Gradient {
                colors: [Color::BLACK, Color::BLACK.with_alpha(0.0)],
                start: point((end - soft) / wide, 0.5),
                end: point(end / wide, 0.5),
            });
            bright.set_mask(Some(mask));
        }
        all.add_sublayer(&bright);
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_light_gets_more_with_each_step_and_never_less() {
        let mut light = Light::default();
        let mut last = 0.0;
        for near in [Near::Found, Near::Coming, Near::Starting, Near::Found, Near::Here] {
            light.go(near);
            for _ in 0..240 {
                light.advance(1.0 / 240.0, false);
                assert!(light.seen() >= last - 1e-6, "{near:?}");
                last = light.seen();
            }
            if near == Near::Coming {
                assert!((0.46..0.66).contains(&last), "{last}");
            }
        }
        assert!(light.is_whole());
        let go = |near, light: &mut Light| {
            let before = light.seen();
            if near == Near::Sought {
                light.restart(near)
            } else {
                light.go(near)
            }
            light.advance(1.0 / 240.0, false);
            assert!(before - light.seen() < 0.05, "it goes out and does not jump");
            (0..480).for_each(|_| _ = light.advance(1.0 / 240.0, false));
            light.seen()
        };
        assert!(go(Near::Sought, &mut light) < 0.18);
        assert!(go(Near::Starting, &mut light) > 0.42);
        assert!(go(Near::Lost, &mut light) < 0.01);
    }

    #[test]
    fn a_step_that_lasts_long_comes_to_rest() {
        let mut light = Light::default();
        light.go(Near::Starting);
        let moved = (0..240 * 60).filter(|_| light.advance(1.0 / 240.0, false)).count();
        assert!(moved < 240 * 15, "nobody draws forever for something that waits");
        assert!(light.seen() < 0.93);
    }

    #[test]
    fn a_picture_covers_the_whole_window() {
        let data = ImageData::new(160, 90, Vec::new());
        for whole in [rect(0.0, 0.0, 1000.0, 1000.0), rect(5.0, 9.0, 2000.0, 500.0)] {
            let frame = covering(&data, whole);
            assert!(frame.min_x() <= whole.min_x() + 1e-9 && frame.max_x() >= whole.max_x() - 1e-9);
            assert!(frame.min_y() <= whole.min_y() + 1e-9 && frame.max_y() >= whole.max_y() - 1e-9);
            assert!((frame.size.width / frame.size.height - 16.0 / 9.0).abs() < 1e-9);
        }
    }
}
