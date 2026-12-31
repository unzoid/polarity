//! A button made of glass. At its regular size it is the one of UiUi's navigation bar.

use crate::animation::{Animated, Spring, ease};
use crate::colors::DynamicColor;
use crate::control::{Control, Environment, Extent, Host, Moment, Phase, Touch, control_view};
use crate::flow::{COMES, GOES, moves};
use crate::glass::{Appearance, GlassGroup, GlassMaterial, GlassShape, GlassVariant};
use crate::ink::Ink;
use crate::letters::Letters;
use crate::menu::MenuPicture;
use crate::press::{Press, PressKind};
use crate::symbol::{Symbol, SymbolWeight, center_on_pixels};
use crate::text::{Paragraph, TextStyle};
use gpui::{
    Context, Edges, EventEmitter, FontWeight, Pixels, Role, SharedString, StatefulInteractiveElement, Task, Window,
};
use std::time::Duration;
use uiui_render::color::Color;
use uiui_render::geometry::{Affine, Point, Rect, Size, point, rect, size};
use uiui_render::layer::Layer;

const SYMBOL_GAP: f64 = 6.0;
/// Between a picture and the title.
const PICTURE_GAP: f64 = 8.0;
const CHEVRONS_SIZE: f64 = 11.0;
const CHEVRONS_GAP: f64 = 10.0;
/// Of the colour over the glass of a prominent button.
const PROMINENCE: f32 = 0.88;
/// How long a press waits before it opens a menu.
const MENU_DELAY: f64 = 0.15;
/// How long a button tells that something was done.
const TELLS: Duration = Duration::from_millis(1500);
/// How long a dimmed face takes to come back.
const RETURN: f64 = 0.47;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GlassButtonEvent {
    Pressed,
    /// A button with [`GlassButton::opens_menu`] was held for a moment or clicked. Present the menu
    /// now, so the press goes on in it.
    MenuWanted,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GlassButtonSize {
    Small,
    /// As high as a segmented control of glass, to go beside one.
    Medium,
    #[default]
    Regular,
    Large,
}

impl GlassButtonSize {
    fn height(self) -> f64 {
        match self {
            Self::Small => 34.0,
            Self::Medium => 36.0,
            Self::Regular => 44.0,
            Self::Large => 50.0,
        }
    }

    fn title_inset(self) -> f64 {
        match self {
            Self::Small => 12.0,
            Self::Medium => 14.0,
            Self::Regular => 16.0,
            Self::Large => 20.0,
        }
    }

    fn text(self) -> TextStyle {
        match self {
            Self::Small | Self::Medium => TextStyle::SUBHEADLINE.weight(FontWeight::MEDIUM),
            _ => TextStyle::BODY.weight(FontWeight::MEDIUM),
        }
    }
}

/// What is on the glass, from left to right.
#[derive(Clone, Debug, Default, PartialEq)]
struct Face {
    symbol: Option<Symbol>,
    /// Stands before the title in its own colours, where others have a symbol.
    picture: Option<MenuPicture>,
    title: Option<SharedString>,
    /// Chevrons at the right edge. The rest begins at the left one.
    chevrons: Option<Symbol>,
    size: GlassButtonSize,
    prominent: bool,
    /// It takes something away, so it is red where others have the tint.
    destructive: bool,
}

impl Face {
    /// How much room there is for what stands before the title.
    fn lead(&self) -> f64 {
        match (&self.picture, self.symbol) {
            (Some(picture), _) => picture.size().width + PICTURE_GAP,
            (None, Some(_)) => symbol_side(self.size.text().size) + SYMBOL_GAP,
            (None, None) => 0.0,
        }
    }
}

/// Where a piece of a [`GlassMorph`](crate::GlassMorph) is on its way to its own place.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Gather {
    /// Where all pieces meet, in window points.
    pub center: Point,
    /// 0 while they are one, 1 while each is in its place.
    pub progress: f64,
    /// The one piece that is seen while they are one.
    pub leads: bool,
    /// How far the face has turned, in radians.
    pub turn: f64,
    pub opens: bool,
}

/// How a face turns into another one: which symbols, letters and colours are seen, and how much.
#[derive(Default)]
struct Look {
    letters: Letters,
    /// Where the letters begin.
    start: f64,
    /// Where the picture begins.
    picture: f64,
    /// Each with its middle, and whether it is the one that stays.
    symbols: Vec<(Symbol, f64, f64, bool)>,
    width: Animated,
    /// From 0 to 1: it can be pressed, it is filled with the tint, it has the light of the keyboard, and
    /// something else stands in for the face.
    able: Animated,
    prominent: Animated,
    lit: Animated,
    busy: Animated,
    goes_on: bool,
}

impl Look {
    fn advance(&mut self, time: f64) -> bool {
        let quick = Spring::new(0.2, 0.0);
        self.goes_on = self.letters.advance(time);
        self.width.advance(moves(), time);
        self.goes_on |= self.width.settle(0.2, 10.0);
        for part in [&mut self.able, &mut self.prominent, &mut self.lit, &mut self.busy] {
            part.advance(quick, time);
            self.goes_on |= part.settle(0.004, 0.05);
        }
        for (_, _, here, stays) in &mut self.symbols {
            *here = if *stays { (*here + time / COMES).min(1.0) } else { *here - time / GOES };
            self.goes_on |= *here < 1.0;
        }
        self.symbols.retain(|(_, _, here, stays)| *stays || *here > 0.0);
        self.goes_on
    }

    fn is_at_once(&mut self) {
        for part in [&mut self.width, &mut self.able, &mut self.prominent, &mut self.lit, &mut self.busy] {
            part.set(part.target);
        }
        self.symbols.retain(|(_, _, _, stays)| *stays);
        self.symbols.iter_mut().for_each(|(_, _, here, _)| *here = 1.0);
    }
}

/// How strongly the face is drawn. A press dims it at once.
struct Dimming {
    from: f64,
    value: f64,
    target: f64,
    /// How long it is on its way, until it is there.
    elapsed: Option<f64>,
    /// The press that goes on has dimmed it before.
    again: bool,
}

impl Dimming {
    fn new() -> Self {
        Self { from: 1.0, value: 1.0, target: 1.0, elapsed: None, again: false }
    }

    fn aim(&mut self, target: f64) {
        if self.target == target {
            return;
        }
        (self.from, self.target) = (self.value, target);
        let dims = target < 1.0;
        if dims && !self.again {
            (self.value, self.elapsed) = (target, None);
        } else {
            self.elapsed = Some(0.0);
        }
        self.again |= dims;
    }

    /// Returns whether it goes on.
    fn advance(&mut self, interval: f64) -> bool {
        let Some(elapsed) = &mut self.elapsed else { return false };
        *elapsed += interval;
        let part = (*elapsed / RETURN).min(1.0);
        self.value = self.from + (self.target - self.from) * ease(part);
        if part >= 1.0 {
            self.elapsed = None;
        }
        self.elapsed.is_some()
    }
}

struct Hold {
    since: f64,
    inside: bool,
}

pub struct GlassButton {
    host: Host,
    face: Face,
    /// What it tells for a moment in place of that.
    told: Option<(Face, Task<()>)>,
    /// The button has room for each of these titles.
    room_for: Vec<SharedString>,
    opens_menu: bool,
    is_wide: bool,
    enabled: bool,
    is_busy: bool,
    look: Look,
    layer: Layer,
    glass: GlassGroup,
    glass_key: Option<(Size, Appearance, f64)>,
    variant: GlassVariant,
    /// What moves with a press.
    body: Layer,
    /// The icon and the light of a press. A menu takes both along.
    content: Layer,
    icon: Layer,
    icon_layers: Vec<Layer>,
    press: Press,
    dimming: Dimming,
    hold: Option<Hold>,
    menu_task: Option<Task<()>>,
    /// Something that grew out of the button shows its content now.
    lent: bool,
    /// What that is in the window as long as it is almost the button, whose glass it still is.
    carried: Option<GlassShape>,
    /// Something else draws the glass, along with that of other buttons.
    grouped: bool,
    /// It lies on a larger piece of glass and has none of its own.
    is_bare: bool,
    /// What a bare one is filled with while it has the light of the keyboard.
    plate: Layer,
    /// How far around it a press still means it.
    reach: Edges<Pixels>,
    /// How much wider it is than its face.
    spread: Pixels,
    light: Color,
    gather: Option<Gather>,
    /// How far the button is from its place.
    offset: Point,
    drawn: Option<(Face, bool, Environment, Size, gpui::Font)>,
    title_paragraph: Option<(SharedString, GlassButtonSize, gpui::Font, Paragraph)>,
    room_width: Option<(GlassButtonSize, gpui::Font, f64)>,
    origin: Point,
    advanced_at: Option<f64>,
}

control_view!(GlassButton);
impl EventEmitter<GlassButtonEvent> for GlassButton {}

impl GlassButton {
    fn new(face: Face) -> Self {
        let [layer, body, content, icon, plate] = std::array::from_fn(|_| Layer::new());
        let glass = GlassGroup::new(1.0);
        let press = Press::new(PressKind::Glass);
        layer.add_sublayer(glass.layer());
        layer.add_sublayer(&body);
        body.add_sublayer(&plate);
        body.add_sublayer(&content);
        content.add_sublayer(&icon);
        content.add_sublayer(press.layer());
        Self {
            host: Host::default(),
            face,
            told: None,
            room_for: Vec::new(),
            opens_menu: false,
            is_wide: false,
            enabled: true,
            is_busy: false,
            look: Look::default(),
            layer,
            glass,
            glass_key: None,
            variant: GlassVariant::Regular,
            body,
            content,
            icon,
            icon_layers: Vec::new(),
            press,
            dimming: Dimming::new(),
            hold: None,
            menu_task: None,
            lent: false,
            carried: None,
            grouped: false,
            is_bare: false,
            plate,
            reach: Edges::default(),
            spread: Pixels::ZERO,
            light: Color::CLEAR,
            gather: None,
            offset: point(0.0, 0.0),
            drawn: None,
            title_paragraph: None,
            room_width: None,
            origin: point(0.0, 0.0),
            advanced_at: None,
        }
    }

    /// A round button.
    pub fn symbol(symbol: Symbol, label: impl Into<SharedString>, _: &mut Context<Self>) -> Self {
        let mut button = Self::new(Face { symbol: Some(symbol), ..Face::default() });
        button.host.label = Some(label.into());
        button
    }

    pub fn title(title: impl Into<SharedString>, _: &mut Context<Self>) -> Self {
        let title = title.into();
        let mut button = Self::new(Face { title: Some(title.clone()), ..Face::default() });
        button.host.label = Some(title);
        button
    }

    /// Puts a symbol before the title.
    pub fn with_symbol(mut self, symbol: Symbol) -> Self {
        self.face.symbol = Some(symbol);
        self
    }

    /// Puts a picture before the title, such as the logo of what it is about.
    pub fn with_picture(mut self, picture: MenuPicture) -> Self {
        self.face.picture = Some(picture);
        self
    }

    pub fn size(mut self, size: GlassButtonSize) -> Self {
        self.face.size = size;
        self
    }

    /// Fills the glass with the tint, for the one button that matters most.
    pub fn prominent(mut self) -> Self {
        self.face.prominent = true;
        self
    }

    /// Fills the glass with red, for one that takes something away for good.
    pub fn destructive(mut self) -> Self {
        self.face.destructive = true;
        self.prominent()
    }

    fn own_tint(&self, environment: &Environment) -> Color {
        let tint = if self.face.destructive { DynamicColor::RED } else { environment.tint };
        tint.resolve(environment.appearance)
    }

    /// Leaves its glass out, for a button that lies on a larger piece of it. A menu still grows out of it as
    /// glass.
    pub fn bare(mut self) -> Self {
        self.is_bare = true;
        self
    }

    /// Takes presses this far around it as well, such as those between it and the edge of the screen.
    pub fn reaches(mut self, reach: Edges<Pixels>) -> Self {
        self.reach = reach;
        self
    }

    /// Makes it wider by this, with its face where it was, for words that something else draws there.
    pub fn set_spread(&mut self, right: Pixels, cx: &mut Context<Self>) {
        if self.spread != right {
            self.spread = right;
            cx.notify();
        }
    }

    /// How strongly its face is drawn, which words beside it follow.
    pub fn face_opacity(&self) -> f64 {
        self.dimming.value
    }

    /// Lies over its glass, as for the mouse that is on it.
    pub fn set_light(&mut self, light: Color, cx: &mut Context<Self>) {
        if self.light != light {
            self.light = light;
            cx.notify();
        }
    }

    /// As wide as the place it is put in.
    pub fn wide(mut self) -> Self {
        self.is_wide = true;
        self
    }

    pub fn set_prominent(&mut self, prominent: bool, cx: &mut Context<Self>) {
        if self.face.prominent != prominent {
            self.face.prominent = prominent;
            cx.notify();
        }
    }

    /// Keeps to one appearance, whatever the application's is. On a dark picture, glass is dark in the light too.
    pub fn appearance(mut self, appearance: Appearance) -> Self {
        self.host.appearance = Some(appearance);
        self
    }

    /// For a button over a film: dark in the light too, and white on it can be read whatever is behind.
    pub fn over_film(mut self) -> Self {
        self.variant = GlassVariant::Film;
        self.appearance(Appearance::Dark)
    }

    /// Makes it look like something one chooses with, and as wide as the widest of `titles`.
    pub(crate) fn with_chevrons(mut self, titles: Vec<SharedString>) -> Self {
        self.face.chevrons = Some(Symbol::CHEVRONS);
        self.room_for = titles;
        self
    }

    /// Makes it look like something that leads to a longer list. It is only as wide as its title.
    pub fn with_chevron(mut self) -> Self {
        self.face.chevrons = Some(Symbol::CHEVRON_DOWN);
        self
    }

    pub(crate) fn set_chevrons(&mut self, titles: Vec<SharedString>, cx: &mut Context<Self>) {
        if self.room_for != titles {
            self.room_for = titles;
            self.room_width = None;
            cx.notify();
        }
    }

    /// Makes the button send [`GlassButtonEvent::MenuWanted`].
    pub fn opens_menu(mut self) -> Self {
        self.opens_menu = true;
        self
    }

    pub fn set_title(&mut self, title: impl Into<SharedString>, cx: &mut Context<Self>) {
        let title = title.into();
        if self.host.label.as_ref() != Some(&title) || self.face.title.as_ref() != Some(&title) {
            self.host.label = Some(title.clone());
            self.face.title = Some(title);
            cx.notify();
        }
    }

    /// Whether its title is seen, or only its symbol where there is little room.
    pub fn show_title(&mut self, is_shown: bool, cx: &mut Context<Self>) {
        if self.face.title.is_some() != is_shown {
            self.face.title = self.host.label.clone().filter(|_| is_shown);
            cx.notify();
        }
    }

    pub fn set_size(&mut self, size: GlassButtonSize, cx: &mut Context<Self>) {
        if self.face.size != size {
            self.face.size = size;
            cx.notify();
        }
    }

    pub fn set_symbol(&mut self, symbol: Option<Symbol>, cx: &mut Context<Self>) {
        if self.face.symbol != symbol {
            self.face.symbol = symbol;
            cx.notify();
        }
    }

    /// Fades the button, its glass included. It can be pressed as long as it is there.
    pub fn set_opacity(&mut self, opacity: f64, cx: &mut Context<Self>) {
        if self.layer.opacity() != opacity {
            self.layer.set_opacity(opacity);
            cx.notify();
        }
    }

    pub fn set_enabled(&mut self, enabled: bool, cx: &mut Context<Self>) {
        if self.enabled != enabled {
            self.enabled = enabled;
            if !enabled {
                self.hold = None;
                self.menu_task = None;
                self.press.cancel();
                self.dimming.aim(1.0);
            }
            cx.notify();
        }
    }

    /// Takes the face away for something else on the same glass, as a spinner. It can't be pressed then.
    pub fn set_busy(&mut self, is_busy: bool, cx: &mut Context<Self>) {
        if self.is_busy != is_busy {
            self.is_busy = is_busy;
            self.hold = None;
            self.menu_task = None;
            self.press.cancel();
            self.dimming.aim(1.0);
            cx.notify();
        }
    }

    pub fn is_busy(&self) -> bool {
        self.is_busy
    }

    /// Says for a moment what came of the press, with a check mark, and then is what it was.
    pub fn tell(&mut self, title: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.tell_with(Symbol::CHECKMARK, title, cx);
    }

    /// The same with another mark.
    pub fn tell_with(&mut self, symbol: Symbol, title: impl Into<SharedString>, cx: &mut Context<Self>) {
        let face = Face { symbol: Some(symbol), picture: None, title: Some(title.into()), ..self.face.clone() };
        let ends = cx.spawn(async move |button, cx| {
            cx.background_executor().timer(TELLS).await;
            button
                .update(cx, |button, cx| {
                    button.told = None;
                    cx.notify();
                })
                .ok();
        });
        self.told = Some((face, ends));
        cx.notify();
    }

    pub fn is_telling(&self) -> bool {
        self.told.is_some()
    }

    fn face(&self) -> &Face {
        self.told.as_ref().map_or(&self.face, |(face, _)| face)
    }

    pub(crate) fn content(&self) -> &Layer {
        &self.content
    }

    /// The colour over its glass, if it has one of its own.
    pub(crate) fn tint(&self) -> Option<Color> {
        let (.., environment, _, _) = self.drawn.as_ref().filter(|_| self.face.prominent)?;
        Some(self.own_tint(environment))
    }

    /// The same as it is seen on the glass.
    pub(crate) fn glass_tint(&self) -> Option<Color> {
        self.tint().map(|tint| tint.with_alpha(tint.alpha * PROMINENCE))
    }

    pub(crate) fn is_bare(&self) -> bool {
        self.is_bare
    }

    /// The glass at rest, in window points.
    pub(crate) fn frame(&self) -> Rect {
        self.body.bounds().offset(self.origin + self.offset)
    }

    /// The glass as it is drawn, in window points.
    pub(crate) fn pressed_frame(&self) -> Rect {
        self.shown().offset(self.origin)
    }

    fn shown(&self) -> Rect {
        self.body.placement().bounding_box(self.body.bounds())
    }

    /// Leaves the glass to a group.
    pub(crate) fn join(&mut self) {
        self.grouped = true;
    }

    pub fn is_prominent(&self) -> bool {
        self.face.prominent
    }

    /// The glass a group draws for it, in window points.
    pub(crate) fn grouped_shape(&self) -> Option<GlassShape> {
        let shape = if self.lent { self.carried } else { Some(GlassShape::capsule(self.pressed_frame())) };
        shape.filter(|_| self.grouped)
    }

    pub(crate) fn glass_material(&self) -> GlassMaterial {
        self.glass.material()
    }

    pub(crate) fn gather(&mut self, gather: Gather) {
        if self.is_away() != !(gather.opens || gather.leads) {
            self.hold = None;
            self.menu_task = None;
            self.press.cancel();
            self.dimming.aim(1.0);
        }
        self.gather = Some(gather);
    }

    /// It is part of another button, or about to be.
    fn is_away(&self) -> bool {
        self.gather.is_some_and(|gather| !gather.opens && !gather.leads)
    }

    #[cfg(test)]
    pub(crate) fn is_lent(&self) -> bool {
        self.lent
    }

    /// It waits, and what grew out of it is back in it with its face.
    pub fn shows_busy(&self) -> bool {
        self.is_busy && !self.lent
    }

    pub(crate) fn lend(&mut self, lent: bool, cx: &mut Context<Self>) {
        self.lent = lent;
        self.carried = None;
        self.hold = None;
        self.menu_task = None;
        self.press.cancel();
        if lent {
            self.dim();
        } else {
            self.dimming.aim(1.0);
        }
        self.content.set_draws_in_parent(!lent);
        cx.notify();
    }

    /// What grew out of the button has this shape, and is still or again so small that its glass goes along.
    pub(crate) fn carry(&mut self, shape: Option<GlassShape>, cx: &mut Context<Self>) {
        if self.lent && self.carried != shape {
            self.carried = shape;
            cx.notify();
        }
    }

    /// What grew out of the button begins to go back into it.
    pub(crate) fn brighten(&mut self, cx: &mut Context<Self>) {
        self.dimming.aim(1.0);
        cx.notify();
    }

    fn dim(&mut self) {
        let dark = matches!(&self.drawn, Some((_, _, environment, ..)) if environment.appearance == Appearance::Dark);
        self.dimming.aim(if dark { 0.4 } else { 0.2 });
    }

    /// Is released once the button is not in the window any more.
    pub(crate) fn mark(&self) -> Option<gpui::Entity<()>> {
        self.host.shown()
    }

    /// Whether it is not in the window any more.
    pub(crate) fn has_left(&self) -> bool {
        self.host.has_left()
    }

    pub(crate) fn is_held(&self) -> bool {
        self.host.is_touched()
    }

    fn ensure_title_paragraph(&mut self, title: &SharedString, size: GlassButtonSize, window: &Window) {
        let font = window.text_style().font();
        let hit = self.title_paragraph.as_ref().is_some_and(|(cached_title, cached_size, cached_font, _)| {
            cached_title == title && *cached_size == size && *cached_font == font
        });
        if !hit {
            let paragraph = Paragraph::new_with_signs(title, size.text(), 1e6, 1, window);
            self.title_paragraph = Some((title.clone(), size, font, paragraph));
        }
    }

    fn width(&mut self, window: &Window) -> f64 {
        let (lead, title, chevrons, size) = {
            let face = self.face();
            (face.lead(), face.title.clone(), face.chevrons.is_some(), face.size)
        };
        let height = size.height();
        let title_width = title.as_ref().map(|title| {
            self.ensure_title_paragraph(title, size, window);
            self.title_paragraph.as_ref().unwrap().3.width().ceil()
        });
        let room_max = if self.room_for.is_empty() {
            None
        } else {
            let font = window.text_style().font();
            match &self.room_width {
                Some((cached_size, cached_font, widest)) if *cached_size == size && *cached_font == font => {
                    Some(*widest)
                }
                _ => {
                    let widest = self
                        .room_for
                        .iter()
                        .map(|title| Paragraph::new(title, size.text(), 1e6, 1, window).width().ceil())
                        .reduce(f64::max);
                    if let Some(widest) = widest {
                        self.room_width = Some((size, font, widest));
                    }
                    widest
                }
            }
        };
        let Some(widest) = title_width.into_iter().chain(room_max).reduce(f64::max) else {
            return height;
        };
        let chevrons = if chevrons { symbol_side(CHEVRONS_SIZE) + CHEVRONS_GAP } else { 0.0 };
        (lead + widest + chevrons + 2.0 * size.title_inset()).max(height)
    }

    /// Has the look follow the face, with `width` as the one of the whole.
    fn turn(&mut self, width: f64, environment: &Environment, window: &Window) {
        let face = self.face().clone();
        let lead = if face.title.is_some() { face.lead() } else { 0.0 };
        let Face { symbol, title, chevrons, size, prominent, .. } = face;
        let chevrons = chevrons.is_some();
        let moves = !self.host.is_still && !std::mem::take(&mut self.host.is_fresh);
        let style = size.text();
        if let Some(title) = &title {
            self.ensure_title_paragraph(title, size, window);
        }
        let text = title.as_ref().and_then(|_| self.title_paragraph.as_ref().map(|(_, _, _, paragraph)| paragraph));
        let wide = text.map_or(0.0, |text| text.width().ceil());
        let side = symbol_side(style.size);
        let start = if chevrons { size.title_inset() } else { environment.to_pixel((width - lead - wide) / 2.0) };
        let look = &mut self.look;
        if let Some((title, text)) = title.as_ref().zip(text) {
            let start = match (environment.right_to_left, chevrons) {
                (false, _) => start + lead,
                (true, false) => start,
                (true, true) => width - size.title_inset() - lead - wide,
            };
            if moves {
                look.letters.nudge(look.start - start);
            }
            look.letters.show(title, text, moves);
            look.start = start;
            look.picture = if environment.right_to_left { start + wide + PICTURE_GAP } else { start - lead };
        }
        let middle = match (title.is_some(), environment.right_to_left) {
            (false, _) => width / 2.0,
            (true, false) => start + side / 2.0,
            (true, true) if chevrons => width - size.title_inset() - side / 2.0,
            (true, true) => start + wide + lead - side / 2.0,
        };
        for (known, _, _, stays) in &mut look.symbols {
            *stays &= Some(*known) == symbol;
        }
        match (look.symbols.iter_mut().find(|(.., stays)| *stays), symbol) {
            (Some(own), _) => own.1 = middle,
            (None, Some(symbol)) => look.symbols.push((symbol, middle, 0.0, true)),
            (None, None) => {}
        }
        let part = |is: bool| if is { 1.0 } else { 0.0 };
        look.able.target = part(self.enabled);
        look.prominent.target = part(prominent);
        look.lit.target = part(environment.is_lit);
        look.busy.target = part(self.is_busy && !self.lent);
        if !moves {
            look.is_at_once();
        }
    }

    fn draw(&mut self, extent: Size, environment: &Environment, window: &Window) {
        self.icon_layers.drain(..).for_each(|layer| layer.remove_from_superlayer());
        let bounds = Rect::from_size(extent);
        let (title, picture, chevrons, size) = {
            let face = self.face();
            (face.title.clone(), face.picture.clone(), face.chevrons, face.size)
        };
        let style = size.text();
        let baseline = title.as_ref().map(|title| {
            self.ensure_title_paragraph(title, size, window);
            let top = (extent.height - style.line_height) / 2.0;
            environment.to_pixel(top + self.title_paragraph.as_ref().unwrap().3.baseline_in_line())
        });
        let look = &self.look;
        let part = |value: Animated| value.value.clamp(0.0, 1.0);
        let (able, prominent, lit) = (part(look.able), part(look.prominent), part(look.lit));
        // The colours of two faces lie on each other while one turns into the other.
        let icon_parent = &self.icon;
        let icon_layers = &mut self.icon_layers;
        if let Some(picture) = picture {
            let (layer, extents) = (picture.layer(environment.appearance), picture.size());
            layer.set_bounds(Rect::from_size(extents));
            center_on_pixels(&layer, point(look.picture + extents.width / 2.0, extent.height / 2.0), environment);
            layer.set_opacity(0.5 + 0.5 * able);
            icon_parent.add_sublayer(&layer);
            icon_layers.push(layer);
        }
        let inks = [
            (lit, None, environment.light()[1]),
            ((1.0 - lit) * prominent, None, Color::WHITE.with_alpha(0.5 + 0.5 * able as f32)),
            ((1.0 - lit) * (1.0 - prominent) * able, Some(Ink::Button), Color::CLEAR),
            ((1.0 - lit) * (1.0 - prominent) * (1.0 - able), Some(Ink::Tertiary), Color::CLEAR),
        ];
        for (light, ink, color) in inks.into_iter().filter(|(light, ..)| *light > 0.0) {
            let (ink, color) = match ink {
                Some(ink) => ink.layer(icon_parent, bounds, environment.appearance, false),
                None => {
                    let layer = Layer::new();
                    layer.set_bounds(bounds);
                    layer.set_position(bounds.center());
                    icon_parent.add_sublayer(&layer);
                    (layer, color)
                }
            };
            icon_layers.push(ink.clone());
            ink.set_opacity(light);
            let place = |symbol: Symbol, text_size: f64, center: f64, here: f64| {
                let icon = symbol.layer(text_size, SymbolWeight::Medium, color, environment.display_scale);
                center_on_pixels(&icon, point(center, extent.height / 2.0), environment);
                if here < 1.0 {
                    let part = ease(here.max(0.0));
                    icon.set_opacity(part);
                    icon.set_transform(Affine::scale(0.6 + 0.4 * part, 0.6 + 0.4 * part));
                }
                ink.add_sublayer(&icon);
            };
            for (symbol, center, here, _) in &look.symbols {
                place(*symbol, style.size, *center, *here);
            }
            if let Some(chevrons) = chevrons {
                let side = symbol_side(CHEVRONS_SIZE);
                let center = size.title_inset() + side / 2.0;
                let center = if environment.right_to_left { center } else { extent.width - center };
                place(chevrons, CHEVRONS_SIZE, center, 1.0);
            }
            if let Some(baseline) = baseline {
                look.letters.draw(&ink, look.start, baseline, color);
            }
        }
    }

    fn emit(&mut self, cx: &mut Context<Self>) {
        cx.emit(if self.opens_menu { GlassButtonEvent::MenuWanted } else { GlassButtonEvent::Pressed });
    }
}

/// How wide a symbol beside a title is, without the room around its lines.
fn symbol_side(text_size: f64) -> f64 {
    (text_size * 1.2).round()
}

impl Control for GlassButton {
    fn host(&mut self) -> &mut Host {
        &mut self.host
    }

    fn layer(&self) -> &Layer {
        &self.layer
    }

    fn prepare(&mut self, cx: &mut Context<Self>) {
        let now = self.host.now(cx);
        if self.opens_menu && self.hold.as_ref().is_some_and(|hold| hold.inside && now - hold.since >= MENU_DELAY) {
            self.hold = None;
            self.menu_task = None;
            self.emit(cx);
        }
    }

    fn semantics(&self, view: gpui::Stateful<gpui::Div>, _: &Context<Self>) -> gpui::Stateful<gpui::Div> {
        view.role(Role::Button).aria_disabled(!self.enabled)
    }

    fn extent(&mut self, _: &Environment, window: &Window) -> Extent {
        let width = self.width(window);
        self.look.width.target = width;
        if self.host.is_fresh || self.host.is_still {
            self.look.width.set(width);
        }
        let own = size(self.look.width.value + f64::from(f32::from(self.spread)), self.face.size.height());
        if self.is_wide { Extent::Stretching(own) } else { Extent::Fixed(own) }
    }

    fn layout(&mut self, extent: Size, environment: &Environment, window: &Window) {
        let drawn = Some((self.face().clone(), self.enabled, *environment, extent, window.text_style().font()));
        let is_new = self.host.is_fresh
            || self.drawn.as_ref().is_none_or(|(face, enabled, before, ..)| {
                (face, *enabled, before) != (self.face(), self.enabled, environment)
            });
        let has_grown = self.is_wide && self.drawn.as_ref().is_none_or(|(.., before, _)| *before != extent);
        self.host.is_fresh |= has_grown;
        if is_new || has_grown || self.shows_busy() != (self.look.busy.target > 0.0) {
            self.turn(if self.is_wide { extent.width } else { self.look.width.target }, environment, window);
        } else if self.drawn == drawn && !self.look.goes_on {
            return;
        }
        self.drawn = drawn;
        let bounds = Rect::from_size(extent);
        for layer in [&self.layer, &self.body, &self.content, &self.icon] {
            layer.set_bounds(bounds);
            layer.set_position(bounds.center());
        }
        self.plate.set_corner_radius(extent.height / 2.0);
        self.press.set_corner_radius(extent.height / 2.0);
        self.draw(extent, environment, window);
        let glass_key = (extent, environment.appearance, environment.display_scale);
        if self.glass_key != Some(glass_key) {
            self.glass_key = Some(glass_key);
            self.glass.set_display_scale(environment.display_scale);
            self.glass.set_material(GlassMaterial::resolve(
                self.variant,
                extent,
                environment.appearance,
                environment.display_scale,
            ));
        }
    }

    fn advance(&mut self, moment: Moment) -> bool {
        self.origin = moment.origin;
        let interval = self.advanced_at.replace(moment.time).map_or(0.0, |last| (moment.time - last).clamp(0.0, 0.1));
        let extent = self.body.bounds().size;
        let center = self.body.bounds().center() + moment.origin;
        let mut moves = self.press.advance(extent, center, 0.0, moment.time, interval);
        // The last step is still to be drawn.
        moves |= self.look.goes_on | self.look.advance(interval);
        moves |= self.dimming.advance(interval);
        let (mut scale, mut opacity) = (1.0, 1.0);
        if let Some(Gather { center: meeting, progress, leads, turn, .. }) = self.gather {
            let way = meeting - center;
            self.offset = point(way.x * (1.0 - progress), way.y * (1.0 - progress));
            self.icon.set_transform(Affine::rotation(turn));
            if !leads {
                let folded = 1.0 - progress.clamp(0.0, 1.0);
                let part = ((progress - 0.25) * 2.0).clamp(0.0, 1.0);
                (scale, opacity) = (1.0 - folded * folded, part * part * (3.0 - 2.0 * part));
            }
        }
        let busy = self.look.busy.value.clamp(0.0, 1.0);
        self.icon.set_opacity(self.dimming.value * opacity * (1.0 - busy));
        self.press.layer().set_opacity(opacity);
        self.body.set_transform(
            Affine::translation(self.offset.x, self.offset.y)
                .after(Affine::scale(scale, scale))
                .after(self.press.transform()),
        );
        let tint = self.drawn.as_ref().map_or(Color::CLEAR, |(_, _, environment, ..)| {
            let part = |value: Animated| value.value.clamp(0.0, 1.0);
            let (able, prominent, lit) = (part(self.look.able), part(self.look.prominent), part(self.look.lit));
            let tint = self.own_tint(environment);
            let tint = tint.with_alpha(tint.alpha * PROMINENCE * (prominent * (0.4 + 0.6 * able)) as f32);
            let light = environment.light()[0];
            let ground = if prominent > 0.0 { tint } else { light.with_alpha(0.0) };
            if lit > 0.0 { ground.mix(light, lit) } else { tint }
        });
        self.plate.set_frame(Rect::from_size(extent));
        // Without glass of its own nothing else is left of it while something that grew out of it is open.
        self.plate.set_background(match self.is_bare {
            true if self.lent => Color::CLEAR,
            true => tint,
            false => self.light,
        });
        let to_own = point(-moment.origin.x, -moment.origin.y);
        let carried = self.carried.map(|shape| GlassShape { rect: shape.rect.offset(to_own), ..shape });
        self.glass.layer().set_hidden(self.grouped || (self.lent || self.is_bare) && carried.is_none());
        if !self.grouped {
            self.glass.set_shapes([carried.unwrap_or_else(|| GlassShape::capsule(self.shown())).tint(tint)]);
        }
        if !moves {
            self.advanced_at = None;
        }
        moves
    }

    fn is_enabled(&self) -> bool {
        self.enabled && !self.is_busy && !self.is_away()
    }

    fn can_be_lit(&self) -> bool {
        true
    }

    fn ring(&self) -> Option<Rect> {
        (!self.lent).then(|| self.shown())
    }

    fn touch_area(&self, size: Size) -> Rect {
        let Edges { top, right, bottom, left } = self.reach.map(|side| f64::from(f32::from(*side)));
        rect(self.offset.x - left, self.offset.y - top, size.width + left + right, size.height + top + bottom)
    }

    fn touch(&mut self, touch: Touch, cx: &mut Context<Self>) {
        let extent = self.body.bounds().size;
        let inside = self.touch_area(extent).contains(touch.location);
        let touch = Touch { location: touch.location - self.offset, ..touch };
        match touch.phase {
            Phase::Began => {
                if let Some((_, _, environment, ..)) = &self.drawn {
                    self.press.begin(touch.location, extent, environment.appearance);
                }
                self.dimming.again = false;
                self.dim();
                self.hold = Some(Hold { since: touch.time, inside });
                if self.opens_menu {
                    self.menu_task = Some(cx.spawn(async move |button, cx| {
                        cx.background_executor().timer(Duration::from_secs_f64(MENU_DELAY)).await;
                        button
                            .update(cx, |button, cx| {
                                button.menu_task = None;
                                if button.opens_menu && button.hold.as_ref().is_some_and(|hold| hold.inside) {
                                    button.hold = None;
                                    button.emit(cx);
                                    cx.notify();
                                }
                            })
                            .ok();
                    }));
                }
            }
            Phase::Moved => {
                self.press.move_to(touch.location, extent);
                if let Some(hold) = &mut self.hold {
                    hold.inside = inside;
                    if inside {
                        self.dim();
                    } else {
                        self.dimming.aim(1.0);
                    }
                }
            }
            Phase::Ended | Phase::Cancelled => {
                self.menu_task = None;
                self.press.end();
                if !self.lent {
                    self.dimming.aim(1.0);
                }
                if self.hold.take().is_some() && inside && touch.phase == Phase::Ended {
                    self.emit(cx);
                }
            }
        }
    }

    fn key(&mut self, event: &gpui::KeyDownEvent, cx: &mut Context<Self>) -> bool {
        let pressed = matches!(event.keystroke.key.as_str(), "enter" | "space");
        if pressed {
            self.emit(cx);
        }
        pressed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::bench;
    use gpui::{TestAppContext, px};

    #[gpui::test]
    fn a_symbol_comes_to_a_button_nobody_presses(cx: &mut TestAppContext) {
        let mut bench = bench(cx, size(100.0, 60.0), |cx| GlassButton::symbol(Symbol::CHECKMARK, "Done", cx));
        bench.wait(1.0);
        bench.update(|button, cx| button.set_symbol(Some(Symbol::SPEAKER), cx));
        bench.wait(1.0);
        let seen = bench
            .read(|button| button.look.symbols.iter().map(|(symbol, _, here, _)| (*symbol, *here)).collect::<Vec<_>>());
        assert_eq!(seen, [(Symbol::SPEAKER, 1.0)]);
    }

    #[gpui::test]
    fn a_button_takes_what_lies_around_it(cx: &mut TestAppContext) {
        let reach = Edges { bottom: px(12.0), right: px(20.0), ..Edges::default() };
        let mut bench =
            bench(cx, size(300.0, 200.0), |cx| GlassButton::symbol(Symbol::CHEVRON, "Back", cx).bare().reaches(reach));
        let side = GlassButtonSize::default().height();
        let told = bench.told::<GlassButtonEvent>();
        let hits = |bench: &mut crate::testing::Bench<GlassButton>, x: f64, y: f64| {
            bench.click(x, y);
            std::mem::take(&mut *told.borrow_mut()).len()
        };
        assert_eq!(hits(&mut bench, side / 2.0, side / 2.0), 1);
        assert_eq!(hits(&mut bench, side + 16.0, side + 8.0), 1, "between it and the edge");
        assert_eq!(hits(&mut bench, side + 60.0, side / 2.0), 0);
        bench.update(|button, cx| button.set_spread(px(100.0), cx));
        assert_eq!(hits(&mut bench, side + 60.0, side / 2.0), 1, "the words beside it belong to it");
        assert_eq!(hits(&mut bench, side + 130.0, side / 2.0), 0);
    }
}
