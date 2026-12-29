//! Searches what is said in the film and goes there. Opens above the bar like the tracks panel, while the film goes on.

use super::clock;
use super::deck::{CELL, DIGITS, EDGE, HIGH};
use super::hint::GAP;
use crate::design::color;
use gpui::{
    AnyElement, App, Context, Entity, EventEmitter, FocusHandle, Focusable, FontWeight, HighlightStyle, KeyDownEvent,
    Keystroke, Role, ScrollStrategy, SharedString, StyledText, Task, UniformListScrollHandle, Window, div, prelude::*,
    px, uniform_list,
};
use polarity_backend::cues::{Cue, Index};
use polarity_backend::words::t;
use std::ops::Range;
use std::sync::Arc;
use uiui::colors::DynamicColor;
use uiui::text::{TextStyle, tabular};
use uiui::{Popover, PopoverAlign, PopoverSide, Symbol, TextField, TextFieldEvent, TextFieldStyle, Theme};

const WIDTH: f32 = 520.0;
const HEIGHT: f32 = 420.0;
const FIELD: f32 = 44.0;
const ROW: f32 = 48.0;
const TIME: f32 = 56.0;
const FOOT: f32 = 32.0;

/// How much of what is said can be searched.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Reach {
    /// mpv has not answered yet. The list is empty and says nothing.
    #[default]
    Unknown,
    Whole,
    SoFar,
    /// There are subtitles, but none is on.
    Off,
    Nothing,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum FindEvent {
    /// Where in the film the line begins.
    Chosen(f64),
    /// Escape closed the panel.
    Closed,
}

/// One row in the list, pointing into `Find::cues`.
#[derive(Clone, Debug, PartialEq)]
struct Row {
    index: usize,
    part: Option<Range<usize>>,
}

pub struct Find {
    field: Entity<TextField>,
    /// Separate from the field, so A on a controller chooses a line and does not open the keyboard.
    list_focus: FocusHandle,
    scroll: UniformListScrollHandle,
    cues: Arc<[Cue]>,
    index: Option<Index>,
    indexing: Option<Task<()>>,
    generation: u64,
    shown: Vec<Row>,
    chosen: Option<usize>,
    now: f64,
    delay: f64,
    reach: Reach,
    #[cfg(test)]
    drawn: std::cell::Cell<usize>,
}

impl EventEmitter<FindEvent> for Find {}

impl Focusable for Find {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.field.focus_handle(cx)
    }
}

/// Clamps a match range from [`Index::find`] to valid byte boundaries of `text`.
fn clamp_part(text: &str, part: Range<usize>) -> Option<Range<usize>> {
    let start = part.start.min(text.len());
    let end = part.end.min(text.len());
    (start < end && text.is_char_boundary(start) && text.is_char_boundary(end)).then_some(start..end)
}

/// Printable text typed with no command modifiers, for jumping back from the list into the field.
fn typed_text(keystroke: &Keystroke) -> Option<&str> {
    let modifiers = keystroke.modifiers;
    if modifiers.control || modifiers.platform || modifiers.alt {
        return None;
    }
    if let Some(text) = keystroke.key_char.as_deref() {
        return (!text.is_empty() && !text.chars().all(char::is_control)).then_some(text);
    }
    let key = keystroke.key.as_str();
    (key.chars().count() == 1 && !key.chars().all(char::is_control)).then_some(key)
}

impl Find {
    pub fn new(now: f64, delay: f64, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let field = cx.new(|cx| {
            TextField::new(t("Find a line"), cx).style(TextFieldStyle::Bare).symbol(Symbol::MAGNIFYING_GLASS)
        });
        cx.subscribe(&field, |find, _, event: &TextFieldEvent, cx| match event {
            TextFieldEvent::Changed => find.refresh(cx),
            TextFieldEvent::Submitted => find.choose_current(cx),
            TextFieldEvent::Cancelled => cx.emit(FindEvent::Closed),
        })
        .detach();
        // Keep the focus in the field after `present_popover` focuses its own container.
        let focus = field.focus_handle(cx);
        window.defer(cx, move |window, cx| window.focus(&focus, cx));
        Self {
            field,
            list_focus: cx.focus_handle(),
            scroll: UniformListScrollHandle::new(),
            cues: Arc::from([]),
            index: None,
            indexing: None,
            generation: 0,
            shown: Vec::new(),
            chosen: None,
            now,
            delay,
            reach: Reach::Unknown,
            #[cfg(test)]
            drawn: std::cell::Cell::new(0),
        }
    }

    /// `cues` is empty unless the reach is `Whole` or `SoFar`.
    pub fn set_lines(&mut self, cues: Arc<[Cue]>, reach: Reach, cx: &mut Context<Self>) {
        self.generation = self.generation.wrapping_add(1);
        self.cues = cues;
        self.reach = reach;
        self.index = None;
        self.indexing = None;
        if !matches!(reach, Reach::Whole | Reach::SoFar) || self.cues.is_empty() {
            self.index = Some(Index::default());
            self.refresh(cx);
            return;
        }
        // With an empty field all lines can be shown at once while the index builds in the background.
        if self.field.read(cx).text().trim().is_empty() {
            self.refresh(cx);
        } else {
            self.shown.clear();
            self.chosen = None;
            cx.notify();
        }
        let cues = self.cues.clone();
        let generation = self.generation;
        self.indexing = Some(cx.spawn(async move |view, cx| {
            let index = cx.background_executor().spawn(async move { Index::new(&cues) }).await;
            let _ = view.update(cx, |find, cx| {
                if find.generation != generation {
                    return;
                }
                find.index = Some(index);
                find.indexing = None;
                if !find.field.read(cx).text().trim().is_empty() {
                    find.refresh(cx);
                } else {
                    cx.notify();
                }
            });
        }));
    }

    pub fn popover(view: Entity<Self>, window: &Window) -> Popover {
        let room = (f32::from(window.viewport_size().height) - (2.0 * EDGE + HIGH + GAP) as f32 - 60.0).max(0.0);
        let extent = gpui::size(px(WIDTH), px(HEIGHT.min(room)));
        // From the button to the edge of the bar, and as far again as the hints are.
        let gap = (HIGH - CELL) / 2.0 + GAP;
        Popover::new(view, t("Find a line"), extent)
            .beside(PopoverSide::Top, PopoverAlign::Center)
            .without_arrow()
            .apart(px(gap as f32))
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        let query = self.field.read(cx).text().to_owned();
        if !matches!(self.reach, Reach::Whole | Reach::SoFar) {
            self.shown.clear();
            self.chosen = None;
            cx.notify();
            return;
        }
        let own = self.now - self.delay;
        if query.trim().is_empty() {
            self.shown = (0..self.cues.len()).map(|index| Row { index, part: None }).collect();
            self.chosen = if self.shown.is_empty() {
                None
            } else {
                let at = self.cues.partition_point(|cue| cue.from <= own).saturating_sub(1);
                Some(at)
            };
        } else if let Some(index) = &self.index {
            self.shown = index
                .find(&query)
                .into_iter()
                .map(|found| Row { index: found.index, part: Some(found.part) })
                .collect();
            self.chosen = self
                .shown
                .iter()
                .position(|row| self.cues[row.index].from >= own)
                .or_else(|| self.shown.len().checked_sub(1));
        } else {
            self.shown.clear();
            self.chosen = None;
        }
        if let Some(chosen) = self.chosen {
            self.scroll.scroll_to_item(chosen, ScrollStrategy::Center);
        }
        cx.notify();
    }

    fn choose(&mut self, row: usize, cx: &mut Context<Self>) {
        let Some(row) = self.shown.get(row) else { return };
        cx.emit(FindEvent::Chosen(self.cues[row.index].from + self.delay));
    }

    fn choose_current(&mut self, cx: &mut Context<Self>) {
        if let Some(chosen) = self.chosen {
            self.choose(chosen, cx);
        }
    }

    fn message(&self, cx: &App) -> Option<&'static str> {
        match self.reach {
            Reach::Unknown => None,
            Reach::Nothing => Some(t("There are no lines to search.")),
            Reach::Off => Some(t("Turn on subtitles to search them.")),
            Reach::Whole if self.shown.is_empty() && self.index.is_some() => {
                if self.field.read(cx).text().trim().is_empty() {
                    Some(t("There are no lines to search."))
                } else {
                    Some(t("Nobody says that."))
                }
            }
            Reach::SoFar if self.shown.is_empty() && self.index.is_some() => {
                (!self.field.read(cx).text().trim().is_empty()).then(|| t("Nobody has said that yet."))
            }
            Reach::Whole | Reach::SoFar => None,
        }
    }

    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let key = event.keystroke.key.as_str();
        let in_list = self.list_focus.is_focused(window);
        if !in_list {
            match key {
                "down" => {
                    if !self.shown.is_empty() {
                        let at = self.chosen.unwrap_or(0).min(self.shown.len() - 1);
                        self.chosen = Some(at);
                        self.scroll.scroll_to_item(at, ScrollStrategy::Nearest);
                        window.focus(&self.list_focus, cx);
                        cx.notify();
                    }
                    cx.stop_propagation();
                }
                "up" => cx.stop_propagation(),
                _ => {}
            }
            return;
        }
        match key {
            "down" => {
                if !self.shown.is_empty() {
                    let next = self.chosen.map_or(0, |at| (at + 1).min(self.shown.len() - 1));
                    self.chosen = Some(next);
                    self.scroll.scroll_to_item(next, ScrollStrategy::Nearest);
                    cx.notify();
                }
                cx.stop_propagation();
            }
            "up" => {
                match self.chosen {
                    None | Some(0) => {
                        window.focus(&self.field.focus_handle(cx), cx);
                        cx.notify();
                    }
                    Some(at) => {
                        let prev = at - 1;
                        self.chosen = Some(prev);
                        self.scroll.scroll_to_item(prev, ScrollStrategy::Nearest);
                        cx.notify();
                    }
                }
                cx.stop_propagation();
            }
            "enter" => {
                self.choose_current(cx);
                cx.stop_propagation();
            }
            "escape" => {
                cx.emit(FindEvent::Closed);
                cx.stop_propagation();
            }
            "backspace" if !event.keystroke.modifiers.modified() => {
                window.focus(&self.field.focus_handle(cx), cx);
                self.field.update(cx, |field, cx| field.erase(window, cx));
                cx.stop_propagation();
            }
            _ => {
                if let Some(text) = typed_text(&event.keystroke) {
                    window.focus(&self.field.focus_handle(cx), cx);
                    self.field.update(cx, |field, cx| field.write(text, window, cx));
                    cx.stop_propagation();
                }
            }
        }
    }

    fn row(&self, row_index: usize, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let row = &self.shown[row_index];
        let cue = &self.cues[row.index];
        let [label, quiet, hover, press, ground] = [
            DynamicColor::LABEL,
            DynamicColor::SECONDARY_LABEL,
            DynamicColor::TERTIARY_SYSTEM_FILL,
            DynamicColor::SYSTEM_FILL,
            DynamicColor::SYSTEM_BACKGROUND,
        ]
        .map(|own| color(own, window, cx));
        let is_chosen = self.chosen == Some(row_index);
        let lights_focus = cx.try_global::<Theme>().is_some_and(|theme| theme.lights_focus);
        let list_focused = self.list_focus.is_focused(window) && window.is_focus_visible();
        let is_lit = is_chosen && lights_focus && list_focused;
        let (ink, time_ink) = if is_lit { (ground, ground.opacity(0.7)) } else { (label, quiet) };
        let time: SharedString = clock((cue.from + self.delay).max(0.0)).into();
        let text: SharedString = cue.text.clone().into();
        let aria: SharedString = format!("{time} {text}").into();
        let words = match row.part.clone().and_then(|part| clamp_part(&cue.text, part)) {
            Some(part) => div()
                .flex_1()
                .min_w_0()
                .line_clamp(2)
                .text_ellipsis()
                .overflow_hidden()
                .text_color(ink.opacity(0.72))
                .child(
                    StyledText::new(text)
                        .with_highlights([(part, HighlightStyle { color: Some(ink), ..Default::default() })]),
                ),
            None => {
                div().flex_1().min_w_0().line_clamp(2).text_ellipsis().overflow_hidden().text_color(ink).child(text)
            }
        };
        let button = div()
            .id(("line", row.index))
            .role(Role::Button)
            .aria_label(aria)
            .aria_selected(is_chosen)
            .size_full()
            .px(px(10.0))
            .rounded(px(10.0))
            .flex()
            .items_center()
            .gap(px(12.0))
            .when(is_lit, |view| view.bg(label))
            .when(is_chosen && !is_lit, |view| {
                view.bg(hover).when(list_focused, |view| view.border_2().border_color(label))
            })
            .when(!is_chosen, |view| view.hover(move |style| style.bg(hover)).active(move |style| style.bg(press)))
            .child(
                div()
                    .flex_none()
                    .w(px(TIME))
                    .flex()
                    .justify_end()
                    .text_size(px(DIGITS.size as f32))
                    .line_height(px(DIGITS.line_height as f32))
                    .font_weight(DIGITS.weight)
                    .font_features(tabular())
                    .text_color(time_ink)
                    .child(time),
            )
            .child(words)
            .on_click(cx.listener(move |find, _, _, cx| find.choose(row_index, cx)));
        div().w_full().h(px(ROW)).px(px(8.0)).py(px(2.0)).child(button).into_any_element()
    }
}

impl Render for Find {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(test)]
        self.drawn.set(0);
        let ground = color(DynamicColor::ELEVATED_SYSTEM_BACKGROUND, window, cx).opacity(0.72);
        let line = color(DynamicColor::SEPARATOR, window, cx);
        let quiet = color(DynamicColor::SECONDARY_LABEL, window, cx);
        let label = color(DynamicColor::LABEL, window, cx);
        let body = if let Some(words) = self.message(cx) {
            div()
                .flex_1()
                .min_h_0()
                .w_full()
                .px(px(20.0))
                .flex()
                .items_center()
                .justify_center()
                .text_color(quiet)
                .child(words)
                .into_any_element()
        } else {
            let count = self.shown.len();
            uniform_list(
                "lines",
                count,
                cx.processor(|find, range: Range<usize>, window, cx| {
                    #[cfg(test)]
                    find.drawn.set(find.drawn.get() + range.len());
                    range.map(|index| find.row(index, window, cx)).collect::<Vec<_>>()
                }),
            )
            .track_scroll(&self.scroll)
            .flex_1()
            .min_h_0()
            .w_full()
            .into_any_element()
        };
        let foot = (self.reach == Reach::SoFar).then(|| {
            div().flex_none().w_full().flex().flex_col().child(div().flex_none().h(px(1.0)).bg(line)).child(
                div()
                    .flex_none()
                    .h(px(FOOT))
                    .px(px(16.0))
                    .flex()
                    .items_center()
                    .text_size(px(TextStyle::FOOTNOTE.size as f32))
                    .line_height(px(TextStyle::FOOTNOTE.line_height as f32))
                    .font_weight(FontWeight::NORMAL)
                    .text_color(quiet)
                    .child(t("Only what was said so far")),
            )
        });
        div()
            .id("find")
            .size_full()
            .overflow_hidden()
            .bg(ground)
            .flex()
            .flex_col()
            .text_size(px(14.0))
            .line_height(px(18.0))
            .font_weight(FontWeight::MEDIUM)
            .text_color(label)
            .on_key_down(cx.listener(Self::key))
            .child(div().flex_none().h(px(FIELD)).px(px(6.0)).child(self.field.clone()))
            .child(div().flex_none().h(px(1.0)).bg(line))
            .child(div().flex_1().min_h_0().w_full().flex().flex_col().track_focus(&self.list_focus).child(body))
            .children(foot)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{TestAppContext, VisualTestContext};
    use std::cell::RefCell;
    use std::rc::Rc;

    fn cue(from: f64, to: f64, text: &str) -> Cue {
        Cue { from, to, text: text.into() }
    }

    fn talk() -> Arc<[Cue]> {
        Arc::from([
            cue(10.0, 12.0, "Where were you?"),
            cue(14.0, 16.0, "I was at the harbour,"),
            cue(16.2, 18.0, "waiting for the boat."),
            cue(18.5, 20.5, "It never came."),
            cue(60.0, 62.0, "Good morning at the café."),
        ])
    }

    fn open(
        now: f64,
        delay: f64,
        cx: &mut TestAppContext,
    ) -> (Entity<Find>, Rc<RefCell<Vec<FindEvent>>>, VisualTestContext) {
        cx.update(|cx| cx.set_global(Theme::default()));
        let window = cx.add_window(|window, cx| Find::new(now, delay, window, cx));
        let find = window.root(cx).unwrap();
        let mut view = VisualTestContext::from_window(window.into(), cx);
        let events = Rc::new(RefCell::new(Vec::new()));
        let heard = events.clone();
        view.update(|_, cx| {
            cx.subscribe(&find, move |_, event: &FindEvent, _| heard.borrow_mut().push(*event)).detach();
        });
        view.run_until_parked_with_frame();
        (find, events, view)
    }

    #[gpui::test]
    fn opens_with_the_current_line_chosen_and_typing_narrows(cx: &mut TestAppContext) {
        let (find, events, mut cx) = open(17.0, 0.0, cx);
        find.update(&mut cx, |find, cx| find.set_lines(talk(), Reach::Whole, cx));
        cx.run_until_parked_with_frame();
        assert_eq!(find.read_with(&cx, |find, _| (find.shown.len(), find.chosen)), (5, Some(2)));
        cx.simulate_input("cafe");
        cx.run_until_parked_with_frame();
        assert_eq!(find.read_with(&cx, |find, _| (find.shown.len(), find.chosen)), (1, Some(0)));
        assert_eq!(find.read_with(&cx, |find, _| find.shown[0].index), 4);
        // Searching for a word spoken before and after now chooses the first at or after now.
        cx.simulate_keystrokes("secondary-a backspace");
        cx.simulate_input("at the");
        cx.run_until_parked_with_frame();
        assert_eq!(find.read_with(&cx, |find, _| find.shown.iter().map(|row| row.index).collect::<Vec<_>>()), [1, 4]);
        assert_eq!(find.read_with(&cx, |find, _| find.chosen), Some(1));
        // A match spanning into the next line returns `usize::MAX` as end and clamps safely when drawn.
        cx.simulate_keystrokes("secondary-a backspace");
        cx.simulate_input("harbour waiting for");
        cx.run_until_parked_with_frame();
        assert_eq!(find.read_with(&cx, |find, _| (find.shown.len(), find.chosen)), (1, Some(0)));
        assert_eq!(find.read_with(&cx, |find, _| find.shown[0].index), 1);
        assert!(events.borrow().is_empty());
    }

    #[gpui::test]
    fn keys_move_between_field_and_list_and_choose_with_delay(cx: &mut TestAppContext) {
        let (find, events, mut cx) = open(15.5, 1.5, cx);
        find.update(&mut cx, |find, cx| find.set_lines(talk(), Reach::Whole, cx));
        cx.run_until_parked_with_frame();
        // `now - delay` = 14.0, so cue 1 (14.0..16.0) is chosen.
        assert_eq!(find.read_with(&cx, |find, _| find.chosen), Some(1));
        // Up in the field does nothing.
        cx.simulate_keystrokes("up");
        assert!(cx.update(|window, cx| TextField::focused(window, cx).is_some()));
        // Down goes into the list, leaving the field unfocused for controller A.
        cx.simulate_keystrokes("down");
        assert!(cx.update(|window, cx| TextField::focused(window, cx).is_none()));
        assert_eq!(find.read_with(&cx, |find, _| find.chosen), Some(1));
        // Down in the list moves to the next row.
        cx.simulate_keystrokes("down");
        assert_eq!(find.read_with(&cx, |find, _| find.chosen), Some(2));
        // Enter chooses with delay added: 16.2 + 1.5 = 17.7.
        cx.simulate_keystrokes("enter");
        assert_eq!(*events.borrow(), [FindEvent::Chosen(17.7)]);
        // Up moves back to row 0, and once more returns to the field.
        cx.simulate_keystrokes("up up");
        assert_eq!(find.read_with(&cx, |find, _| find.chosen), Some(0));
        assert!(cx.update(|window, cx| TextField::focused(window, cx).is_none()));
        cx.simulate_keystrokes("up");
        assert!(cx.update(|window, cx| TextField::focused(window, cx).is_some()));
        // Typing a letter in the list returns to the field and types it.
        cx.simulate_keystrokes("down");
        assert!(cx.update(|window, cx| TextField::focused(window, cx).is_none()));
        cx.simulate_input("boat");
        cx.run_until_parked_with_frame();
        assert!(cx.update(|window, cx| TextField::focused(window, cx).is_some()));
        assert_eq!(find.read_with(&cx, |find, cx| find.field.read(cx).text().to_owned()), "boat");
        assert_eq!(find.read_with(&cx, |find, _| find.shown.len()), 1);
        // Enter in the field also chooses with delay added.
        cx.simulate_keystrokes("enter");
        assert_eq!(*events.borrow(), [FindEvent::Chosen(17.7), FindEvent::Chosen(17.7)]);
        // Escape closes from both field and list.
        cx.simulate_keystrokes("escape");
        cx.simulate_keystrokes("down escape");
        assert_eq!(
            *events.borrow(),
            [FindEvent::Chosen(17.7), FindEvent::Chosen(17.7), FindEvent::Closed, FindEvent::Closed]
        );
    }

    #[gpui::test]
    fn each_reach_shows_its_words(cx: &mut TestAppContext) {
        let (find, _, mut cx) = open(10.0, 0.0, cx);
        let says = |cx: &VisualTestContext| find.read_with(cx, |find, cx| find.message(cx));
        assert_eq!(says(&cx), None, "Unknown says nothing");
        find.update(&mut cx, |find, cx| find.set_lines(Arc::from([]), Reach::Nothing, cx));
        assert_eq!(says(&cx), Some(t("There are no lines to search.")));
        find.update(&mut cx, |find, cx| find.set_lines(Arc::from([]), Reach::Off, cx));
        assert_eq!(says(&cx), Some(t("Turn on subtitles to search them.")));
        find.update(&mut cx, |find, cx| find.set_lines(talk(), Reach::Whole, cx));
        cx.run_until_parked_with_frame();
        assert_eq!(says(&cx), None);
        cx.simulate_input("moonlight");
        cx.run_until_parked_with_frame();
        assert_eq!(says(&cx), Some(t("Nobody says that.")));
        find.update(&mut cx, |find, cx| find.set_lines(talk(), Reach::SoFar, cx));
        cx.run_until_parked_with_frame();
        assert_eq!(says(&cx), Some(t("Nobody has said that yet.")));
    }

    #[gpui::test]
    fn six_thousand_lines_draw_only_the_rows_that_are_seen(cx: &mut TestAppContext) {
        let (find, _, mut cx) = open(1500.0, 0.0, cx);
        let film: Arc<[Cue]> = (0..6000)
            .map(|at| cue(at as f64, at as f64 + 0.9, "Somebody says something about the boat again."))
            .collect();
        find.update(&mut cx, |find, cx| find.set_lines(film, Reach::Whole, cx));
        cx.run_until_parked_with_frame();
        let drawn = find.read_with(&cx, |find, _| find.drawn.get());
        assert!(drawn > 0 && drawn < 40, "drew {drawn} rows of 6000");
    }

    #[gpui::test]
    fn lines_arriving_while_typed_keep_the_words_in_the_field(cx: &mut TestAppContext) {
        let (find, _, mut cx) = open(10.0, 0.0, cx);
        cx.simulate_input("harbour");
        cx.run_until_parked_with_frame();
        assert_eq!(find.read_with(&cx, |find, cx| find.field.read(cx).text().to_owned()), "harbour");
        find.update(&mut cx, |find, cx| find.set_lines(talk(), Reach::Whole, cx));
        cx.run_until_parked_with_frame();
        assert_eq!(find.read_with(&cx, |find, cx| find.field.read(cx).text().to_owned()), "harbour");
        assert_eq!(find.read_with(&cx, |find, _| find.shown.len()), 1);
        assert_eq!(find.read_with(&cx, |find, _| find.shown[0].index), 1);
    }

    #[gpui::test]
    fn popover_fits_within_the_window(cx: &mut TestAppContext) {
        let (find, _, mut cx) = open(10.0, 0.0, cx);
        let popover = cx.update(|window, _| Find::popover(find.clone(), window));
        assert_eq!(popover.size.width, px(WIDTH));
        assert!(popover.size.height <= px(HEIGHT));
        assert!(popover.size.height > px(0.0));
    }
}
