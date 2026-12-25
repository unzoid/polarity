//! Going from card to card, and to the buttons between them, with the arrow keys.

use crate::scroll::Scroll;
use gpui::{
    App, Bounds, Div, Entity, FocusHandle, Focusable, Global, KeyDownEvent, Pixels, ScrollHandle, SharedString,
    WeakEntity, Window, canvas, div, point, prelude::*, px,
};

/// Something the arrow keys can go to. It is one for as long as its view is on the page.
pub struct Spot {
    pub focus: FocusHandle,
    pub place: Bounds<Pixels>,
}

#[derive(Default)]
struct Spots(Vec<WeakEntity<Spot>>);

impl Global for Spots {}

impl Spot {
    pub fn new(cx: &mut App) -> Entity<Self> {
        let focus = cx.focus_handle().tab_stop(true);
        Self::of(focus, cx)
    }

    fn of(focus: FocusHandle, cx: &mut App) -> Entity<Self> {
        let spot = cx.new(|_| Self { focus, place: Bounds::default() });
        let spots = &mut cx.default_global::<Spots>().0;
        if spots.len() >= 32 && spots.len() == spots.capacity() {
            spots.retain(|spot| spot.upgrade().is_some());
        }
        spots.push(spot.downgrade());
        spot
    }
}

/// What makes an element one that the arrow keys can go to: its focus, and a child that tells where it is.
pub fn spot(id: &SharedString, window: &mut Window, cx: &mut App) -> (FocusHandle, impl IntoElement + use<>) {
    let (focus, spot) = bare_spot(id, window, cx);
    (focus, place(&spot))
}

/// The same for what draws itself and tells the spot where it is.
pub fn bare_spot(id: &SharedString, window: &mut Window, cx: &mut App) -> (FocusHandle, Entity<Spot>) {
    let spot =
        window.use_keyed_state((gpui::ElementId::from(id.clone()), "spot"), cx, |_, cx| Spot::new(cx)).read(cx).clone();
    (spot.read(cx).focus.clone(), spot)
}

fn place(spot: &Entity<Spot>) -> impl IntoElement + use<> {
    let spot = spot.clone();
    canvas(|_, _, _| {}, move |bounds, (), _, cx| spot.update(cx, |spot, _| spot.place = bounds)).absolute().inset_0()
}

/// A button, or another control with a focus of its own, that the arrow keys can go to.
pub fn reach<V: Focusable + Render>(control: &Entity<V>, window: &mut Window, cx: &mut App) -> Div {
    let focus = control.focus_handle(cx);
    let spot = window.use_keyed_state(("reach", control.entity_id()), cx, |_, cx| Spot::of(focus, cx)).read(cx).clone();
    div().relative().flex_none().child(control.clone()).child(place(&spot))
}

/// What a key does in a list of cards: it goes to the next one, or scrolls when there is none. `within` is
/// around all of the list. Returns whether the key meant any of that.
pub fn steer(scroll: &mut Scroll, key: &str, within: &FocusHandle, window: &mut Window, cx: &mut App) -> bool {
    let now = cx.background_executor().now();
    let (from, spots) = spots(within, window, cx);
    let room = scroll.room();
    // Coming from somewhere else, the first card that is seen is the next one.
    let next = match (&from, key) {
        (None, "down") => first(&spots, room),
        (None, _) => None,
        (Some(from), _) => next(from, key, &spots, window.viewport_size().width),
    };
    if let Some(next) = next {
        window.focus(&spots[next].0, cx);
        scroll.go(f64::from(scroll.offset(1.0) + f32::from(spots[next].1.center().y - room.center().y)), now);
        return true;
    }
    let screen = f64::from(f32::from(room.size.height)) - 60.0;
    let to = match key {
        // Whatever has the focus is pressed by it.
        "space" if from.is_some() => return false,
        "pagedown" | "space" => scroll.target() + screen,
        "pageup" => scroll.target() - screen,
        "home" => 0.0,
        "end" => scroll.limit(),
        "down" => scroll.target() + 90.0,
        // There is nothing above. Whoever has something there can go to it.
        "up" if scroll.target() <= 0.0 => return false,
        "up" if from.is_some() => 0.0,
        "up" => scroll.target() - 90.0,
        _ => return false,
    };
    scroll.go(to, now);
    true
}

/// The same for a row, which only goes sideways. Returns where the next card is.
pub fn steer_row(key: &str, within: &FocusHandle, window: &mut Window, cx: &mut App) -> Option<Bounds<Pixels>> {
    if matches!(key, "left" | "right") { step(key, within, window, cx) } else { None }
}

/// Goes to what is next to the one with the focus, where nothing scrolls.
pub fn step(key: &str, within: &FocusHandle, window: &mut Window, cx: &mut App) -> Option<Bounds<Pixels>> {
    let (from, spots) = spots(within, window, cx);
    let (focus, place) = &spots[next(&from?, key, &spots, window.viewport_size().width)?];
    window.focus(focus, cx);
    Some(*place)
}

/// What the arrow keys do in a sheet. The `lists` are the parts of it that scroll.
pub fn walk<'a>(
    within: &FocusHandle,
    lists: impl IntoIterator<Item = &'a ScrollHandle>,
) -> impl Fn(&KeyDownEvent, &mut Window, &mut App) + 'static {
    let (within, lists) = (within.clone(), lists.into_iter().cloned().collect::<Vec<_>>());
    move |event, window, cx| {
        let key = event.keystroke.key.as_str();
        if event.keystroke.modifiers.modified() || !matches!(key, "up" | "down" | "left" | "right") {
            return;
        }
        let (from, spots) = spots(&within, window, cx);
        let room = Bounds { origin: Default::default(), size: window.viewport_size() };
        let next = match from {
            Some(from) => next(&from, key, &spots, room.size.width),
            None => first(&spots, room),
        };
        let Some((focus, place)) = next.map(|next| &spots[next]) else { return };
        window.focus(focus, cx);
        cx.stop_propagation();
        // In the middle of the list, so that the next one is never hidden.
        let Some(list) = lists.iter().find(|list| list.bounds().intersects(place)) else { return };
        let to = list.offset().y + list.bounds().center().y - place.center().y;
        list.set_offset(point(px(0.0), to.min(px(0.0)).max(-list.max_offset().y)));
        window.refresh();
    }
}

type Placed = (FocusHandle, Bounds<Pixels>);

/// Where the focus is, and all there is.
fn spots(within: &FocusHandle, window: &Window, cx: &App) -> (Option<Bounds<Pixels>>, Vec<Placed>) {
    let known = cx.try_global::<Spots>().map_or(&[][..], |spots| &spots.0);
    let all: Vec<Placed> = known
        .iter()
        .filter_map(|spot| {
            let spot = spot.upgrade()?;
            let Spot { focus, place } = spot.read(cx);
            within.contains(focus, window).then(|| (focus.clone(), *place))
        })
        .collect();
    (all.iter().find(|(focus, _)| focus.is_focused(window)).map(|(_, place)| *place), all)
}

/// Where the card or button with the focus is.
pub fn focused(window: &Window, cx: &App) -> Option<Bounds<Pixels>> {
    let spots = &cx.try_global::<Spots>()?.0;
    spots
        .iter()
        .filter_map(WeakEntity::upgrade)
        .find(|spot| spot.read(cx).focus.is_focused(window))
        .map(|spot| spot.read(cx).place)
}

fn first(spots: &[Placed], room: Bounds<Pixels>) -> Option<usize> {
    let seen = spots.iter().enumerate().filter(|(_, (_, place))| {
        place.top() >= room.top() && place.center().y < room.bottom() && place.left() >= room.left()
    });
    let across = |place: &Bounds<Pixels>| if gpui::is_right_to_left() { -place.right() } else { place.left() };
    seen.min_by_key(|(_, (_, place))| [place.top(), across(place)].map(whole)).map(|(index, _)| index)
}

fn whole(way: Pixels) -> i32 {
    f32::from(way).round() as i32
}

/// The card one comes to from `from`, first by how near its row is and then by how near it is in it.
fn next(from: &Bounds<Pixels>, key: &str, spots: &[Placed], width: Pixels) -> Option<usize> {
    let ways = spots.iter().enumerate().filter_map(|(index, (_, place))| {
        let [right, down] = [place.left() - from.left(), place.top() - from.top()].map(whole);
        let is_beside = place.top() < from.bottom() && place.bottom() > from.top();
        // A row may go on where nobody sees it, and one gets there along the row only.
        let is_whole = whole(place.left()) >= 0 && place.right() <= width;
        let way = match key {
            "right" => (is_beside && right > 0).then_some([right, 0]),
            "left" => (is_beside && right < 0).then_some([-right, 0]),
            "down" => (is_whole && !is_beside && down > 0).then_some([down, right.abs()]),
            "up" => (is_whole && !is_beside && down < 0).then_some([-down, right.abs()]),
            _ => None,
        };
        way.map(|way| (way, index))
    });
    ways.min().map(|(_, index)| index)
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{TestAppContext, point, px, size};

    #[gpui::test]
    fn arrows_go_to_the_nearest_card_of_the_next_row(cx: &mut TestAppContext) {
        // Two rows of a page, the lower one scrolled by a third of a card, and a wide card below them.
        let places = [
            [60.0, 100.0, 200.0],
            [280.0, 100.0, 200.0],
            [500.0, 100.0, 200.0],
            [-20.0, 300.0, 200.0],
            [200.0, 300.0, 200.0],
            [420.0, 300.0, 200.0],
            [640.0, 300.0, 200.0],
            [60.0, 500.0, 640.0],
        ];
        let spots: Vec<Placed> = cx.update(|cx| {
            let place = |[x, y, width]: [f32; 3]| Bounds::new(point(px(x), px(y)), size(px(width), px(112.0)));
            places.iter().map(|at| (cx.focus_handle(), place(*at))).collect()
        });
        let go = |from: usize, key: &str| next(&spots[from].1, key, &spots, px(760.0));
        assert_eq!(go(0, "right"), Some(1));
        assert_eq!(go(0, "left"), None);
        assert_eq!(go(0, "up"), None);
        assert_eq!(go(0, "down"), Some(4), "the one at the edge is not seen whole");
        assert_eq!(go(2, "down"), Some(5));
        assert_eq!(go(5, "right"), Some(6), "a row goes on beyond the edge");
        assert_eq!(go(5, "up"), Some(2));
        assert_eq!(go(5, "down"), Some(7));
        assert_eq!(go(7, "up"), Some(4));
        assert_eq!(first(&spots, Bounds::new(point(px(0.0), px(64.0)), size(px(760.0), px(500.0)))), Some(0));
        assert_eq!(first(&spots, Bounds::new(point(px(0.0), px(150.0)), size(px(760.0), px(500.0)))), Some(4));
    }
}
