//! How glass with something on it grows out of a glass button, or opens at the pointer. A port of the
//! motion of UiUi's `ContextMenuView` (MIT, Copyright (c) 2026 ktiays).

use super::Container;
use crate::animation::{Animated, Spring};
use crate::control::Environment;
use crate::glass::{GlassGroup, GlassMaterial, GlassShape, GlassVariant};
use crate::morph::{Channel, Content, Ends, Item, LiquidMorph, Pull, pull};
use uiui_render::color::Color;
use uiui_render::geometry::{Affine, Point, Rect, Size, point, rect, size};
use uiui_render::layer::{CornerCurve, Layer};

pub(super) const RADIUS: f64 = 32.0;
/// How far from the edges of the window it stays.
pub(super) const CONTAINER_INSET: f64 = 8.0;
const EXPAND: Pull = pull(0.8, 0.32);
const SHRINK: Pull = pull(0.85, 0.35);

fn open_spring() -> Spring {
    Spring::from_response(0.32, 0.8)
}

fn close_spring() -> Spring {
    Spring::from_response(0.35, 0.85)
}

/// What something comes out of, in window points.
#[derive(Clone, Debug)]
pub(super) enum Origin {
    Pointer(Point),
    Button {
        /// The glass at rest.
        frame: Rect,
        /// The glass as it was drawn when the button asked.
        pressed: Rect,
        content: Layer,
        /// The colour on the glass.
        tint: Option<Color>,
        /// It has no glass at rest. That comes and goes on the way.
        is_bare: bool,
    },
}

/// A morph with the glass that belongs to it.
///
/// UiUi draws it twice while it hands it over: below, beside the button, and above, on the stage. The
/// copy below never has the contents of the host. Here one copy is as opaque as both are together.
struct Transition {
    morph: LiquidMorph,
    glass: GlassGroup,
    layer: Layer,
    /// How opaque the copy beside the button is, which stays once it is there.
    below: Animated,
    /// How opaque the copy on the stage is, before the stage itself fades.
    above: Animated,
    /// How much of the glass there is.
    clear: Animated,
}

/// The ticks by which UiUi's view animations are ahead of its morph when it closes. The morph waits for
/// the next frame, the views do not.
const CLOSING_LEAD: f64 = 2.0 / 60.0;

/// How many times as large as the button the glass still is when it begins to go, where the button has none.
const MELTS: f64 = 2.4;

fn handover_spring() -> Spring {
    Spring::from_response(0.2, 1.0)
}

/// Takes what is open from the size it had to the size of what is on it now.
fn turn_spring() -> Spring {
    Spring::from_response(0.36, 1.0)
}

pub(super) struct Opening {
    origin: Origin,
    root: Layer,
    /// Holds the host and its glass. It shrinks and fades on its own, beside what the morph shows of
    /// them.
    stage: Layer,
    host: Layer,
    frame: Rect,
    /// Where it was before what is on it changed, and how far it still has to go from there, from one to zero.
    was: Rect,
    turns: Animated,
    anchor: Point,
    hangs_down: bool,
    presence: Animated,
    transition: Option<Transition>,
    material: Channel,
    open_glass: GlassMaterial,
    source_glass: GlassMaterial,
    closing: bool,
    /// Since it closes, it was told where the button is.
    found: bool,
    known: Option<(Environment, Container)>,
    /// With reduced motion it fades where it opens, and nothing grows or flows.
    still: bool,
}

pub(super) fn material(extent: Size, environment: &Environment) -> GlassMaterial {
    GlassMaterial::resolve(GlassVariant::Regular, extent, environment.appearance, environment.display_scale)
}

pub(super) fn follow(value: &mut Animated, spring: Spring, time: f64, closeness: f64) -> bool {
    value.advance(spring, time);
    value.settle(closeness, closeness * 10.0)
}

fn lerp(from: f64, to: f64, t: f64) -> f64 {
    from + (to - from) * t
}

/// Scales around a point given from the middle of the layer.
pub(super) fn scale_about(scale: f64, from_center: Point) -> Affine {
    Affine::translation(from_center.x * (1.0 - scale), from_center.y * (1.0 - scale)).after(Affine::scale(scale, scale))
}

impl Opening {
    pub fn new(origin: Origin) -> Self {
        let (root, stage, host) = (Layer::new(), Layer::new(), Layer::new());
        root.add_sublayer(&stage);
        host.set_corner_curve(CornerCurve::Continuous);
        let glass = GlassMaterial::identity();
        Self {
            origin,
            root,
            stage,
            host,
            frame: Rect::default(),
            was: Rect::default(),
            turns: Animated::at(0.0),
            anchor: point(0.5, 0.0),
            hangs_down: true,
            presence: Animated::at(0.0),
            transition: None,
            material: Channel::at(0.0),
            open_glass: glass,
            source_glass: glass,
            closing: false,
            found: false,
            known: None,
            still: false,
        }
    }

    pub fn layer(&self) -> &Layer {
        &self.root
    }

    /// Has the size of the window. The host belongs on it.
    pub fn stage(&self) -> &Layer {
        &self.stage
    }

    /// Holds what is on the glass.
    pub fn host(&self) -> &Layer {
        &self.host
    }

    /// Where it is once it is open.
    pub fn frame(&self) -> Rect {
        self.frame
    }

    /// Where it is on its way from the size it had to the size it gets.
    pub fn shown(&self) -> Rect {
        let part = |was: f64, will: f64| lerp(will, was, self.turns.value);
        let (was, will) = (self.was, self.frame);
        rect(
            part(was.min_x(), will.min_x()),
            part(was.min_y(), will.min_y()),
            part(was.size.width, will.size.width),
            part(was.size.height, will.size.height),
        )
    }

    /// Goes to its place from `was`, or is there at once.
    pub fn turn_from(&mut self, was: Option<Rect>) {
        self.turns = Animated::at(if was.is_some() && !self.still { 1.0 } else { 0.0 });
        self.turns.target = 0.0;
        self.was = was.unwrap_or(self.frame);
        self.aim();
    }

    pub fn turns(&self) -> f64 {
        self.turns.value
    }

    /// The part of the frame it grows from.
    pub fn anchor(&self) -> Point {
        self.anchor
    }

    pub fn hangs_down(&self) -> bool {
        self.hangs_down
    }

    pub fn glass(&self) -> GlassMaterial {
        self.open_glass
    }

    pub fn is_pointer(&self) -> bool {
        matches!(self.origin, Origin::Pointer(_))
    }

    pub fn is_closing(&self) -> bool {
        self.closing
    }

    /// Whether the glass of the button and that of the host flow into each other, in place of the
    /// host's own.
    pub fn is_morphing(&self) -> bool {
        self.transition.is_some()
    }

    pub fn known(&self) -> Option<(Environment, Container)> {
        self.known
    }

    /// Whether motion is reduced. Something that flows already is where it goes at once.
    pub fn set_still(&mut self, still: bool) {
        self.still = still;
        if still && let Some(transition) = self.transition.take() {
            transition.layer.remove_from_superlayer();
            self.host.set_draws_in_parent(true);
        }
    }

    /// Takes over where it is shown. Returns whether the environment or container changed.
    pub fn enter(&mut self, environment: Environment, container: Container) -> (bool, bool) {
        self.root.set_frame(Rect::from_size(container.size));
        match self.known.replace((environment, container)) {
            None => (true, true),
            Some((prev_env, prev_container)) => (prev_env != environment, prev_container != container),
        }
    }

    /// Finds the place for something as large as `wanted`. Returns the size there is for it.
    pub fn place(&mut self, wanted: Size) -> Size {
        let Some((environment, container)) = self.known else { return wanted };
        let room = container.inside(CONTAINER_INSET);
        let extent = size(wanted.width.min(room.size.width), wanted.height.min(room.size.height));
        let clamped = |x: f64, y: f64| {
            point(
                x.min(room.max_x() - extent.width).max(room.min_x()),
                y.min(room.max_y() - extent.height).max(room.min_y()),
            )
        };
        self.open_glass = material(extent, &environment);
        match &self.origin {
            Origin::Pointer(at) => {
                let corner = clamped(at.x + 2.0, at.y);
                let part = |at: f64, start: f64, side: f64| ((at - start) / side.max(1.0)).clamp(0.0, 1.0);
                self.anchor = point(part(at.x, corner.x, extent.width), part(at.y, corner.y, extent.height));
                self.hangs_down = self.anchor.y <= 0.5;
                self.frame = Rect { origin: corner, size: extent };
                self.source_glass = self.open_glass;
            }
            Origin::Button { frame, pressed, .. } => {
                self.hangs_down = pressed.center().y <= container.size.height / 2.0;
                let y = if self.hangs_down { pressed.min_y() } else { pressed.max_y() - extent.height };
                let offset = frame.center().x - container.size.width / 2.0;
                let dead_zone = (container.size.width * 0.05).max(2.0);
                let (x, anchor) = if offset > dead_zone {
                    (pressed.max_x() - extent.width, 1.0)
                } else if offset < -dead_zone {
                    (pressed.min_x(), 0.0)
                } else {
                    (pressed.center().x - extent.width / 2.0, 0.5)
                };
                self.anchor = point(anchor, if self.hangs_down { 0.0 } else { 1.0 });
                self.frame = Rect { origin: clamped(x, y), size: extent };
                self.source_glass = material(frame.size, &environment);
            }
        }
        if let Some(transition) = &mut self.transition {
            transition.morph.set_container(container.size, environment.display_scale);
        }
        self.aim();
        extent
    }

    /// A morph that goes on ends at the new place.
    fn aim(&mut self) {
        let ends = self.ends();
        if let (Some(transition), Some(ends)) = (&mut self.transition, ends) {
            transition.morph.set_ends(ends);
        }
    }

    fn ends(&self) -> Option<Ends> {
        let Origin::Button { frame, pressed, content, .. } = &self.origin else { return None };
        // On the way back the button is at rest again.
        let pressed = if self.closing { frame } else { pressed };
        let center = pressed.center();
        let group = rect(
            center.x - frame.size.width / 2.0,
            center.y - frame.size.height / 2.0,
            frame.size.width,
            frame.size.height,
        );
        Some(Ends {
            collapsed: Item {
                content: Content { layer: Some(content.clone()), area: content.bounds() },
                frame: group,
                corner_radius: frame.size.shorter_side() / 2.0,
                scale: pressed.size.width / frame.size.width.max(1e-6),
            },
            expanded: Item {
                content: Content { layer: Some(self.host.clone()), area: Rect::from_size(self.shown().size) },
                frame: self.shown(),
                corner_radius: RADIUS,
                scale: 1.0,
            },
            pivot: *frame,
            anchor_y: if self.hangs_down { 0.0 } else { 1.0 },
        })
    }

    fn morph(&mut self, expanding: bool) {
        let Some((environment, container)) = self.known else { return };
        let Some(ends) = self.ends() else { return };
        let host = if expanding { EXPAND } else { SHRINK };
        match &mut self.transition {
            Some(transition) => transition.morph.turn(ends, expanding, host),
            None => {
                let morph = LiquidMorph::new(ends, expanding, host, container.size, environment.display_scale);
                let glass = GlassGroup::new(environment.display_scale);
                let layer = Layer::new();
                layer.add_sublayer(glass.layer());
                layer.add_sublayer(morph.layer());
                // Submenus open on the stage before the morph has come to rest.
                self.root.insert_sublayer(&layer, 0);
                let [mut below, above] = if expanding { [1.0, 0.0] } else { [0.0, 1.0] }.map(Animated::at);
                below.target = 1.0;
                let is_bare = matches!(self.origin, Origin::Button { is_bare: true, .. });
                let mut clear = Animated::at(if is_bare && expanding { 0.0 } else { 1.0 });
                clear.target = 1.0;
                self.transition = Some(Transition { morph, glass, layer, below, above, clear });
            }
        }
        if let Some(transition) = &mut self.transition {
            transition.above.target = if expanding { 1.0 } else { 0.0 };
            transition.clear.target = 1.0;
        }
        self.host.set_draws_in_parent(false);
    }

    /// Begins to open, once it has a place.
    pub fn open(&mut self) {
        self.presence.target = 1.0;
        if !self.is_pointer() && !self.still {
            self.presence.set(1.0);
            self.morph(true);
        }
    }

    pub fn close(&mut self) {
        self.closing = true;
        self.found = false;
        self.presence.target = 0.0;
        if !self.is_pointer() && self.known.is_some() && !self.still {
            self.morph(false);
            follow(&mut self.presence, close_spring(), CLOSING_LEAD, 0.001);
            if let Some(transition) = &mut self.transition {
                for copy in [&mut transition.below, &mut transition.above] {
                    follow(copy, handover_spring(), CLOSING_LEAD, 0.001);
                }
            }
            self.material.animate(1.0, SHRINK);
        }
    }

    /// Opens again while it is still on its way out. It needs a place again, and then
    /// [`Self::go_on_opening`].
    pub fn reopen(&mut self, origin: Origin) {
        self.closing = false;
        self.origin = origin;
        self.presence.target = 1.0;
    }

    /// Goes back to where the button is now, which may have moved since. When the button moves while that
    /// goes on, as on a page that scrolls, all of it moves along at once. Returns how far.
    pub fn follow(&mut self, now: Rect, color: Option<Color>) -> Point {
        let nowhere = point(0.0, 0.0);
        let Origin::Button { frame, pressed, tint, .. } = &mut self.origin else { return nowhere };
        *tint = color;
        if !self.closing {
            return nowhere;
        }
        let was_found = std::mem::replace(&mut self.found, true);
        if *frame == now {
            return nowhere;
        }
        let by = now.origin - frame.origin;
        let moves_along = was_found && frame.size == now.size;
        *frame = now;
        if moves_along {
            *pressed = pressed.offset(by);
            self.frame = self.frame.offset(by);
            self.was = self.was.offset(by);
            if let Some(transition) = &mut self.transition {
                transition.morph.carry(by);
            }
            return by;
        }
        let ends = self.ends();
        if let (Some(transition), Some(ends)) = (&mut self.transition, ends) {
            transition.morph.set_ends(ends);
        }
        nowhere
    }

    pub fn go_on_opening(&mut self) {
        if !self.closing && !self.is_pointer() && !self.still {
            self.presence.set(1.0);
            if self.transition.is_some() {
                self.material.animate(0.0, EXPAND);
                self.morph(true);
            }
        }
    }

    /// Returns whether it goes on, and whether the glass has just become the host's own.
    pub fn advance(&mut self, time: f64) -> (bool, bool) {
        let spring = if self.still {
            handover_spring()
        } else if self.closing {
            close_spring()
        } else {
            open_spring()
        };
        let mut moves = follow(&mut self.presence, spring, time, 0.001);
        if self.turns.value != 0.0 {
            if self.still {
                self.turns.set(0.0);
            }
            moves |= follow(&mut self.turns, turn_spring(), time, 0.001);
            self.aim();
        }
        let Some(transition) = &mut self.transition else { return (moves, false) };
        if let Origin::Button { frame, is_bare: true, .. } = &self.origin
            && self.closing
        {
            let blob = transition.morph.shapes()[0].rect.size;
            if blob.width.max(blob.height) < MELTS * frame.size.width.max(frame.size.height) {
                transition.clear.target = 0.0;
            }
        }
        for copy in [&mut transition.below, &mut transition.above, &mut transition.clear] {
            moves |= follow(copy, handover_spring(), time, 0.001);
        }
        let above = (transition.above.value * self.presence.value).clamp(0.0, 1.0);
        let both = 1.0 - (1.0 - transition.below.value.clamp(0.0, 1.0)) * (1.0 - above);
        transition.layer.set_opacity(both);
        transition.morph.set_menu_opacity(above / both.max(1e-6));
        let morphs = transition.morph.advance(time);
        moves |= self.material.advance(time, 1e-6);
        let is_home = self.closing
            && transition.morph.is_home()
            && self.material.is_near(0.01)
            && transition.below.value > 0.99
            && above < 0.01;
        if is_home {
            return (false, false);
        }
        let arrived = !morphs && !self.closing;
        if arrived && let Some(transition) = self.transition.take() {
            transition.layer.remove_from_superlayer();
            self.host.set_draws_in_parent(true);
        }
        (moves | morphs | arrived, arrived)
    }

    /// Moves the stage and what morphs. Returns the frame the host has on the stage now, and how much
    /// lower what is on it lies.
    pub fn lay_out(&self) -> (Rect, f64) {
        let t = self.presence.value;
        let frame = self.shown();
        let (full, pointer) = (frame.size, self.is_pointer());
        let anchor = if pointer {
            point(frame.min_x() + full.width * self.anchor.x, frame.min_y() + full.height * self.anchor.y)
        } else {
            let at = self.ends().map_or(frame.center(), |ends| ends.pivot.center());
            point(at.x.clamp(frame.min_x(), frame.max_x()), at.y.clamp(frame.min_y(), frame.max_y()))
        };
        let shrinks = (pointer || self.closing) && !self.still;
        let scale = if shrinks { lerp(0.2, 1.0, t).max(0.01) } else { 1.0 };
        self.stage.set_frame(self.root.bounds());
        self.stage.set_transform(scale_about(scale, anchor - self.root.bounds().center()));
        self.stage.set_opacity(if shrinks || self.still { t.clamp(0.0, 1.0) } else { 1.0 });

        if let (Some(Transition { morph, glass, layer, above, clear, .. }), Some((environment, _))) =
            (&self.transition, self.known)
        {
            layer.set_frame(self.root.bounds());
            let shapes = morph.shapes();
            glass.set_display_scale(environment.display_scale);
            glass.set_gaussian_radius(morph.union_radius());
            glass.layer().set_opacity(clear.value.clamp(0.0, 1.0));
            let [menu, button] = shapes.map(|shape| GlassShape::new(shape.rect, shape.corner_radius));
            // The colour stays with the button and goes as the other glass comes.
            let color = match &self.origin {
                Origin::Button { tint: Some(tint), .. } => {
                    tint.with_alpha(tint.alpha * (1.0 - above.value.clamp(0.0, 1.0)) as f32)
                }
                _ => Color::CLEAR,
            };
            glass.set_shapes([menu.tint(color.with_alpha(0.0)), button.tint(color)]);
            glass.set_material(
                GlassMaterial::interpolated(&self.open_glass, &self.source_glass, self.material.value())
                    .clamped_opacities(),
            );
        }
        if !pointer {
            return (frame, 0.0);
        }
        let height = lerp(full.height.min(110.0), full.height, if self.still { 1.0 } else { t }).max(1.0);
        let top = anchor.y - height * self.anchor.y;
        (rect(frame.min_x(), top, full.width, height), -self.anchor.y * (full.height - height))
    }

    /// Moves what morphs like the host, which it stands for.
    pub fn follow_host(&self) {
        if let Some(Transition { layer, .. }) = &self.transition {
            let center = self.host.position() - self.root.bounds().center();
            layer.set_transform(
                Affine::translation(center.x, center.y)
                    .after(self.host.transform())
                    .after(Affine::translation(-center.x, -center.y)),
            );
        }
    }
}

/// Makes `glass` follow `host`, wherever its transform takes it.
pub(super) fn shape_glass(glass: &GlassGroup, host: &Layer, material: GlassMaterial, scale: f64) {
    let drawn = host.placement().bounding_box(host.bounds());
    let extent = host.bounds().size;
    let radius = RADIUS.min(extent.shorter_side() / 2.0) * drawn.size.width / extent.width.max(1e-6);
    glass.set_display_scale(scale);
    glass.set_shapes([GlassShape::new(drawn, radius)]);
    glass.set_material(material);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::colors::DynamicColor;
    use crate::glass::Appearance;
    use crate::presentation::Edges;

    const BUTTON: Rect = rect(400.0, 300.0, 90.0, 36.0);

    /// One that closes for some frames, while its button moves by `step` in each of them. Returns where the
    /// blobs were in each frame, seen from the button, and how much of the glass was left in the end.
    fn close(step: f64, is_bare: bool) -> (Vec<[Rect; 2]>, f64) {
        let content = Layer::new();
        content.set_bounds(Rect::from_size(BUTTON.size));
        let mut opening = Opening::new(Origin::Button { frame: BUTTON, pressed: BUTTON, content, tint: None, is_bare });
        let environment = Environment {
            appearance: Appearance::Dark,
            display_scale: 1.0,
            tint: DynamicColor::BLUE,
            is_deep: false,
            is_lit: false,
            right_to_left: false,
        };
        let safe = Edges { top: 0.0, right: 0.0, bottom: 0.0, left: 0.0 };
        opening.enter(environment, Container { size: size(1000.0, 800.0), safe });
        opening.place(size(250.0, 200.0));
        opening.open();
        while opening.advance(1.0 / 240.0).0 {}
        opening.close();
        let (mut button, mut seen) = (BUTTON, Vec::new());
        for _ in 0..240 {
            opening.follow(button, None);
            let moves = opening.advance(1.0 / 240.0).0;
            let shapes = opening.transition.as_ref().unwrap().morph.shapes();
            seen.push(shapes.map(|shape| shape.rect.offset(point(0.0, -button.origin.y))));
            if !moves {
                return (seen, opening.transition.as_ref().unwrap().clear.value);
            }
            button = button.offset(point(0.0, step));
        }
        panic!("it never comes to an end")
    }

    #[test]
    fn it_goes_back_into_a_button_that_scrolls_as_into_one_that_rests() {
        let ((rests, left), (scrolls, _)) = (close(0.0, false), close(-3.0, false));
        assert_eq!(left, 1.0, "the button has the same glass");
        assert_eq!(rests.len(), scrolls.len());
        for (a, b) in rests.iter().flatten().zip(scrolls.iter().flatten()) {
            assert!((a.min_y() - b.min_y()).abs() < 1e-6 && (a.min_x() - b.min_x()).abs() < 1e-6, "{a:?} {b:?}");
        }
    }
    #[test]
    fn with_reduced_motion_it_fades_where_it_opens_and_closes() {
        let content = Layer::new();
        content.set_bounds(Rect::from_size(BUTTON.size));
        let origin = Origin::Button { frame: BUTTON, pressed: BUTTON, content, tint: None, is_bare: false };
        let mut opening = Opening::new(origin);
        let environment = Environment {
            appearance: Appearance::Dark,
            display_scale: 1.0,
            tint: DynamicColor::BLUE,
            is_deep: false,
            is_lit: false,
            right_to_left: false,
        };
        let safe = Edges { top: 0.0, right: 0.0, bottom: 0.0, left: 0.0 };
        opening.enter(environment, Container { size: size(1000.0, 800.0), safe });
        opening.place(size(250.0, 200.0));
        opening.set_still(true);
        opening.open();
        let mut seen = Vec::new();
        for closes in [false, true] {
            if closes {
                opening.close();
            }
            let mut frames = 0;
            while opening.advance(1.0 / 240.0).0 {
                assert_eq!(opening.lay_out().0, opening.frame());
                assert!(opening.transition.is_none());
                assert_eq!(opening.stage.transform(), Affine::IDENTITY);
                seen.push(opening.stage.opacity());
                frames += 1;
                assert!(frames < 240, "it comes to an end");
            }
        }
        let top = seen.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1)).unwrap().0;
        assert!(seen[..top].windows(2).all(|pair| pair[0] <= pair[1]), "{seen:?}");
        assert!(seen[top..].windows(2).all(|pair| pair[0] >= pair[1]), "{seen:?}");
        // It is seen within 0.2 s, as other things that fade.
        let seen_at = seen.iter().position(|&opacity| opacity > 0.95).unwrap();
        assert!(seen_at < 48 && *seen.last().unwrap() < 0.01, "{seen:?}");
    }

    #[test]
    fn nothing_is_left_of_the_glass_at_a_button_that_has_none() {
        let (seen, left) = close(0.0, true);
        assert!(left < 0.01, "{left}");
        assert!(seen.len() <= close(0.0, false).0.len(), "and it takes no longer");
    }
}
