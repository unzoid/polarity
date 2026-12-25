//! How glass gives way under a finger and lights up there, from UiUi's `FlexInteraction` (MIT,
//! Copyright (c) 2026 ktiays).

use crate::animation::{Animated, Motion, MotionTracker, Spring};
use crate::glass::Appearance;
use crate::lens::soft_limit;
use std::rc::Rc;
use uiui_render::color::{Color, ColorMatrix};
use uiui_render::filter::Filter;
use uiui_render::geometry::{Affine, Point, Rect, Size, point, rect};
use uiui_render::layer::{Contents, CornerCurve, ImageData, Layer};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PressKind {
    /// A button or a card. The larger it is, the less it moves.
    Glass,
    Menu,
}

struct Specification {
    lift: f64,
    threshold: f64,
    movement: f64,
    rest: (f64, f64),
    held: (f64, f64),
    whole_glow: f64,
    spot_glow: f64,
    impulse: f64,
}

fn specification(kind: PressKind, size: Size) -> Specification {
    let longer = size.width.max(size.height);
    if kind == PressKind::Menu {
        return Specification {
            lift: 0.0,
            threshold: 6000.0,
            movement: 5.0,
            rest: (0.6, 0.5),
            held: (0.15, 0.5),
            whole_glow: 0.0,
            spot_glow: 0.5,
            impulse: 0.016,
        };
    }
    let small = Specification {
        lift: 16.0,
        threshold: 2000.0,
        movement: 10.0,
        rest: (0.4, 0.375),
        held: (0.262, 0.625),
        whole_glow: 1.0,
        spot_glow: 1.0,
        impulse: 0.0,
    };
    if longer < 120.0 {
        return small;
    }
    let part = |side: f64| ((side - 44.0) / 116.0).clamp(0.0, 1.0);
    let lerp = |from: f64, to: f64, t: f64| from + (to - from) * t;
    let (t, spring) = (part(size.shorter_side()), part(longer));
    Specification {
        lift: lerp(16.0, 4.0, t),
        threshold: lerp(6000.0, 24000.0, t),
        movement: lerp(10.0, 5.0, t),
        rest: (lerp(0.4, 0.36, spring), lerp(0.375, 0.6, spring)),
        held: (lerp(0.262, 0.314, spring), 0.625),
        whole_glow: 1.0 - t,
        spot_glow: lerp(0.3, 0.2, t),
        impulse: 0.0,
    }
}

/// Scale along x and y, then the shift along x and y.
const REST: [f64; 4] = [1.0, 1.0, 0.0, 0.0];
const NORMALIZATION: f64 = 10000.0;
const SAMPLE_INTERVAL: f64 = 0.4 / 240.0;

#[derive(Clone, Copy, Debug)]
struct Contact {
    start: Point,
    at: Point,
    /// Whether a frame saw it. A press that is over before that is shown for one frame.
    seen: bool,
    ended: bool,
}

pub(crate) struct Press {
    kind: PressKind,
    contact: Option<Contact>,
    values: [Animated; 4],
    spring: Spring,
    tracker: MotionTracker,
    motion: Motion,
    sampled: Option<f64>,
    /// Follows a finger that drags a menu, and stretches the menu as it moves.
    pulse: Animated,
    glow: Glow,
}

impl Press {
    pub fn new(kind: PressKind) -> Self {
        Self {
            kind,
            contact: None,
            values: REST.map(Animated::at),
            spring: Spring::from_response(0.4, 0.375),
            tracker: MotionTracker::default(),
            motion: Motion::default(),
            sampled: None,
            pulse: Animated::default(),
            glow: Glow::new(),
        }
    }

    /// Goes above what is on the glass.
    pub fn layer(&self) -> &Layer {
        &self.glow.layer
    }

    /// That of the glass at rest.
    pub fn set_corner_radius(&mut self, radius: f64) {
        self.glow.radius = radius;
    }

    /// Points count from the corner of the glass at rest.
    pub fn begin(&mut self, at: Point, size: Size, appearance: Appearance) {
        self.contact = Some(Contact { start: at, at, seen: false, ended: false });
        self.pulse = Animated::default();
        self.rest_tracker();
        self.glow.show(clip(at, size), size, appearance);
    }

    pub fn move_to(&mut self, at: Point, size: Size) {
        if let Some(contact) = &mut self.contact
            && !contact.ended
        {
            contact.at = at;
            let way = at - contact.start;
            self.glow.dissipated |= way.x.hypot(way.y) > 50.0;
            self.glow.target_place = clip(at, size);
        }
    }

    pub fn end(&mut self) {
        match &mut self.contact {
            Some(contact) if !contact.seen => contact.ended = true,
            _ => self.cancel(),
        }
    }

    pub fn cancel(&mut self) {
        self.contact = None;
        self.rest_tracker();
        self.glow.target = 0.0;
    }

    fn rest_tracker(&mut self) {
        self.tracker.reset();
        self.motion = Motion::default();
        self.sampled = None;
    }

    pub fn scale(&self) -> Point {
        point(self.values[0].value, self.values[1].value)
    }

    fn shift(&self) -> Point {
        let scale = self.scale();
        point(self.values[2].value * scale.x, self.values[3].value * scale.y)
    }

    pub fn transform(&self) -> Affine {
        let (scale, shift) = (self.scale(), self.shift());
        Affine::translation(shift.x, shift.y).after(Affine::scale(scale.x, scale.y))
    }

    fn target(&self, size: Size, anchor_y: f64) -> [f64; 4] {
        let Some(contact) = self.contact.filter(|_| !size.is_empty()) else { return REST };
        let s = specification(self.kind, size);
        let (inside, first) = (clip(contact.at, size), contact.start);
        let (total, inner) = (contact.at - first, inside - first);
        let lift = 1.0 + s.lift / size.width.max(size.height);
        let amount = |total: f64, inner: f64, side: f64| {
            let weight = if self.kind == PressKind::Menu { 40.0 / side } else { 0.25 };
            (total.abs() - inner.abs() + inner.abs() * weight) / s.threshold
        };
        let x = amount(total.x, inner.x, size.width);
        let y = amount(total.y, inner.y, size.height);
        let mut target =
            [lift + x - y, lift + y - x, size.width * x.copysign(total.x), size.height * y.copysign(total.y)];
        if self.kind == PressKind::Menu {
            let direction = 1.0 - 2.0 * anchor_y;
            let pulse = self.pulse.velocity * direction / 8000.0;
            let (wide, high) = (1.0 - pulse * 50.0 / size.width, 1.0 + pulse * 32.0 / size.height);
            target[0] = soft_limit(target[0] * wide, 0.9, 1.1);
            target[1] = soft_limit(target[1] * high, 0.9, 1.1);
            target[3] -= direction * size.height * (1.0 - high) * 0.7;
            return target;
        }
        let limits = |side: f64| ((1.0 - s.movement / side).max(0.9), (1.0 + s.movement / side).min(1.1));
        let ((low_x, high_x), (low_y, high_y)) = (limits(size.width), limits(size.height));
        let along_x = self.motion.acceleration.x / NORMALIZATION;
        let along_y = self.motion.acceleration.y / NORMALIZATION;
        let xx = soft_limit(1.0 + along_x * (high_x - 1.0), low_x, high_x);
        let xy = soft_limit(1.0 + along_x * (low_y - 1.0), low_y, high_y);
        let yy = soft_limit(1.0 + along_y * (high_y - 1.0), low_y, high_y);
        let yx = soft_limit(1.0 + along_y * (low_x - 1.0), low_x, high_x);
        target[0] += xx + yx - 2.0;
        target[1] += xy + yy - 2.0;
        target[2] += (1.0 - xx) * size.width * 0.5 * 1f64.copysign(self.motion.velocity.x);
        target[3] += (1.0 - yy) * size.height * 0.5 * 1f64.copysign(self.motion.velocity.y);
        target
    }

    /// `center` is where the middle of the glass belongs in the window, `anchor_y` 0 for a menu
    /// that hangs down. Returns whether it goes on.
    pub fn advance(&mut self, size: Size, center: Point, anchor_y: f64, time: f64, interval: f64) -> bool {
        if self.contact.is_some() && self.sampled.is_none_or(|sampled| time - sampled >= SAMPLE_INTERVAL) {
            let rest =
                |value: Point| if value.x.abs() < 1e-3 && value.y.abs() < 1e-3 { point(0.0, 0.0) } else { value };
            let motion = self.tracker.sample(center + self.shift(), time);
            self.motion = Motion { velocity: rest(motion.velocity), acceleration: rest(motion.acceleration) };
            self.sampled = Some(time);
        }
        if self.kind == PressKind::Menu {
            self.pulse.target = self.contact.map_or(0.0, |contact| contact.at.y - contact.start.y);
            self.pulse.advance(Spring::from_response(0.574, 0.548), interval);
        }
        let mut goes_on = self.contact.is_some();
        for value in &mut self.values {
            value.advance(self.spring, interval);
            goes_on |= value.settle(0.00001, 0.0001);
        }
        let s = specification(self.kind, size);
        let (response, damping) = if self.contact.is_some() { s.held } else { s.rest };
        self.spring = Spring::from_response(response, damping);
        let targets = self.target(size, anchor_y);
        for (value, target) in self.values.iter_mut().zip(targets) {
            goes_on |= value.target != target;
            value.retarget(target, self.spring, s.impulse);
        }
        goes_on |= self.glow.advance(size, s.whole_glow, s.spot_glow, interval);
        self.glow.outline(size, self.scale());
        if let Some(contact) = &mut self.contact
            && interval > 0.0
        {
            contact.seen = true;
            if contact.ended {
                self.cancel();
            }
        }
        goes_on
    }
}

fn clip(at: Point, size: Size) -> Point {
    point(at.x.clamp(0.0, size.width.max(0.0)), at.y.clamp(0.0, size.height.max(0.0)))
}

/// The light over the whole glass and the spot under the finger.
struct Glow {
    /// Has the outline of the glass as it is drawn.
    layer: Layer,
    /// Is stretched along with what is on the glass.
    lights: Layer,
    whole: Layer,
    radius: f64,
    spot: Option<Spot>,
    fading: Vec<Spot>,
    opacity: Animated,
    target: f64,
    target_place: Point,
    dissipated: bool,
}

struct Spot {
    layer: Layer,
    place: [Animated; 2],
    opacity: Animated,
    scale: Animated,
}

const SPOT_SIDE: usize = 96;
/// The width of the picture of a spot, in diameters.
const SPOT_EXTENT: f64 = 3.0;

thread_local! {
    static SPOT: Rc<ImageData> = Rc::new(spot_image());
}

/// Precomputed radial blur of a unit disk (σ = 0.5), matching the 256×48×48 Riemann integral.
const SPOT_TABLE: [f64; 256] = [
    0.39253934, 0.39249743, 0.39237173, 0.39216232, 0.39186933, 0.39149294, 0.39103339, 0.39049096, 0.38986598,
    0.38915886, 0.38837002, 0.38749996, 0.38654921, 0.38551837, 0.38440806, 0.38321898, 0.38195185, 0.38060745,
    0.37918662, 0.37769021, 0.37611914, 0.37447436, 0.37275688, 0.37096773, 0.36910799, 0.36717879, 0.36518128,
    0.36311665, 0.36098613, 0.35879100, 0.35653254, 0.35421209, 0.35183101, 0.34939069, 0.34689255, 0.34433803,
    0.34172862, 0.33906579, 0.33635109, 0.33358603, 0.33077219, 0.32791115, 0.32500450, 0.32205385, 0.31906083,
    0.31602708, 0.31295425, 0.30984401, 0.30669801, 0.30351795, 0.30030549, 0.29706233, 0.29379015, 0.29049065,
    0.28716552, 0.28381644, 0.28044510, 0.27705318, 0.27364235, 0.27021430, 0.26677067, 0.26331312, 0.25984329,
    0.25636281, 0.25287329, 0.24937634, 0.24587353, 0.24236645, 0.23885663, 0.23534561, 0.23183490, 0.22832600,
    0.22482038, 0.22131947, 0.21782471, 0.21433748, 0.21085917, 0.20739112, 0.20393466, 0.20049106, 0.19706160,
    0.19364751, 0.19025000, 0.18687025, 0.18350938, 0.18016854, 0.17684878, 0.17355117, 0.17027672, 0.16702641,
    0.16380121, 0.16060203, 0.15742975, 0.15428523, 0.15116929, 0.14808271, 0.14502625, 0.14200063, 0.13900652,
    0.13604458, 0.13311543, 0.13021965, 0.12735779, 0.12453037, 0.12173788, 0.11898076, 0.11625943, 0.11357429,
    0.11092569, 0.10831396, 0.10573938, 0.10320222, 0.10070272, 0.09824108, 0.09581747, 0.09343204, 0.09108490,
    0.08877615, 0.08650586, 0.08427405, 0.08208073, 0.07992590, 0.07780952, 0.07573152, 0.07369181, 0.07169029,
    0.06972682, 0.06780126, 0.06591343, 0.06406313, 0.06225016, 0.06047429, 0.05873526, 0.05703280, 0.05536665,
    0.05373649, 0.05214201, 0.05058288, 0.04905877, 0.04756932, 0.04611415, 0.04469289, 0.04330515, 0.04195053,
    0.04062861, 0.03933898, 0.03808120, 0.03685485, 0.03565947, 0.03449462, 0.03335983, 0.03225465, 0.03117862,
    0.03013125, 0.02911207, 0.02812060, 0.02715637, 0.02621889, 0.02530768, 0.02442224, 0.02356209, 0.02272674,
    0.02191571, 0.02112851, 0.02036465, 0.01962365, 0.01890503, 0.01820830, 0.01753298, 0.01687861, 0.01624470,
    0.01563079, 0.01503642, 0.01446112, 0.01390443, 0.01336591, 0.01284510, 0.01234156, 0.01185486, 0.01138456,
    0.01093023, 0.01049146, 0.01006783, 0.00965892, 0.00926435, 0.00888370, 0.00851660, 0.00816265, 0.00782148,
    0.00749272, 0.00717600, 0.00687097, 0.00657728, 0.00629458, 0.00602254, 0.00576083, 0.00550912, 0.00526710,
    0.00503446, 0.00481090, 0.00459612, 0.00438984, 0.00419177, 0.00400164, 0.00381917, 0.00364412, 0.00347623,
    0.00331523, 0.00316091, 0.00301301, 0.00287131, 0.00273559, 0.00260564, 0.00248123, 0.00236217, 0.00224826,
    0.00213930, 0.00203511, 0.00193551, 0.00184031, 0.00174936, 0.00166249, 0.00157953, 0.00150033, 0.00142474,
    0.00135262, 0.00128382, 0.00121821, 0.00115567, 0.00109606, 0.00103925, 0.00098515, 0.00093362, 0.00088456,
    0.00083787, 0.00079344, 0.00075118, 0.00071098, 0.00067277, 0.00063644, 0.00060193, 0.00056914, 0.00053800,
    0.00050843, 0.00048037, 0.00045374, 0.00042847, 0.00040451, 0.00038180, 0.00036026, 0.00033985, 0.00032052,
    0.00030221, 0.00028487, 0.00026846, 0.00025293,
];

/// A disk one unit wide after a blur with a deviation of half a unit.
fn spot_image() -> ImageData {
    const STEPS: usize = SPOT_TABLE.len();
    let reach = SPOT_EXTENT * 0.5 * 2f64.sqrt();
    let mut pixels = Vec::with_capacity(SPOT_SIDE * SPOT_SIDE * 4);
    let part = |at: usize| ((at as f64 + 0.5) / SPOT_SIDE as f64 - 0.5) * SPOT_EXTENT;
    for y in 0..SPOT_SIDE {
        for x in 0..SPOT_SIDE {
            let position = part(x).hypot(part(y)) / reach * (STEPS - 1) as f64;
            let lower = (position as usize).min(STEPS - 2);
            let value = SPOT_TABLE[lower]
                + (SPOT_TABLE[lower + 1] - SPOT_TABLE[lower]) * (position - lower as f64).clamp(0.0, 1.0);
            pixels.extend([(value.clamp(0.0, 1.0) * 255.0).round() as u8; 4]);
        }
    }
    ImageData { width: SPOT_SIDE as u32, height: SPOT_SIDE as u32, pixels }
}

fn saturation(amount: f32, gain: f32, bias: f32) -> ColorMatrix {
    let mut matrix = ColorMatrix::IDENTITY;
    for row in 0..3 {
        for (column, weight) in [0.2126, 0.7152, 0.0722].into_iter().enumerate() {
            let own = if row == column { amount } else { 0.0 };
            matrix.0[5 * row + column] = gain * (weight * (1.0 - amount) + own);
        }
        matrix.0[5 * row + 4] = bias;
    }
    matrix
}

fn lit(layer: &Layer, matrix: ColorMatrix) {
    layer.set_filters(vec![Filter::VibrantColorMatrix { matrix, clamp_limit: 1.0, preserves_hue: false }]);
}

impl Glow {
    /// Glass that is stretched keeps round corners. The layer undoes the stretch, which would turn its own
    /// into parts of an ellipse.
    fn outline(&self, size: Size, scale: Point) {
        let (x, y) = (scale.x.max(0.01), scale.y.max(0.01));
        let drawn = rect(0.0, 0.0, size.width * x, size.height * y);
        let is_capsule = self.radius >= size.shorter_side() / 2.0;
        self.layer.set_bounds(drawn);
        self.layer.set_position(Rect::from_size(size).center());
        self.layer.set_transform(Affine::scale(1.0 / x, 1.0 / y));
        self.layer.set_corner_radius(if is_capsule { drawn.size.shorter_side() / 2.0 } else { self.radius * x });
        self.lights.set_bounds(Rect::from_size(size));
        self.lights.set_position(drawn.center());
        self.lights.set_transform(Affine::scale(x, y));
    }

    fn new() -> Self {
        let layer = Layer::new();
        layer.set_masks_to_bounds(true);
        layer.set_corner_curve(CornerCurve::Continuous);
        layer.set_hidden(true);
        let whole = Layer::new();
        whole.set_background(Color::WHITE);
        lit(&whole, saturation(1.2, 1.0, 0.05));
        let lights = Layer::new();
        lights.add_sublayer(&whole);
        layer.add_sublayer(&lights);
        Self {
            layer,
            lights,
            whole,
            radius: 0.0,
            spot: None,
            fading: Vec::new(),
            opacity: Animated::default(),
            target: 0.0,
            target_place: point(0.0, 0.0),
            dissipated: false,
        }
    }

    fn show(&mut self, at: Point, size: Size, appearance: Appearance) {
        self.fading.extend(self.spot.take());
        let side = (1.5 * size.shorter_side()).min(160.0) * SPOT_EXTENT;
        let layer = Layer::new();
        layer.set_bounds(rect(0.0, 0.0, side, side));
        let white = if appearance == Appearance::Dark { 0.75 } else { 0.4 };
        lit(&layer, saturation(1.5, 1.0 / (1.0 - white), 0.0));
        let image = Layer::new();
        image.set_frame(rect(0.0, 0.0, side, side));
        image.set_contents(Contents::Image { data: SPOT.with(Rc::clone), tint: None });
        layer.add_sublayer(&image);
        layer.set_opacity(0.0);
        self.lights.add_sublayer(&layer);
        self.spot = Some(Spot {
            layer,
            place: [Animated::at(at.x), Animated::at(at.y)],
            opacity: Animated::default(),
            scale: Animated::at(1.0),
        });
        (self.target, self.target_place, self.dissipated) = (1.0, at, false);
        self.layer.set_hidden(false);
    }

    fn advance(&mut self, size: Size, whole: f64, spot_opacity: f64, time: f64) -> bool {
        if self.spot.is_none() {
            return false;
        }
        self.whole.set_frame(Rect::from_size(size));
        let slow = Spring::from_response(0.5, 1.0);
        self.fading.retain_mut(|spot| {
            (spot.opacity.target, spot.scale.target) = (0.0, 4.0);
            spot.opacity.advance(slow, time);
            spot.scale.advance(slow, time);
            spot.draw(spot_opacity);
            let stays = spot.opacity.value > 0.001;
            if !stays {
                spot.layer.remove_from_superlayer();
            }
            stays
        });
        let shown = self.target > 0.0;
        self.opacity.target = self.target;
        self.opacity.advance(Spring::from_response(if shown { 0.1 } else { 0.5 }, 1.0), time);
        self.whole.set_opacity(whole * self.opacity.value);
        let spring = Spring::from_response(if self.dissipated || !shown { 0.5 } else { 0.1 }, 1.0);
        if let Some(spot) = &mut self.spot {
            spot.opacity.target = if self.dissipated { 0.5 * self.target } else { self.target };
            spot.scale.target = if !shown {
                4.0
            } else if self.dissipated {
                2.0
            } else {
                1.0
            };
            spot.opacity.advance(spring, time);
            spot.scale.advance(spring, time);
            for (place, target) in spot.place.iter_mut().zip([self.target_place.x, self.target_place.y]) {
                place.target = target;
                place.advance(Spring::from_response(0.15, 1.0), time);
            }
            spot.draw(spot_opacity);
        }
        if !shown && self.opacity.value < 0.001 && self.fading.is_empty() {
            if let Some(spot) = self.spot.take() {
                spot.layer.remove_from_superlayer();
            }
            self.opacity = Animated::default();
            self.layer.set_hidden(true);
            return false;
        }
        true
    }
}

impl Spot {
    fn draw(&self, opacity: f64) {
        self.layer.set_position(point(self.place[0].value, self.place[1].value));
        self.layer.set_transform(Affine::scale(self.scale.value, self.scale.value));
        self.layer.set_opacity((opacity * self.opacity.value).clamp(0.0, 1.0));
    }
}
