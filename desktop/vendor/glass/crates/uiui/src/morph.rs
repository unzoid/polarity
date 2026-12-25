//! One thing that flows into another, from UiUi's `LiquidMorphAnimation` and `MagicMorphLayer`
//! (MIT, Copyright (c) 2026 ktiays).
//!
//! Two blobs run at once. One starts as a small circle on the pressed button and becomes the
//! expanded thing, the other starts as the button's group and shrinks into it. The glass is made of
//! both shapes, and [`LiquidMorph::layer`] shows what is on it, bent and blurred where they meet.

use crate::animation::Spring;
use uiui_render::filter::Filter;
use uiui_render::geometry::{Affine, Point, Rect, Size, point, rect, size};
use uiui_render::layer::{CornerCurve, Layer, PortalLayer, SdfEffect, SdfElementLayer, SdfLayer};

/// A damping ratio and a response in seconds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Pull {
    damping: f64,
    response: f64,
}

pub(crate) const fn pull(damping: f64, response: f64) -> Pull {
    Pull { damping, response }
}

/// The springs of the morph itself all run this much faster than they are written.
const SPEED: f64 = 0.7;

impl Pull {
    const fn sped_up(self) -> Self {
        pull(self.damping, self.response * SPEED)
    }

    fn spring(self) -> Spring {
        Spring::from_response(self.response, self.damping)
    }

    /// The time over which a speed counts as a distance when a spring is asked whether it is done.
    fn reach(self) -> f64 {
        self.damping * self.response / std::f64::consts::PI
    }
}

const EJECT: Pull = pull(0.75, 0.5).sped_up();
const ABSORB: Pull = pull(0.8, 0.7).sped_up();
const COLLAPSE_SOURCE: Pull = pull(1.0, 0.3).sped_up();
const RETURN_TO_SOURCE: Pull = pull(0.8, 0.3).sped_up();
const BLUR_IN: Pull = pull(1.0, 0.3).sped_up();
const BLUR_OUT: Pull = pull(0.8, 0.45).sped_up();
const LENS_OFF_GROWING: Pull = pull(1.0, 0.6).sped_up();
const LENS_OFF_SHRINKING: Pull = pull(1.0, 0.4).sped_up();
const UNION_RISE: Pull = pull(1.0, 0.1).sped_up();
const UNION_RETURN: Pull = pull(1.0, 0.6).sped_up();
const KICK_RISE: Pull = pull(1.0, 0.2).sped_up();

const COLLAPSED_RATIO: f64 = 0.25;
const UNION_RADIUS: f64 = 20.0;
const CROSSFADE_BLUR: f64 = 4.0;
const LENS_BLUR: f64 = 4.0;
const LENS_BEND: f64 = 75.0;
const LENS_LEAST: f64 = -0.001;
const LENS_FULL_SIDE: f64 = 250.0;
const MENU_KICK: f64 = -80.0;
const GROUP_KICK: f64 = 40.0;

/// How close to its end a spring stops, squared.
const FINE: f64 = 0.001 * 0.001;
const COARSE: f64 = 0.05 * 0.05;
/// A place or a scale that moves by less than this is left alone.
const COMPONENT: f64 = 0.001;

/// One number, pulled to its target by whichever spring it was given last.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Channel {
    target: f64,
    value: f64,
    velocity: f64,
    pull: Option<Pull>,
}

impl Channel {
    pub fn at(value: f64) -> Self {
        Self { target: value, value, velocity: 0.0, pull: None }
    }

    pub fn value(&self) -> f64 {
        self.value
    }

    pub fn set(&mut self, value: f64) {
        *self = Self::at(value);
    }

    pub fn animate(&mut self, target: f64, pull: Pull) {
        self.target = target;
        self.pull = Some(pull);
    }

    /// Changes where it goes and keeps the spring. At rest it jumps.
    fn redirect(&mut self, target: f64) {
        if self.pull.is_some() { self.target = target } else { self.set(target) }
    }

    /// Whether what is left of its way is less than `distance`.
    pub fn is_near(&self, distance: f64) -> bool {
        let reach = self.pull.map_or(0.0, Pull::reach);
        (self.target - self.value).abs() + (self.velocity * reach).abs() < distance
    }

    /// Is somewhere else at once, and moves on from there as it did.
    fn carry(&mut self, by: f64) {
        self.value += by;
        self.target += by;
    }

    /// Returns whether it still moves.
    pub fn advance(&mut self, time: f64, closeness: f64) -> bool {
        let Some(pull) = self.pull else { return false };
        let way = self.target - self.value;
        if time != 0.0 && (way != 0.0 || self.velocity != 0.0) {
            let (moved, speed) = pull.spring().step(way, self.velocity, time);
            self.velocity = speed;
            self.value += moved;
        }
        let (distance, carried) = (self.target - self.value, self.velocity * pull.reach());
        if distance * distance + carried * carried <= closeness {
            self.set(self.target);
            return false;
        }
        true
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Write {
    Now,
    Pulled(Pull),
}

fn write(channel: &mut Channel, target: f64, how: Write) {
    if channel.target != target {
        match how {
            Write::Now => channel.set(target),
            Write::Pulled(pull) => channel.animate(target, pull),
        }
    }
}

fn write_component(channel: &mut Channel, target: f64, how: Write) {
    if (channel.target - target).abs() > COMPONENT {
        write(channel, target, how);
    }
}

/// What a blob shows of another layer.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Content {
    pub layer: Option<Layer>,
    /// The part that is shown, in the layer's points.
    pub area: Rect,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Item {
    pub content: Content,
    pub frame: Rect,
    pub corner_radius: f64,
    pub scale: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Ends {
    pub collapsed: Item,
    pub expanded: Item,
    /// The bounds of the pressed button. Its height is the size of the circle in between.
    pub pivot: Rect,
    /// 0 for a menu that hangs down from its button, 1 for one that rises from it.
    pub anchor_y: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Shape {
    pub rect: Rect,
    pub corner_radius: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Pivot,
    Group,
    Menu,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    Pivot,
    Source,
    CollapsedSource,
    Quarter,
    Overrounded,
    Menu,
}

#[derive(Clone, Copy, Debug)]
struct State {
    stage: Stage,
    kind: Kind,
    center: Point,
    size: Size,
    scale: f64,
    radius: f64,
    item: Size,
    tracked: Option<Point>,
}

/// Which side of an item keeps its proportions while the blob around it changes shape.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Axis {
    Both,
    Width,
    Height,
}

fn axis(item: Size, bounds: Size) -> Axis {
    let off = |item: f64, bounds: f64| if bounds != 0.0 { (item - bounds).abs() / bounds } else { 0.0 };
    if off(item.height, bounds.height) >= off(item.width, bounds.width) { Axis::Width } else { Axis::Height }
}

struct Destination {
    kind: Kind,
    item: Size,
    radius: f64,
    progress: Channel,
    blur_radius: f64,
    layer: Layer,
    clip: Layer,
    portal: PortalLayer,
}

impl Destination {
    fn new(state: &State, progress: f64) -> Self {
        let layer = Layer::new();
        layer.set_anchor_point(point(0.5, 0.0));
        let clip = Layer::new();
        clip.set_masks_to_bounds(true);
        let portal = PortalLayer::new();
        clip.add_sublayer(&portal);
        layer.add_sublayer(&clip);
        Self {
            kind: state.kind,
            item: state.item,
            radius: state.radius,
            progress: Channel::at(progress),
            blur_radius: 0.0,
            layer,
            clip,
            portal,
        }
    }

    fn show(&self, content: &Content) {
        if self.portal.source() != content.layer {
            self.portal.set_source(content.layer.as_ref());
        }
        let Some(source) = &content.layer else { return };
        let bounds = source.bounds();
        self.clip.set_frame(Rect::from_size(content.area.size));
        self.portal.set_frame(bounds.offset(point(-content.area.origin.x, -content.area.origin.y)));
    }

    fn place(&mut self, blob: Size, axis: Axis, opacity: f64) {
        let (item, ratio) = (self.item, |part: f64, whole: f64| if whole != 0.0 { part / whole } else { 1.0 });
        let (mut x, mut y) = (ratio(blob.width, item.width), ratio(blob.height, item.height));
        let bounds = match axis {
            Axis::Both => item,
            Axis::Width => {
                y = x;
                size(item.width, if x != 0.0 { blob.height / x } else { 0.0 })
            }
            Axis::Height => {
                x = y;
                size(if y != 0.0 { blob.width / y } else { 0.0 }, item.height)
            }
        };
        self.layer.set_transform(Affine::scale(x, y));
        self.layer.set_bounds(Rect::from_size(bounds));
        self.layer.set_position(point(blob.width / 2.0, 0.0));
        let progress = self.progress.value();
        let effective_opacity = progress.clamp(0.0, 1.0) * opacity;
        self.layer.set_opacity(effective_opacity);
        let radius = if effective_opacity > 0.0 { (1.0 - progress) * CROSSFADE_BLUR } else { 0.0 };
        if self.blur_radius != radius {
            self.blur_radius = radius;
            self.layer.set_filters(if radius > 0.0 { vec![Filter::Blur { radius }] } else { Vec::new() });
        }
    }
}

struct Blob {
    x: Channel,
    y: Channel,
    scale: Channel,
    width: Channel,
    height: Channel,
    radius: Channel,
    kick: Channel,
    kick_scale: Channel,
    size: Size,
    /// The last one is on top.
    destinations: Vec<Destination>,
    axis: Axis,
    item_changed: bool,
    state: State,
    how: Write,
    layer: Layer,
}

impl Blob {
    fn new(state: State) -> Self {
        let layer = Layer::new();
        let destination = Destination::new(&state, 1.0);
        layer.add_sublayer(&destination.layer);
        Self {
            x: Channel::at(state.center.x),
            y: Channel::at(state.center.y),
            scale: Channel::at(state.scale),
            width: Channel::at(state.size.width),
            height: Channel::at(state.size.height),
            radius: Channel::at(state.radius),
            kick: Channel::at(0.0),
            kick_scale: Channel::at(state.scale),
            size: state.size,
            destinations: vec![destination],
            axis: Axis::Both,
            item_changed: false,
            state,
            how: Write::Now,
            layer,
        }
    }

    fn extent(&self) -> Size {
        size(self.width.value(), self.height.value())
    }

    fn lay_out(&mut self, how: Write) {
        let extent = self.extent();
        let Some(top) = self.destinations.last() else { return };
        if std::mem::take(&mut self.item_changed) && self.axis != Axis::Both {
            self.axis = axis(top.item, extent);
        }
        write(&mut self.radius, top.radius, how);
        write(&mut self.width, self.size.width, how);
        write(&mut self.height, self.size.height, how);
        let last = self.destinations.len() - 1;
        for (index, destination) in self.destinations.iter_mut().enumerate() {
            write(&mut destination.progress, if index == last { 1.0 } else { 0.0 }, how);
        }
    }

    /// `host` is the spring of whoever started the morph. A thing the blob already shows is laid
    /// out with that one first.
    fn animate(&mut self, state: State, how: Write, host: Option<Write>) {
        let shown = self.destinations.iter().position(|destination| destination.kind == state.kind);
        let mut waits = shown.is_some();
        if let Some(index) = shown {
            self.destinations[index].item = state.item;
            self.destinations[index].radius = state.radius;
            self.item_changed = true;
            if let Some(host) = host {
                self.lay_out(host);
                waits = false;
            }
        }
        self.state = state;
        self.how = how;
        // The width goes before the height, each with a layout of its own.
        for next in [size(state.size.width, self.size.height), state.size] {
            if self.size != next || waits {
                self.size = next;
                self.lay_out(how);
                waits = false;
            }
        }
        if self.axis == Axis::Both {
            self.axis = axis(state.item, self.extent());
        }
        let destination = match shown {
            Some(index) => {
                self.item_changed = true;
                self.destinations.remove(index)
            }
            None => Destination::new(&state, 0.0),
        };
        self.layer.add_sublayer(&destination.layer);
        self.destinations.push(destination);
        self.lay_out(how);
        write_component(&mut self.x, state.center.x, how);
        write_component(&mut self.y, state.center.y, how);
        write_component(&mut self.scale, state.scale, how);
        write(&mut self.kick_scale, state.scale, how);
    }

    fn carry(&mut self, by: Point) {
        self.x.carry(by.x);
        self.y.carry(by.y);
        self.state.center = self.state.center + by;
        self.state.tracked = self.state.tracked.map(|center| center + by);
    }

    fn track(&mut self) {
        let Some(center) = self.state.tracked else { return };
        for (channel, target) in [(&mut self.x, center.x), (&mut self.y, center.y)] {
            if (channel.target - target).abs() > COMPONENT {
                channel.redirect(target);
            }
        }
    }

    fn advance(&mut self, time: f64, pixel: f64) -> bool {
        let mut moves = self.radius.advance(time, pixel);
        for channel in [
            &mut self.x,
            &mut self.y,
            &mut self.scale,
            &mut self.width,
            &mut self.height,
            &mut self.kick,
            &mut self.kick_scale,
        ] {
            moves |= channel.advance(time, FINE);
        }
        for destination in &mut self.destinations {
            moves |= destination.progress.advance(time, FINE);
        }
        moves
    }

    /// Whether nobody can tell any more that it moves.
    fn is_near(&self) -> bool {
        [&self.x, &self.y, &self.width, &self.height, &self.radius, &self.kick]
            .iter()
            .all(|channel| channel.is_near(0.3))
            && self.scale.is_near(0.003)
            && self.destinations.iter().all(|destination| destination.progress.is_near(0.01))
    }

    fn center(&self) -> Point {
        point(self.x.value(), self.y.value() + self.kick_scale.value() * self.kick.value())
    }

    fn shape(&self) -> Shape {
        let (extent, scale, center) = (self.extent(), self.scale.value(), self.center());
        let (width, height) = (extent.width * scale, extent.height * scale);
        Shape {
            rect: rect(center.x - width / 2.0, center.y - height / 2.0, width, height),
            corner_radius: self.radius.value().min(extent.shorter_side() / 2.0).max(0.0) * scale,
        }
    }

    fn update(&mut self, ends: &Ends, menu_opacity: f64) {
        let (extent, scale) = (self.extent(), self.scale.value());
        self.layer.set_bounds(Rect::from_size(extent));
        self.layer.set_position(self.center());
        self.layer.set_transform(Affine::scale(scale, scale));
        let empty = Content::default();
        for destination in &mut self.destinations {
            destination.show(match destination.kind {
                Kind::Pivot => &empty,
                Kind::Group => &ends.collapsed.content,
                Kind::Menu => &ends.expanded.content,
            });
            destination.place(extent, self.axis, if destination.kind == Kind::Menu { menu_opacity } else { 1.0 });
        }
    }
}

fn states(ends: &Ends) -> impl Fn(Stage) -> State + use<> {
    let (pivot, group, menu) = (ends.pivot, ends.collapsed.frame, ends.expanded.frame);
    let (group_radius, group_scale, menu_radius) =
        (ends.collapsed.corner_radius, ends.collapsed.scale, ends.expanded.corner_radius);
    // As UiUi does it: a lower limit above the upper one wins.
    fn clamp(value: f64, low: f64, high: f64) -> f64 {
        value.min(high).max(low)
    }
    let centered = |at: Point, side: f64| {
        let round = |center: f64| (center - side / 2.0).round() + side / 2.0;
        point(round(at.x), round(at.y))
    };
    let within = move |at: Point, area: Rect, x: f64, y: f64| {
        point(clamp(at.x, area.min_x() + x, area.max_x() - x), clamp(at.y, area.min_y() + y, area.max_y() - y))
    };
    move |stage| {
        let on_group = within(pivot.center(), group, pivot.size.width / 2.0, pivot.size.height / 2.0);
        let side = group.size.shorter_side();
        let (kind, center, extent, scale, radius, item, tracked) = match stage {
            Stage::Pivot => {
                let width = menu.size.width;
                let scale = pivot.size.height * 0.5 / width.max(menu.size.height);
                let center = centered(on_group, width);
                (Kind::Pivot, center, size(width, width), scale, width / 2.0, pivot.size, Some(group.center()))
            }
            Stage::Source => (Kind::Group, group.center(), group.size, group_scale, group_radius, group.size, None),
            Stage::CollapsedSource => {
                (Kind::Group, centered(on_group, side), size(side, side), 1.0, side / 2.0, group.size, None)
            }
            Stage::Quarter => {
                let (from, to) = (pivot.center(), menu.center());
                let part = |from: f64, to: f64| from + (to - from) * COLLAPSED_RATIO;
                let inset = side * COLLAPSED_RATIO * 0.5;
                let center = within(point(part(from.x, to.x), part(from.y, to.y)), menu, inset, inset);
                let center = centered(center, side);
                (Kind::Pivot, center, size(side, side), COLLAPSED_RATIO, side / 2.0, pivot.size, None)
            }
            Stage::Overrounded => (Kind::Menu, menu.center(), menu.size, 1.0, menu.size.width, menu.size, None),
            Stage::Menu => (Kind::Menu, menu.center(), menu.size, 1.0, menu_radius, menu.size, None),
        };
        State { stage, kind, center, size: extent, scale, radius, item, tracked }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    FullyExpand,
    MenuKickReturn,
    GroupKickReturn,
    LensOff,
    UnionOff,
}

pub(crate) struct LiquidMorph {
    ends: Ends,
    expanding: bool,
    time: f64,
    /// Ordered by time.
    steps: Vec<(f64, Step)>,
    menu: Blob,
    group: Blob,
    lens_amount: Channel,
    lens_blur: Channel,
    lens_height: Channel,
    lens_scale: Channel,
    union: Channel,
    display_scale: f64,
    container: Size,
    menu_opacity: f64,
    layer: Layer,
    layer_filters: Option<(f64, f64)>,
    blobs: Layer,
    field: SdfLayer,
    elements: [SdfElementLayer; 2],
}

impl LiquidMorph {
    /// Starts to grow, or to shrink, from rest.
    pub fn new(ends: Ends, expanding: bool, host: Pull, container: Size, display_scale: f64) -> Self {
        let at = states(&ends);
        let menu = Blob::new(at(if expanding { Stage::Pivot } else { Stage::Menu }));
        let group = Blob::new(at(if expanding { Stage::Source } else { Stage::Quarter }));
        let (layer, blobs, field) = (Layer::new(), Layer::new(), SdfLayer::new());
        blobs.add_sublayer(&group.layer);
        blobs.add_sublayer(&menu.layer);
        layer.add_sublayer(&blobs);
        field.set_draws_in_parent(false);
        let elements = std::array::from_fn(|_| {
            let element = SdfElementLayer::new();
            element.set_ovalization(0.5);
            element.set_corner_curve(CornerCurve::Continuous);
            field.add_sublayer(&element);
            element
        });
        layer.add_sublayer(&field);
        let mut morph = Self {
            ends,
            expanding,
            time: 0.0,
            steps: Vec::new(),
            menu,
            group,
            lens_amount: Channel::at(LENS_LEAST),
            lens_blur: Channel::at(0.0),
            lens_height: Channel::at(20.0),
            lens_scale: Channel::at(1.0),
            union: Channel::at(0.0),
            display_scale,
            container,
            menu_opacity: 1.0,
            layer,
            layer_filters: None,
            blobs,
            field,
            elements,
        };
        morph.start(false, host);
        morph
    }

    pub fn layer(&self) -> &Layer {
        &self.layer
    }

    /// The menu's blob, then the group's.
    pub fn shapes(&self) -> [Shape; 2] {
        [self.menu.shape(), self.group.shape()]
    }

    /// How soft the outline of both shapes together is.
    pub fn union_radius(&self) -> f64 {
        self.union.value()
    }

    /// Turns around from where everything is now.
    pub fn turn(&mut self, ends: Ends, expanding: bool, host: Pull) {
        self.ends = ends;
        if self.expanding == expanding {
            self.aim_again();
        } else {
            self.expanding = expanding;
            self.start(true, host);
        }
    }

    pub fn set_container(&mut self, container: Size, display_scale: f64) {
        self.display_scale = display_scale;
        if self.container != container {
            self.container = container;
            self.update();
        }
    }

    /// How much of the expanded item's contents is seen, on top of the crossfade of the morph.
    pub fn set_menu_opacity(&mut self, opacity: f64) {
        self.menu_opacity = opacity;
    }

    /// New places for the same direction.
    pub fn set_ends(&mut self, ends: Ends) {
        if self.ends != ends {
            self.ends = ends;
            self.aim_again();
        }
    }

    /// Moves all of it at once. The springs don't notice.
    pub fn carry(&mut self, by: Point) {
        for frame in [&mut self.ends.collapsed.frame, &mut self.ends.expanded.frame, &mut self.ends.pivot] {
            *frame = frame.offset(by);
        }
        self.menu.carry(by);
        self.group.carry(by);
        self.update();
    }

    fn aim_again(&mut self) {
        let at = states(&self.ends);
        for blob in [&mut self.menu, &mut self.group] {
            blob.animate(at(blob.state.stage), blob.how, None);
            blob.track();
        }
        self.update();
    }

    fn start(&mut self, was_running: bool, host: Pull) {
        self.time = 0.0;
        self.steps.clear();
        let host = Some(Write::Pulled(host));
        if self.expanding {
            if was_running {
                self.aim(Stage::Pivot, Stage::Source, RETURN_TO_SOURCE, host);
            }
            self.aim(Stage::Pivot, Stage::CollapsedSource, COLLAPSE_SOURCE, host);
            self.aim(Stage::Overrounded, Stage::Quarter, EJECT, host);
            let kick = self.kick(MENU_KICK);
            write(&mut self.menu.kick, kick, Write::Pulled(KICK_RISE));
            self.steps.extend([
                (0.1 * SPEED, Step::FullyExpand),
                (0.1 * SPEED, Step::MenuKickReturn),
                (0.12 * SPEED, Step::LensOff),
                (0.3 * SPEED, Step::UnionOff),
            ]);
        } else {
            self.aim(Stage::Menu, Stage::Quarter, ABSORB, host);
            self.aim(Stage::Pivot, Stage::Source, ABSORB, host);
            let kick = self.kick(MENU_KICK);
            write(&mut self.menu.kick, kick, Write::Pulled(KICK_RISE));
            let kick = self.kick(GROUP_KICK);
            write(&mut self.group.kick, kick, Write::Pulled(ABSORB));
            self.steps.extend([
                (0.1 * SPEED, Step::MenuKickReturn),
                (0.1 * SPEED, Step::LensOff),
                (0.1 * SPEED, Step::UnionOff),
                (0.15 * SPEED, Step::GroupKickReturn),
            ]);
        }
        self.bend(true);
        write(&mut self.union, UNION_RADIUS, Write::Pulled(UNION_RISE));
        self.menu.track();
        self.group.track();
        self.update();
    }

    fn aim(&mut self, menu: Stage, group: Stage, pull: Pull, host: Option<Write>) {
        let at = states(&self.ends);
        self.menu.animate(at(menu), Write::Pulled(pull), host);
        self.group.animate(at(group), Write::Pulled(pull), host);
    }

    /// How far a blob is thrown along the way it opens.
    fn kick(&self, base: f64) -> f64 {
        let part = ((self.ends.expanded.frame.size.height - 60.0) / 140.0).clamp(0.5, 1.0);
        (2.0 * self.ends.anchor_y - 1.0) * base * part
    }

    fn bend(&mut self, on: bool) {
        let menu = self.ends.expanded.frame.size;
        let side = if self.expanding { menu.shorter_side() } else { self.ends.collapsed.frame.size.shorter_side() };
        let strength = if on { (side / LENS_FULL_SIDE).min(1.0) } else { 0.0 };
        let lens = Write::Pulled(match (on, self.expanding) {
            (true, true) => EJECT,
            (true, false) => ABSORB,
            (false, true) => LENS_OFF_GROWING,
            (false, false) => LENS_OFF_SHRINKING,
        });
        write(&mut self.lens_height, LENS_BEND * strength, lens);
        write(&mut self.lens_amount, (-LENS_BEND * strength).min(LENS_LEAST), lens);
        let blur = Write::Pulled(if on { BLUR_IN } else { BLUR_OUT });
        let scale = 1.65 + (1.2 - 1.65) * ((menu.height - 215.0) / 305.0).clamp(0.0, 1.0);
        write(&mut self.lens_blur, if on { LENS_BLUR } else { 0.0 }, blur);
        write(&mut self.lens_scale, if on { scale } else { 1.0 }, blur);
    }

    fn take(&mut self, step: Step) {
        let home = Write::Pulled(if self.expanding { EJECT } else { ABSORB });
        match step {
            Step::FullyExpand => self.aim(Stage::Menu, Stage::Quarter, EJECT, None),
            Step::MenuKickReturn => write(&mut self.menu.kick, 0.0, home),
            Step::GroupKickReturn => write(&mut self.group.kick, 0.0, home),
            Step::LensOff => self.bend(false),
            Step::UnionOff => write(&mut self.union, 0.0, Write::Pulled(UNION_RETURN)),
        }
    }

    /// Returns whether it goes on. A step that falls due takes effect in the next frame.
    pub fn advance(&mut self, time: f64) -> bool {
        let pixel = 1.0 / (self.display_scale * self.display_scale);
        let mut moves = self.menu.advance(time, pixel);
        moves |= self.group.advance(time, pixel);
        moves |= self.lens_amount.advance(time, COARSE);
        moves |= self.lens_height.advance(time, COARSE);
        moves |= self.lens_blur.advance(time, pixel);
        moves |= self.lens_scale.advance(time, FINE);
        moves |= self.union.advance(time, pixel);
        self.time += time;
        while let Some(&(due, step)) = self.steps.first()
            && due <= self.time + 1e-12
        {
            self.steps.remove(0);
            self.take(step);
            moves = true;
        }
        self.menu.track();
        self.group.track();
        self.update();
        moves || !self.steps.is_empty()
    }

    /// Whether it looks like the button it went back into. The last springs come to rest much later, and
    /// what is left of the menu is inside of the button by then.
    pub fn is_home(&self) -> bool {
        let [menu, group] = self.shapes().map(|shape| shape.rect);
        !self.expanding
            && self.steps.is_empty()
            && self.group.is_near()
            && self.menu.destinations.iter().all(|destination| destination.progress.is_near(0.01))
            && group.contains(menu.origin)
            && group.contains(point(menu.max_x(), menu.max_y()))
            && self.lens_blur.is_near(0.2)
            && self.lens_scale.is_near(0.003)
            && self.lens_amount.is_near(0.5)
            && self.union.is_near(0.5)
    }

    fn update(&mut self) {
        let whole = Rect::from_size(self.container);
        self.layer.set_frame(whole);
        self.menu.update(&self.ends, self.menu_opacity);
        self.group.update(&self.ends, self.menu_opacity);
        let [menu, group] = self.shapes();
        let scale = self.lens_scale.value();
        let (middle, center) = (whole.center(), menu.rect.center());
        self.blobs.set_frame(whole);
        self.blobs.set_transform(
            Affine::translation((1.0 - scale) * (center.x - middle.x), (1.0 - scale) * (center.y - middle.y))
                .after(Affine::scale(scale, scale)),
        );
        self.field.set_frame(whole);
        self.field.set_gaussian_radius(self.union_radius());
        self.field.set_effect(SdfEffect::Displacement {
            height: self.lens_height.value(),
            curvature: 1.0,
            angle: 0.0,
            mask_offset: 0.0,
        });
        for (element, shape) in self.elements.iter().zip([menu, group]) {
            let extent = size(shape.rect.size.width.max(0.0), shape.rect.size.height.max(0.0));
            element.set_frame(Rect { origin: shape.rect.origin, size: extent });
            element.set_corner_radius(shape.corner_radius.clamp(0.0, extent.shorter_side() / 2.0));
        }
        let blur = self.lens_blur.value().max(0.0);
        let amount = self.lens_amount.value();
        if self.layer_filters != Some((blur, amount)) {
            self.layer_filters = Some((blur, amount));
            let mut filters = Vec::with_capacity(usize::from(blur > 0.0) + 1);
            if blur > 0.0 {
                filters.push(Filter::Blur { radius: blur });
            }
            filters.push(Filter::Displacement { amount, map: (*self.field).clone() });
            self.layer.set_filters(filters);
        }
    }
}
