//! A question in the middle of the window. A port of UiUi's `AlertController` (MIT, Copyright (c)
//! 2026 ktiays).

use super::body::Body;
use super::opening::follow;
use super::{Container, Dialog, DialogAction, DialogContent, dimming, glass_ground};
use crate::animation::{Animated, Spring, ease_in_out};
use crate::colors::DynamicColor;
use crate::control::Environment;
use crate::flow::moves;
use crate::glass::{GlassGroup, GlassMaterial, GlassShape, GlassVariant};
use crate::menu::MenuPicture;
use crate::press::{Press, PressKind};
use crate::text::{Alignment, Paragraph, TextStyle, text_layer};
use gpui::{FontWeight, SharedString, Window};
use std::rc::Rc;
use uiui_render::color::Color;
use uiui_render::geometry::{Affine, Point, Rect, Size, point, rect, size};
use uiui_render::layer::{Contents, CornerCurve, Glyph, Layer};

const WIDTH: f64 = 320.0;
const PAGE_TITLE: TextStyle = TextStyle::new(24.0, 30.0).weight(FontWeight::BOLD);
/// Longer words are read more easily when they are not as grey.
const PAGE_WORDS: DynamicColor = DynamicColor::LABEL.with_alpha(0.7);
const RADIUS: f64 = 34.0;
const LABEL_INSET: f64 = 30.0;
const ACTION_INSET: f64 = 16.0;
const ACTION_SPACING: f64 = 8.0;
const ACTION_HEIGHT: f64 = 48.0;
const ACTION_MARGIN: f64 = 12.0;
const WINDOW_INSET: f64 = 8.0;
const DURATION: f64 = 0.404;
/// The pace of a critically damped spring that is a thousandth away after [`DURATION`].
const PACE: f64 = 9.233_413_476_451_586 / DURATION;
const HIGHLIGHT_DURATION: f64 = 0.1;
/// How far a view is below the words.
const CONTENT_ABOVE: f64 = 10.0;
/// How far the picture of an action is before its label.
const PICTURE_GAP: f64 = 9.0;
/// How far the picture above the title is from the upper edge, and from the title.
const PICTURE_INSETS: [f64; 2] = [26.0, 8.0];
/// How long the words before go away, and then the new ones come.
const SWAP: f64 = 0.12;

fn fraction(time: f64) -> f64 {
    if time >= DURATION { 1.0 } else { Spring::from_response(std::f64::consts::TAU / PACE, 1.0).value(1.0, 0.0, time) }
}

struct Pill {
    action: DialogAction,
    frame: Rect,
    /// Where it is seen on the way there, as its corner and its size.
    seen: [Animated; 4],
    layer: Layer,
    fill: Layer,
    /// Where the fill's opacity comes from and goes to, and since when.
    fade: (f64, f64, f64),
    /// The label and the picture before it, laid out for `frame`.
    words: Layer,
    /// The ones it had, and the middle they were laid out around.
    old_words: Option<(Layer, Point)>,
    label: Layer,
    glyphs: Rc<[Glyph]>,
    /// The fill and the words before and now, and since when.
    colors: ([Color; 2], [Color; 2], f64),
}

impl Pill {
    fn colors(&self) -> [Color; 2] {
        let (from, to, time) = self.colors;
        let way = ease_in_out(time / SWAP);
        [from[0].mix(to[0], way), from[1].mix(to[1], way)]
    }

    fn paint(&self) {
        let [fill, ink] = self.colors();
        self.fill.set_background(fill);
        self.label.set_contents(Contents::Text { glyphs: self.glyphs.clone(), color: ink, fineness: 1 });
    }

    fn seen(&self) -> Rect {
        let [x, y, width, height] = self.seen.map(|side| side.value);
        rect(x, y, width, height)
    }

    fn place(&self) {
        let seen = self.seen();
        self.fill.set_frame(seen);
        let old = self.old_words.as_ref().map(|(words, middle)| (words, *middle));
        for (words, middle) in old.into_iter().chain([(&self.words, self.frame.center())]) {
            words.set_frame(Rect { origin: seen.center() - middle, size: Size::default() });
        }
    }

    fn opacity(&self) -> f64 {
        let (from, to, time) = self.fade;
        from + (to - from) * ease_in_out(time / HIGHLIGHT_DURATION)
    }

    fn highlight(&mut self, on: bool) {
        let to = if on { 0.4 } else { 1.0 };
        if self.fade.1 != to {
            self.fade = (self.opacity(), to, 0.0);
        }
    }
}

fn sides(frame: Rect) -> [f64; 4] {
    [frame.min_x(), frame.min_y(), frame.size.width, frame.size.height]
}

/// Whether two layers draw the same at the same place.
fn is_same(one: &Layer, other: &Layer) -> bool {
    let draws_same = match (one.contents(), other.contents()) {
        (Contents::None, Contents::None) => true,
        (Contents::Image { data, tint }, Contents::Image { data: other, tint: to }) => {
            Rc::ptr_eq(&data, &other) && tint == to
        }
        (Contents::Text { glyphs, color, .. }, Contents::Text { glyphs: other, color: to, .. }) => {
            glyphs == other && color == to
        }
        _ => false,
    };
    let (parts, others) = (one.sublayers(), other.sublayers());
    draws_same
        && one.position() == other.position()
        && one.bounds() == other.bounds()
        && one.background() == other.background()
        && one.corner_radii() == other.corner_radii()
        && parts.len() == others.len()
        && parts.iter().zip(&others).all(|(part, other)| is_same(part, other))
}

/// How much room the picture of an action takes from its label.
fn picture_room(action: &DialogAction) -> f64 {
    action.picture.as_ref().map_or(0.0, |picture| picture.size().width + PICTURE_GAP)
}

/// Puts a picture on a layer, with its corner on a pixel.
fn put(picture: &MenuPicture, on: &Layer, corner: Point, environment: &Environment) -> Layer {
    let layer = picture.layer(environment.appearance);
    let origin = point(environment.to_pixel(corner.x), environment.to_pixel(corner.y));
    layer.set_frame(Rect { origin, size: picture.size() });
    on.add_sublayer(&layer);
    layer
}

fn action_style(action: &DialogAction) -> TextStyle {
    TextStyle::BODY.weight(if action.preferred { FontWeight::SEMIBOLD } else { FontWeight::MEDIUM })
}

/// The title of an action, made smaller when it is too wide, and how far its baseline is below the
/// middle of the action. Reuses `wanted` when it already fits.
fn action_label(action: &DialogAction, wanted: Paragraph, room: f64, window: &Window) -> (Paragraph, f64) {
    let style = action_style(action);
    let width = wanted.width();
    let scale = (room / width.max(1.0)).clamp(0.58, 1.0);
    let scaled_line_height = style.line_height * scale;
    let text = if scale == 1.0 && width <= room.max(1.0) {
        wanted
    } else {
        let style = TextStyle { size: style.size * scale, line_height: scaled_line_height, ..style };
        Paragraph::new(&action.label, style, room.max(1.0), 1, window)
    };
    let below = text.baseline_in_line() - scaled_line_height / 2.0;
    (text, below)
}

impl Before {
    /// Takes away what the other one has as well. What is new there has to come.
    fn meets(&mut self, new: &Layer) {
        let all = self.content.sublayers();
        let old = all.iter().find(|old| **old != self.row && is_same(old, new));
        old.into_iter().for_each(Layer::remove_from_superlayer);
        self.comes.push((new.clone(), old.map_or(0.0, Layer::opacity)));
    }

    fn end(&self) {
        self.content.remove_from_superlayer();
        self.goes.iter().for_each(|(layer, _)| layer.remove_from_superlayer());
    }
}

/// What was on a card until something else came. What both have is not part of it, and stays as it is.
struct Before {
    content: Layer,
    row: Layer,
    /// How high the card was for it.
    height: f64,
    /// For how long something else is there.
    since: f64,
    /// The other one was laid out, and what follows is known.
    is_met: bool,
    /// Words that go on an action that stays, and what only the other one has. With how much was seen of each.
    goes: Vec<(Layer, f64)>,
    comes: Vec<(Layer, f64)>,
}

pub(super) struct DialogStage {
    dialog: Dialog,
    /// The app's view on it, and where it is on the card.
    body: Option<(Body, Rect)>,
    /// How far down the view is. `None` until it was laid out.
    top: Option<Animated>,
    /// How high it is. What leaves it is seen until the card is as high as what comes.
    tall: Option<Animated>,
    root: Layer,
    dim: Layer,
    card: Layer,
    glass: GlassGroup,
    content: Layer,
    /// The actions on that. They stay at the lower edge while the card takes another height.
    row: Layer,
    before: Option<Before>,
    press: Press,
    pills: Vec<Pill>,
    /// `None` until it was laid out.
    height: Option<Animated>,
    environment: Option<(Environment, Container)>,
    glass_key: Option<(Size, Environment)>,
    /// Since it began to come or go.
    time: f64,
    closing: bool,
    /// The press began on an action, which selects among them until it ends.
    selecting: bool,
}

impl DialogStage {
    pub fn new(dialog: &Dialog) -> Self {
        let [root, dim, card, content, row] = std::array::from_fn(|_| Layer::new());
        let glass = GlassGroup::new(1.0);
        let mut press = Press::new(PressKind::Glass);
        root.add_sublayer(&dim);
        root.add_sublayer(&card);
        card.add_sublayer(glass.layer());
        card.add_sublayer(&content);
        card.add_sublayer(press.layer());
        press.set_corner_radius(RADIUS);
        let body = dialog.content.as_ref().map(|content| (Body::new(content.view.clone()), Rect::default()));
        if let Some((body, _)) = &body {
            card.insert_sublayer(body.layer(), 2);
        }
        Self {
            dialog: dialog.clone(),
            body,
            top: None,
            tall: None,
            root,
            dim,
            card,
            glass,
            content,
            row,
            before: None,
            press,
            pills: Vec::new(),
            height: None,
            environment: None,
            glass_key: None,
            time: 0.0,
            closing: false,
            selecting: false,
        }
    }

    pub fn layer(&self) -> &Layer {
        &self.root
    }

    /// Turns it into another question. It takes its height, and only what is written on it changes.
    pub fn turn(&mut self, dialog: &Dialog) {
        if self.dialog == *dialog {
            return;
        }
        let is_new = |view: &DialogContent| self.dialog.content.as_ref().is_none_or(|before| before.view != view.view);
        if dialog.content.as_ref().is_none_or(is_new) {
            (self.top, self.tall) = (None, None);
            if let Some((body, _)) = self.body.take() {
                body.layer().remove_from_superlayer();
            }
            self.body = dialog.content.as_ref().map(|content| {
                let body = Body::new(content.view.clone());
                self.card.insert_sublayer(body.layer(), self.card.sublayers().len() - 1);
                (body, Rect::default())
            });
        }
        // It may be another one again before it was laid out as this one.
        if self.before.as_ref().is_none_or(|before| before.is_met) {
            let content = Layer::new();
            self.card.insert_sublayer(&content, 1);
            let content = std::mem::replace(&mut self.content, content);
            let row = std::mem::replace(&mut self.row, Layer::new());
            let height = self.height.map_or(0.0, |height| height.target);
            let before =
                Before { content, row, height, since: 0.0, is_met: false, goes: Vec::new(), comes: Vec::new() };
            if let Some(older) = self.before.replace(before) {
                older.end();
            }
        }
        self.dialog = dialog.clone();
        self.selecting = false;
        // It is laid out once more.
        self.environment = None;
    }

    pub fn body(&self) -> Option<(&Body, Rect)> {
        let corner = self.frame().origin;
        self.body.as_ref().map(|(body, place)| (body, place.offset(corner)))
    }

    pub fn is_steady(&self) -> bool {
        !self.closing
    }

    pub fn close(&mut self) {
        if self.closing {
            return;
        }
        // What has not come all the way leaves from where it is.
        let shown = fraction(self.time);
        (self.closing, self.selecting) = (true, false);
        let target = 1.0 - shown;
        let (mut lo, mut hi) = (0u32, 404u32);
        while lo < hi {
            let mid = (lo + hi) / 2;
            if fraction(f64::from(mid) / 1000.0) >= target {
                hi = mid;
            } else {
                lo = mid + 1;
            }
        }
        self.time = if fraction(f64::from(lo) / 1000.0) >= target { f64::from(lo) / 1000.0 } else { 0.0 };
        self.press.cancel();
    }

    fn width(&self) -> f64 {
        self.dialog.width.map_or(WIDTH, |width| f64::from(f32::from(width)))
    }

    /// The card at rest.
    pub fn frame(&self) -> Rect {
        let Some((_, container)) = self.environment else { return Rect::default() };
        let height = self.height.map_or(0.0, |height| height.value).min(container.inside(WINDOW_INSET).size.height);
        let center = container.inside(0.0).center();
        let room = container.inside(WINDOW_INSET);
        let top = (center.y - height / 2.0).min(room.max_y() - height).max(room.min_y());
        rect(center.x - self.width() / 2.0, top, self.width(), height)
    }

    /// The actions as they are laid out, with where they are in the window.
    pub fn actions(&self) -> impl Iterator<Item = (&DialogAction, Rect)> {
        let corner = self.frame().origin;
        self.pills.iter().map(move |pill| (&pill.action, pill.frame.offset(corner)))
    }

    fn pill_at(&self, at: Point) -> Option<usize> {
        let corner = self.frame().origin;
        self.pills.iter().position(|pill| pill.frame.offset(corner).contains(at))
    }

    fn highlight(&mut self, at: Option<Point>) {
        let hit = at.and_then(|at| self.pill_at(at));
        for (index, pill) in self.pills.iter_mut().enumerate() {
            pill.highlight(hit == Some(index) && pill.action.enabled);
        }
    }

    pub fn press(&mut self, at: Point) {
        let frame = self.frame();
        if self.closing || !frame.contains(at) {
            return;
        }
        if let Some((environment, _)) = self.environment {
            self.press.begin(at - frame.origin, frame.size, environment.appearance);
        }
        let group = self.pills.iter().map(|pill| pill.frame.min_y()).fold(f64::INFINITY, f64::min) - ACTION_INSET;
        self.selecting = at.y - frame.min_y() >= group;
        if self.selecting {
            self.highlight(Some(at));
        }
    }

    /// Returns whether the host needs to wake.
    pub fn move_to(&mut self, at: Point, pressed: bool) -> bool {
        if !pressed {
            let was_selecting = std::mem::take(&mut self.selecting);
            self.press.end();
            self.highlight(None);
            return was_selecting;
        }
        let frame = self.frame();
        self.press.move_to(at - frame.origin, frame.size);
        if self.selecting {
            self.highlight(Some(at));
        }
        true
    }

    /// Returns the action that was let go of.
    pub fn release(&mut self, at: Point) -> Option<SharedString> {
        self.press.end();
        let selecting = std::mem::take(&mut self.selecting);
        self.highlight(None);
        let hit = self.pill_at(at).filter(|_| selecting && !self.closing)?;
        let action = &self.pills[hit].action;
        action.enabled.then(|| action.id.clone())
    }

    fn lay_out(&mut self, environment: &Environment, window: &Window) {
        for layer in [&self.content, &self.row] {
            layer.sublayers().iter().for_each(Layer::remove_from_superlayer);
        }
        self.content.add_sublayer(&self.row);
        // Laid out anew for another window or look, everything is at its place at once.
        let mut before = self.before.take();
        if let Some(met) = before.take_if(|before| std::mem::replace(&mut before.is_met, true)) {
            met.end();
        }
        let mut old_pills: Vec<_> = std::mem::take(&mut self.pills).into_iter().map(Some).collect();
        let color = |color: DynamicColor| color.resolve(environment.appearance);
        let card = self.width();
        let width = card - 2.0 * LABEL_INSET;
        let Dialog { picture, title, message, actions, content, width: page } = self.dialog.clone();
        let (titled, told) = (!title.is_empty(), !message.is_empty());
        let headline = TextStyle::BODY.weight(FontWeight::SEMIBOLD);
        let title_style = match page {
            Some(_) => PAGE_TITLE,
            None if told || content.is_some() => headline,
            None => TextStyle::BODY,
        };
        let title_look = (title_style, DynamicColor::LABEL);
        let message_look = if page.is_some() {
            (TextStyle::SUBHEADLINE, PAGE_WORDS)
        } else if titled {
            (TextStyle::SUBHEADLINE, DynamicColor::SECONDARY_LABEL)
        } else {
            (TextStyle::BODY, DynamicColor::LABEL)
        };
        let labels: Vec<_> = [(&title, title_look), (&message, message_look)]
            .into_iter()
            .filter(|(text, _)| !text.is_empty())
            .map(|(text, (style, ink))| (Paragraph::new(text, style, width, usize::MAX, window), style, ink))
            .collect();
        let wraps = page.is_some() || labels.iter().any(|(text, ..)| text.line_count() > 1);
        let alignment = match (wraps, gpui::is_right_to_left()) {
            (false, _) => Alignment::Center,
            (true, false) => Alignment::Leading,
            (true, true) => Alignment::Trailing,
        };
        let mut baseline = 0.0;
        if let Some(picture) = &picture {
            let [above, below] = PICTURE_INSETS;
            let room = width - picture.size().width;
            let x = match alignment {
                Alignment::Leading => 0.0,
                Alignment::Center => room / 2.0,
                Alignment::Trailing => room,
            };
            let layer = put(picture, &self.content, point(LABEL_INSET + x, above), environment);
            before.iter_mut().for_each(|before| before.meets(&layer));
            baseline = above + picture.size().height + below - 18.0;
        }
        for (index, (text, style, ink)) in labels.iter().enumerate() {
            baseline += match index {
                0 if labels.len() == 1 && actions.is_empty() && content.is_none() => 30.0 + style.line_height,
                0 if page.is_some() => 24.0 + style.line_height,
                0 => 18.0 + style.line_height,
                _ => 8.0 + style.line_height,
            };
            let label = text_layer(text.glyphs(LABEL_INSET, baseline, width, alignment), color(*ink));
            self.content.add_sublayer(&label);
            before.iter_mut().for_each(|before| before.meets(&label));
            baseline += text.drop();
        }
        let mut header = match (labels.is_empty(), actions.is_empty()) {
            (true, _) => 0.0,
            (_, true) => baseline + LABEL_INSET,
            _ => baseline + 8.0,
        };
        if let (Some(content), Some((_, place))) = (&content, &mut self.body) {
            let top = if labels.is_empty() { ACTION_INSET } else { baseline + 8.0 + CONTENT_ABOVE };
            let height = f64::from(f32::from(content.height));
            let from = self.top.get_or_insert(Animated::at(top));
            from.target = top;
            let tall = self.tall.get_or_insert(Animated::at(height));
            tall.target = height;
            *place = rect(ACTION_INSET, from.value, card - 2.0 * ACTION_INSET, tall.value);
            header = top + height + if actions.is_empty() { ACTION_INSET } else { 0.0 };
        }

        let count = actions.len();
        let room = card - 2.0 * ACTION_INSET;
        let share = (room - (count.max(1) - 1) as f64 * ACTION_SPACING) / count.max(1) as f64;
        let mut titles: Vec<Option<Paragraph>> = actions
            .iter()
            .map(|action| Some(Paragraph::new(&action.label, action_style(action), 1e6, 1, window)))
            .collect();
        let in_row =
            count < 3 && titles.iter().flatten().zip(&actions).all(|(title, action)| {
                title.width().ceil() + picture_room(action) + 2.0 * ACTION_MARGIN <= share
            });
        let mut order: Vec<usize> = (0..count).filter(|&index| !actions[index].cancels).collect();
        let cancels = (0..count).filter(|&index| actions[index].cancels);
        if in_row {
            order.splice(0..0, cancels);
        } else {
            order.extend(cancels);
        }
        if in_row && gpui::is_right_to_left() {
            order.reverse();
        }
        let rows = if in_row { 1 } else { count } as f64;
        let below =
            if count == 0 { 0.0 } else { 2.0 * ACTION_INSET + rows * ACTION_HEIGHT + (rows - 1.0) * ACTION_SPACING };
        let height = (header + below).max(44.0);
        // Both rows are at the lower edge of the card, wherever that is on the way.
        let lower = before.as_ref().map_or(0.0, |before| height - before.height);
        for (place, index) in order.into_iter().enumerate() {
            let (place, top) = (place as f64, header + ACTION_INSET);
            let frame = if in_row {
                rect(ACTION_INSET + place * (share + ACTION_SPACING), top, share, ACTION_HEIGHT)
            } else {
                rect(ACTION_INSET, top + place * (ACTION_HEIGHT + ACTION_SPACING), room, ACTION_HEIGHT)
            };
            let action = &actions[index];
            let tinted = action.preferred && action.enabled && !action.destructive;
            let ink = match action {
                DialogAction { enabled: false, .. } => DynamicColor::TERTIARY_LABEL,
                DialogAction { destructive: true, .. } => DynamicColor::RED,
                DialogAction { preferred: true, .. } => DynamicColor::WHITE,
                _ => DynamicColor::LABEL,
            };
            // It is the same one if it does the same, or if it takes the place of one that is gone.
            let same = |pill: &Pill| pill.action.id == action.id;
            let in_place = |pill: &Pill| {
                let is_there = sides(pill.frame.offset(point(0.0, lower)));
                is_there.iter().zip(sides(frame)).all(|(side, other)| (side - other).abs() < 0.5)
                    && actions.iter().all(|other| other.id != pill.action.id)
            };
            let find = |is: &dyn Fn(&Pill) -> bool| old_pills.iter().position(|pill| pill.as_ref().is_some_and(is));
            let old = before.as_ref().and_then(|_| find(&same).or_else(|| find(&in_place)));
            let old = old.and_then(|index| old_pills[index].take());
            let layer = Layer::new();
            let fill = Layer::new();
            fill.set_corner_radius(ACTION_HEIGHT / 2.0);
            let colors =
                [color(if tinted { environment.tint } else { DynamicColor::TERTIARY_SYSTEM_FILL }), color(ink)];
            self.row.add_sublayer(&layer);
            layer.add_sublayer(&fill);
            let aside = picture_room(action);
            let room = frame.size.width - 2.0 * ACTION_MARGIN - aside;
            let wanted = titles[index].take().expect("unique action index");
            let (label, below) = action_label(action, wanted, room, window);
            let baseline = environment.to_pixel(frame.center().y + below);
            let is_mirrored = gpui::is_right_to_left();
            let from = frame.min_x() + ACTION_MARGIN + if is_mirrored { 0.0 } else { aside };
            let glyphs = label.glyphs(from, baseline, room, Alignment::Center);
            let wide = label.width();
            let [words, label] = [(); 2].map(|()| Layer::new());
            words.add_sublayer(&label);
            layer.add_sublayer(&words);
            if let Some(picture) = &action.picture {
                let Size { width, height } = picture.size();
                let free = (room - wide) / 2.0;
                let x = if is_mirrored { from + free + wide + PICTURE_GAP } else { from + free - PICTURE_GAP - width };
                put(picture, &words, point(x, frame.center().y - height / 2.0), environment);
            }
            let mut pill = Pill {
                action: action.clone(),
                frame,
                seen: sides(frame).map(Animated::at),
                layer,
                fill,
                fade: (1.0, 1.0, HIGHLIGHT_DURATION),
                words,
                old_words: None,
                label,
                glyphs: glyphs.into(),
                colors: (colors, colors, SWAP),
            };
            match (old, &mut before) {
                (Some(old), Some(before)) => {
                    old.layer.remove_from_superlayer();
                    before.comes.push((pill.layer.clone(), old.layer.opacity()));
                    pill.colors = (old.colors(), colors, 0.0);
                    pill.fade = old.fade;
                    pill.fill.set_opacity(pill.opacity());
                    pill.seen = old.seen;
                    pill.seen[1].value += lower;
                    for (side, target) in pill.seen.iter_mut().zip(sides(frame)) {
                        side.target = target;
                    }
                    let is_said =
                        |action: &DialogAction| (action.label.clone(), action.preferred, picture_room(action));
                    if is_said(&old.action) != is_said(action) {
                        pill.layer.insert_sublayer(&old.words, 1);
                        before.goes.push((old.words.clone(), old.words.opacity()));
                        before.comes.push((pill.words.clone(), 0.0));
                        pill.old_words = Some((old.words, old.frame.center()));
                    }
                }
                (_, Some(before)) => before.comes.push((pill.layer.clone(), 0.0)),
                _ => {}
            }
            pill.place();
            pill.paint();
            self.pills.push(pill);
        }
        self.before = before;
        self.height.get_or_insert(Animated::at(height)).target = height;
    }

    /// Moves everything on and returns whether it goes on. A dialog that is closing and does not is gone.
    pub fn advance(
        &mut self,
        environment: Environment,
        container: Container,
        window: &Window,
        now: f64,
        time: f64,
        still: bool,
    ) -> bool {
        let is_new = self.environment.replace((environment, container)) != Some((environment, container));
        if is_new {
            self.lay_out(&environment, window);
        }
        // What leaves the view is taken from where it was seen, so nothing has moved by then.
        let step = if is_new { 0.0 } else { time };
        let mut moves = if self.time < DURATION {
            self.time = (self.time + time).min(DURATION);
            self.time < DURATION
        } else {
            false
        };
        if let Some(height) = &mut self.height {
            if still {
                height.set(height.target);
            }
            moves |= follow(height, self::moves(), step, 0.05);
        }
        if let (Some((_, place)), Some(top), Some(tall)) = (&mut self.body, &mut self.top, &mut self.tall) {
            for side in [&mut *top, &mut *tall] {
                if still {
                    side.set(side.target);
                }
                moves |= follow(side, self::moves(), step, 0.05);
            }
            place.origin.y = environment.to_pixel(top.value);
            place.size.height = tall.value;
        }
        if let Some(before) = &mut self.before {
            before.since = if still { 2.0 * SWAP } else { before.since + time };
            let left = 1.0 - ease_in_out(before.since / SWAP);
            before.content.set_opacity(left);
            before.goes.iter().for_each(|(layer, from)| layer.set_opacity(from * left));
            let come = ease_in_out((before.since - 0.5 * SWAP) / SWAP);
            before.comes.iter().for_each(|(layer, from)| layer.set_opacity(from + (1.0 - from) * come));
            if before.since < 1.5 * SWAP {
                moves = true;
            } else {
                before.end();
                self.before = None;
                self.pills.iter_mut().for_each(|pill| pill.old_words = None);
            }
        }
        let part = fraction(self.time);
        let shown = if self.closing { 1.0 - part } else { part };
        for pill in &mut self.pills {
            let mut goes_on = false;
            for side in &mut pill.seen {
                if still {
                    side.set(side.target);
                }
                goes_on |= follow(side, self::moves(), step, 0.05);
            }
            pill.place();
            moves |= goes_on;
            if pill.fade.2 < HIGHLIGHT_DURATION {
                pill.fade.2 = (pill.fade.2 + time).min(HIGHLIGHT_DURATION);
                moves |= pill.fade.2 < HIGHLIGHT_DURATION;
                pill.fill.set_opacity(pill.opacity());
            }
            if pill.colors.2 < SWAP {
                pill.colors.2 = if still { SWAP } else { (pill.colors.2 + time).min(SWAP) };
                moves |= pill.colors.2 < SWAP;
                pill.paint();
            }
        }
        let frame = self.frame();
        moves |= self.press.advance(frame.size, frame.center(), 0.0, now, time);

        let bounds = Rect::from_size(frame.size);
        self.root.set_frame(Rect::from_size(container.size));
        self.dim.set_frame(Rect::from_size(container.size));
        self.dim.set_background(dimming(environment.appearance));
        self.dim.set_opacity(shown);
        self.card.set_bounds(bounds);
        self.card.set_position(frame.center());
        let scale = if self.closing { 1.0 } else { 1.2 - 0.2 * shown };
        self.card.set_transform(Affine::scale(scale, scale).after(self.press.transform()));
        self.card.set_opacity(shown);
        // Only what is about to change can be higher than the card is.
        let height = self.height.unwrap_or_default();
        let is_turning = moves && height.value != height.target;
        let old = self.before.as_ref().map(|before| (&before.content, &before.row, before.height));
        for (words, row, own) in old.into_iter().chain([(&self.content, &self.row, height.target)]) {
            words.set_frame(bounds);
            words.set_masks_to_bounds(is_turning);
            words.set_corner_radius(if is_turning { RADIUS } else { 0.0 });
            let by = if is_turning { height.value - own } else { 0.0 };
            row.set_frame(bounds.offset(point(0.0, by)));
        }
        if let Some((_, place)) = &self.body {
            let place = place.offset(frame.origin);
            if let Some((body, _)) = &mut self.body {
                body.ground = glass_ground(environment.appearance);
                body.place(place, frame, container.size, environment.display_scale);
            }
        }
        self.press.layer().set_corner_curve(CornerCurve::Continuous);
        let glass_key = (frame.size, environment);
        if self.glass_key != Some(glass_key) {
            self.glass_key = Some(glass_key);
            self.glass.set_display_scale(environment.display_scale);
            self.glass.set_shapes([GlassShape::new(bounds, RADIUS)]);
            self.glass.set_material(GlassMaterial::resolve(
                GlassVariant::Regular,
                size(frame.size.width, frame.size.height),
                environment.appearance,
                environment.display_scale,
            ));
        }
        moves
    }
}

#[cfg(test)]
mod tests {
    use super::super::{PresentationHost, Stage};
    use super::*;
    use gpui::{TestAppContext, TestBackgroundExecutorExt as _, VisualTestContext};
    use std::time::Duration;

    fn wait(cx: &mut VisualTestContext, seconds: f64) {
        for _ in 0..(seconds * 240.0).round() as u32 {
            cx.executor().advance_clock(Duration::from_secs_f64(1.0 / 240.0));
            cx.run_until_parked_with_frame();
        }
    }

    fn dialog(message: &'static str, actions: Vec<DialogAction>) -> Dialog {
        Dialog { title: "Import".into(), message: message.into(), actions, ..Dialog::default() }
    }

    /// The title, the message, the frame of the first action and its opacity, and how many others are there.
    fn seen(host: &PresentationHost) -> (f64, f64, Rect, f64, usize) {
        let Stage::Dialog(stage) = &host.shown[0].stage else { panic!("not a dialog") };
        let words = stage.content.sublayers();
        let pill = &stage.pills[0];
        (words[1].opacity(), words[2].opacity(), pill.fill.bounds(), pill.layer.opacity(), stage.pills.len())
    }

    #[gpui::test]
    fn what_both_dialogs_have_stays_as_it_is(cx: &mut TestAppContext) {
        cx.update(crate::init).unwrap();
        let (host, cx) = &mut cx.add_window_view(|_, cx| PresentationHost::new(cx));
        let cancel = || DialogAction::new("cancel", "Cancel").cancels();
        let go = || DialogAction::new("go", "Import");
        host.update_in(cx, |host, window, cx| host.present_dialog(dialog("A link", vec![cancel()]), window, cx));
        wait(cx, 1.0);
        let before = host.read_with(cx, |host, _| seen(host));

        host.update_in(cx, |host, window, cx| host.turn_dialog(dialog("Nothing is there", vec![cancel()]), window, cx));
        wait(cx, SWAP / 2.0);
        let (title, message, frame, opacity, _) = host.read_with(cx, |host, _| seen(host));
        assert_eq!((title, opacity), (1.0, 1.0), "the title and the action are in both");
        assert!(message < 0.5, "the sentence is another one: {message}");
        assert_eq!(frame, before.2);

        let two = dialog("Nothing is there", vec![cancel(), go()]);
        host.update_in(cx, |host, window, cx| host.turn_dialog(two, window, cx));
        wait(cx, 0.05);
        let (_, _, narrower, opacity, count) = host.read_with(cx, |host, _| seen(host));
        assert_eq!((opacity, count), (1.0, 2));
        assert!(narrower.size.width < frame.size.width, "it makes room for the other one");
        wait(cx, 1.0);
        let (title, message, there, ..) = host.read_with(cx, |host, _| seen(host));
        assert_eq!((title, message), (1.0, 1.0), "nothing stays behind when one follows another at once");
        assert!(there.size.width < narrower.size.width, "it was still on its way");
    }
}
