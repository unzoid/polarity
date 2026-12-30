//! Things that come, go and change places without a jump. The springs are those measured in the wallet
//! [Family](https://family.co).

use crate::animation::{Animated, Spring, ease};
use crate::colors::DynamicColor;
use crate::control::Environment;
use gpui::{
    AnyElement, App, Bounds, ContentMask, Element, ElementId, GlobalElementId, InspectorElementId, IntoElement,
    LayoutId, Painted, Pixels, Refineable as _, Size, Style, StyleRefinement, Styled, Window, point as at, px,
    relative,
};
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher as _};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;
use uiui_render::color::Color;
use uiui_render::geometry::{Affine, Point, point, rect};
use uiui_render::layer::{Capture, Contents, Dust, Layer};
use uiui_render::{capture, capture_over, paint, sees_behind};

/// How long something takes to go, and to come. Both begin at once.
pub const GOES: f64 = 0.14;
pub const COMES: f64 = 0.17;
/// How long a page takes to become another one.
pub const CROSSES: f64 = 0.14;

/// What opens, as a tray does.
pub fn opens() -> Spring {
    Spring::from_response(0.22, 0.88)
}

/// Places and sizes.
pub fn moves() -> Spring {
    Spring::from_response(0.26, 0.9)
}

/// Large things, and long ways.
pub fn travels() -> Spring {
    Spring::from_response(0.37, 0.94)
}

/// How much is seen of the page before and of the next one, so many seconds after it was turned. It is one in all,
/// so nothing gets brighter or darker than it is on one of the two.
pub fn crossing(time: f64) -> [f64; 2] {
    let come = ease((time / CROSSES).clamp(0.0, 1.0));
    [1.0 - come, come]
}

/// From here on a way is a long one.
const LONG: f64 = 260.0;
/// How much smaller something is as it comes, and how far its edges move for that at most.
const SMALLER: f64 = 0.05;
const REACH: f64 = 10.0;
/// What is drawn around an element, as a ring is, if nothing else is said.
const AROUND: f32 = 16.0;

/// Lays its items out as a `div` does. One that is new fades in, one that is gone fades out where it
/// was, the others glide to where they are now, and the whole takes its new size on the way. What an
/// item is goes by its key. Something else in the same place is an item with another key.
pub struct Flow {
    id: ElementId,
    style: StyleRefinement,
    items: Vec<(ElementId, AnyElement)>,
    hugs: Option<f64>,
    way: Point,
    returns: bool,
    crosses: bool,
    keeps_size: bool,
    turn: Option<u64>,
    held: Option<(ElementId, Pixels)>,
    dissolves: Option<ElementId>,
    beyond: f32,
}

/// A column, unless it is told to be something else.
pub fn flow(id: impl Into<ElementId>) -> Flow {
    let style = StyleRefinement::default().flex().flex_col();
    Flow {
        id: id.into(),
        style,
        items: Vec::new(),
        hugs: None,
        way: Point::default(),
        returns: false,
        crosses: false,
        keeps_size: false,
        turn: None,
        held: None,
        dissolves: None,
        beyond: AROUND,
    }
}

impl Flow {
    pub fn item(mut self, key: impl Into<ElementId>, element: impl IntoElement) -> Self {
        self.items.push((key.into(), element.into_any_element()));
        self
    }

    pub fn items<K: Into<ElementId>, E: IntoElement>(mut self, items: impl IntoIterator<Item = (K, E)>) -> Self {
        self.items.extend(items.into_iter().map(|(key, element)| (key.into(), element.into_any_element())));
        self
    }

    /// Only as wide as its items. While that changes, the part `anchor` of the way from where rows begin stays.
    pub fn hugs(mut self, anchor: f64) -> Self {
        self.hugs = Some(anchor);
        self
    }

    /// Where new items come from, seen from their place. What is gone leaves the other way.
    pub fn way(mut self, x: f64, y: f64) -> Self {
        self.way = point(x, y);
        self
    }

    /// Items come from there and go back there, as what is shown for a while does.
    pub fn comes_from(self, x: f64, y: f64) -> Self {
        Self { returns: true, ..self.way(x, y) }
    }

    /// There is one item that fills all of it, as a page does. Another one is mixed with it, each with the ground
    /// it lies on. Two pages that are both half seen would let the ground through, or show the light of both.
    pub fn crosses(mut self) -> Self {
        self.crosses = true;
        self
    }

    /// The size is that of the items at once, as something else moves with it.
    pub fn keeps_size(mut self) -> Self {
        self.keeps_size = true;
        self
    }

    /// The item that is held, as with the mouse, and where its upper edge is in the window. It stays above the
    /// others until it is let go and back in its place.
    pub fn holds(mut self, held: Option<(impl Into<ElementId>, Pixels)>) -> Self {
        self.held = held.map(|(key, top)| (key.into(), top));
        self
    }

    /// How far beyond their edges the items draw, as cards with a large shadow do.
    pub fn draws_beyond(mut self, beyond: f32) -> Self {
        self.beyond = beyond;
        self
    }

    /// If the item with this key goes, it turns to dust that is carried off above the others. That is for what the
    /// user took away. The others close the gap once the dust gets thin.
    pub fn dissolves(mut self, key: Option<impl Into<ElementId>>) -> Self {
        self.dissolves = key.map(Into::into);
        self
    }

    /// For a part of a longer list that is scrolled, where items come and go all the time. Only when `turn`
    /// is another one, such as after it was sorted, are the changes seen.
    pub fn turns_with(mut self, turn: impl Hash) -> Self {
        let mut hasher = DefaultHasher::new();
        turn.hash(&mut hasher);
        self.turn = Some(hasher.finish());
        self
    }
}

impl Styled for Flow {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

/// How an item is seen on its way.
#[derive(Clone, Debug, Default)]
struct Pose {
    x: Animated,
    y: Animated,
    /// How far it has come, from 0 to 1.
    here: f64,
    is_far: bool,
    is_held: bool,
    is_above: bool,
    /// There is glass on it. It then comes over what is really behind it, and so does not get smaller.
    is_glass: bool,
    /// It came, and what is below it may not have made room yet. How far down it is seen until then.
    is_new: bool,
    edge: Option<Pixels>,
    picture: Option<Rc<Capture>>,
}

impl Pose {
    fn rests(&self) -> bool {
        !self.is_held && self.here >= 1.0 && self.x == Animated::default() && self.y == Animated::default()
    }

    fn turn(&mut self, x: f64, y: f64) {
        self.x.value += x;
        self.y.value += y;
        self.is_far = self.x.value.hypot(self.y.value) > LONG;
    }

    /// Is `y` below its place for as long as it is held.
    fn hold(&mut self, y: Option<f64>) {
        self.is_held = y.is_some();
        if let Some(y) = y {
            (self.x, self.y) = (Animated::default(), Animated { value: y, ..Animated::default() });
            (self.here, self.is_above, self.is_far) = (1.0, true, false);
        }
    }

    fn advance(&mut self, time: f64, comes: f64) {
        if self.is_held {
            return;
        }
        let spring = if self.is_far { travels() } else { moves() };
        for way in [&mut self.x, &mut self.y] {
            way.advance(spring, time);
            way.settle(0.05, 1.0);
        }
        self.here = (self.here + time / comes).min(1.0);
        if self.rests() {
            *self = Self { here: 1.0, is_glass: self.is_glass, is_new: self.is_new, ..Self::default() };
        }
    }
}

struct Seen {
    key: ElementId,
    /// Seen from the point of the flow that stays, which is its corner if nothing else is said.
    rest: Bounds<Pixels>,
    pose: Pose,
    painted: Option<Painted>,
}

/// An item that is not there any more.
struct Gone {
    picture: Rc<Capture>,
    /// How much of each place in the picture is the item, when what was behind it is there too.
    shape: Option<Rc<Capture>>,
    place: Bounds<Pixels>,
    /// What was below it, and may come up to where it was.
    below: Option<ElementId>,
    part: f64,
    way: Point,
    crosses: bool,
    /// It turns to this dust.
    dust: Option<u32>,
}

struct Leaves {
    key: ElementId,
    below: Option<ElementId>,
    painted: Painted,
    place: Bounds<Pixels>,
    is_glass: bool,
}

#[derive(Default)]
struct State {
    was_seen: bool,
    turn: Option<u64>,
    seen: Vec<Seen>,
    /// What went in this frame, and where it was painted in the one before.
    leaves: Vec<Leaves>,
    gone: Vec<Gone>,
    /// The size it had, and while that changes also the one it has on the way.
    was: Size<Pixels>,
    size: Option<[Animated; 2]>,
    /// Where the point is that stays, and where it was a frame before.
    corner: gpui::Point<Pixels>,
    left: gpui::Point<Pixels>,
    last: Option<Instant>,
    /// How long the others stay where they are, so that something turns to dust on an empty ground.
    waits: f64,
}

pub struct Laid {
    inner: LayoutId,
    items: Vec<LayoutId>,
    has_turned: bool,
    style: Style,
}

/// Two items with one key would each take the other for the one that was there before, in every frame.
fn tell_apart(items: &mut [(ElementId, AnyElement)]) {
    if items.len() <= 16 {
        let has_dup = items.iter().enumerate().any(|(i, (key, _))| items[..i].iter().any(|(prev, _)| prev == key));
        if !has_dup {
            return;
        }
    }
    let mut known: HashMap<ElementId, usize> = HashMap::with_capacity(items.len());
    for (key, _) in items {
        let count = known.entry(key.clone()).or_default();
        *count += 1;
        if *count > 1 {
            *key = ElementId::NamedChild(Arc::new(key.clone()), format!("again {count}").into());
        }
    }
}

fn wide(size: Size<Pixels>) -> [f64; 2] {
    [size.width, size.height].map(|side| f32::from(side).into())
}

/// On whole pixels, and not smaller.
fn around(bounds: Bounds<Pixels>, window: &Window) -> Bounds<Pixels> {
    let scale = window.scale_factor();
    let down = |v: Pixels| px((f32::from(v) * scale + 0.01).floor() / scale);
    let up = |v: Pixels| px((f32::from(v) * scale - 0.01).ceil() / scale);
    let (first, last) = (bounds.origin, bounds.bottom_right());
    Bounds::from_corners(at(down(first.x), down(first.y)), at(up(last.x), up(last.y)))
}

fn seen_part(bounds: Bounds<Pixels>, beyond: f32, window: &Window) -> Bounds<Pixels> {
    let whole = Bounds::new(Default::default(), window.viewport_size());
    around(bounds.dilate(px(beyond)).intersect(&whole), window).intersect(&whole)
}

fn shown(picture: &Rc<Capture>, size: Size<Pixels>) -> Layer {
    let [width, height] = wide(size);
    let layer = Layer::new();
    layer.set_bounds(rect(0.0, 0.0, width, height));
    layer.set_position(point(width / 2.0, height / 2.0));
    layer.set_contents(Contents::Capture(picture.clone()));
    layer
}

/// Matches each item key to the first unused index in `before` (O(n) for large lists, zero-alloc for small ones).
fn match_before(before: &[Seen], items: &[(ElementId, AnyElement)]) -> Vec<Option<usize>> {
    if before.len() <= 16 {
        let mut used = [false; 16];
        return items
            .iter()
            .map(|(key, _)| {
                let at = before.iter().enumerate().position(|(i, seen)| !used[i] && seen.key == *key)?;
                used[at] = true;
                Some(at)
            })
            .collect();
    }
    let mut heads: HashMap<&ElementId, usize> = HashMap::with_capacity(before.len());
    let mut next = vec![None; before.len()];
    for i in (0..before.len()).rev() {
        next[i] = heads.insert(&before[i].key, i);
    }
    items
        .iter()
        .map(|(key, _)| {
            let head = heads.get_mut(key)?;
            let at = *head;
            if let Some(after) = next[at] {
                *head = after;
            } else {
                heads.remove(key);
            }
            Some(at)
        })
        .collect()
}

impl State {
    /// Takes note of what is there now. The items that stayed begin where they were.
    fn turn(&mut self, items: &[(ElementId, AnyElement)], rests: &[Bounds<Pixels>], way: Point) {
        let before = std::mem::take(&mut self.seen);
        let matches = match_before(&before, items);
        let mut slots: Vec<Option<Seen>> = before.into_iter().map(Some).collect();
        self.seen = items
            .iter()
            .zip(rests)
            .zip(matches)
            .map(|(((key, _), rest), found)| {
                if let Some(at) = found
                    && let Some(mut seen) = slots[at].take()
                {
                    let [x, y] =
                        [seen.rest.origin.x - rest.origin.x, seen.rest.origin.y - rest.origin.y].map(f32::from);
                    seen.pose.turn(x.into(), y.into());
                    return Seen { rest: *rest, ..seen };
                }
                let mut pose = Pose { is_new: true, ..Pose::default() };
                pose.turn(way.x, way.y);
                Seen { key: key.clone(), rest: *rest, pose, painted: None }
            })
            .collect();
        for seen in slots.into_iter().flatten() {
            if let Some(painted) = seen.painted {
                let offset = at(px(seen.pose.x.value as f32), px(seen.pose.y.value as f32));
                let place = Bounds::new(seen.rest.origin + offset, seen.rest.size);
                let below = self.below(place, |other| other.top()).map(|(other, _)| other.key.clone());
                self.leaves.push(Leaves { key: seen.key, below, painted, place, is_glass: seen.pose.is_glass });
            }
        }
    }

    /// Takes note of what is there now, as if it had always been.
    fn scroll(&mut self, items: &[(ElementId, AnyElement)], rests: &[Bounds<Pixels>]) {
        let before = std::mem::take(&mut self.seen);
        let matches = match_before(&before, items);
        let mut slots: Vec<Option<Seen>> = before.into_iter().map(Some).collect();
        let mut by = None;
        self.seen = items
            .iter()
            .zip(rests)
            .zip(matches)
            .map(|(((key, _), rest), found)| match found.and_then(|at| slots[at].take()) {
                Some(seen) => {
                    by.get_or_insert(rest.origin - seen.rest.origin);
                    Seen { rest: *rest, ..seen }
                }
                None => {
                    Seen { key: key.clone(), rest: *rest, pose: Pose { here: 1.0, ..Pose::default() }, painted: None }
                }
            })
            .collect();
        self.follow(by);
    }

    /// The dust goes along when the others are scrolled. Nothing else is there for so long.
    fn follow(&mut self, by: Option<gpui::Point<Pixels>>) {
        for gone in self.gone.iter_mut().filter(|gone| gone.dust.is_some()) {
            gone.place.origin += by.unwrap_or_default();
        }
    }

    /// Goes on by `time`. Returns whether anything moves.
    fn advance(&mut self, time: f64, comes: f64) -> bool {
        for gone in &mut self.gone {
            gone.part += time / gone.lasts(comes);
        }
        self.gone.retain(|gone| gone.part < 1.0);
        let waited = time.min(self.waits);
        self.waits -= waited;
        let time = time - waited;
        for seen in &mut self.seen {
            seen.pose.advance(time, comes);
        }
        if let Some(size) = &mut self.size {
            let mut is_on_its_way = false;
            for side in size {
                side.advance(moves(), time);
                is_on_its_way |= side.settle(0.3, 20.0);
            }
            if !is_on_its_way {
                self.size = None;
            }
        }
        self.size.is_some()
            || !self.gone.is_empty()
            || !self.leaves.is_empty()
            || self.seen.iter().any(|seen| !seen.pose.is_held && !seen.pose.rests())
    }
}

impl Seen {
    /// Where its upper edge is now.
    fn top(&self) -> Pixels {
        self.rest.top() + px(self.pose.y.value as f32)
    }
}

impl State {
    /// What was there before and is the next one below `place` by its `top`, without going to the side.
    fn below(&self, place: Bounds<Pixels>, top: impl Fn(&Seen) -> Pixels) -> Option<(&Seen, Pixels)> {
        let near = px(0.5);
        let below = self.seen.iter().filter(|other| {
            top(other) >= place.bottom() - near
                && px(other.pose.x.value as f32).abs() < near
                && !other.pose.is_new
                && !other.pose.is_held
                && other.rest.left() < place.right()
                && other.rest.right() > place.left()
        });
        below.map(|other| (other, top(other))).reduce(|one, other| if other.1 < one.1 { other } else { one })
    }

    /// How far down something is seen that came to `place`, until what is below it has made room.
    fn edge(&self, place: Bounds<Pixels>) -> Option<Pixels> {
        let (below, rest) = self.below(place, |other| other.rest.top())?;
        Some(below.top()).filter(|top| *top < rest - px(0.5))
    }

    /// The same for something that is gone, until what was below it has taken its room.
    fn edge_of_gone(&self, gone: &Gone) -> Option<Pixels> {
        let below = gone.below.as_ref()?;
        self.seen.iter().find(|seen| seen.key == *below).map(Seen::top)
    }

    /// Paints the one page there is, or a mix of it and what was seen before.
    fn cross(
        &mut self,
        area: Bounds<Pixels>,
        corner: gpui::Point<Pixels>,
        window: &mut Window,
        draw: impl FnOnce(&mut Window),
    ) {
        for Leaves { painted, .. } in std::mem::take(&mut self.leaves) {
            let picture = Rc::new(Capture::default());
            // A page that was not all there yet is painted again with what was still seen below it.
            if !area.is_empty()
                && window.with_full_opacity(|window| {
                    capture_over(&picture, area, window, |window| window.paint_again(painted))
                })
            {
                let place = area - corner;
                let way = Point::default();
                let (part, below) = (0.0, None);
                self.gone = vec![Gone { picture, shape: None, place, below, part, way, crosses: true, dust: None }];
            }
        }
        let [seen] = self.seen.as_mut_slice() else { return };
        let painted = seen.painted.expect("it was prepainted");
        window.paint_kept(painted, |window| {
            let Some(gone) = self.gone.last().filter(|_| !area.is_empty()) else { return draw(window) };
            let picture = seen.pose.picture.get_or_insert_default().clone();
            window.with_full_opacity(|window| capture_over(&picture, area, window, draw));
            let visible = window.content_mask().bounds;
            paint(&shown(&gone.picture, gone.place.size), corner + gone.place.origin, visible, window);
            let layer = shown(&picture, area.size);
            layer.set_opacity(ease(seen.pose.here));
            paint(&layer, area.origin, visible, window);
        });
    }
}

impl Element for Flow {
    type RequestLayoutState = Laid;
    /// Whether the height changes, so that what is outside is not seen.
    type PrepaintState = bool;

    fn id(&self) -> Option<ElementId> {
        Some(self.id.clone())
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        id: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Laid) {
        tell_apart(&mut self.items);
        let mut style = Style::default();
        style.refine(&self.style);
        let items: Vec<_> = window.with_text_style(style.text_style().cloned(), |window| {
            let laid = self.items.iter_mut();
            laid.map(|(key, item)| window.with_id(key.clone(), |window| item.request_layout(window, cx))).collect()
        });
        // What it is to its parent, and what it is to its items.
        let mut outer = Style {
            physical: style.physical,
            position: style.position,
            inset: style.inset.clone(),
            margin: style.margin.clone(),
            flex_grow: style.flex_grow,
            flex_shrink: style.flex_shrink,
            flex_basis: style.flex_basis.clone(),
            align_self: style.align_self,
            min_size: style.min_size.clone(),
            max_size: style.max_size.clone(),
            size: style.size.clone(),
            ..Style::default()
        };
        let mut inner = style.clone();
        inner.position = gpui::Position::Relative;
        (inner.inset, inner.margin) = (Style::default().inset, Style::default().margin);
        (inner.flex_grow, inner.flex_shrink, inner.flex_basis, inner.align_self) =
            (0.0, 0.0, Style::default().flex_basis, None);
        (inner.min_size.width, inner.max_size.width) =
            (Style::default().min_size.width, Style::default().max_size.width);
        if self.hugs.is_none() {
            outer.flex_direction = gpui::FlexDirection::Column;
            inner.size.width = relative(1.0).into();
            if self.keeps_size {
                // Its height can also come from the edges it is held at.
                inner.flex_grow = 1.0;
            }
        } else {
            outer.align_items = Some(gpui::AlignItems::Start);
        }
        outer.display = gpui::Display::Flex;
        let is_still = cx.reduce_motion();
        let (own, turn, hugs, keeps_size) = (&self.items, self.turn, self.hugs.is_some(), self.keeps_size);
        let has_turned = window.with_element_state_mut::<State, _>(id.expect("a flow has an id"), |state, _| {
            let state = state.get_or_insert_default();
            if !state.was_seen {
                return false;
            }
            let has_turned =
                turn != state.turn || !own.iter().map(|(key, _)| key).eq(state.seen.iter().map(|seen| &seen.key));
            if is_still || keeps_size {
                state.size = None;
            } else if has_turned && state.size.is_none() {
                state.size = Some(wide(state.was).map(Animated::at));
            }
            if let Some([width, height]) = state.size {
                outer.size.height = px(height.value.max(0.0) as f32).into();
                outer.min_size.height = px(0.0).into();
                if hugs {
                    outer.size.width = px(width.value.max(0.0) as f32).into();
                    (outer.flex_shrink, outer.min_size.width) = (0.0, px(0.0).into());
                }
            }
            has_turned
        });
        let inner = window.request_layout(inner, items.iter().copied(), cx);
        (window.request_layout(outer, [inner], cx), Laid { inner, items, has_turned, style })
    }

    fn prepaint(
        &mut self,
        id: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        laid: &mut Laid,
        window: &mut Window,
        cx: &mut App,
    ) -> bool {
        let natural = window.layout_bounds(laid.inner);
        let mut anchor = self.hugs.unwrap_or(0.0) as f32;
        if window.is_right_to_left() {
            (anchor, self.way.x) = (1.0 - anchor, -self.way.x);
        }
        let scale = window.scale_factor();
        let round = |v: Pixels| px((f32::from(v) * scale).round() / scale);
        let corner = at(round(bounds.left() + bounds.size.width * anchor), natural.top());
        // The items grow out of the point that stays, wherever the layout has them now.
        let shift = at(corner.x - round(natural.size.width * anchor) - natural.left(), px(0.0));
        let rests: Vec<_> = laid.items.iter().map(|item| window.layout_bounds(*item) + shift - corner).collect();
        let (now, is_still) = (cx.background_executor().now(), cx.reduce_motion());
        let has_turned = std::mem::take(&mut laid.has_turned);
        window.with_element_state_mut::<State, _>(id.expect("a flow has an id"), |slot, window| {
            let state = slot.as_mut().expect("it was laid out");
            let is_new = !std::mem::replace(&mut state.was_seen, true);
            let is_scrolled = !is_new && self.turn.is_some() && state.turn == self.turn;
            state.turn = self.turn;
            if has_turned && is_scrolled {
                state.scroll(&self.items, &rests);
            } else if is_new || has_turned {
                state.turn(&self.items, &rests, if is_new { Point::default() } else { self.way });
                if is_new || is_still {
                    state.leaves.clear();
                    state.seen.iter_mut().for_each(|seen| seen.pose = Pose { here: 1.0, ..Pose::default() });
                }
                if state.leaves.iter().any(|gone| self.dissolves.as_ref() == Some(&gone.key)) {
                    state.waits = Dust::THINS;
                }
            } else {
                state.follow(rests.first().zip(state.seen.first()).map(|(rest, seen)| rest.origin - seen.rest.origin));
                for (seen, rest) in state.seen.iter_mut().zip(&rests) {
                    seen.rest = *rest;
                }
            }
            for seen in &mut state.seen {
                let held = self.held.as_ref().filter(|(key, _)| *key == seen.key);
                let below = |top: Pixels| f64::from(f32::from(top - corner.y));
                let last = f64::from(f32::from(natural.size.height - seen.rest.size.height)).max(0.0);
                seen.pose
                    .hold(held.map(|(_, top)| within(below(*top), last) - f64::from(f32::from(seen.rest.origin.y))));
                if is_still && !seen.pose.is_held {
                    seen.pose = Pose { here: 1.0, ..Pose::default() };
                }
            }
            if let Some(size) = &mut state.size {
                for (side, natural) in size.iter_mut().zip(wide(natural.size)) {
                    side.target = natural;
                }
            }
            let time = state
                .last
                .filter(|_| !has_turned)
                .map_or(0.0, |last| now.saturating_duration_since(last).as_secs_f64().min(0.05));
            let moves = state.advance(time, if self.crosses { CROSSES } else { COMES });
            state.last = moves.then_some(now);
            if moves {
                window.request_animation_frame();
            }
            state.was = bounds.size;
            (state.left, state.corner) = (state.corner, corner);
            let clips = state.size.is_some_and(|[_, height]| (height.target - height.value).abs() > 0.5);
            window.with_text_style(laid.style.text_style().cloned(), |window| {
                window.with_content_mask(clips.then(|| clip(bounds)), |window| {
                    for ((key, item), seen) in lowest_first(&mut self.items, &mut state.seen) {
                        let [x, y] = [&seen.pose.x, &seen.pose.y].map(|way| round(px(way.value as f32)));
                        let (painted, ()) = window.prepaint_kept(|window| {
                            window.with_element_offset(shift + at(x, y), |window| {
                                window.with_id(key.clone(), |window| item.prepaint(window, cx))
                            });
                        });
                        seen.painted = Some(painted);
                    }
                });
            });
            clips
        })
    }

    fn paint(
        &mut self,
        id: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        laid: &mut Laid,
        clips: &mut bool,
        window: &mut Window,
        cx: &mut App,
    ) {
        let ground = DynamicColor::SYSTEM_BACKGROUND.resolve(Environment::of(window, cx).appearance);
        let (items, dissolves, beyond) = (&mut self.items, self.dissolves.as_ref(), self.beyond);
        let way = if self.returns { point(-self.way.x, -self.way.y) } else { self.way };
        let text = laid.style.text_style().cloned();
        // What is beyond the edges of a sheet that slides is not part of the item.
        let mask = window.content_mask().bounds;
        window.with_element_state_mut::<State, _>(id.expect("a flow has an id"), |state, window| {
            let state = state.as_mut().expect("it was prepainted");
            let (left, corner) = (state.left, state.corner);
            if self.crosses
                && let [(key, item)] = items.as_mut_slice()
            {
                let area = seen_part(bounds, beyond, window);
                return window.with_text_style(text, |window| {
                    let draw = |window: &mut Window| window.with_id(key.clone(), |window| item.paint(window, cx));
                    state.cross(area, corner, window, draw)
                });
            }
            window.with_content_mask(clips.then(|| clip(bounds)), |window| {
                let paint_gone = |state: &State, gone: &Gone, window: &mut Window| {
                    let edge = state.edge_of_gone(gone).map(|edge| ends(bounds, corner.y + edge));
                    window.with_content_mask(edge, |window| gone.paint(corner, window));
                };
                for gone in state.gone.iter().filter(|gone| gone.dust.is_none()) {
                    paint_gone(state, gone, window);
                }
                for Leaves { key, below, painted, place, is_glass } in std::mem::take(&mut state.leaves) {
                    let place = seen_part(place + left, beyond, window).intersect(&around(mask, window));
                    if place.size.width <= px(0.0) || place.size.height <= px(0.0) {
                        continue;
                    }
                    let [picture, whole] = [(); 2].map(|()| Rc::new(Capture::default()));
                    let again = |window: &mut Window| window.paint_again(painted);
                    if capture(&picture, place, ground, window, again) {
                        let dust = (dissolves == Some(&key)).then(|| own_dust(&key));
                        let is_over = is_glass && dust.is_none() && capture_over(&whole, place, window, again);
                        let shape = is_over.then(|| picture.clone());
                        let picture = if is_over { whole } else { picture };
                        // From where it was seen, also when all of it is somewhere else at once.
                        let place = place - corner;
                        let gone = Gone { picture, shape, place, below, part: 0.0, way, crosses: self.crosses, dust };
                        if dust.is_none() {
                            paint_gone(state, &gone, window);
                        }
                        state.gone.push(gone);
                    }
                }
                for index in 0..state.seen.len() {
                    let new = Some(&state.seen[index]).filter(|seen| seen.pose.is_new);
                    let edge = new.and_then(|seen| state.edge(seen.rest));
                    let pose = &mut state.seen[index].pose;
                    (pose.is_new, pose.edge) = (edge.is_some(), edge);
                }
                window.with_text_style(text, |window| {
                    for ((key, item), seen) in lowest_first(items, &mut state.seen) {
                        let painted = seen.painted.expect("it was prepainted");
                        window.paint_kept(painted, |window| {
                            window.with_id(key.clone(), |window| {
                                let place = seen.rest + corner;
                                let draw = |window: &mut Window| item.paint(window, cx);
                                let edge = seen.pose.edge.map(|edge| ends(bounds, corner.y + edge));
                                let ((), is_glass) = window.with_content_mask(edge, |window| {
                                    sees_behind(|| carry(&mut seen.pose, place, beyond, ground, window, draw))
                                });
                                seen.pose.is_glass |= is_glass;
                            });
                        });
                    }
                });
            });
            for gone in state.gone.iter().filter(|gone| gone.dust.is_some()) {
                gone.paint(corner, window);
            }
        });
    }
}

/// The dust of one item flies like that of no other.
fn own_dust(key: &ElementId) -> u32 {
    let mut hasher = DefaultHasher::new();
    key.hash(&mut hasher);
    hasher.finish() as u32
}

/// Something that is held can be pulled out a little, against a growing resistance.
fn within(top: f64, last: f64) -> f64 {
    let over = top - top.clamp(0.0, last);
    top - over + over / (1.0 + over.abs() / 24.0)
}

/// What is held comes last, to be above the others.
fn lowest_first<'a, T>(items: &'a mut [T], seen: &'a mut [Seen]) -> impl Iterator<Item = (&'a mut T, &'a mut Seen)> {
    let mut above = Vec::new();
    let mut all = items.iter_mut().zip(seen);
    std::iter::from_fn(move || {
        for (item, seen) in all.by_ref() {
            if !seen.pose.is_above {
                return Some((item, seen));
            }
            above.push((item, seen));
        }
        above.pop()
    })
}

/// Only the lower edge hides something, as what is below it goes along.
fn clip(bounds: Bounds<Pixels>) -> ContentMask<Pixels> {
    ends(bounds, bounds.bottom())
}

fn ends(bounds: Bounds<Pixels>, below: Pixels) -> ContentMask<Pixels> {
    let far = px(4096.0);
    ContentMask {
        bounds: Bounds::from_corners(at(bounds.left() - far, bounds.top() - far), at(bounds.right() + far, below)),
    }
}

/// Paints something that rests at `place` where its pose has it.
fn carry(
    pose: &mut Pose,
    place: Bounds<Pixels>,
    beyond: f32,
    ground: Color,
    window: &mut Window,
    draw: impl FnOnce(&mut Window),
) {
    if pose.rests() {
        return draw(window);
    }
    let scale = f64::from(window.scale_factor());
    let round = |v: f64| (v * scale).round() / scale;
    let (x, y) = (pose.x.value, pose.y.value);
    let place = place + at(px(round(x) as f32), px(round(y) as f32));
    let area = seen_part(place, beyond, window);
    if area.is_empty() {
        return draw(window);
    }
    let come = ease(pose.here);
    if pose.is_glass && come >= 1.0 {
        return draw(window);
    }
    let picture = pose.picture.get_or_insert_default().clone();
    if pose.is_glass {
        // Outside of the item it is what is there anyway, as long as it stays at its place.
        window.with_full_opacity(|window| capture_over(&picture, area, window, draw));
        let layer = shown(&picture, area.size);
        layer.set_opacity(come);
        return paint(&layer, area.origin, window.content_mask().bounds, window);
    }
    window.with_full_opacity(|window| capture(&picture, area, ground, window, draw));
    let [width, height] = wide(place.size);
    let part = 1.0 - (1.0 - come) * SMALLER.min(2.0 * REACH / width.max(height).max(1.0));
    let layer = shown(&picture, area.size);
    let away = |middle: Pixels, own: Pixels| f64::from(f32::from(middle - own)) * (1.0 - part);
    let (middle, own) = (place.center(), area.center());
    let transform = Affine::translation(away(middle.x, own.x) + x - round(x), away(middle.y, own.y) + y - round(y));
    layer.set_transform(transform.after(Affine::scale(part, part)));
    layer.set_opacity(come);
    paint(&layer, area.origin, window.content_mask().bounds, window);
}

impl Gone {
    fn lasts(&self, comes: f64) -> f64 {
        match self.dust {
            Some(_) => Dust::LASTS,
            None if self.crosses => comes,
            None => GOES,
        }
    }

    fn paint(&self, corner: gpui::Point<Pixels>, window: &mut Window) {
        let part = self.part.clamp(0.0, 1.0);
        let layer = shown(&self.picture, self.place.size);
        if let Some(seed) = self.dust {
            let picture = self.picture.clone();
            layer.set_contents(Contents::Dust(Dust { picture, age: part * Dust::LASTS, seed }));
        } else {
            let part = ease(part);
            if let Some(shape) = &self.shape {
                layer.set_mask(Some(shown(shape, self.place.size)));
            }
            layer.set_opacity(1.0 - part);
            layer.set_transform(Affine::translation(-self.way.x * part, -self.way.y * part));
        }
        paint(&layer, corner + self.place.origin, window.content_mask().bounds, window);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{
        Context, Entity, ParentElement as _, Render, TestAppContext, TestBackgroundExecutorExt as _, VisualTestContext,
        canvas, div,
    };
    use std::cell::RefCell;
    use std::time::Duration;

    type Places = Rc<RefCell<Vec<(&'static str, [f32; 2])>>>;

    /// A flow of items that are as wide and high as they say, and something below it.
    struct Page {
        items: Vec<(&'static str, f32, f32)>,
        hugs: Option<f64>,
        turn: Option<u64>,
        held: Option<(&'static str, f32)>,
        dissolves: Option<&'static str>,
        places: Places,
    }

    impl Render for Page {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let mark = |name: &'static str| {
                let places = self.places.clone();
                canvas(
                    move |bounds, window, _| {
                        let edge = window.content_mask().bounds.bottom();
                        let place = [bounds.left().into(), bounds.top().into()];
                        places.borrow_mut().extend([(name, place), ("edge", [0.0, edge.into()])]);
                    },
                    |_, (), _, _| {},
                )
                .size_full()
            };
            self.places.borrow_mut().clear();
            let items = self.items.iter().map(|&(name, width, height)| {
                (name, div().flex_none().w(px(width)).h(px(height)).bg(gpui::red()).child(mark(name)))
            });
            let held = self.held.map(|(key, top)| (key, px(top)));
            let own = flow("flow").holds(held).dissolves(self.dissolves).items(items);
            let own = match self.turn {
                Some(turn) => own.turns_with(turn),
                None => own,
            };
            let own = match self.hugs {
                Some(anchor) => own.flex_row().hugs(anchor),
                None => own,
            };
            let end = if self.hugs == Some(1.0) { div().flex().justify_end() } else { div() };
            div().w(px(400.0)).child(end.child(own)).child(div().h(px(10.0)).child(mark("below")))
        }
    }

    struct Bench {
        page: Entity<Page>,
        places: Places,
        cx: VisualTestContext,
    }

    fn bench(cx: &mut TestAppContext, items: &[(&'static str, f32, f32)], hugs: Option<f64>) -> Bench {
        let places = Places::default();
        let items = items.to_vec();
        let page = Page { items, hugs, turn: None, held: None, dissolves: None, places: places.clone() };
        let (page, cx) = cx.add_window_view(|_, _| page);
        cx.simulate_scale_factor_change(1.0);
        cx.run_until_parked();
        Bench { page, places, cx }
    }

    impl Bench {
        fn show(&mut self, items: &[(&'static str, f32, f32)]) {
            let items = items.to_vec();
            self.page.update(&mut self.cx, |page, cx| {
                page.items = items;
                cx.notify();
            });
            self.cx.run_until_parked_with_frame();
        }

        fn at(&self, name: &str) -> [f32; 2] {
            self.places.borrow().iter().find(|(known, _)| *known == name).expect("it is seen").1
        }

        /// Where something is in each frame of a second.
        fn film(&mut self, name: &str) -> Vec<[f32; 2]> {
            let frame = |bench: &mut Self| {
                bench.cx.executor().advance_clock(Duration::from_secs_f64(1.0 / 240.0));
                bench.cx.run_until_parked_with_frame();
                bench.at(name)
            };
            (0..240).map(|_| frame(self)).collect()
        }
    }

    #[test]
    fn a_page_that_becomes_another_one_never_gets_darker_than_both() {
        for step in 0..=20 {
            let [left, come] = crossing(CROSSES * f64::from(step) / 20.0);
            assert!((left + come - 1.0).abs() < 1e-12);
        }
        assert!(crossing(0.0)[0] > 0.999 && crossing(CROSSES)[1] > 0.999 && crossing(9.0)[1] > 0.999);
    }

    #[gpui::test]
    fn what_stays_glides_and_what_is_below_goes_along(cx: &mut TestAppContext) {
        let mut bench = bench(cx, &[("a", 50.0, 100.0), ("b", 50.0, 40.0)], None);
        assert_eq!(
            [bench.at("a"), bench.at("b"), bench.at("below")],
            [[0.0, 0.0], [0.0, 100.0], [0.0, 140.0]],
            "nothing moves at first"
        );
        bench.show(&[("b", 50.0, 40.0)]);
        assert_eq!(
            [bench.at("b"), bench.at("below")],
            [[0.0, 100.0], [0.0, 140.0]],
            "the first frame is as the last one"
        );
        let film = bench.film("b");
        assert!(film.windows(2).all(|pair| pair[0][1] - pair[1][1] < 12.0), "it never jumps");
        assert!((0.1..0.35).contains(&(film.iter().position(|place| place[1] < 1.0).unwrap() as f64 / 240.0)));
        assert_eq!([bench.at("b"), bench.at("below")], [[0.0, 0.0], [0.0, 40.0]]);
    }

    #[test]
    fn what_comes_and_what_goes_never_lies_on_what_is_below_it() {
        let place = |top: f32, high: f32| Bounds::new(at(px(0.0), px(top)), gpui::size(px(50.0), px(high)));
        let items = |keys: &[&'static str]| -> Vec<_> {
            keys.iter().map(|key| (ElementId::from(*key), div().into_any_element())).collect()
        };
        let mut state = State::default();
        state.turn(&items(&["below"]), &[place(0.0, 40.0)], Point::default());
        state.advance(1.0, COMES);
        let is_painted = |state: &mut State| state.seen.iter_mut().for_each(|seen| seen.pose.is_new = false);
        is_painted(&mut state);
        state.turn(&items(&["new", "below"]), &[place(0.0, 100.0), place(100.0, 40.0)], Point::default());
        assert_eq!(state.edge(place(0.0, 100.0)), Some(px(0.0)), "there is no room at first");
        state.advance(0.05, COMES);
        let edge = f32::from(state.edge(place(0.0, 100.0)).unwrap());
        assert!(edge > 5.0 && edge < 95.0, "{edge}");
        for _ in 0..40 {
            state.advance(0.05, COMES);
        }
        assert_eq!(state.edge(place(0.0, 100.0)), None, "it is there");
        is_painted(&mut state);
        let below = |state: &State, top: f32| {
            state.below(place(top, 100.0), Seen::top).map(|(other, top)| (other.key.clone(), f32::from(top)))
        };
        assert_eq!(below(&state, 0.0), Some(("below".into(), 100.0)));
        assert_eq!(below(&state, 80.0), None, "it began above that");
        state.turn(&items(&["below"]), &[place(0.0, 40.0)], Point::default());
        assert_eq!(state.seen[0].top(), px(100.0), "it comes up from where it was");
        assert_eq!(state.edge(place(-100.0, 100.0)), None);
    }

    #[gpui::test]
    fn the_others_wait_until_the_dust_is_thin(cx: &mut TestAppContext) {
        let mut bench = bench(cx, &[("a", 50.0, 100.0), ("b", 50.0, 40.0)], None);
        bench.page.update(&mut bench.cx, |page, _| page.dissolves = Some("a"));
        bench.show(&[("b", 50.0, 40.0)]);
        let film = bench.film("b");
        let begins = film.iter().position(|place| place[1] < 100.0).unwrap() as f64 / 240.0;
        assert!((Dust::THINS..Dust::THINS + 0.03).contains(&begins), "{begins}");
        assert_eq!([film[239], bench.at("below")], [[0.0, 0.0], [0.0, 40.0]]);
        let is_drawn = |bench: &mut Bench, time: f64| {
            bench.cx.executor().advance_clock(Duration::from_secs_f64(time));
            bench.places.borrow_mut().clear();
            bench.cx.run_until_parked_with_frame();
            !bench.places.borrow().is_empty()
        };
        // No step is longer than this.
        let steps = (0..60).take_while(|_| is_drawn(&mut bench, 0.05)).count() as f64;
        assert!((1.0 + 0.05 * steps - Dust::LASTS).abs() < 0.1, "the dust flies for {steps} steps more");
    }

    #[gpui::test]
    fn only_a_height_that_changes_hides_what_is_below(cx: &mut TestAppContext) {
        let mut bench = bench(cx, &[("a", 50.0, 40.0)], Some(1.0));
        let whole = bench.at("edge");
        bench.show(&[("b", 90.0, 40.0)]);
        assert_eq!(bench.at("edge"), whole, "the shadows of a row are seen as it gets wider");
        bench.show(&[("c", 90.0, 90.0)]);
        assert_eq!(bench.at("edge"), [0.0, 40.0], "what comes is hidden until there is room");
        bench.film("c");
        assert_eq!(bench.at("edge"), whole);
    }

    #[gpui::test]
    fn what_is_held_stays_in_the_hand(cx: &mut TestAppContext) {
        let mut bench = bench(cx, &[("a", 50.0, 40.0), ("b", 50.0, 40.0), ("c", 50.0, 40.0)], None);
        let hold = |bench: &mut Bench, held| {
            bench.page.update(&mut bench.cx, |page, cx| {
                page.held = held;
                cx.notify();
            });
            bench.cx.run_until_parked_with_frame();
        };
        hold(&mut bench, Some(("a", 50.0)));
        assert_eq!([bench.at("a"), bench.at("b")], [[0.0, 50.0], [0.0, 40.0]]);
        bench.show(&[("b", 50.0, 40.0), ("a", 50.0, 40.0), ("c", 50.0, 40.0)]);
        assert_eq!(
            [bench.at("a"), bench.at("b")],
            [[0.0, 50.0], [0.0, 40.0]],
            "it does not jump as another one takes its place"
        );
        assert!(bench.film("a").iter().all(|place| place[1] == 50.0));
        assert_eq!(bench.at("b"), [0.0, 0.0]);
        hold(&mut bench, Some(("a", 400.0)));
        assert!((80.0..110.0).contains(&bench.at("a")[1]), "it cannot be pulled far out");
        hold(&mut bench, None);
        let film = bench.film("a");
        assert!(film[0][1] > 80.0 && film.last() == Some(&[0.0, 40.0]), "it goes back from where it was let go");
    }

    #[gpui::test]
    fn a_new_one_makes_room_first(cx: &mut TestAppContext) {
        let mut bench = bench(cx, &[("a", 50.0, 40.0)], None);
        bench.show(&[("a", 50.0, 40.0), ("b", 50.0, 60.0)]);
        assert_eq!([bench.at("b"), bench.at("below")], [[0.0, 40.0], [0.0, 40.0]]);
        let film = bench.film("below");
        assert!(film.windows(2).all(|pair| (pair[1][1] - pair[0][1]).abs() < 8.0));
        assert_eq!(film[239], [0.0, 100.0]);
    }

    #[gpui::test]
    fn the_right_end_stays_where_it_is(cx: &mut TestAppContext) {
        let mut bench = bench(cx, &[("a", 50.0, 20.0)], Some(1.0));
        assert_eq!(bench.at("a"), [350.0, 0.0]);
        bench.show(&[("b", 70.0, 20.0), ("a", 50.0, 20.0)]);
        assert_eq!([bench.at("a"), bench.at("b")], [[350.0, 0.0], [280.0, 0.0]]);
        assert!(bench.film("a").iter().all(|place| *place == [350.0, 0.0]));
        bench.show(&[("a", 50.0, 20.0), ("c", 100.0, 20.0)]);
        assert_eq!(bench.at("a"), [350.0, 0.0]);
        assert_eq!(bench.film("a")[239], [250.0, 0.0]);
    }

    #[gpui::test]
    fn a_change_on_the_way_goes_on_from_there(cx: &mut TestAppContext) {
        let mut bench = bench(cx, &[("a", 50.0, 100.0), ("b", 50.0, 40.0)], None);
        bench.show(&[("b", 50.0, 40.0)]);
        for _ in 0..12 {
            bench.cx.executor().advance_clock(Duration::from_secs_f64(1.0 / 240.0));
            bench.cx.run_until_parked_with_frame();
        }
        let [on_the_way, below] = [bench.at("b")[1], bench.at("below")[1]];
        assert!((5.0..95.0).contains(&on_the_way));
        bench.show(&[("a", 50.0, 100.0), ("b", 50.0, 40.0)]);
        assert!((bench.at("b")[1] - on_the_way).abs() < 6.0 && (bench.at("below")[1] - below).abs() < 6.0);
        assert_eq!(bench.film("b")[239], [0.0, 100.0]);
    }

    #[gpui::test]
    fn one_held_at_its_edges_has_their_size(cx: &mut TestAppContext) {
        struct Held(Places);
        impl Render for Held {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                let places = self.0.clone();
                let size = canvas(
                    move |bounds, _, _| {
                        places.borrow_mut().push(("size", [bounds.size.width.into(), bounds.size.height.into()]))
                    },
                    |_, (), _, _| {},
                );
                let own =
                    flow("flow").absolute().inset_0().keeps_size().item("a", div().size_full().child(size.size_full()));
                div().relative().w(px(300.0)).h(px(200.0)).child(own)
            }
        }
        let places = Places::default();
        let held = Held(places.clone());
        let (_, cx) = cx.add_window_view(|_, _| held);
        cx.run_until_parked();
        assert_eq!(places.borrow().last(), Some(&("size", [300.0, 200.0])));
    }

    #[gpui::test]
    fn what_is_scrolled_does_not_glide(cx: &mut TestAppContext) {
        let mut bench = bench(cx, &[("a", 50.0, 100.0), ("b", 50.0, 40.0)], None);
        let turn = |bench: &mut Bench, turn| bench.page.update(&mut bench.cx, |page, _| page.turn = Some(turn));
        turn(&mut bench, 1);
        bench.show(&[("a", 50.0, 100.0), ("b", 50.0, 40.0)]);
        bench.show(&[("b", 50.0, 40.0)]);
        assert_eq!(bench.at("b"), [0.0, 0.0], "it is only scrolled");
        turn(&mut bench, 2);
        bench.show(&[("a", 50.0, 100.0), ("b", 50.0, 40.0)]);
        assert_eq!(bench.at("b"), [0.0, 0.0], "it is sorted, and goes there");
        assert_eq!(bench.film("b")[239], [0.0, 100.0]);
    }

    #[gpui::test]
    fn two_with_one_key_come_to_rest(cx: &mut TestAppContext) {
        let mut bench = bench(cx, &[("a", 50.0, 100.0)], None);
        bench.show(&[("a", 50.0, 100.0), ("a", 50.0, 40.0)]);
        assert_eq!(bench.film("below")[239], [0.0, 140.0]);
        bench.cx.executor().advance_clock(Duration::from_secs(1));
        bench.places.borrow_mut().clear();
        bench.cx.run_until_parked_with_frame();
        assert!(bench.places.borrow().is_empty(), "nothing is drawn any more");
    }

    #[gpui::test]
    fn without_motion_it_is_there_at_once(cx: &mut TestAppContext) {
        let mut bench = bench(cx, &[("a", 50.0, 100.0), ("b", 50.0, 40.0)], None);
        bench.cx.update(|_, cx| cx.set_reduce_motion(true));
        bench.show(&[("b", 50.0, 40.0)]);
        assert_eq!([bench.at("b"), bench.at("below")], [[0.0, 0.0], [0.0, 40.0]]);
    }
}
