//! The light of a search that understands what is described: it glides along the field while something is
//! looked for, goes around it once when that is found, and stays above the page as a faint glow.

use crate::design::appearance;
use gpui::{Bounds, IntoElement, Pixels, Styled, canvas};
use std::cell::RefCell;
use std::f64::consts::TAU;
use std::rc::Rc;
use std::time::Instant;
use uiui::animation::{ease, ease_in_out};
use uiui::color::Color;
use uiui::geometry::{Affine, Rect, Size, point, rect, size};
use uiui::glass::Appearance;
use uiui::layer::{Contents, ImageData, Layer};

const COOL: u32 = 0x4f7bff;
const MIDDLE: u32 = 0x6e6bff;
const WARM: u32 = 0xa47bff;

/// How long the light takes from one end of the field to the other.
const GLIDE: f64 = 1.25;
/// How long it goes on at least. Most is found sooner than anybody could see it.
const LEAST: f64 = 0.9;
/// How long the ring takes around the field, and how thick it is.
const RING: f64 = 0.96;
const THICK: f64 = 1.75;
/// How far the glow reaches down the page.
const AURORA: f64 = 300.0;

/// A value on its way to another one.
#[derive(Clone, Copy, Default)]
struct Fade {
    from: f64,
    to: f64,
    since: Option<Instant>,
    time: f64,
}

impl Fade {
    fn aim(&mut self, to: f64, time: f64, now: Instant) {
        if self.to != to {
            *self = Self { from: self.at(now), to, since: Some(now), time };
        }
    }

    fn at(&self, now: Instant) -> f64 {
        let part = self.since.map_or(1.0, |since| now.saturating_duration_since(since).as_secs_f64() / self.time);
        self.from + (self.to - self.from) * ease(part.clamp(0.0, 1.0))
    }

    fn moves(&self, now: Instant) -> bool {
        self.since.is_some_and(|since| now.saturating_duration_since(since).as_secs_f64() < self.time)
    }
}

#[derive(Default)]
pub struct Glow {
    /// Since when something is looked for.
    looking: Option<Instant>,
    /// When it was found.
    found: Option<Instant>,
    beam: Fade,
    aurora: Fade,
}

impl Glow {
    /// `described` is whether the words say what a title is like, `busy` whether somebody types or waits.
    pub fn follow(&mut self, described: bool, busy: bool, now: Instant) {
        let lasts = self.looking.map(|since| now.saturating_duration_since(since).as_secs_f64());
        if !described {
            // Also when the words change into a name on their way.
            if !busy || self.looking.is_none() {
                (self.looking, self.found) = (None, None);
                self.beam.aim(0.0, 0.36, now);
                self.aurora.aim(0.0, 0.92, now);
            }
        } else if busy {
            self.looking.get_or_insert(now);
            self.found = None;
            self.beam.aim(1.0, 0.15, now);
            self.aurora.aim(0.96, 0.34, now);
        } else if lasts.is_some_and(|lasts| lasts >= LEAST) {
            (self.looking, self.found) = (None, Some(now));
            self.beam.aim(0.0, 0.36, now);
            self.aurora.aim(0.44, 0.92, now);
        }
    }

    pub fn forget(&mut self) {
        *self = Self::default();
    }

    /// Whether the next frame is another one.
    pub fn moves(&self, now: Instant) -> bool {
        let rings = self.found.is_some_and(|found| now.saturating_duration_since(found).as_secs_f64() < RING);
        self.looking.is_some() || rings || self.beam.moves(now) || self.aurora.moves(now)
    }

    /// The light within the field, below its words. `still` leaves it in the middle.
    pub fn beam(&self, still: bool, now: Instant) -> Option<impl IntoElement + use<>> {
        let seen = self.beam.at(now);
        let time = self.looking.map_or(0.0, |since| now.saturating_duration_since(since).as_secs_f64());
        let way = if still { 0.5 } else { there_and_back(time / GLIDE) };
        (seen > 0.0).then(|| light(move |extent, appearance, _| beam(extent, way, seen, appearance)))
    }

    /// The light that goes around the field, above everything on it.
    pub fn ring(&self, still: bool, now: Instant) -> Option<impl IntoElement + use<>> {
        let part = now.saturating_duration_since(self.found?).as_secs_f64() / RING;
        (part < 1.0 && !still).then(|| light(move |extent, _, scale| ring(extent, part, scale)))
    }

    /// The glow over the upper end of the page.
    pub fn aurora(&self, still: bool, now: Instant, epoch: Instant) -> Option<impl IntoElement + use<>> {
        let seen = self.aurora.at(now);
        let time = if still { 0.0 } else { now.saturating_duration_since(epoch).as_secs_f64() };
        (seen > 0.0).then(|| light(move |extent, appearance, _| aurora(extent, time, seen, appearance)))
    }
}

/// 0 and 1 in turn, for every whole number.
fn there_and_back(time: f64) -> f64 {
    let part = time.rem_euclid(2.0);
    ease_in_out(if part > 1.0 { 2.0 - part } else { part })
}

/// Something drawn over all of its `relative` parent.
fn light(draw: impl Fn(Size, Appearance, f64) -> Layer + 'static) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |bounds: Bounds<Pixels>, (), window, cx| {
            let extent = size(f32::from(bounds.size.width).into(), f32::from(bounds.size.height).into());
            let layer = draw(extent, appearance(window, cx), window.scale_factor().into());
            uiui::paint(&layer, bounds.origin, window.content_mask().bounds, window);
        },
    )
    .absolute()
    .inset_0()
}

fn image(data: Rc<ImageData>, frame: Rect) -> Layer {
    let layer = Layer::new();
    layer.set_frame(frame);
    layer.set_contents(Contents::Image { data, tint: None });
    layer
}

fn beam(extent: Size, way: f64, seen: f64, appearance: Appearance) -> Layer {
    let is_dark = appearance == Appearance::Dark;
    let root = Layer::new();
    root.set_frame(Rect::from_size(extent));
    root.set_corner_radius(extent.height / 2.0);
    root.set_masks_to_bounds(true);
    root.set_mask(Some(image(kept(Kind::Ends), Rect::from_size(extent))));
    root.set_opacity(seen);
    let width = 0.68 * extent.width;
    let left = -0.3 * extent.width + 1.35 * width * way;
    // The picture has room for the blur around it.
    let glow = image(kept(Kind::Beam), rect(left, extent.height + 10.0 - 28.0, width, 28.0).outset(BLUR));
    glow.set_opacity(if is_dark { 0.86 } else { 0.44 });
    root.add_sublayer(&glow);
    let line = image(kept(Kind::Line), rect(left, extent.height - 2.0, width, 2.0));
    line.set_opacity(if is_dark { 0.98 } else { 0.82 });
    root.add_sublayer(&line);
    root
}

fn ring(extent: Size, part: f64, scale: f64) -> Layer {
    let whole = Rect::from_size(extent);
    let root = Layer::new();
    root.set_frame(whole);
    root.set_mask(Some(image(outline(extent, scale), whole)));
    let side = extent.width.hypot(extent.height);
    let turned = image(kept(Kind::Turn), rect((extent.width - side) / 2.0, (extent.height - side) / 2.0, side, side));
    let on_way = 1.0 - (1.0 - part).powi(4);
    turned.set_transform(Affine::rotation((180.0 + 405.0 * on_way) / 360.0 * TAU));
    root.add_sublayer(&turned);
    root.set_opacity(match part {
        ..0.14 => part / 0.14,
        ..0.7 => 1.0 - 0.04 * (part - 0.14) / 0.56,
        _ => 0.96 * (1.0 - part) / 0.3,
    });
    root
}

fn aurora(extent: Size, time: f64, seen: f64, appearance: Appearance) -> Layer {
    let root = Layer::new();
    let whole = rect(0.0, 0.0, extent.width, AURORA);
    root.set_frame(whole);
    root.set_masks_to_bounds(true);
    root.set_mask(Some(image(kept(Kind::Down), whole)));
    root.set_opacity(seen * if appearance == Appearance::Dark { 1.0 } else { 0.6 });
    let (width, height) = (0.72 * extent.width, 1.2 * AURORA);
    let drift = |time: f64, from: f64, to: f64| from + (to - from) * there_and_back(time);
    for (kind, left, aside, lasts, grown) in [
        (Kind::Cool, -0.1 * extent.width, [-0.06, 0.26], 7.2, [1.0, 1.1]),
        (Kind::Warm, extent.width * 1.1 - width, [0.06, -0.26], 8.6, [1.06, 0.96]),
    ] {
        let time = time / lasts;
        let glow = image(kept(kind), rect(left, -0.38 * AURORA, width, height));
        let scale = drift(time, grown[0], grown[1]);
        let moved = Affine::translation(drift(time, aside[0], aside[1]) * width, drift(time, 0.0, 0.05) * height);
        glow.set_transform(moved.after(Affine::scale(scale, scale)));
        root.add_sublayer(&glow);
    }
    root
}

/// What of all this is a picture.
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    /// Full in the middle, and nothing at the left and right end.
    Ends,
    /// Full at the top, and nothing at the bottom.
    Down,
    Beam,
    Line,
    /// Colours around a point.
    Turn,
    Cool,
    Warm,
}

/// How far the beam is blurred beyond its own edge.
const BLUR: f64 = 26.0;

type Outline = (Size, f64, Rc<ImageData>);

thread_local! {
    static KEPT: RefCell<Vec<(Kind, Rc<ImageData>)>> = const { RefCell::new(Vec::new()) };
    static OUTLINE: RefCell<Option<Outline>> = const { RefCell::new(None) };
}

fn kept(kind: Kind) -> Rc<ImageData> {
    KEPT.with_borrow_mut(|kept| {
        if let Some((_, data)) = kept.iter().find(|(known, _)| *known == kind) {
            return data.clone();
        }
        let data = Rc::new(make(kind));
        kept.push((kind, data.clone()));
        data
    })
}

/// Red, green, blue and how much there is of it.
type Ink = [f64; 4];

fn ink(color: u32, alpha: f64) -> Ink {
    let color = Color::hex(color);
    [color.red.into(), color.green.into(), color.blue.into(), alpha]
}

/// What is at `at` between colours at some places, as browsers mix them.
fn mixed(stops: &[(f64, Ink)], at: f64) -> Ink {
    let next = stops.iter().position(|(place, _)| *place > at);
    let Some(next) = next else { return stops[stops.len() - 1].1 };
    if next == 0 {
        return stops[0].1;
    }
    let ((before, from), (after, to)) = (stops[next - 1], stops[next]);
    let part = (at - before) / (after - before);
    let alpha = from[3] + (to[3] - from[3]) * part;
    let own = |index: usize| {
        let sum = from[index] * from[3] * (1.0 - part) + to[index] * to[3] * part;
        if alpha > 0.0 { sum / alpha } else { 0.0 }
    };
    [own(0), own(1), own(2), alpha]
}

fn picture(width: u32, height: u32, at: impl Fn(f64, f64) -> Ink) -> ImageData {
    let mut pixels = Vec::with_capacity((4 * width * height) as usize);
    for y in 0..height {
        for x in 0..width {
            let [red, green, blue, alpha] =
                at((f64::from(x) + 0.5) / f64::from(width), (f64::from(y) + 0.5) / f64::from(height));
            pixels.extend(
                [blue * alpha, green * alpha, red * alpha, alpha]
                    .map(|part| (part.clamp(0.0, 1.0) * 255.0).round() as u8),
            );
        }
    }
    ImageData { width, height, pixels }
}

fn make(kind: Kind) -> ImageData {
    let white = |alpha| ink(0xff_ff_ff, alpha);
    let clear = |color| ink(color, 0.0);
    match kind {
        Kind::Ends => {
            let stops = [(0.02, white(0.0)), (0.12, white(1.0)), (0.88, white(1.0)), (0.98, white(0.0))];
            picture(256, 1, |x, _| mixed(&stops, x))
        }
        Kind::Down => {
            let stops = [(0.0, white(1.0)), (0.44, white(0.62)), (1.0, white(0.0))];
            picture(1, 256, |_, y| mixed(&stops, y))
        }
        Kind::Line => {
            let stops = [
                (0.0, clear(COOL)),
                (0.16, ink(COOL, 0.5)),
                (0.34, ink(COOL, 1.0)),
                (0.52, ink(MIDDLE, 1.0)),
                (0.7, ink(WARM, 1.0)),
                (0.86, ink(WARM, 0.5)),
                (1.0, clear(WARM)),
            ];
            picture(256, 1, |x, _| mixed(&stops, x))
        }
        Kind::Turn => {
            let stops = [
                (130.0, clear(COOL)),
                (180.0, ink(COOL, 0.35)),
                (225.0, ink(COOL, 1.0)),
                (275.0, ink(MIDDLE, 1.0)),
                (315.0, ink(WARM, 1.0)),
                (340.0, ink(WARM, 0.45)),
                (360.0, clear(WARM)),
            ];
            // From the top on, as the hands of a clock go.
            picture(384, 384, |x, y| mixed(&stops, (x - 0.5).atan2(0.5 - y).rem_euclid(TAU) / TAU * 360.0))
        }
        Kind::Cool | Kind::Warm => {
            let [inner, outer] = if kind == Kind::Cool {
                [ink(COOL, 0.24), ink(MIDDLE, 0.15)]
            } else {
                [ink(WARM, 0.22), ink(MIDDLE, 0.14)]
            };
            let stops = [(0.0, inner), (0.42, outer), (0.74, clear(MIDDLE))];
            picture(192, 96, |x, y| {
                // The farthest corner is where a radial gradient ends.
                let far = ((x - 0.5) / 0.5).hypot((y - 0.45) / 0.55) / 2f64.sqrt();
                let inside = (2.0 * (x - 0.5)).hypot(2.0 * (y - 0.5));
                let [red, green, blue, alpha] = mixed(&stops, far);
                [red, green, blue, alpha * ((1.0 - inside) * 12.0).clamp(0.0, 1.0)]
            })
        }
        Kind::Beam => blurred_beam(),
    }
}

/// The ellipse of the beam after a blur of 11 points, as wide as it is in a field of 300.
fn blurred_beam() -> ImageData {
    let (wide, high) = (204.0, 28.0);
    let stops = [(0.0, ink(WARM, 1.0)), (0.38, ink(MIDDLE, 1.0)), (0.72, ink(COOL, 1.0)), (1.0, ink(COOL, 0.0))];
    // Each pixel is two points.
    let [columns, rows] = [wide, high].map(|side: f64| ((side + 2.0 * BLUR) / 2.0) as usize);
    let mut plane = vec![[0.0; 4]; columns * rows];
    for (index, own) in plane.iter_mut().enumerate() {
        let x = ((index % columns) as f64 * 2.0 + 1.0 - BLUR) / wide;
        let y = ((index / columns) as f64 * 2.0 + 1.0 - BLUR) / high;
        if (2.0 * (x - 0.5)).hypot(2.0 * (y - 0.5)) <= 1.0 {
            let [red, green, blue, alpha] = mixed(&stops, ((x - 0.5) / 0.5).hypot((y - 0.88) / 0.88) / 2f64.sqrt());
            *own = [red * alpha, green * alpha, blue * alpha, alpha];
        }
    }
    let weights: Vec<f64> = (-16i32..=16).map(|at| (-0.5 * (f64::from(at) * 2.0 / 11.0).powi(2)).exp()).collect();
    let whole: f64 = weights.iter().sum();
    let mut other = vec![[0.0; 4]; columns * rows];
    for [length, across, step, over] in [[columns, rows, 1, columns], [rows, columns, columns, 1]] {
        let before = &plane;
        for line in 0..across {
            for at in 0..length {
                let mut sum = [0.0; 4];
                for (weight, from) in weights.iter().zip(at as i32 - 16..) {
                    if (0..length as i32).contains(&from) {
                        let pixel = before[line * over + from as usize * step];
                        sum.iter_mut().zip(pixel).for_each(|(sum, part)| *sum += weight / whole * part);
                    }
                }
                other[line * over + at * step] = sum;
            }
        }
        std::mem::swap(&mut plane, &mut other);
    }
    let byte = |part: f64| (part.clamp(0.0, 1.0) * 255.0).round() as u8;
    let pixels =
        plane.iter().flat_map(|[red, green, blue, alpha]| [blue, green, red, alpha].map(|part| byte(*part))).collect();
    ImageData { width: columns as u32, height: rows as u32, pixels }
}

/// A line along the inside of a capsule.
fn outline(extent: Size, scale: f64) -> Rc<ImageData> {
    OUTLINE.with_borrow_mut(|kept| {
        if let Some((known, at, data)) = kept.as_ref()
            && (*known, *at) == (extent, scale)
        {
            return data.clone();
        }
        let [width, height] = [extent.width, extent.height].map(|side| (side * scale).round().max(1.0));
        let radius = height / 2.0;
        let data = Rc::new(picture(width as u32, height as u32, |x, y| {
            let at = point(x * width, y * height);
            let middle = at.x.clamp(radius, (width - radius).max(radius));
            let inside = radius - (at.x - middle).hypot(at.y - radius);
            let covered = |from: f64| (from + 0.5).clamp(0.0, 1.0);
            ink(0xff_ff_ff, covered(inside) * covered(THICK * scale - inside))
        }));
        *kept = Some((extent, scale, data.clone()));
        data
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn it_glides_until_something_is_found_and_goes_around_once() {
        let start = Instant::now();
        let at = |seconds: f64| start + Duration::from_secs_f64(seconds);
        let mut glow = Glow::default();
        glow.follow(false, true, start);
        assert!(!glow.moves(start), "a name is no description");
        glow.follow(true, true, start);
        assert!(glow.beam(false, at(0.3)).is_some() && glow.ring(false, at(0.3)).is_none());
        // Found at once, and still seen for a moment.
        glow.follow(true, false, at(0.2));
        assert!(glow.looking.is_some());
        glow.follow(true, false, at(1.0));
        assert!(glow.ring(false, at(1.1)).is_some() && glow.beam(false, at(2.0)).is_none());
        glow.follow(true, false, at(5.0));
        assert!(!glow.moves(at(5.0)) && glow.aurora(false, at(5.0), start).is_some());
        glow.follow(false, false, at(5.0));
        assert!(!glow.moves(at(6.0)) && glow.aurora(false, at(6.0), start).is_none());
    }

    #[test]
    fn colours_are_mixed_without_getting_dark() {
        let stops = [(0.0, ink(0xff_ff_ff, 0.0)), (1.0, ink(0xff_ff_ff, 1.0))];
        assert_eq!(mixed(&stops, 0.5), [1.0, 1.0, 1.0, 0.5]);
        assert!(
            [(0.0, 0.0), (1.0, 1.0), (2.0, 0.0)].iter().all(|(at, there)| (there_and_back(*at) - there).abs() < 1e-6)
        );
    }
}
