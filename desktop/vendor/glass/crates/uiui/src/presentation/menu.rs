//! A menu on glass that grows out of a glass button, or opens at the pointer. A port of UiUi's
//! `ContextMenuView` (MIT, Copyright (c) 2026 ktiays).

use super::Container;
use super::menu_list::{HIGHLIGHT_INSET, Leading, MenuList, SECTION_INSET, WIDTH};
use super::opening::{CONTAINER_INSET, Opening, Origin, RADIUS, follow, material, scale_about, shape_glass};
use crate::animation::{Animated, Spring};
use crate::control::{Environment, along};
use crate::glass::GlassGroup;
use crate::menu::{Menu, MenuItem};
use crate::press::{Press, PressKind};
use gpui::{SharedString, Window};
use std::rc::Rc;
use uiui_render::color::Color;
use uiui_render::geometry::{Point, Rect, point, rect, size};
use uiui_render::layer::{CornerCurve, Layer};

const COVERED_SCALE: f64 = 0.97;
const NAVIGATION_DELAY: f64 = 0.5;
const UNHIGHLIGHT_DELAY: f64 = 0.1;
/// How far a press beside the menu may move before it closes the menu.
const OUTSIDE_MOVEMENT: f64 = 10.0;

/// What a pointer or a key did to the menu.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Outcome {
    Nothing,
    Chosen { id: SharedString, keeps_open: bool },
    Dismissed,
}

struct Level {
    menu: Rc<Menu>,
    /// The item a submenu belongs to, and where its row starts.
    header: Option<(MenuItem, Leading)>,
    list: MenuList,
    host: Layer,
    clip: Layer,
    glass: GlassGroup,
    press: Press,
    scale: Animated,
    opacity: Animated,
    title: Animated,
    frame: [Animated; 4],
    row: Rect,
    rest: Rect,
    closing: bool,
}

impl Level {
    fn new(
        host: Layer,
        menu: Rc<Menu>,
        header: Option<(MenuItem, Leading)>,
        environment: &Environment,
        window: &Window,
    ) -> Self {
        let list = Self::list(&menu, &header, environment, window);
        let clip = Layer::new();
        for layer in [&host, &clip] {
            layer.set_corner_curve(CornerCurve::Continuous);
        }
        clip.set_masks_to_bounds(true);
        clip.add_sublayer(list.layer());
        host.add_sublayer(&clip);
        let press = Press::new(PressKind::Menu);
        host.add_sublayer(press.layer());
        Self {
            menu,
            header,
            list,
            host,
            clip,
            glass: GlassGroup::new(environment.display_scale),
            press,
            scale: Animated::at(1.0),
            opacity: Animated::at(1.0),
            title: Animated::at(1.0),
            frame: Default::default(),
            row: Rect::default(),
            rest: Rect::default(),
            closing: false,
        }
    }

    fn list(menu: &Menu, header: &Option<(MenuItem, Leading)>, environment: &Environment, window: &Window) -> MenuList {
        MenuList::new(menu, header.as_ref().map(|(item, leading)| (item, *leading)), environment, window)
    }

    fn rebuild(&mut self, environment: &Environment, window: &Window) {
        let highlighted = self.list.highlighted().map(|index| self.list.entries[index].item.id.clone());
        let next = Self::list(&self.menu, &self.header, environment, window);
        self.list.layer().remove_from_superlayer();
        self.clip.add_sublayer(next.layer());
        self.list = next;
        self.list.highlight(highlighted.and_then(|id| self.list.find(&id)));
    }

    /// Lays out the host at `frame`, in the points of the stage, with the list `list_y` lower.
    fn place(&mut self, frame: Rect, list_y: f64) {
        let extent = frame.size;
        let radius = RADIUS.min(extent.shorter_side() / 2.0);
        self.host.set_bounds(Rect::from_size(extent));
        self.host.set_position(frame.center());
        self.clip.set_frame(Rect::from_size(extent));
        self.clip.set_corner_radius(radius);
        self.press.set_corner_radius(radius);
        self.list.layer().set_frame(rect(0.0, list_y, WIDTH, self.list.height()));
    }
}

pub(super) struct MenuStage {
    menu: Rc<Menu>,
    opening: Opening,
    levels: Vec<Level>,
    /// Set by events, done in the next frame, which can lay out text.
    opens: Option<SharedString>,
    replaced: bool,
    elapsed: f64,
    unhighlight_at: Option<f64>,
    navigate_at: Option<(f64, SharedString)>,
    unselectable: Option<SharedString>,
    /// The mouse button is down, and whether that began in the menu.
    held: Option<Held>,
}

#[derive(Clone, Copy, Debug)]
struct Held {
    start: Point,
    inside: bool,
}

impl Held {
    /// A press that began on what the menu came out of counts as one in the menu.
    const ELSEWHERE: Self = Self { start: point(0.0, 0.0), inside: true };
}

impl MenuStage {
    pub fn new(menu: Rc<Menu>, origin: Origin, held: bool) -> Self {
        Self {
            menu,
            opening: Opening::new(origin),
            levels: Vec::new(),
            opens: None,
            replaced: false,
            elapsed: 0.0,
            unhighlight_at: None,
            navigate_at: None,
            unselectable: None,
            held: held.then_some(Held::ELSEWHERE),
        }
    }

    pub fn layer(&self) -> &Layer {
        self.opening.layer()
    }

    /// Shows other items in place of the ones there are.
    pub fn replace(&mut self, menu: Rc<Menu>) {
        if self.menu != menu {
            self.menu = menu;
            self.replaced = true;
        }
    }

    /// The enabled and disabled items of the front level with where they are, for assistive tools.
    pub fn items(&self) -> impl Iterator<Item = (&MenuItem, bool, Rect)> {
        let active = self
            .levels
            .last()
            .filter(|_| !self.opening.is_closing())
            .map(|level| (level, level.list.layer().placement_in_root(), level.list.highlighted()));
        active.into_iter().flat_map(|(level, placement, highlighted)| {
            level.list.entries.iter().enumerate().map(move |(index, entry)| {
                (&entry.item, highlighted == Some(index), placement.bounding_box(level.list.shown_frame(index)))
            })
        })
    }

    fn place_menu(&mut self) {
        let list = &mut self.levels[0].list;
        let extent = self.opening.place(size(WIDTH, list.height()));
        list.set_visible(extent.height);
    }

    pub fn close(&mut self) {
        if self.opening.is_closing() {
            return;
        }
        (self.navigate_at, self.unhighlight_at, self.opens, self.held) = (None, None, None, None);
        for (index, level) in self.levels.iter_mut().enumerate() {
            level.list.clear_highlight();
            level.press.cancel();
            if index > 0 && !self.opening.is_pointer() {
                level.opacity.target = 0.0;
            }
        }
        self.opening.close();
    }

    /// Opens again while it is still on its way out.
    pub fn reopen(&mut self, menu: Rc<Menu>, origin: Origin, held: bool) {
        self.held = held.then_some(Held::ELSEWHERE);
        self.menu = menu;
        self.replaced = true;
        self.opening.reopen(origin);
    }

    fn begin(&mut self, environment: Environment, container: Container, window: &Window) {
        let (env_changed, container_changed) = self.opening.enter(environment, container);
        if self.levels.is_empty() {
            let level = Level::new(self.opening.host().clone(), self.menu.clone(), None, &environment, window);
            self.add_level(level);
            self.place_menu();
            self.opening.open();
            return;
        }
        if std::mem::take(&mut self.replaced) {
            while self.levels.len() > 1 {
                self.remove_level();
            }
            self.levels[0].scale.set(1.0);
            self.levels[0].menu = self.menu.clone();
            self.levels[0].rebuild(&environment, window);
            self.place_menu();
            self.opening.go_on_opening();
        } else if env_changed {
            for level in &mut self.levels {
                level.rebuild(&environment, window);
            }
            self.place_menu();
            for index in 1..self.levels.len() {
                let id = self.levels[index].header.as_ref().map(|(item, _)| item.id.clone());
                self.levels[index - 1].list.conceal(id.as_deref());
            }
        } else if container_changed {
            self.place_menu();
        }
        if let Some(id) = self.opens.take() {
            self.open_submenu(&id, &environment, container, window);
        }
    }

    fn add_level(&mut self, level: Level) {
        self.opening.stage().add_sublayer(level.glass.layer());
        self.opening.stage().add_sublayer(&level.host);
        self.levels.push(level);
    }

    fn remove_level(&mut self) {
        let Some(level) = self.levels.pop() else { return };
        level.glass.layer().remove_from_superlayer();
        level.host.remove_from_superlayer();
        if let Some(parent) = self.levels.last() {
            parent.list.conceal(None);
        }
    }

    /// Where a row is in the points of the window, as if its menu were not scaled.
    fn row_in_window(&self, level: usize, index: usize) -> Rect {
        let parent = &self.levels[level];
        let place = parent.list.layer().placement_in_root();
        let row = parent.list.shown_frame(index);
        Rect { origin: place.apply(row.origin), size: row.size }
    }

    fn open_submenu(&mut self, id: &str, environment: &Environment, container: Container, window: &Window) {
        let last = self.levels.len() - 1;
        let Some(index) = self.levels[last].list.find(id) else { return };
        let entry = &self.levels[last].list.entries[index];
        let Some(menu) = entry.item.submenu.clone().filter(|_| !entry.is_header) else { return };
        let header = MenuItem { submenu: None, checked: false, enabled: true, ..entry.item.clone() };
        let header = MenuItem { submenu: Some(menu.clone()), ..header };
        let mut level = Level::new(Layer::new(), menu, Some((header, entry.leading)), environment, window);
        let row = self.row_in_window(last, index);
        let scale = self.levels[last].scale.value;
        let start = rect(
            row.min_x() + HIGHLIGHT_INSET,
            row.min_y(),
            (row.size.width - 2.0 * HIGHLIGHT_INSET) * scale,
            row.size.height * scale,
        );
        // The title ends up where the shrunken row does, with the inset of its section above it.
        let frame = self.opening.frame();
        let anchor = frame.min_y();
        let row_top = anchor + (start.min_y() - anchor) * COVERED_SCALE / scale;
        let room = container.inside(CONTAINER_INSET);
        let height = level.list.height().min(room.size.height);
        // Further up where the window ends too early for all of it.
        let top = (row_top - SECTION_INSET).min(room.max_y() - height).max(room.min_y());
        level.list.set_visible(height);
        level.rest = rect(frame.min_x(), top, frame.size.width, height);
        level.row = start;
        level.set_frame(start);
        level.aim(level.rest);
        level.opacity = Animated { target: 1.0, ..Animated::at(0.0) };
        level.title = Animated { target: 1.0, ..Animated::at(0.0) };
        let parent = &mut self.levels[last];
        parent.list.highlight(None);
        parent.list.conceal(Some(id));
        parent.press.cancel();
        self.add_level(level);
    }

    fn close_submenu(&mut self) {
        let last = self.levels.len() - 1;
        if last == 0 || self.levels[last].closing {
            return;
        }
        self.navigate_at = None;
        let id = self.levels[last].header.as_ref().map(|(item, _)| item.id.clone());
        let row = id.and_then(|id| self.levels[last - 1].list.find(&id)).map(|index| {
            let row = self.row_in_window(last - 1, index);
            let anchor = self.opening.frame().min_y();
            rect(
                row.min_x() + HIGHLIGHT_INSET,
                anchor + (row.min_y() - anchor) / self.levels[last - 1].scale.value,
                row.size.width - 2.0 * HIGHLIGHT_INSET,
                row.size.height,
            )
        });
        let level = &mut self.levels[last];
        level.closing = true;
        level.press.cancel();
        level.list.highlight(None);
        if let Some(row) = row {
            level.aim(row);
            level.row = row;
        }
        (level.opacity.target, level.title.target) = (0.0, 0.0);
    }

    /// The front list that still takes input.
    fn front(&self) -> Option<usize> {
        let last = self.levels.len().checked_sub(1)?;
        (!self.levels[last].closing && !self.opening.is_closing()).then_some(last)
    }

    fn point_in(&self, level: usize, at: Point) -> Point {
        let place = self.levels[level].list.layer().placement_in_root();
        place.inverse().map_or(point(-1.0, -1.0), |inverse| inverse.apply(at))
    }

    fn entry_at(&self, at: Point) -> Option<usize> {
        let level = self.front()?;
        self.levels[level].list.entry_at(self.point_in(level, at))
    }

    fn level_at(&self, at: Point) -> Option<usize> {
        (0..self.levels.len()).rev().find(|&index| {
            let level = &self.levels[index];
            let drawn = level.host.placement_in_root().bounding_box(level.host.bounds());
            !level.closing && drawn.contains(at)
        })
    }

    fn highlight(&mut self, index: Option<usize>, held: bool) -> bool {
        let Some(level) = self.levels.last_mut() else { return false };
        let id = index.map(|index| level.list.entries[index].item.id.clone());
        if level.list.highlighted() == index || (id.is_some() && id == self.unselectable) {
            return false;
        }
        self.unselectable = None;
        self.navigate_at = None;
        level.list.highlight(index);
        if let Some(index) = index
            && held
            && level.list.entries[index].item.submenu.is_some()
            && let Some(id) = id
        {
            self.navigate_at = Some((self.elapsed + NAVIGATION_DELAY, id));
        }
        true
    }

    fn choose(&mut self, index: usize) -> Outcome {
        let Some(level) = self.front() else { return Outcome::Nothing };
        self.navigate_at = None;
        let entry = &self.levels[level].list.entries[index];
        let item = &entry.item;
        if !item.enabled {
            return Outcome::Nothing;
        }
        if entry.is_header {
            self.close_submenu();
            return Outcome::Nothing;
        }
        let id = item.id.clone();
        if item.submenu.is_some() {
            self.opens = Some(id);
            return Outcome::Nothing;
        }
        let keeps_open = item.keeps_open;
        if keeps_open {
            self.highlight(Some(index), false);
            self.unhighlight_at = Some(self.elapsed + UNHIGHLIGHT_DELAY);
        }
        Outcome::Chosen { id, keeps_open }
    }

    pub fn press(&mut self, at: Point) {
        let Some(front) = self.front() else { return };
        let level = self.level_at(at);
        self.held = Some(Held { start: at, inside: level.is_some() });
        self.unhighlight_at = None;
        if level == Some(front)
            && let Some((environment, _)) = self.opening.known()
        {
            let origin = self.host_corner(front);
            let level = &mut self.levels[front];
            let extent = level.host.bounds().size;
            level.press.begin(at - origin, extent, environment.appearance);
        }
        if level.is_some() {
            self.highlight(self.entry_at(at), true);
        }
    }

    /// Where the front corner of a level is while nothing presses it.
    fn host_corner(&self, level: usize) -> Point {
        let host = &self.levels[level].host;
        let half = point(host.bounds().size.width / 2.0, host.bounds().size.height / 2.0);
        self.opening.stage().placement().apply(host.position()) - half
    }

    /// `pressed` tells whether the mouse button is down. Returns the outcome and whether the host needs to wake.
    pub fn move_to(&mut self, at: Point, pressed: bool) -> (Outcome, bool) {
        let Some(front) = self.front() else { return (Outcome::Nothing, false) };
        match self.held {
            Some(held) if pressed => {
                if !held.inside {
                    let way = at - held.start;
                    if way.x.abs().max(way.y.abs()) >= OUTSIDE_MOVEMENT {
                        return (Outcome::Dismissed, true);
                    }
                    return (Outcome::Nothing, false);
                }
                let origin = self.host_corner(front);
                let level = &mut self.levels[front];
                let extent = level.host.bounds().size;
                level.press.move_to(at - origin, extent);
                self.highlight(self.entry_at(at), true);
                (Outcome::Nothing, true)
            }
            _ => {
                let was_held = self.held.take().is_some();
                self.levels[front].press.end();
                let changed = self.highlight(self.entry_at(at), false);
                (Outcome::Nothing, was_held || changed)
            }
        }
    }

    pub fn release(&mut self, at: Point) -> Outcome {
        let Some(held) = self.held.take() else { return Outcome::Nothing };
        let Some(front) = self.front() else { return Outcome::Nothing };
        self.levels[front].press.end();
        if !held.inside {
            return if self.level_at(at).is_none() { Outcome::Dismissed } else { Outcome::Nothing };
        }
        if let Some(index) = self.levels[front].list.highlighted()
            && self.entry_at(at) == Some(index)
        {
            let outcome = self.choose(index);
            if self.unhighlight_at.is_none() && self.opens.is_none() {
                self.highlight(None, false);
            }
            return outcome;
        }
        // Letting go over a menu that is covered goes back to it.
        if self.level_at(at).is_some_and(|level| level < front) {
            self.close_submenu();
        }
        self.unselectable = None;
        self.highlight(None, false);
        Outcome::Nothing
    }

    pub fn follow(&mut self, button: Rect, tint: Option<Color>) {
        let by = self.opening.follow(button, tint);
        for level in self.levels.iter_mut().skip(1) {
            for (value, by) in level.frame.iter_mut().zip([by.x, by.y]) {
                value.value += by;
                value.target += by;
            }
            (level.rest, level.row) = (level.rest.offset(by), level.row.offset(by));
        }
    }

    pub fn scroll(&mut self, distance: f64, at: Point) -> bool {
        let Some(front) = self.front() else { return false };
        let moved = self.levels[front].list.scroll_by(distance);
        if moved {
            self.highlight(self.entry_at(at), false);
        }
        moved
    }

    pub fn key(&mut self, key: &str) -> Option<Outcome> {
        let front = self.front()?;
        let highlighted = self.levels[front].list.highlighted();
        match along(key, gpui::is_right_to_left()) {
            "escape" => return Some(Outcome::Dismissed),
            "left" => self.close_submenu(),
            "right" => {
                if let Some(index) = highlighted
                    && !self.levels[front].list.entries[index].is_header
                    && self.levels[front].list.entries[index].item.submenu.is_some()
                {
                    return Some(self.choose(index));
                }
            }
            "up" | "down" => {
                let next = self.levels[front].list.neighbor(key == "down");
                self.highlight(next, false);
                if let Some(next) = next {
                    self.levels[front].list.reveal(next);
                }
            }
            "enter" | "space" => {
                if let Some(index) = highlighted {
                    return Some(self.choose(index));
                }
            }
            _ => return None,
        }
        Some(Outcome::Nothing)
    }

    /// Moves everything on and returns whether it goes on. A menu that is closing and does not is gone.
    pub fn advance(
        &mut self,
        environment: Environment,
        container: Container,
        window: &Window,
        now: f64,
        time: f64,
    ) -> bool {
        self.begin(environment, container, window);
        self.elapsed += time;
        let closing = self.opening.is_closing();
        let (mut moves, arrived) = self.opening.advance(time);
        if arrived {
            self.levels[0].list.flash_indicator();
        }
        let anchor_y = if self.opening.hangs_down() { 0.0 } else { 1.0 };
        for index in 0..self.levels.len() {
            let covered = self.levels.get(index + 1).is_some_and(|next| !next.closing);
            let center = self.host_corner(index);
            let level = &mut self.levels[index];
            level.scale.target = if covered { COVERED_SCALE } else { 1.0 };
            let (goes, returns) = (Spring::from_response(0.4, 0.85), Spring::from_response(0.4, 1.0));
            moves |= follow(&mut level.scale, if covered { goes } else { returns }, time, 0.0001);
            if index > 0 {
                let spring = if level.closing { returns } else { goes };
                for value in &mut level.frame {
                    moves |= follow(value, spring, time, 0.01);
                }
                moves |= follow(&mut level.opacity, spring, time, 0.001);
                let title = if level.closing { 0.5 } else { 0.2 };
                moves |= follow(&mut level.title, Spring::from_response(title, 1.0), time, 0.001);
            }
            moves |= level.list.advance(time);
            let extent = level.host.bounds().size;
            let center = center + point(extent.width / 2.0, extent.height / 2.0);
            if !closing {
                moves |= level.press.advance(extent, center, anchor_y, now, time);
            }
        }
        while let [.., level] = &self.levels[..]
            && level.closing
            && (level.frame[3].value - level.frame[3].target).abs() < 0.5
            && level.opacity.value < 0.01
        {
            self.remove_level();
        }
        moves |= self.keep_time();
        self.lay_out(&environment);
        moves
    }

    fn keep_time(&mut self) -> bool {
        if let Some(at) = self.unhighlight_at
            && self.elapsed >= at
        {
            self.unhighlight_at = None;
            self.highlight(None, false);
        }
        if let Some((at, id)) = self.navigate_at.clone()
            && self.elapsed >= at
        {
            self.navigate_at = None;
            let shown = self.front().and_then(|level| {
                let index = self.levels[level].list.highlighted()?;
                (self.levels[level].list.entries[index].item.id == id).then_some(index)
            });
            if let Some(index) = shown {
                self.choose(index);
                self.unselectable = Some(id);
            }
        }
        self.unhighlight_at.is_some() || self.navigate_at.is_some() || self.opens.is_some()
    }

    fn lay_out(&mut self, environment: &Environment) {
        let (frame, list_y) = self.opening.lay_out();
        let (place, anchor, scale) = (self.opening.frame(), self.opening.anchor(), environment.display_scale);
        let edge = place.min_x() + place.size.width * anchor.x;
        for (index, level) in self.levels.iter_mut().enumerate() {
            if index == 0 {
                level.place(frame, list_y);
                let corner = point(edge, frame.min_y());
                let shrunk = scale_about(level.scale.value, corner - frame.center());
                level.host.set_transform(shrunk.after(level.press.transform()));
                self.opening.follow_host();
                let morphing = self.opening.is_morphing();
                level.glass.layer().set_hidden(morphing);
                if !morphing {
                    shape_glass(&level.glass, &level.host, self.opening.glass(), scale);
                }
            } else {
                let frame = level.frame();
                let span = level.rest.size.height - level.row.size.height;
                let expansion =
                    if span > 0.0 { ((frame.size.height - level.row.size.height) / span).clamp(0.0, 1.0) } else { 1.0 };
                level.place(frame, -SECTION_INSET * (1.0 - expansion));
                let list = level.list.layer();
                list.set_position(list.position() + point(level.rest.min_x() - frame.min_x(), 0.0));
                let corner = point(edge, frame.min_y());
                let shrunk = scale_about(level.scale.value, corner - frame.center());
                level.host.set_transform(shrunk.after(level.press.transform()));
                shape_glass(&level.glass, &level.host, material(frame.size, environment), scale);
                level.glass.layer().set_opacity(level.opacity.value.clamp(0.0, 1.0));
                level.list.set_expansion(level.title.value, level.closing);
            }
            let covered = ((1.0 - level.scale.value) / (1.0 - COVERED_SCALE)).clamp(0.0, 1.0);
            level.list.set_opacity(1.0 - 0.5 * covered);
        }
    }
}

impl Level {
    fn set_frame(&mut self, frame: Rect) {
        for (value, start) in self.frame.iter_mut().zip(parts(frame)) {
            value.set(start);
        }
    }

    fn aim(&mut self, frame: Rect) {
        for (value, target) in self.frame.iter_mut().zip(parts(frame)) {
            value.target = target;
        }
    }

    fn frame(&self) -> Rect {
        let [x, y, width, height] = self.frame.map(|value| value.value);
        rect(x, y, width.max(0.0), height.max(0.0))
    }
}

fn parts(frame: Rect) -> [f64; 4] {
    [frame.origin.x, frame.origin.y, frame.size.width, frame.size.height]
}
