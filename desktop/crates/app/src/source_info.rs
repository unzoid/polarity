//! All that is known about one source, on a step after the list it is in.

use crate::design::{SHEET_INSET, TITLE, button, color, lettering, paragraph, sheet_height, sheet_width};
use crate::reading::paint_words;
use crate::scroll::{Scroll, Scrolls, scroll_bar, ways};
use crate::steer::{reach, steer};
use crate::symbols;
use gpui::{
    ClipboardItem, Context, Entity, EventEmitter, FocusHandle, FontWeight, KeyDownEvent, SharedString, Window, div,
    prelude::*, px,
};
use polarity_backend::provenance::{Part, as_text};
use polarity_backend::words::t;
use std::rc::Rc;
use uiui::colors::DynamicColor;
use uiui::text::{Paragraph, TextStyle};
use uiui::{GlassButton, GlassButtonSize, Symbol};

/// Where the facts begin, and how wide their names are.
const TOP: f32 = 88.0;
const NAMES: f32 = 168.0;
const BETWEEN: f32 = 16.0;
const FACT: TextStyle = TextStyle::new(14.0, 20.0);
const FACT_GAP: f32 = 10.0;
const PART_GAP: f32 = 26.0;
/// A description is a few lines, but nobody promises that.
const MOST_LINES: usize = 24;

pub enum InfoEvent {
    Back,
    Close,
}

struct Line {
    /// From the top of all.
    top: f32,
    height: f32,
    name: Rc<Paragraph>,
    /// None for the title of a part.
    value: Option<Vec<(Rc<Paragraph>, f32)>>,
}

pub struct SourceInfo {
    short: SharedString,
    parts: Vec<Part>,
    /// All of it laid out, for a width and a lettering, and how high that is.
    lines: Option<(u32, u32, Vec<Line>, f32)>,
    scroll: Scroll,
    focus: FocusHandle,
    back: Entity<GlassButton>,
    copy: Entity<GlassButton>,
    close: Entity<GlassButton>,
}

impl EventEmitter<InfoEvent> for SourceInfo {}

impl Scrolls for SourceInfo {
    fn scroll(&mut self) -> &mut Scroll {
        &mut self.scroll
    }
}

fn lay_out(parts: &[Part], room: f32, window: &Window) -> (Vec<Line>, f32) {
    let shape = |text: &str, style: TextStyle, width: f32, lines: usize| {
        let shaped = paragraph(&SharedString::from(text.to_owned()), style, width.into(), lines, window);
        let height = shaped.line_count() as f32 * style.line_height as f32;
        (Rc::new(shaped), height)
    };
    let title = TextStyle::FOOTNOTE.weight(FontWeight::MEDIUM);
    let (mut lines, mut top) = (Vec::new(), 0.0);
    for (index, part) in parts.iter().enumerate() {
        top += if index > 0 { PART_GAP } else { 0.0 };
        let (name, height) = shape(part.title, title, room, 1);
        lines.push(Line { top, height, name, value: None });
        top += height + FACT_GAP;
        for fact in &part.facts {
            let (name, name_height) = shape(&fact.name, FACT, NAMES, 2);
            let written = fact.value.lines().filter(|line| !line.trim().is_empty());
            let value: Vec<_> =
                written.take(MOST_LINES).map(|line| shape(line, FACT, room - NAMES - BETWEEN, MOST_LINES)).collect();
            let height = value.iter().map(|(_, height)| height).sum::<f32>().max(name_height);
            lines.push(Line { top, height, name, value: Some(value) });
            top += height + FACT_GAP;
        }
        top -= FACT_GAP;
    }
    (lines, top)
}

impl SourceInfo {
    pub fn new(short: String, parts: Vec<Part>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let medium = GlassButtonSize::Medium;
        let back = button(
            |cx| GlassButton::symbol(symbols::BACK, t("Back"), cx).size(medium),
            window,
            cx,
            |_, _, cx| cx.emit(InfoEvent::Back),
        );
        let copy = button(
            |cx| GlassButton::title(t("Copy"), cx).with_symbol(Symbol::COPY).size(medium),
            window,
            cx,
            |info: &mut Self, _, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(as_text(&info.parts)));
                info.copy.update(cx, |copy, cx| copy.tell(t("Copied"), cx));
            },
        );
        let close = button(
            |cx| GlassButton::symbol(Symbol::XMARK, t("Close"), cx).size(medium),
            window,
            cx,
            |_, _, cx| cx.emit(InfoEvent::Close),
        );
        Self {
            short: short.into(),
            parts,
            lines: None,
            scroll: Scroll::default(),
            focus: cx.focus_handle(),
            back,
            copy,
            close,
        }
    }

    pub fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if event.keystroke.modifiers.modified() {
            return;
        }
        if event.keystroke.key == "escape" {
            cx.stop_propagation();
            cx.emit(InfoEvent::Back);
        } else if steer(&mut self.scroll, &event.keystroke.key, &self.focus, window, cx) {
            cx.stop_propagation();
            cx.notify();
        }
    }
}

impl Render for SourceInfo {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (width, height) = (sheet_width(window), sheet_height(window));
        let room = width - 2.0 * SHEET_INSET;
        let made_for = (room.to_bits(), lettering(window));
        if self.lines.as_ref().is_none_or(|(room, letters, ..)| (*room, *letters) != made_for) {
            let (lines, high) = lay_out(&self.parts, room, window);
            self.lines = Some((made_for.0, made_for.1, lines, high));
        }
        let visible = height - TOP;
        let all = self.lines.as_ref().map_or(0.0, |(.., high)| *high);
        self.scroll.set_limit(f64::from(all + SHEET_INSET - visible).max(0.0));
        if self.scroll.advance(cx.background_executor().now()) {
            window.request_animation_frame();
        }
        let offset = self.scroll.offset(window.scale_factor());
        let lines = self.lines.as_ref().map_or(&[][..], |(_, _, lines, _)| lines.as_slice());
        let secondary = DynamicColor::SECONDARY_LABEL;
        let lines: Vec<_> = lines
            .iter()
            .filter(|line| line.top + line.height > offset && line.top < offset + visible)
            .map(|line| {
                let place = div().absolute().left(px(SHEET_INSET)).w(px(room)).top(px(line.top - offset));
                let Some(value) = &line.value else {
                    return place.child(paint_words(line.name.clone(), line.height, secondary));
                };
                let value =
                    value.iter().map(|(words, height)| paint_words(words.clone(), *height, DynamicColor::LABEL));
                place
                    .flex()
                    .gap(px(BETWEEN))
                    .child(div().flex_none().w(px(NAMES)).child(paint_words(line.name.clone(), line.height, secondary)))
                    .child(div().flex_1().min_w_0().flex().flex_col().children(value))
            })
            .collect();
        let heading = |style: TextStyle| {
            let style_of = div().text_size(px(style.size as f32)).line_height(px(style.line_height as f32));
            style_of.font_weight(style.weight).truncate()
        };
        div()
            .size_full()
            .relative()
            .track_focus(&self.focus)
            .bg(color(DynamicColor::ELEVATED_SYSTEM_BACKGROUND, window, cx))
            .child(
                div()
                    .id("facts")
                    .absolute()
                    .left_0()
                    .right_0()
                    .top(px(TOP))
                    .h(px(visible))
                    .overflow_hidden()
                    .on_scroll(cx.listener(|info, event: &gpui::ScrollEvent, _, cx| {
                        let ([_, down], exact) = ways(&event.delta);
                        if info.scroll.wheel(down, exact, cx.background_executor().now()) {
                            cx.notify();
                        }
                    }))
                    .children(lines),
            )
            .child(
                div()
                    .absolute()
                    .top(px(16.0))
                    .left(px(16.0))
                    .right(px(16.0))
                    .h(px(46.0))
                    .flex()
                    .items_center()
                    .gap(px(14.0))
                    .child(reach(&self.back, window, cx))
                    .child(
                        div().flex_1().min_w_0().flex().flex_col().child(heading(TITLE).child(t("Source Info"))).child(
                            heading(TextStyle::FOOTNOTE)
                                .text_color(color(secondary, window, cx))
                                .child(self.short.clone()),
                        ),
                    )
                    .child(reach(&self.copy, window, cx))
                    .child(reach(&self.close, window, cx)),
            )
            .child(scroll_bar(&mut self.scroll, [TOP, 24.0], window, cx))
    }
}
