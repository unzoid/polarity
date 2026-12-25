//! What is told once to somebody who had the older app: what is new, and that all they had there is here or can
//! come along.

use crate::design::{color, paragraph};
use crate::store::Store;
use crate::symbols;
use gpui::{App, Context, Div, Entity, EventEmitter, FontWeight, SharedString, Task, Window, div, prelude::*, px};
use polarity_backend::many;
use polarity_backend::older::Brought;
use polarity_backend::words::t;
use std::path::PathBuf;
use uiui::colors::DynamicColor;
use uiui::flow::flow;
use uiui::text::TextStyle;
use uiui::{Dialog, DialogAction, DialogContent, Symbol};

const WIDTH: f32 = 440.0;
/// From the edge of what a dialog shows to its words, which are further in.
const INSET: f32 = 14.0;
const ICON: f32 = 27.0;
/// How high an icon of that size is.
const HIGH: f32 = 38.0;
const PLACE: f32 = 40.0;
const BETWEEN: f32 = 16.0;
const ROWS_APART: f32 = 22.0;
const LINES_APART: f32 = 3.0;
/// Below the title, and above the buttons.
const ROOM: f32 = 10.0;
const HEADING: TextStyle = TextStyle::BODY.weight(FontWeight::SEMIBOLD);
const WORDS: TextStyle = TextStyle::SUBHEADLINE;

const GO_ON: &str = "news go on";
const BRING: &str = "news bring";
const CLOSE: &str = "news close";

/// What it says to the window.
pub enum Told {
    /// It shows something else now.
    Turned,
    Done,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    New,
    /// All from the older app can come along.
    Older,
    Bringing,
    Brought,
    Failed,
}

pub struct News {
    step: Step,
    /// An older app beside this one, if it has something that is not here.
    older: Option<PathBuf>,
    /// This app took the place of the older one, with all that it had.
    is_heir: bool,
    /// What can come along, or is here.
    brought: Brought,
    store: Entity<Store>,
    work: Option<Task<()>>,
}

impl EventEmitter<Told> for News {}

struct Row {
    symbol: Symbol,
    heading: SharedString,
    words: SharedString,
}

fn is_something(brought: &Brought) -> bool {
    *brought != Brought::default()
}

impl News {
    pub fn new(older: Option<(PathBuf, Brought)>, store: Entity<Store>, cx: &App) -> Self {
        let is_heir = store.read(cx).backend.with_memory(|memory| memory.came_over.is_some());
        let (older, brought) = older.filter(|(_, brought)| is_something(brought)).unzip();
        Self { step: Step::New, older, is_heir, brought: brought.unwrap_or_default(), store, work: None }
    }

    /// What is told after what is new.
    fn next(&self, cx: &App) -> Option<(Step, Brought)> {
        if self.older.is_some() {
            return Some((Step::Older, self.brought));
        }
        // Only now is it clear who watches.
        let held = self.store.read(cx).backend.held();
        (self.is_heir && is_something(&held)).then_some((Step::Brought, held))
    }

    fn rows(&self) -> Vec<Row> {
        if self.step == Step::New {
            let row = |symbol, heading: &'static str, words: &'static str| Row {
                symbol,
                heading: heading.into(),
                words: words.into(),
            };
            return vec![
                row(
                    symbols::SPARKLE,
                    t("A new look"),
                    t("Buttons, menus and the player are made of glass, and one opens out of the other."),
                ),
                row(
                    symbols::STACK,
                    t("One place for what is yours"),
                    t("Your list, calendar, history and downloads are beside each other in the library."),
                ),
                row(
                    symbols::SPEED,
                    t("Quicker to react"),
                    t("It is a program of its own now and no longer a web page in a window."),
                ),
            ];
        }
        let Brought { titles, watched, addons } = self.brought;
        [
            (titles, symbols::LIST, many!(titles; "1 title", "{} titles")),
            (watched, symbols::EYE, many!(watched; "1 watched title", "{} watched titles")),
            (addons, symbols::PUZZLE, many!(addons; "1 add-on", "{} add-ons")),
        ]
        .into_iter()
        .filter(|(count, ..)| *count > 0)
        .map(|(_, symbol, heading)| Row { symbol, heading: heading.into(), words: SharedString::default() })
        .collect()
    }

    fn turn(&mut self, step: Step, cx: &mut Context<Self>) {
        self.step = step;
        cx.notify();
        cx.emit(Told::Turned);
    }

    /// Does what was chosen on the dialog.
    pub fn act(&mut self, act: &str, cx: &mut Context<Self>) {
        match act {
            GO_ON => {
                let Some((step, brought)) = self.next(cx) else { return cx.emit(Told::Done) };
                self.brought = brought;
                self.turn(step, cx);
            }
            BRING => self.bring(cx),
            _ => cx.emit(Told::Done),
        }
    }

    fn bring(&mut self, cx: &mut Context<Self>) {
        let Some(file) = self.older.clone() else { return };
        let backend = self.store.read(cx).backend.clone();
        let work = cx.background_spawn(async move { backend.bring(&file) });
        self.work = Some(cx.spawn(async move |news, cx| {
            let brought = work.await;
            news.update(cx, |news, cx| {
                news.store.update(cx, Store::refresh_own);
                let step = match brought {
                    Ok(_) => Step::Brought,
                    Err(error) => {
                        tracing::warn!("nothing came along: {error:#}");
                        Step::Failed
                    }
                };
                news.turn(step, cx);
            })
            .ok();
        }));
        self.turn(Step::Bringing, cx);
    }

    /// How high the rows are, which depends on the language.
    fn height(&self, window: &Window) -> f32 {
        let width = WIDTH - 2.0 * 16.0 - 2.0 * INSET - PLACE - BETWEEN;
        let lines = |words: &SharedString, style: TextStyle| {
            let count = paragraph(words, style, width.into(), usize::MAX, window).line_count();
            count as f32 * style.line_height as f32
        };
        let rows = self.rows();
        let high: f32 = rows.iter().map(|row| (lines(&row.heading, HEADING) + self.below(row, &lines)).max(HIGH)).sum();
        high + rows.len().saturating_sub(1) as f32 * ROWS_APART + 2.0 * ROOM
    }

    fn below(&self, row: &Row, lines: &impl Fn(&SharedString, TextStyle) -> f32) -> f32 {
        if row.words.is_empty() { 0.0 } else { LINES_APART + lines(&row.words, WORDS) }
    }

    pub fn dialog(own: &Entity<Self>, window: &Window, cx: &App) -> Dialog {
        let news = own.read(cx);
        let close = |label| DialogAction::new(CLOSE, label).cancels();
        if news.store.read(cx).backend.import_pending() {
            return Dialog {
                title: t("The other app's data could not be read.").into(),
                message: t("Restart Polarity to retry the import. Some settings are temporary until then.").into(),
                actions: vec![close(t("OK")).preferred()],
                ..Dialog::default()
            };
        }
        let (title, message, actions) = match news.step {
            Step::New => {
                let next = match news.next(cx) {
                    Some(_) => DialogAction::new(GO_ON, t("Continue")).keeps_open(),
                    None => DialogAction::new(CLOSE, t("Continue")),
                };
                (t("What’s New in Polarity"), "", vec![next.preferred()])
            }
            Step::Older | Step::Bringing => {
                let bring = DialogAction::new(BRING, t("Import")).preferred().keeps_open();
                let bring = if news.step == Step::Bringing { bring.disabled() } else { bring };
                let about = t("Copies your list, progress, add-ons and settings. Nothing changes in the other app.");
                (t("Bring everything along?"), about, vec![close(t("Not Now")), bring])
            }
            Step::Brought => {
                let about = if news.older.is_none() { t("Your settings, shortcuts and downloads too.") } else { "" };
                (t("Everything is here"), about, vec![close(t("Done")).preferred()])
            }
            Step::Failed => (
                t("Nothing came along"),
                t("The other app's data could not be read."),
                vec![close(t("OK")).preferred()],
            ),
        };
        Dialog {
            picture: None,
            title: title.into(),
            message: message.into(),
            actions,
            content: Some(DialogContent::new(own.clone(), px(news.height(window)))),
            width: Some(px(WIDTH)),
        }
    }
}

fn icon(symbol: Symbol) -> Div {
    div()
        .w(px(PLACE))
        .h(px(HIGH))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .child(symbol.icon(ICON, DynamicColor::BLUE))
}

impl Render for News {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let secondary = color(DynamicColor::LABEL, window, cx).opacity(0.7);
        let words = |words: SharedString, style: TextStyle| {
            div().text_size(px(style.size as f32)).line_height(px(style.line_height as f32)).child(words)
        };
        let is_new = self.step == Step::New;
        let has_come = self.step == Step::Brought;
        let rows = self.rows().into_iter().map(|row| {
            let told = !row.words.is_empty();
            let mark = if has_come { symbols::DONE } else { row.symbol };
            div()
                .flex()
                .when(!told, |view| view.items_center())
                .gap(px(BETWEEN))
                .child(flow(row.heading.clone()).keeps_size().item(if has_come { "here" } else { "there" }, icon(mark)))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(LINES_APART))
                        .child(words(row.heading, HEADING).font_weight(FontWeight::SEMIBOLD))
                        .when(told, |view| view.child(words(row.words, WORDS).text_color(secondary))),
                )
        });
        let page = div().w_full().px(px(INSET)).py(px(ROOM)).flex().flex_col().gap(px(ROWS_APART)).children(rows);
        flow("news").size_full().keeps_size().item(if is_new { "new" } else { "older" }, page)
    }
}
