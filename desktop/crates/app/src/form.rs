//! Rows on cards, for everything that is chosen or read rather than watched. What changes on them moves there.

use crate::design::{appearance, color, plate};
use crate::found;
use crate::settings::PANEL;
use gpui::{
    AnyElement, App, AppContext as _, Div, ElementId, Entity, FontWeight, Pixels, SharedString, Window, div,
    prelude::*, px,
};
use uiui::Symbol;
use uiui::color::Color;
use uiui::colors::DynamicColor;
use uiui::flow::{Flow, flow};
use uiui::letters::morph;
use uiui::text::TextStyle;
use uiui::{Switch, Theme};

const ROW: f32 = 50.0;
/// Above and below what is in a row, which makes one with a second line 62 high.
const ROW_INSET: f32 = 9.5;
/// The size of what stands in a row.
const LETTERS: f32 = 15.0;
pub const LINE: f32 = 24.0;
pub const INSET: f32 = 16.0;
pub const CARD_RADIUS: f64 = 16.0;
const PLATE: DynamicColor = DynamicColor::QUATERNARY_SYSTEM_FILL;
/// A mark is as large as an icon beside text of this size.
const MARK: f32 = 17.0;

/// What glass in a row sees below it while that moves.
pub fn ground(window: &Window, cx: &App) -> Color {
    let appearance = appearance(window, cx);
    let plate = PLATE.resolve(appearance);
    PANEL.resolve(appearance).mix(plate.with_alpha(1.0), plate.alpha.into())
}

/// A row on a card, or a card on a page. It is the same one as long as it has the same key, and then
/// glides to its new place when others come and go.
pub struct Piece {
    pub key: SharedString,
    pub view: Div,
}

impl Piece {
    pub fn new(key: impl Into<SharedString>, view: Div) -> Self {
        Self { key: key.into(), view }
    }

    pub fn key(mut self, key: impl Into<SharedString>) -> Self {
        self.key = key.into();
        self
    }

    pub fn with(mut self, change: impl FnOnce(Div) -> Div) -> Self {
        self.view = change(self.view);
        self
    }
}

/// A switch in the colour of the app, as its own is green.
pub fn switch(is_on: bool, label: impl Into<SharedString>, cx: &mut App) -> Entity<Switch> {
    let tint = cx.global::<Theme>().tint;
    let switch = cx.new(|cx| Switch::new(is_on, cx));
    switch.update(cx, |switch, cx| {
        switch.set_on_tint(tint, cx);
        switch.set_accessibility_label(label, cx);
    });
    switch
}

/// What is said about something.
#[derive(Clone, Debug, PartialEq)]
pub struct Note {
    words: SharedString,
    went_wrong: bool,
}

impl Note {
    /// Why something is not done.
    pub fn problem(words: impl Into<SharedString>) -> Self {
        Self { words: words.into(), went_wrong: true }
    }

    fn view(&self, window: &Window, cx: &App) -> Div {
        small("", window, cx).when(self.went_wrong, |view| view.text_color(color(DynamicColor::RED, window, cx)))
    }
}

impl<T: Into<SharedString>> From<T> for Note {
    fn from(words: T) -> Self {
        Self { words: words.into(), went_wrong: false }
    }
}

/// A label on the left and something to change it with on the right.
pub fn row(
    label: impl Into<SharedString>,
    about: Option<Note>,
    control: Option<AnyElement>,
    window: &Window,
    cx: &App,
) -> Piece {
    let label = label.into();
    let head = name(&label);
    headed_row(label, head, about, control, window, cx)
}

fn name(label: &SharedString) -> AnyElement {
    div().w_full().truncate().line_height(px(LINE)).child(label.clone()).into_any_element()
}

/// The same with something else than words on the left. It is found by its `label`.
pub fn headed_row(
    label: impl Into<SharedString>,
    head: AnyElement,
    about: Option<Note>,
    control: Option<AnyElement>,
    window: &Window,
    cx: &App,
) -> Piece {
    begun_row(None, label.into(), head, about, control, window, cx)
}

fn begun_row(
    mark: Option<AnyElement>,
    label: SharedString,
    head: AnyElement,
    about: Option<Note>,
    control: Option<AnyElement>,
    window: &Window,
    cx: &App,
) -> Piece {
    let about = about.map(|about| {
        ("about", about.view(window, cx).id("about").fades().pt(px(1.0)).child(morph("about", about.words)))
    });
    let words = flow("words").w_full().item("label", head).items(about);
    let view = div()
        .relative()
        .children(found::light(&label, 12.0, 0.0, window, cx))
        .min_h(px(ROW))
        .px(px(INSET))
        .py(px(ROW_INSET))
        .flex()
        .items_center()
        .justify_between()
        .gap(px(20.0))
        .child(
            div()
                .min_w_0()
                .flex_1()
                .flex()
                .items_center()
                .children(mark.map(|mark| div().flex_none().pr(px(12.0)).child(mark)))
                .child(div().min_w_0().flex_1().child(words)),
        )
        .children(control.map(|control| div().flex_none().child(control)));
    Piece::new(label, view)
}

pub fn icon(symbol: Symbol) -> impl IntoElement {
    symbol.icon(MARK, DynamicColor::SECONDARY_LABEL)
}

/// A row that begins with the mark of something, in the grey of what is said about it.
pub fn marked_row(
    mark: impl IntoElement,
    label: impl Into<SharedString>,
    about: Option<Note>,
    control: Option<AnyElement>,
    window: &Window,
    cx: &App,
) -> Piece {
    let label = label.into();
    let head = name(&label);
    begun_row(Some(mark.into_any_element()), label, head, about, control, window, cx)
}

/// What there is to press in a row. When that changes, it does so towards the right end of the row.
pub fn controls<K: Into<ElementId>, E: IntoElement>(all: impl IntoIterator<Item = (K, E)>) -> AnyElement {
    flow("controls").hugs(1.0).flex_row().items_center().gap(px(8.0)).items(all).into_any_element()
}

/// The buttons at the end of a sheet. When there are others, they change where they are.
pub fn answers<K: Into<ElementId>>(all: impl IntoIterator<Item = (K, AnyElement)>) -> Div {
    div().flex().justify_end().child(flow("answers").hugs(1.0).flex_row().items_center().gap(px(10.0)).items(all))
}

/// Small words that make room for others, `above` below what is there anyway.
pub fn telling(
    id: impl Into<ElementId>,
    words: Option<impl Into<Note>>,
    above: f32,
    window: &Window,
    cx: &App,
) -> Flow {
    let note: Option<Note> = words.map(Into::into);
    flow(id).items(note.map(|note| (note.words.clone(), note.view(window, cx).pt(px(above)).child(note.words))))
}

/// The small grey words below something.
pub fn small(words: impl Into<SharedString>, window: &Window, cx: &App) -> Div {
    let words = words.into();
    div()
        .text_size(px(TextStyle::FOOTNOTE.size as f32))
        .line_height(px(TextStyle::FOOTNOTE.line_height as f32))
        .text_color(color(DynamicColor::SECONDARY_LABEL, window, cx))
        .when(!words.is_empty(), |view| view.child(words))
}

/// Rows on one card, with a heading above it and a note below it.
pub fn section(
    heading: impl Into<SharedString>,
    rows: impl IntoIterator<Item = Piece>,
    note: Option<Note>,
    window: &Window,
    cx: &App,
) -> Piece {
    section_held(heading, rows, note, None, window, cx)
}

/// The same, where one of the rows may be held with the mouse, with its upper edge at some place in the window.
pub fn section_held(
    heading: impl Into<SharedString>,
    rows: impl IntoIterator<Item = Piece>,
    note: Option<Note>,
    held: Option<(SharedString, Pixels)>,
    window: &Window,
    cx: &App,
) -> Piece {
    let separator = color(DynamicColor::SEPARATOR, window, cx);
    let heading = heading.into();
    let rows = rows.into_iter().enumerate().map(|(index, Piece { key, view })| {
        let is_held = held.as_ref().is_some_and(|(held, _)| *held == key);
        let line = (index > 0 && !is_held)
            .then(|| div().absolute().top_0().left(px(INSET)).right(px(INSET)).h(px(1.0)).bg(separator));
        (key, view.relative().w_full().children(line))
    });
    let rows: Vec<_> = rows.collect();
    let note = note.map(|note| (note.words.clone(), note.view(window, cx).px(px(2.0)).pt(px(10.0)).child(note.words)));
    let view = div()
        .relative()
        .w_full()
        .children(found::light(&heading, 26.0, 12.0, window, cx))
        .flex()
        .flex_col()
        .when(!heading.is_empty(), |view| {
            view.child(
                div()
                    .pl(px(2.0))
                    .pb(px(10.0))
                    .text_size(px(TextStyle::SUBHEADLINE.size as f32))
                    .line_height(px(TextStyle::SUBHEADLINE.line_height as f32))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(heading.clone()),
            )
        })
        .child(
            div()
                .relative()
                .text_size(px(LETTERS))
                .child(plate(PLATE, CARD_RADIUS))
                .child(flow("rows").w_full().holds(held).items(rows)),
        )
        .child(flow("note").w_full().items(note));
    Piece::new(heading, view)
}
