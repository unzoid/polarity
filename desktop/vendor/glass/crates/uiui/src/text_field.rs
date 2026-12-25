//! One line of text the user writes, on glass or on a filled background.

use crate::colors::DynamicColor;
use crate::control::{Environment, along};
use crate::glass_panel::GlassPanel;
use crate::symbol::Symbol;
use gpui::{
    App, Bounds, ClipboardItem, Context, CursorStyle, Element, ElementId, ElementInputHandler, Entity,
    EntityInputHandler, EventEmitter, FocusHandle, Focusable, FontWeight, Global, GlobalElementId, IntoElement,
    KeyDownEvent, LayoutId, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PaintQuad, Pixels, Point,
    Render, Role, ShapedLine, SharedString, Style, Task, TextRun, UTF16Selection, UnderlineStyle, WeakEntity, Window,
    div, fill, point, prelude::*, px, relative, size,
};
use std::ops::Range;
use std::panic;
use std::time::Duration;
use unicode_segmentation::UnicodeSegmentation;

/// What the keymap knows a field by.
pub(crate) const CONTEXT: &str = "TextField";
const HEIGHT: f32 = 36.0;
const TEXT: f32 = 15.0;
const LINE: f32 = 20.0;
const CARET: f32 = 1.5;
/// How long the caret is seen, and how long it isn't.
const BLINK: Duration = Duration::from_millis(530);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TextFieldStyle {
    /// On a sheet or a page.
    #[default]
    Plain,
    /// Over a page that scrolls below, beside glass buttons of medium size.
    Glass,
    /// Without a ground of its own, for a place that has one.
    Bare,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextFieldEvent {
    Changed,
    /// The return key.
    Submitted,
    /// The escape key.
    Cancelled,
}

struct LineCache {
    rev: u64,
    secret: bool,
    marked: Option<Range<usize>>,
    placeholder: bool,
    font: gpui::Font,
    font_size: Pixels,
    color: gpui::Hsla,
    line: ShapedLine,
}

/// Emits [`TextFieldEvent`]s. As wide as the place it is put in.
pub struct TextField {
    focus: FocusHandle,
    style: TextFieldStyle,
    glass: GlassPanel,
    symbol: Option<Symbol>,
    placeholder: SharedString,
    text: String,
    text_rev: u64,
    /// What is typed is a key or a password, so only dots are shown.
    secret: bool,
    /// In bytes of the text.
    selection: Range<usize>,
    /// The caret is at the start of the selection.
    reversed: bool,
    /// What an input method is still working on.
    marked: Option<Range<usize>>,
    /// How far a long text has moved to the left.
    scroll: Pixels,
    line: Option<ShapedLine>,
    line_cache: Option<LineCache>,
    bounds: Option<Bounds<Pixels>>,
    drags: bool,
    caret_shown: bool,
    window_active: bool,
    blink: Option<Task<()>>,
}

impl EventEmitter<TextFieldEvent> for TextField {}

impl Focusable for TextField {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

/// All fields there are, so that the one with the focus can be found.
#[derive(Default)]
struct Fields(Vec<WeakEntity<TextField>>);

impl Global for Fields {}

impl TextField {
    /// The placeholder is shown while the field is empty, and told to assistive tools.
    pub fn new(placeholder: impl Into<SharedString>, cx: &mut Context<Self>) -> Self {
        let own = cx.weak_entity();
        let fields = &mut cx.default_global::<Fields>().0;
        fields.retain(|field| field.upgrade().is_some());
        fields.push(own);
        Self {
            focus: cx.focus_handle().tab_stop(true),
            style: TextFieldStyle::Plain,
            glass: GlassPanel::capsule(),
            symbol: None,
            placeholder: placeholder.into(),
            text: String::new(),
            text_rev: 0,
            secret: false,
            selection: 0..0,
            reversed: false,
            marked: None,
            scroll: px(0.0),
            line: None,
            line_cache: None,
            bounds: None,
            drags: false,
            caret_shown: true,
            window_active: true,
            blink: None,
        }
    }

    pub fn style(mut self, style: TextFieldStyle) -> Self {
        self.style = style;
        self
    }

    pub fn symbol(mut self, symbol: Symbol) -> Self {
        self.symbol = Some(symbol);
        self
    }

    pub fn secret(mut self) -> Self {
        self.secret = true;
        self
    }

    /// The field that is written in, for a keyboard on the screen.
    pub fn focused(window: &Window, cx: &App) -> Option<Entity<Self>> {
        let fields = &cx.try_global::<Fields>()?.0;
        fields.iter().filter_map(WeakEntity::upgrade).find(|field| field.read(cx).focus.is_focused(window))
    }

    pub fn placeholder(&self) -> &SharedString {
        &self.placeholder
    }

    pub fn set_placeholder(&mut self, placeholder: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.placeholder = placeholder.into();
        cx.notify();
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn set_text(&mut self, text: impl Into<String>, cx: &mut Context<Self>) {
        // One line, so what separates lines becomes a space.
        self.text = text.into().replace(['\r', '\n'], " ");
        self.text_rev = self.text_rev.wrapping_add(1);
        self.selection = self.text.len()..self.text.len();
        self.marked = None;
        cx.notify();
    }

    /// Writes where the caret is, as if it was typed.
    pub fn write(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.replace(self.selection.clone(), text, window, cx);
    }

    /// Takes away what is chosen, or what is before the caret.
    pub fn erase(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let range = match self.selection.is_empty() {
            true => self.before(self.selection.start, false)..self.selection.start,
            false => self.selection.clone(),
        };
        if !range.is_empty() {
            self.replace(range, "", window, cx);
        }
    }

    pub fn select_all(&mut self, cx: &mut Context<Self>) {
        (self.selection, self.reversed) = (0..self.text.len(), false);
        cx.notify();
    }

    fn caret(&self) -> usize {
        if self.reversed { self.selection.start } else { self.selection.end }
    }

    fn move_to(&mut self, at: usize, selects: bool, window: &mut Window, cx: &mut Context<Self>) {
        if selects {
            let anchor = if self.reversed { self.selection.end } else { self.selection.start };
            (self.selection, self.reversed) = (anchor.min(at)..anchor.max(at), at < anchor);
        } else {
            (self.selection, self.reversed) = (at..at, false);
        }
        window.notify_text_selection_changed(&self.focus);
        self.show_caret(cx);
    }

    fn show_caret(&mut self, cx: &mut Context<Self>) {
        self.caret_shown = true;
        if self.window_active {
            self.blink = Some(cx.spawn(async move |field, cx| {
                loop {
                    cx.background_executor().timer(BLINK).await;
                    let keep = field.update(cx, |field, cx| {
                        if !field.window_active {
                            field.blink = None;
                            return false;
                        }
                        field.caret_shown = !field.caret_shown;
                        if field.selection.is_empty() {
                            cx.notify();
                        }
                        true
                    });
                    if !matches!(keep, Ok(true)) {
                        return;
                    }
                }
            }));
        } else {
            self.blink = None;
        }
        cx.notify();
    }

    fn replace(&mut self, range: Range<usize>, new: &str, window: &mut Window, cx: &mut Context<Self>) {
        let new = new.replace(['\r', '\n'], " ");
        self.text.replace_range(range.clone(), &new);
        self.text_rev = self.text_rev.wrapping_add(1);
        let end = range.start + new.len();
        (self.selection, self.reversed, self.marked) = (end..end, false, None);
        window.notify_text_input_changed(&self.focus);
        self.show_caret(cx);
        cx.emit(TextFieldEvent::Changed);
    }

    fn before(&self, at: usize, word: bool) -> usize {
        // Dots don't tell where words are.
        if word && !self.secret {
            let words = self.text.unicode_word_indices().map(|(start, _)| start);
            return words.take_while(|start| *start < at).last().unwrap_or(0);
        }
        if word {
            return 0;
        }
        self.text[..at].grapheme_indices(true).next_back().map_or(0, |(start, _)| start)
    }

    fn after(&self, at: usize, word: bool) -> usize {
        if word && !self.secret {
            let mut ends = self.text.unicode_word_indices().map(|(start, word)| start + word.len());
            return ends.find(|end| *end > at).unwrap_or(self.text.len());
        }
        if word {
            return self.text.len();
        }
        self.text[at..].graphemes(true).next().map_or(self.text.len(), |next| at + next.len())
    }

    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let (key, modifiers) = (event.keystroke.key.as_str(), event.keystroke.modifiers);
        let (word, selects) = (modifiers.control || modifiers.alt, modifiers.shift);
        let command = modifiers.secondary(cx) && !modifiers.alt;
        let key = along(key, !self.secret && is_leftwards(&self.text));
        let chosen = self.selection.clone();
        match key {
            "left" if !selects && !chosen.is_empty() && !word => self.move_to(chosen.start, false, window, cx),
            "right" if !selects && !chosen.is_empty() && !word => self.move_to(chosen.end, false, window, cx),
            "left" => self.move_to(self.before(self.caret(), word), selects, window, cx),
            "right" => self.move_to(self.after(self.caret(), word), selects, window, cx),
            "home" => self.move_to(0, selects, window, cx),
            "end" => self.move_to(self.text.len(), selects, window, cx),
            "backspace" | "delete" => {
                let range = match chosen.is_empty() {
                    false => chosen,
                    true if key == "backspace" => self.before(chosen.start, word)..chosen.start,
                    true => chosen.end..self.after(chosen.end, word),
                };
                if !range.is_empty() {
                    self.replace(range, "", window, cx);
                }
            }
            "a" if command => self.select_all(cx),
            // What is secret on the screen stays off the clipboard, too.
            "c" | "x" if command && !self.secret => {
                if !chosen.is_empty() {
                    cx.write_to_clipboard(ClipboardItem::new_string(self.text[chosen.clone()].to_owned()));
                    if key == "x" {
                        self.replace(chosen, "", window, cx);
                    }
                }
            }
            "v" if command => {
                if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                    self.replace(chosen, text.trim_end_matches(['\r', '\n']), window, cx);
                }
            }
            "enter" => cx.emit(TextFieldEvent::Submitted),
            "escape" => cx.emit(TextFieldEvent::Cancelled),
            _ => return,
        }
        cx.stop_propagation();
    }

    /// What is on the screen, which is only dots for a secret.
    pub fn shown(&self) -> SharedString {
        if self.secret { "•".repeat(self.text.chars().count()).into() } else { self.text.clone().into() }
    }

    fn to_shown(&self, at: usize) -> usize {
        if self.secret { self.text[..at].chars().count() * '•'.len_utf8() } else { at }
    }

    fn from_shown(&self, at: usize) -> usize {
        if !self.secret {
            return at;
        }
        self.text.char_indices().nth(at / '•'.len_utf8()).map_or(self.text.len(), |(start, _)| start)
    }

    /// How far the caret before the letter at `at` is from the left of the line.
    fn caret_in(&self, line: &ShapedLine, at: usize) -> Pixels {
        if self.secret {
            return line.x_for_index(self.to_shown(at));
        }
        let at = at.min(self.text.len());
        let Some((before, _)) = self.text[..at].grapheme_indices(true).next_back() else {
            return if is_leftwards(&self.text) { line.width() } else { px(0.0) };
        };
        // A letter that is written to the left ends at its left.
        if self.text[..at].chars().rev().find(|letter| letter.is_alphanumeric()).is_some_and(goes_left) {
            return line.x_for_index(before);
        }
        let start = line.x_for_index(before);
        let ends = line.runs.iter().flat_map(|run| run.glyphs.iter()).map(|glyph| glyph.position.x);
        ends.filter(|x| *x > start).fold(line.width(), |nearest, x| nearest.min(x))
    }

    fn place_at(&self, position: Point<Pixels>) -> usize {
        let (Some(bounds), Some(line)) = (&self.bounds, &self.line) else { return 0 };
        if self.text.is_empty() {
            return 0;
        }
        self.from_shown(line.closest_index_for_x(position.x - bounds.left() + self.scroll))
    }

    fn mouse_down(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        cx.stop_propagation();
        let at = self.place_at(event.position);
        match event.click_count {
            1 => {
                self.drags = true;
                self.move_to(at, event.modifiers.shift, window, cx);
            }
            2 if !self.secret => {
                let words = self.text.split_word_bound_indices().map(|(start, word)| start..start + word.len());
                let word = words.into_iter().find(|word| word.contains(&at) || word.end == self.text.len());
                (self.selection, self.reversed) = (word.unwrap_or(at..at), false);
                self.show_caret(cx);
            }
            _ => self.select_all(cx),
        }
    }

    fn mouse_moved(&mut self, event: &MouseMoveEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.drags && event.dragging() {
            self.move_to(self.place_at(event.position), true, window, cx);
        }
    }

    fn to_utf16(&self, range: &Range<usize>) -> Range<usize> {
        let units = |at: usize| self.text[..at].encode_utf16().count();
        units(range.start)..units(range.end)
    }

    fn from_utf16(&self, range: &Range<usize>) -> Range<usize> {
        let bytes = |units: usize| {
            let mut passed = 0;
            self.text
                .char_indices()
                .find(|(_, letter)| {
                    let here = passed >= units;
                    passed += letter.len_utf16();
                    here
                })
                .map_or(self.text.len(), |(at, _)| at)
        };
        bytes(range.start)..bytes(range.end)
    }
}

impl EntityInputHandler for TextField {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        actual: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let range = self.from_utf16(&range);
        actual.replace(self.to_utf16(&range));
        Some(self.text[range].to_owned())
    }

    fn selected_text_range(&mut self, _: bool, _: &mut Window, _: &mut Context<Self>) -> Option<UTF16Selection> {
        Some(UTF16Selection { range: self.to_utf16(&self.selection), reversed: self.reversed })
    }

    fn set_selected_text_range(&mut self, range: Range<usize>, window: &mut Window, cx: &mut Context<Self>) {
        (self.selection, self.reversed) = (self.from_utf16(&range), false);
        window.notify_text_selection_changed(&self.focus);
        cx.notify();
    }

    fn text_length_utf16(&mut self, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        Some(self.text.encode_utf16().count())
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.marked.as_ref().map(|range| self.to_utf16(range))
    }

    fn unmark_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.marked = None;
        window.notify_text_input_changed(&self.focus);
        cx.notify();
    }

    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        new: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = range.map(|range| self.from_utf16(&range)).or(self.marked.clone());
        self.replace(range.unwrap_or(self.selection.clone()), new, window, cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        new: &str,
        selected: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = range.map(|range| self.from_utf16(&range)).or(self.marked.clone());
        let range = range.unwrap_or(self.selection.clone());
        let start = range.start;
        self.replace(range, new, window, cx);
        self.marked = (!new.is_empty()).then_some(start..start + new.len());
        if let Some(selected) = selected {
            let before = self.text[..start].encode_utf16().count();
            let most = new.encode_utf16().count();
            let within = before + selected.start.min(most)..before + selected.end.min(most);
            self.selection = self.from_utf16(&within);
        }
    }

    fn bounds_for_range(
        &mut self,
        range: Range<usize>,
        bounds: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let range = self.from_utf16(&range);
        let line = self.line.as_ref()?;
        let x = |at| bounds.left() - self.scroll + self.caret_in(line, at);
        let (start, end) = (x(range.start), x(range.end));
        Some(Bounds::from_corners(point(start.min(end), bounds.top()), point(start.max(end), bounds.bottom())))
    }

    fn character_index_for_point(
        &mut self,
        position: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        let at = self.place_at(position);
        Some(self.text[..at].encode_utf16().count())
    }
}

impl Render for TextField {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let active = window.is_window_active();
        self.window_active = active;
        let focused = self.focus.is_focused(window);
        if focused && active && self.blink.is_none() {
            self.show_caret(cx);
        } else if !focused || !active {
            self.blink = None;
            if !focused {
                self.drags = false;
            }
        }
        let Environment { appearance, .. } = Environment::of(window, cx);
        let color = |color: DynamicColor| color.hsla(appearance);
        let clear = (!self.text.is_empty()).then(|| {
            div()
                .id("clear")
                .role(Role::Button)
                .aria_label("Clear")
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .size(px(18.0))
                .rounded_full()
                .bg(color(DynamicColor::SECONDARY_LABEL))
                .cursor_default()
                .child(Symbol::XMARK.icon(9.0, DynamicColor::TERTIARY_SYSTEM_BACKGROUND))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(|field, _, window, cx| {
                    let all = 0..field.text.len();
                    field.replace(all, "", window, cx);
                    window.focus(&field.focus, cx);
                }))
        });
        div()
            .id(("uiui text field", cx.entity_id()))
            .key_context(CONTEXT)
            .track_focus(&self.focus)
            .role(Role::TextInput)
            .aria_label(self.placeholder.clone())
            .relative()
            .flex()
            .items_center()
            .gap(px(8.0))
            .w_full()
            .map(|field| if self.style == TextFieldStyle::Bare { field.h_full() } else { field.h(px(HEIGHT)) })
            .pl(px(if self.symbol.is_some() { 10.0 } else { 14.0 }))
            .pr(px(9.0))
            .text_size(px(TEXT))
            .line_height(px(LINE))
            .when(self.style == TextFieldStyle::Glass, |field| {
                field.font_weight(FontWeight::MEDIUM).child(self.glass.element())
            })
            .when(self.style == TextFieldStyle::Plain, |field| {
                field.rounded_full().bg(color(DynamicColor::TERTIARY_SYSTEM_FILL))
            })
            .text_color(color(DynamicColor::LABEL))
            .cursor(CursorStyle::IBeam)
            .on_key_down(cx.listener(Self::key))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::mouse_down))
            .on_mouse_move(cx.listener(Self::mouse_moved))
            .on_mouse_up(MouseButton::Left, cx.listener(|field, _: &MouseUpEvent, _, _| field.drags = false))
            .on_mouse_up_out(MouseButton::Left, cx.listener(|field, _: &MouseUpEvent, _, _| field.drags = false))
            .children(self.symbol.map(|symbol| symbol.icon(14.0, DynamicColor::SECONDARY_LABEL)))
            .child(div().flex_1().min_w_0().h(px(LINE)).child(Line(cx.entity())))
            .children(clear)
    }
}

/// Whether it is a letter that is written from right to left.
fn goes_left(letter: char) -> bool {
    letter.is_alphabetic()
        && matches!(letter, '\u{590}'..='\u{8ff}' | '\u{fb1d}'..='\u{fdff}' | '\u{fe70}'..='\u{feff}')
}

/// Whether a text is written from right to left, which its first letter tells.
fn is_leftwards(text: &str) -> bool {
    text.chars().find(|letter| letter.is_alphabetic()).is_some_and(goes_left)
}

/// The text itself, with its caret and selection.
struct Line(Entity<TextField>);

struct Placed {
    line: ShapedLine,
    line_changed: bool,
    caret: Option<PaintQuad>,
    selection: Option<PaintQuad>,
}

impl Element for Line {
    type RequestLayoutState = ();
    type PrepaintState = Placed;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let mut style = Style::default();
        style.size.width = relative(1.0).into();
        style.size.height = window.line_height().into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        (): &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> Placed {
        let environment = Environment::of(window, cx);
        let style = window.text_style();
        let font = style.font();
        let font_size = style.font_size.to_pixels(window.rem_size());
        let field = self.0.read(cx);
        let is_placeholder = field.text.is_empty();
        let color =
            if is_placeholder { DynamicColor::SECONDARY_LABEL.hsla(environment.appearance) } else { style.color };
        let marked = field.marked.clone().filter(|_| !is_placeholder);
        let (line, new_cache) = if let Some(cache) = &field.line_cache
            && cache.rev == field.text_rev
            && cache.secret == field.secret
            && cache.placeholder == is_placeholder
            && cache.marked == marked
            && cache.font == font
            && cache.font_size == font_size
            && cache.color == color
        {
            (cache.line.clone(), None)
        } else {
            let shown = if is_placeholder { field.placeholder.clone() } else { field.shown() };
            let run = |len, is_marked: bool| TextRun {
                len,
                font: font.clone(),
                color,
                background_color: None,
                underline: is_marked.then(|| UnderlineStyle { color: Some(color), thickness: px(1.0), wavy: false }),
                strikethrough: None,
            };
            let shown_marked = marked.as_ref().map(|range| field.to_shown(range.start)..field.to_shown(range.end));
            let mut runs = Vec::with_capacity(if shown_marked.is_some() { 3 } else { 1 });
            match shown_marked {
                Some(range) => {
                    if range.start > 0 {
                        runs.push(run(range.start, false));
                    }
                    if !range.is_empty() {
                        runs.push(run(range.len(), true));
                    }
                    if shown.len() > range.end {
                        runs.push(run(shown.len() - range.end, false));
                    }
                }
                None if !shown.is_empty() => runs.push(run(shown.len(), false)),
                None => {}
            }
            let shaped = window.text_system().shape_line(shown, font_size, &runs, None);
            let cache = LineCache {
                rev: field.text_rev,
                secret: field.secret,
                marked,
                placeholder: is_placeholder,
                font,
                font_size,
                color,
                line: shaped.clone(),
            };
            (shaped, Some(cache))
        };

        let is_mirrored = window.is_right_to_left();
        let start = if is_mirrored { line.width() } else { px(0.0) };
        let at = |at| if is_placeholder { start } else { field.caret_in(&line, at) };
        let (caret, room) = (at(field.caret()), bounds.size.width - px(CARET));
        let longest = (line.width() - room).max(px(0.0));
        let scroll = field.scroll.min(caret).max(caret - room).min(longest).max(px(0.0));
        // One that is short ends where the field does, where it begins at the right.
        let scroll = if is_mirrored && line.width() < room { line.width() - room } else { scroll };
        let scroll_changed = field.scroll != scroll;
        let left = bounds.left() - scroll;
        let tint = environment.tint.hsla(environment.appearance);
        let focused = field.focus.is_focused(window);
        let chosen = field.selection.clone();
        let selection = (focused && !chosen.is_empty()).then(|| {
            let (start, end) = (left + at(chosen.start), left + at(chosen.end));
            let corners = [point(start.min(end), bounds.top()), point(start.max(end), bounds.bottom())];
            let shown = Bounds::from_corners(corners[0], corners[1]).intersect(&bounds);
            fill(shown, tint.opacity(0.35))
        });
        let caret = (focused && field.caret_shown && chosen.is_empty() && window.is_window_active()).then(|| {
            let corner = point(left + caret, bounds.top() + px(1.0));
            fill(Bounds::new(corner, size(px(CARET), bounds.size.height - px(2.0))), tint)
        });
        let line_changed = new_cache.is_some();
        if scroll_changed || line_changed {
            self.0.update(cx, |field, _| {
                field.scroll = scroll;
                if let Some(cache) = new_cache {
                    field.line_cache = Some(cache);
                }
            });
        }
        Placed { line, line_changed, caret, selection }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        (): &mut (),
        placed: &mut Placed,
        window: &mut Window,
        cx: &mut App,
    ) {
        let field = self.0.read(cx);
        let (focus, scroll, bounds_changed, line_missing) =
            (field.focus.clone(), field.scroll, field.bounds != Some(bounds), field.line.is_none());
        window.handle_input(&focus, ElementInputHandler::new(bounds, self.0.clone()), cx);
        // The caret may stand a little outside of the text.
        let around = Bounds::new(bounds.origin, bounds.size + size(px(CARET), px(0.0)));
        window.with_content_mask(Some(gpui::ContentMask { bounds: around }), |window| {
            if let Some(selection) = placed.selection.take() {
                window.paint_quad(selection);
            }
            let origin = bounds.origin - point(scroll, px(0.0));
            let _ = placed.line.paint(origin, window.line_height(), gpui::TextAlign::Left, None, window, cx);
            if let Some(caret) = placed.caret.take() {
                window.paint_quad(caret);
            }
        });
        if bounds_changed || line_missing || placed.line_changed {
            let line = placed.line.clone();
            self.0.update(cx, |field, _| {
                field.line = Some(line);
                field.bounds = Some(bounds);
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{Modifiers, TestAppContext, VisualTestContext};

    fn field(cx: &mut TestAppContext) -> (Entity<TextField>, VisualTestContext) {
        let window = cx.add_window(|_, cx| TextField::new("Search", cx));
        let field = window.root(cx).unwrap();
        let mut view = VisualTestContext::from_window(window.into(), cx);
        field.update_in(&mut view, |field, window, cx| window.focus(&field.focus, cx));
        view.run_until_parked();
        (field, view)
    }

    #[gpui::test]
    fn typing_moving_and_deleting_go_by_letters_and_words(cx: &mut TestAppContext) {
        let (field, mut cx) = field(cx);
        cx.simulate_input("one twö three");
        let text = |cx: &VisualTestContext| field.read_with(cx, |field, _| field.text.clone());
        assert_eq!(text(&cx), "one twö three");
        cx.simulate_keystrokes("ctrl-backspace left backspace");
        assert_eq!(text(&cx), "one tw ");
        cx.simulate_keystrokes("home shift-right shift-right delete");
        assert_eq!(text(&cx), "e tw ");
        cx.simulate_keystrokes("end left ctrl-left ctrl-shift-right");
        field.read_with(&cx, |field, _| assert_eq!(field.text[field.selection.clone()], *"tw"));
        cx.simulate_input("x");
        assert_eq!(text(&cx), "e x ");
    }

    #[gpui::test]
    fn arrows_go_the_way_the_letters_go(cx: &mut TestAppContext) {
        let (field, mut cx) = field(cx);
        cx.simulate_input("سلام");
        cx.simulate_keystrokes("right");
        field.read_with(&cx, |field, _| assert_eq!(&field.text[field.caret()..], "م"));
        cx.simulate_keystrokes("left backspace");
        field.read_with(&cx, |field, _| assert_eq!(field.text, "سلا"));
    }

    #[gpui::test]
    fn the_clipboard_works_and_never_gets_a_secret(cx: &mut TestAppContext) {
        let (field, mut cx) = field(cx);
        cx.simulate_input("key 42");
        cx.simulate_keystrokes("ctrl-a ctrl-c end ctrl-v");
        field.read_with(&cx, |field, _| assert_eq!(field.text, "key 42key 42"));
        field.update(&mut cx, |field, _| field.secret = true);
        cx.update(|_, cx| cx.write_to_clipboard(ClipboardItem::new_string("before".into())));
        cx.simulate_keystrokes("ctrl-a ctrl-c ctrl-x");
        let kept = cx.update(|_, cx| cx.read_from_clipboard()).and_then(|item| item.text());
        assert_eq!(kept.as_deref(), Some("before"));
        field.read_with(&cx, |field, _| {
            assert_eq!(field.text, "key 42key 42");
            assert_eq!(field.shown().chars().count(), 12);
            assert_eq!(field.from_shown(field.to_shown(5)), 5);
        });
    }

    #[gpui::test]
    fn an_input_method_marks_what_it_works_on(cx: &mut TestAppContext) {
        let (field, mut cx) = field(cx);
        field.update_in(&mut cx, |field, window, cx| {
            field.replace_and_mark_text_in_range(None, "にほ", Some(2..2), window, cx);
            assert_eq!(field.marked_text_range(window, cx), Some(0..2));
            field.replace_text_in_range(None, "日本", window, cx);
            assert_eq!((field.text.as_str(), field.marked.clone()), ("日本", None));
            assert_eq!(field.selected_text_range(false, window, cx).unwrap().range, 2..2);
        });
        cx.simulate_click(point(px(2.0), px(18.0)), Modifiers::default());
        field.read_with(&cx, |field, _| assert_eq!(field.caret(), 0));
    }
}
