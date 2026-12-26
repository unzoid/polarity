//! What the user thinks of a title, and how it stands with it: stars, a status and how many episodes were seen.
//! It is on a popover of the title's sheet, or on a small sheet of its own.

use crate::design::{HEADLINE, SHEET_INSET, TITLE, Words, button, color, glide, paragraph};
use crate::form::small;
use crate::quiet::{TOOL, chip, tool};
use crate::steer::{reach, spot, step};
use crate::store::Store;
use crate::symbols;
use gpui::{
    App, Bounds, Context, Div, Entity, EventEmitter, FocusHandle, Focusable, FontWeight, KeyDownEvent, MouseMoveEvent,
    Pixels, Role, SharedString, Task, Window, canvas, div, prelude::*, px,
};
use polarity_backend::accounts::Service;
use polarity_backend::marks::{Mark, Part, Status, Wish, told};
use polarity_backend::say;
use polarity_backend::title::Title;
use polarity_backend::words::{self, t};
use std::cell::Cell;
use std::f64::consts::FRAC_PI_2;
use std::rc::Rc;
use std::time::{Duration, Instant};
use uiui::animation::Spring;
use uiui::colors::DynamicColor;
use uiui::flow::flow;
use uiui::letters::morph;
use uiui::text::TextStyle;
use uiui::{
    GlassButton, Popover, PopoverAlign, PopoverSide, Sheet, Slider, Symbol, TextField, TextFieldEvent, ValueChanged,
};

const WIDTH: f32 = 360.0;
const INSET: f32 = 20.0;
const GAP: f32 = 18.0;
/// A star with half of the room on each side of it.
const STAR: f32 = 44.0;
const STAR_SIZE: f32 = 30.0;
/// The size of letters whose icons are as large as 1.
const LETTERS: f32 = 17.0 / 24.0;
const STARS: f32 = 40.0;
const LINE: f32 = 18.0;
/// The stars, and in words what they say.
const RATING: f32 = STARS + 4.0 + LINE;
/// The number of episodes, and what changes it.
const EPISODES: f32 = LINE + 6.0 + TOOL;
const DONE: f32 = 44.0;
const NOTES: f32 = 36.0;
/// The buttons beside the name of a part are higher than it, so they reach into the gap above.
const PART: f32 = TOOL - 10.0;
/// What a title can be, as high and as round as the notes below.
const STATUS: f32 = NOTES;
const STATUS_GAP: f32 = 8.0;
const STATUS_INSET: f32 = 8.0;
const STATUS_WORDS: TextStyle = TextStyle::new(13.0, 17.0).weight(FontWeight::MEDIUM);
/// In each of the two rows.
const STATUS_COLUMNS: usize = 3;
/// A sheet is this much higher than it was asked to be.
const SHEET_EXTRA: f32 = 20.0;
/// How long the notes wait for the next letter.
const WRITING: Duration = Duration::from_millis(700);

/// The user is done with the small sheet.
pub struct Done;

pub struct Opinion {
    store: Entity<Store>,
    title: Rc<Title>,
    title_name: SharedString,
    /// What the title is kept by.
    id: String,
    parts: Rc<Vec<Part>>,
    part: usize,
    part_name: SharedString,
    hearing: Option<SharedString>,
    mark: Mark,
    last_slider: Option<(f64, f64)>,
    /// The halves up to the mouse.
    pointed: Option<u8>,
    /// When the stars were given.
    given: Option<Instant>,
    /// Which way the parts were gone through last.
    way: f64,
    row: Rc<Cell<Bounds<Pixels>>>,
    slider: Entity<Slider>,
    /// From 0 to 100, for those who rate in numbers.
    scale: Option<Entity<Slider>>,
    notes: Entity<TextField>,
    /// What was written is saved after this.
    writing: Option<Task<()>>,
    /// On a sheet: the words above it, and the button below.
    question: Option<(SharedString, Entity<GlassButton>)>,
    focus: FocusHandle,
}

impl EventEmitter<Done> for Opinion {}

impl Focusable for Opinion {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Opinion {
    /// `part` is the one of `parts` to begin with.
    pub fn new(
        store: Entity<Store>,
        title: Rc<Title>,
        id: String,
        parts: Rc<Vec<Part>>,
        part: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let is_heard = store
            .read(cx)
            .backend
            .hearing_of(&id, &parts[part])
            .into_iter()
            .any(|service| matches!(service, Service::Anilist | Service::Mal));
        let notes =
            cx.new(|cx| TextField::new(if is_heard { t("Notes") } else { t("Notes, only on this computer") }, cx));
        cx.subscribe_in(&notes, window, |opinion, _, event: &TextFieldEvent, window, cx| match event {
            TextFieldEvent::Changed => {
                opinion.writing = Some(cx.spawn(async move |opinion, cx| {
                    cx.background_executor().timer(WRITING).await;
                    opinion.update(cx, |opinion, cx| opinion.write(cx)).ok();
                }));
            }
            TextFieldEvent::Submitted | TextFieldEvent::Cancelled => {
                opinion.write(cx);
                window.focus(&opinion.focus, cx);
            }
        })
        .detach();
        cx.on_release(|opinion, cx| {
            if opinion.writing.take().is_some() {
                let (part, notes) = (&opinion.parts[opinion.part], opinion.notes.read(cx).text().to_owned());
                opinion.store.read(cx).backend.rate(&opinion.title, &opinion.id, part, Wish::Notes(notes));
            }
        })
        .detach();
        let slider = cx.new(|cx| {
            let mut slider = Slider::new(0.0, cx).only_sideways();
            slider.set_continuous(false);
            slider
        });
        // The number follows the thumb, and is written down once it is let go.
        cx.observe(&slider, |_, _, cx| cx.notify()).detach();
        cx.subscribe(&slider, |opinion, _, ValueChanged(seen): &ValueChanged<f64>, cx| {
            opinion.wish(Wish::Seen(seen.round() as u32), cx)
        })
        .detach();
        let scale = store.read(cx).backend.with_memory(|memory| memory.rates_in_numbers).then(|| {
            let scale = cx.new(|cx| {
                let mut slider = Slider::new(0.0, cx).only_sideways();
                slider.set_continuous(false);
                slider.set_maximum_value(100.0, cx);
                slider
            });
            cx.observe(&scale, |_, _, cx| cx.notify()).detach();
            cx.subscribe(&scale, |opinion, _, ValueChanged(score): &ValueChanged<f64>, cx| {
                opinion.wish(Wish::Score(score.round() as u8), cx)
            })
            .detach();
            scale
        });
        cx.observe(&store, |opinion, _, cx| opinion.look(cx)).detach();
        let title_name: SharedString = title.name.clone().into();
        let part_name: SharedString = parts[part].name(&parts).unwrap_or_else(|| t("All").to_owned()).into();
        let mut opinion = Self {
            store,
            title,
            title_name,
            id,
            parts,
            part,
            part_name,
            hearing: None,
            mark: Mark::default(),
            last_slider: None,
            pointed: None,
            given: None,
            way: 0.0,
            row: Rc::default(),
            slider,
            scale,
            notes,
            writing: None,
            question: None,
            focus: cx.focus_handle(),
        };
        opinion.hearing = opinion.compute_hearing(cx);
        opinion.read(false, cx);
        opinion
    }

    fn look(&mut self, cx: &mut Context<Self>) {
        self.read(true, cx);
    }

    /// Reads the mark again, which the slider goes to.
    fn read(&mut self, glides: bool, cx: &mut Context<Self>) {
        let mark = self.store.read(cx).backend.mark_of(&self.id, &self.parts[self.part]);
        if glides && mark == self.mark {
            return;
        }
        self.mark = mark;
        let (seen, most) = (f64::from(self.mark.seen), f64::from(self.most()).max(1.0));
        if self.last_slider != Some((most, seen)) {
            let mut updated = false;
            self.slider.update(cx, |slider, cx| {
                if !slider.is_tracking() {
                    slider.set_maximum_value(most, cx);
                    slider.set_value(seen, glides && !cx.reduce_motion(), cx);
                    updated = true;
                }
            });
            if updated {
                self.last_slider = Some((most, seen));
            }
        }
        if let Some(scale) = &self.scale {
            let score = self.mark.score.into();
            scale.update(cx, |scale, cx| {
                if !scale.is_tracking() && scale.value() != score {
                    scale.set_value(score, glides && !cx.reduce_motion(), cx);
                }
            });
        }
        // The field has one line, whatever somebody wrote elsewhere.
        let notes = self.mark.notes.replace(['\r', '\n'], " ");
        if self.writing.is_none() && self.notes.read(cx).text().trim() != notes {
            self.notes.update(cx, |field, cx| field.set_text(notes, cx));
        }
        cx.notify();
    }

    /// How many episodes can have been seen.
    fn most(&self) -> u32 {
        self.mark.total.unwrap_or(self.parts[self.part].episodes.len() as u32).max(self.mark.seen)
    }

    /// A film has no episodes to count, and neither has a show nobody knows them of.
    fn has_episodes(&self) -> bool {
        self.most() > 1
    }

    fn wish(&mut self, wish: Wish, cx: &mut Context<Self>) {
        let part = self.parts[self.part].clone();
        self.store.update(cx, |store, cx| {
            store.backend.rate(&self.title, &self.id, &part, wish);
            store.refresh_own(cx);
        });
        self.look(cx);
    }

    /// Saves what was written, if anything was.
    fn write(&mut self, cx: &mut Context<Self>) {
        if self.writing.take().is_some() {
            let notes = self.notes.read(cx).text().to_owned();
            self.wish(Wish::Notes(notes), cx);
        }
    }

    fn turn(&mut self, by: isize, cx: &mut Context<Self>) {
        self.write(cx);
        let part = self.part.saturating_add_signed(by).min(self.parts.len() - 1);
        if std::mem::replace(&mut self.part, part) != part {
            self.way = by as f64 * 24.0;
            self.part_name = self.parts[part].name(&self.parts).unwrap_or_else(|| t("All").to_owned()).into();
            self.hearing = self.compute_hearing(cx);
            self.last_slider = None;
        }
        self.read(false, cx);
    }

    /// The accounts that hear of this part.
    fn compute_hearing(&self, cx: &App) -> Option<SharedString> {
        let services = self.store.read(cx).backend.hearing_of(&self.id, &self.parts[self.part]);
        let names: Vec<_> = services.into_iter().map(|service| service.display_name()).collect();
        (!names.is_empty()).then(|| say!("Also saved to {}", words::list(&names)).into())
    }

    /// The title, or what is asked. A long one goes on in the next line.
    fn top(&self, window: &Window) -> Words {
        let (words, style, lines) = match &self.question {
            Some((question, _)) => (question, TITLE, 3),
            None => (&self.title_name, HEADLINE, 2),
        };
        Words::new(words, style, DynamicColor::LABEL, WIDTH - 2.0 * INSET, lines, window).centered()
    }

    fn height(&self, window: &Window) -> f32 {
        let is_asking = self.question.is_some();
        let score = if self.scale.is_some() { EPISODES } else { RATING };
        let mut total = self.top(window).height + score + (2.0 * STATUS + STATUS_GAP) + NOTES;
        let mut count = 4usize;
        if self.parts.len() > 1 {
            total += PART;
            count += 1;
        }
        if self.has_episodes() {
            total += EPISODES;
            count += 1;
        }
        if self.hearing.is_some() {
            total += LINE;
            count += 1;
        }
        if is_asking {
            total += DONE;
            count += 1;
        }
        total + GAP * (count - 1) as f32 + 2.0 * self.inset()
    }

    fn inset(&self) -> f32 {
        if self.question.is_some() { SHEET_INSET } else { INSET }
    }

    fn width(&self) -> f32 {
        WIDTH + 2.0 * (self.inset() - INSET)
    }

    pub fn popover(view: Entity<Self>, window: &Window, cx: &App) -> Popover {
        let opinion = view.read(cx);
        let size = gpui::size(px(opinion.width()), px(opinion.height(window)));
        Popover::new(view.clone(), t("Your rating"), size)
            .beside(PopoverSide::Bottom, PopoverAlign::Start)
            .without_arrow()
    }

    /// The same on a sheet that is there for nothing else, below a question.
    pub fn sheet(view: Entity<Self>, question: SharedString, window: &mut Window, cx: &mut App) -> Sheet {
        view.update(cx, |opinion, cx| {
            let done = button(
                |cx| GlassButton::title(t("Done"), cx).prominent().wide(),
                window,
                cx,
                |_: &mut Self, _, cx| cx.emit(Done),
            );
            opinion.question = Some((question.clone(), done));
        });
        let opinion = view.read(cx);
        let size = gpui::size(px(opinion.width()), px(opinion.height(window) - SHEET_EXTRA));
        Sheet::new(view.clone(), question).size(size).focus(opinion.focus.clone())
    }

    fn stars(&self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let own = self.mark.halves().unwrap_or(0);
        let shown = self.pointed.unwrap_or(own);
        let (focus, place) = spot(&"stars".into(), window, cx);
        let focus_ring = crate::design::focus(window, cx);
        let row = self.row.clone();
        let half = |row: &Cell<Bounds<Pixels>>, x: Pixels| {
            ((f32::from(x - row.get().left()) / (STAR / 2.0)).ceil() as i32).clamp(1, 10) as u8
        };
        let (moved, clicked) = (row.clone(), row.clone());
        let now = cx.background_executor().now();
        let since = self
            .given
            .filter(|_| !cx.reduce_motion())
            .map_or(1.0, |given| now.saturating_duration_since(given).as_secs_f64());
        if since < 0.7 {
            window.request_animation_frame();
        }
        // They fill and empty through all of them.
        let reaches = glide("reaches", f64::from(shown) / 2.0, window, cx) as f32;
        let is_guess = self.pointed.is_some() && shown != own;
        let star = |index: u8| {
            // Those that were given jump one after the other.
            let time = if index * 2 < own { since - 0.03 * f64::from(index) } else { 1.0 };
            let size = STAR_SIZE * jump(time) as f32;
            let filled = (reaches - f32::from(index)).clamp(0.0, 1.0);
            let inset = (STAR - size) / 2.0;
            div()
                .relative()
                .w(px(STAR))
                .h(px(STARS))
                .flex()
                .items_center()
                .justify_center()
                .child(symbols::STAR.icon(size * LETTERS, DynamicColor::TERTIARY_LABEL))
                .when(filled > 0.0, |view| {
                    let full = div()
                        .w(px(size))
                        .h(px(size))
                        .flex_none()
                        .child(symbols::STAR_FILL.icon(size * LETTERS, DynamicColor::LABEL));
                    let top = (STARS - size) / 2.0;
                    let part = div()
                        .absolute()
                        .left(px(inset))
                        .top(px(top))
                        .w(px(size * filled))
                        .h(px(size))
                        .overflow_hidden();
                    view.child(
                        part.id(("full", usize::from(index)))
                            .opacity(if is_guess { 0.6 } else { 1.0 })
                            .fades()
                            .child(full),
                    )
                })
        };
        let words: SharedString = match shown {
            0 => t("Not rated").into(),
            shown => told(shown * 10, false).unwrap_or_default().into(),
        };
        div()
            .h(px(RATING))
            .flex()
            .flex_col()
            .items_center()
            .justify_between()
            .child(
                div()
                    .id("stars")
                    .role(Role::Slider)
                    .aria_label(t("Your rating"))
                    .track_focus(&focus)
                    .relative()
                    .flex()
                    .rounded(px(10.0))
                    .focus_visible(move |style| style.border_2().border_color(focus_ring))
                    .child(place)
                    .child(canvas(move |bounds, _, _| row.set(bounds), |_, (), _, _| {}).absolute().inset_0())
                    .children((0..5).map(star))
                    .on_mouse_move(cx.listener(move |opinion, event: &MouseMoveEvent, _, cx| {
                        let pointed = Some(half(&moved, event.position.x));
                        if opinion.pointed != pointed {
                            opinion.pointed = pointed;
                            cx.notify();
                        }
                    }))
                    .on_hover(cx.listener(|opinion, is_over: &bool, _, cx| {
                        if !is_over {
                            opinion.pointed = None;
                            cx.notify();
                        }
                    }))
                    .on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(move |opinion, event: &gpui::MouseDownEvent, _, cx| {
                            let halves = half(&clicked, event.position.x);
                            opinion.pointed = None;
                            // The same once more takes it back.
                            let halves = if opinion.mark.halves() == Some(halves) { 0 } else { halves };
                            opinion.given = Some(cx.background_executor().now());
                            opinion.wish(Wish::Score(halves * 10), cx);
                        }),
                    )
                    .on_key_down(cx.listener(|opinion, event: &KeyDownEvent, _, cx| {
                        let own = opinion.mark.halves().unwrap_or(0);
                        let halves = match event.keystroke.key.as_str() {
                            "right" => (own + 1).min(10),
                            "left" => own.saturating_sub(1),
                            _ => return,
                        };
                        cx.stop_propagation();
                        opinion.wish(Wish::Score(halves * 10), cx);
                    })),
            )
            .child(small("", window, cx).font_weight(FontWeight::MEDIUM).child(morph("rating", words).centered()))
    }

    /// What the title is to the user, in columns that only differ where a word needs more room.
    fn statuses(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let own = self.mark.status;
        // Only what was seen can be seen again.
        let can_repeat = matches!(own, Some(Status::Completed | Status::Again)) || self.mark.again > 0;
        let rows: Vec<_> = Status::ALL
            .chunks(STATUS_COLUMNS)
            .map(|row| {
                let cells: Vec<_> = row
                    .iter()
                    .map(|&offered| {
                        let is_chosen = own == Some(offered);
                        let wished = (!is_chosen).then_some(offered);
                        let is_open = offered != Status::Again || can_repeat;
                        let name = SharedString::from(offered.name());
                        let words = paragraph(&name, STATUS_WORDS, 1e6, 1, window).width().ceil() as f32;
                        chip(name.clone(), name, None, is_chosen, window, cx)
                            .flex_1()
                            .min_w(px(words + 2.0 * STATUS_INSET))
                            .h(px(STATUS))
                            .px(px(STATUS_INSET))
                            .justify_center()
                            .rounded_full()
                            .aria_disabled(!is_open)
                            .when(!is_open, |cell| cell.opacity(0.3))
                            .when(is_open, |cell| {
                                cell.on_click(
                                    cx.listener(move |opinion, _, _, cx| opinion.wish(Wish::Status(wished), cx)),
                                )
                            })
                    })
                    .collect();
                div().flex().gap(px(STATUS_GAP)).children(cells)
            })
            .collect();
        div().flex().flex_col().gap(px(STATUS_GAP)).children(rows)
    }

    /// The same from 0.1 to 10, with a slider in place of the stars.
    fn numbers(&self, scale: &Entity<Slider>, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let shown = told(scale.read(cx).value().round() as u8, true);
        let own = self.mark.score;
        let lower = tool("lower", symbols::MINUS, t("A little lower"), window, cx)
            .on_click(cx.listener(move |opinion, _, _, cx| opinion.wish(Wish::Score(own.saturating_sub(1)), cx)));
        let higher = tool("higher", Symbol::PLUS, t("A little higher"), window, cx)
            .on_click(cx.listener(move |opinion, _, _, cx| opinion.wish(Wish::Score((own + 1).min(100)), cx)));
        let words = shown.unwrap_or_else(|| t("Not rated").to_owned());
        measure(t("Your rating"), "rating", words, [lower, higher], scale.clone(), window, cx)
    }

    fn episodes(&self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let seen = self.slider.read(cx).value().round() as u32;
        let words = match self.mark.total {
            Some(total) => say!("{} of {}", seen, total),
            None => say!("{seen} seen"; seen = seen),
        };
        let own = self.mark.seen;
        let fewer = tool("fewer", symbols::MINUS, t("One episode fewer"), window, cx)
            .on_click(cx.listener(move |opinion, _, _, cx| opinion.wish(Wish::Seen(own.saturating_sub(1)), cx)));
        let more = tool("more", Symbol::PLUS, t("One episode more"), window, cx)
            .on_click(cx.listener(move |opinion, _, _, cx| opinion.wish(Wish::Seen(own + 1), cx)));
        measure(t("Episodes"), "seen", words, [fewer, more], self.slider.clone(), window, cx)
    }
}

/// A slider between two buttons, below what it is about and how much that is now.
fn measure(
    about: &'static str,
    id: &'static str,
    now: String,
    [less, more]: [gpui::Stateful<Div>; 2],
    slider: Entity<Slider>,
    window: &Window,
    cx: &App,
) -> Div {
    let words = div()
        .h(px(LINE))
        .flex()
        .justify_between()
        .child(small(about, window, cx).font_weight(FontWeight::MEDIUM))
        .child(small("", window, cx).child(morph(id, now).ends()));
    let tools = div()
        .h(px(TOOL))
        .mx(px(-8.0))
        .flex()
        .items_center()
        .gap(px(6.0))
        .child(less)
        .child(div().flex_1().min_w_0().child(slider))
        .child(more);
    div().flex().flex_col().gap(px(6.0)).child(words).child(tools)
}

/// How large a star is `time` after it was given.
fn jump(time: f64) -> f64 {
    const UP: f64 = 0.09;
    match time {
        ..=0.0 => 1.0,
        ..=UP => 1.0 + 0.24 * (time / UP * FRAC_PI_2).sin(),
        _ => 1.24 - 0.24 * Spring::from_response(0.3, 0.55).value(1.0, 0.0, time - UP),
    }
}

impl Render for Opinion {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let is_asking = self.question.is_some();
        let top = self.top(window).element();
        let has_parts = self.parts.len() > 1;
        let part = has_parts.then(|| {
            let earlier = tool("earlier", symbols::BACK, t("The part before"), window, cx);
            let later = tool("later", Symbol::CHEVRON, t("The next part"), window, cx);
            let (is_first, is_last) = (self.part == 0, self.part + 1 == self.parts.len());
            div()
                .h(px(TOOL))
                .mt(px(PART - TOOL))
                .mx(px(-8.0))
                .flex()
                .items_center()
                .justify_between()
                .child(
                    earlier
                        .fades()
                        .when(is_first, |view| view.opacity(0.3))
                        .on_click(cx.listener(|opinion, _, _, cx| opinion.turn(-1, cx))),
                )
                .child(flow("part").keeps_size().items_center().way(self.way, 0.0).item(
                    ("part", self.part),
                    small(self.part_name.clone(), window, cx).font_weight(FontWeight::MEDIUM),
                ))
                .child(
                    later
                        .fades()
                        .when(is_last, |view| view.opacity(0.3))
                        .on_click(cx.listener(|opinion, _, _, cx| opinion.turn(1, cx))),
                )
        });
        let score = match self.scale.clone() {
            Some(scale) => self.numbers(&scale, window, cx).into_any_element(),
            None => gpui::left_to_right(self.stars(window, cx)).into_any_element(),
        };
        let statuses = self.statuses(window, cx);
        let episodes = self.has_episodes().then(|| self.episodes(window, cx));
        let hearing = self.hearing.clone().map(|words| small(words, window, cx).h(px(LINE)).text_center().truncate());
        let done = self.question.as_ref().map(|(_, done)| reach(done, window, cx).h(px(DONE)));
        // Glass alone is too clear for this many words.
        let ground = color(DynamicColor::ELEVATED_SYSTEM_BACKGROUND, window, cx).opacity(0.82);
        div()
            .id("opinion")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|opinion, event: &KeyDownEvent, window, cx| {
                if !event.keystroke.modifiers.modified()
                    && step(&event.keystroke.key, &opinion.focus, window, cx).is_some()
                {
                    cx.stop_propagation();
                }
            }))
            .size_full()
            .overflow_hidden()
            .when(!is_asking, |view| view.bg(ground))
            .p(px(self.inset()))
            .flex()
            .flex_col()
            .gap(px(GAP))
            .child(top)
            .children(part)
            .child(score)
            .child(statuses)
            .children(episodes)
            .child(reach(&self.notes, window, cx).w_full())
            .children(hearing)
            .children(done)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_star_jumps_and_comes_back() {
        let sizes: Vec<_> = (-10..700).map(|step| jump(f64::from(step) / 1000.0)).collect();
        assert!(
            sizes.windows(2).all(|pair| (pair[1] - pair[0]).abs() < 0.006),
            "it never jumps from one frame to the next"
        );
        assert!((sizes[0], sizes[10]) == (1.0, 1.0) && (sizes[709] - 1.0).abs() < 2e-3);
        assert!(sizes.iter().copied().fold(0.0, f64::max) > 1.2);
    }
}
