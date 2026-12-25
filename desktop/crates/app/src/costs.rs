//! What drawing and playing cost, over everything else, for those who turned it on in the settings.
//!
//! It is drawn four times in a second by itself. Those pictures don't count: the time between two of them
//! only says something while something moves.
//!
//! It never takes the mouse, and is almost gone below it, so that what it covers can be seen and pressed.

use crate::design::BAR;
use crate::player::Player;
use gpui::{
    App, Bounds, Context, Font, FontWeight, Hsla, MouseExitEvent, MouseMoveEvent, SharedString, Task, WeakEntity,
    Window, canvas, div, fill, frame_costs, frame_costs::FrameCost, point, prelude::*, px, size,
};
use polarity_backend::numbers::{self, Numbers};
use polarity_backend::words::t;
use std::collections::VecDeque;
use std::time::{Duration, Instant};
use uiui::animation::{Animated, Spring};
use uiui::colors::DynamicColor;
use uiui::glass::Appearance;

/// How often the numbers change.
const EVERY: Duration = Duration::from_millis(250);
/// Pictures that are further apart than this belong to nothing that moves.
const APART: Duration = Duration::from_millis(50);
/// How many columns the graph has, how many of them are new each time, and how wide each is.
const COLUMNS: usize = 72;
const NEW: usize = 8;
const COLUMN: f32 = 2.0;
const STEP: f32 = 3.0;
const HIGH: f32 = 32.0;
/// How many pictures of the screen fit in its height.
const TIMES: f32 = 2.0;
const INSET: f32 = 14.0;
/// How much of it is left below the mouse, and how long it takes to go.
const FAINT: f64 = 0.08;
const FADE: f64 = 0.2;

/// What a film needs.
pub struct Film {
    pub numbers: Numbers,
    /// How many bytes of memory the player has that is not in the app.
    pub memory: Option<u64>,
    /// How many pictures it has in a second.
    pub rate: Option<f64>,
    /// How many seconds of it are there already.
    pub ahead: f64,
}

/// The time between two pictures, in seconds.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Gap {
    time: f32,
    /// The later one was wanted at once. Those of a film come when it has another picture.
    is_urgent: bool,
}

pub struct Costs {
    card: Option<SharedString>,
    last: Option<FrameCost>,
    /// The longest time between two pictures for each column. The newest is the last one.
    graph: VecDeque<Gap>,
    /// `None` while nothing moves.
    rate: Option<f64>,
    /// They stay as they were while nothing moves.
    interval: Option<Duration>,
    work: Option<Duration>,
    graphics: Option<Duration>,
    memory: Option<u64>,
    film: Option<Film>,
    pub player: Option<WeakEntity<Player>>,
    is_pointed: bool,
    seen: Animated,
    moved_at: Option<Instant>,
    _ticks: Task<()>,
}

impl Costs {
    pub fn new(window: &Window, cx: &mut Context<Self>) -> Self {
        frame_costs::measure(true);
        let card = window.gpu_specs().map(|card| card.device_name).filter(|name| !name.is_empty());
        let ticks = cx.spawn_in(window, async move |costs, cx| {
            loop {
                cx.background_executor().timer(EVERY).await;
                if costs.update_in(cx, |costs, window, cx| costs.count(window, cx)).is_err() {
                    return;
                }
            }
        });
        Self {
            card: card.map(Into::into),
            last: None,
            graph: VecDeque::new(),
            rate: None,
            interval: None,
            work: None,
            graphics: None,
            memory: numbers::memory_of(None),
            film: None,
            player: None,
            is_pointed: false,
            seen: Animated::at(1.0),
            moved_at: None,
            _ticks: ticks,
        }
    }

    /// Goes out of the way of the mouse, or comes back.
    fn fade(&mut self, window: &mut Window) {
        self.seen.target = if self.is_pointed { FAINT } else { 1.0 };
        let now = Instant::now();
        let since = self.moved_at.map_or(0.0, |at| (now - at).as_secs_f64().min(0.05));
        self.seen.advance(Spring::from_response(FADE, 1.0), since);
        let moves = self.seen.settle(0.005, 0.05);
        self.moved_at = moves.then_some(now);
        if moves {
            window.request_animation_frame();
        }
    }

    fn count(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let frames = window.take_frame_costs();
        let moving = moving(self.last, &frames);
        self.last = frames.last().copied().or(self.last);
        let graphics = frame_costs::take_gpu();
        self.rate = None;
        if !moving.is_empty() {
            let count = moving.len() as u32;
            let interval = moving.iter().map(|(gap, _)| Duration::from_secs_f32(gap.time)).sum::<Duration>() / count;
            self.rate = Some(1.0 / interval.as_secs_f64().max(1e-6));
            self.interval = Some(interval);
            self.work = Some(moving.iter().map(|(_, work)| *work).sum::<Duration>() / count);
            self.graphics = graphics.or(self.graphics);
            let gaps: Vec<_> = moving.iter().map(|(gap, _)| *gap).collect();
            self.graph.extend(longest(&gaps));
            self.graph.drain(..self.graph.len().saturating_sub(COLUMNS));
        }
        self.memory = numbers::memory_of(None);
        self.film = self.player.as_ref().and_then(|player| player.upgrade()?.read(cx).film_numbers());
        cx.notify();
    }
}

impl Drop for Costs {
    fn drop(&mut self) {
        frame_costs::measure(false);
    }
}

/// How long after the one before each picture came, and the work on it, of those that belong to something that
/// moves.
fn moving(last: Option<FrameCost>, frames: &[FrameCost]) -> Vec<(Gap, Duration)> {
    let before = last.into_iter().chain(frames.iter().copied());
    let pairs = before.zip(frames.iter().skip(usize::from(last.is_none())));
    pairs
        .map(|(before, frame)| (frame.at.duration_since(before.at), frame))
        .filter(|(interval, frame)| frame.follows || *interval < APART)
        .map(|(interval, frame)| (Gap { time: interval.as_secs_f32(), is_urgent: frame.follows }, frame.work))
        .collect()
}

/// The longest of each part of `gaps`, in no more than [`NEW`] parts.
fn longest(gaps: &[Gap]) -> impl Iterator<Item = Gap> {
    let part = gaps.len().div_ceil(NEW).max(1);
    gaps.chunks(part).filter_map(|part| part.iter().copied().max_by(|one, other| one.time.total_cmp(&other.time)))
}

fn milliseconds(time: Option<Duration>) -> SharedString {
    time.map_or("–".into(), |time| format!("{:.2} ms", time.as_secs_f64() * 1e3).into())
}

fn bytes(bytes: u64) -> SharedString {
    match bytes as f64 / 1e6 {
        megabytes if megabytes < 1000.0 => format!("{megabytes:.0} MB").into(),
        megabytes => format!("{:.2} GB", megabytes / 1e3).into(),
    }
}

/// Such as `23.976`, without zeros at the end.
fn pace(rate: f64) -> String {
    let text = format!("{rate:.3}");
    text.trim_end_matches('0').trim_end_matches('.').to_owned()
}

fn picture(film: &Film) -> Option<SharedString> {
    let [wide, high] = film.numbers.size?;
    let range = if film.numbers.is_hdr { " HDR" } else { "" };
    let rate = film.rate.map(|rate| format!(" · {} FPS", pace(rate))).unwrap_or_default();
    Some(format!("{wide} × {high}{range}{rate}").into())
}

fn decoder(numbers: &Numbers) -> Option<SharedString> {
    let format = numbers.format.as_ref()?.to_uppercase();
    Some(format!("{format} · {}", numbers.decoder.as_deref().unwrap_or("CPU")).into())
}

fn graph(columns: Vec<Gap>, target: f32, [good, bad, line]: [Hsla; 3]) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |bounds, (), window, _| {
            let high = |time: f32| (time / target / TIMES).min(1.0) * HIGH;
            for (index, gap) in columns.iter().rev().enumerate() {
                let high = high(gap.time).max(1.0);
                let corner = bounds.bottom_right() - point(px(index as f32 * STEP + COLUMN), px(high));
                let ink = if gap.is_urgent && gap.time > target * 1.5 { bad } else { good };
                window.paint_quad(fill(Bounds::new(corner, size(px(COLUMN), px(high))), ink));
            }
            let left = bounds.bottom_left() - point(px(0.0), px(high(target)));
            window.paint_quad(fill(Bounds::new(left, size(bounds.size.width, px(1.0))), line));
        },
    )
    .w_full()
    .h(px(HIGH))
}

impl Render for Costs {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.fade(window);
        let screen = window.refresh_interval(cx);
        let extent = window.viewport_size().map(|side| (f32::from(side) * window.scale_factor()).round());
        let hertz = screen.map(|every| format!(" · {:.0} Hz", 1.0 / every.as_secs_f64())).unwrap_or_default();
        let quiet = gpui::white().opacity(0.6);
        let row = |label: &'static str, value: SharedString| {
            div()
                .flex()
                .justify_between()
                .gap(px(12.0))
                .child(div().flex_none().text_color(quiet).child(label))
                .child(div().truncate().child(value))
        };
        let line = |words: SharedString| div().truncate().child(words);
        let rule = || div().h(px(1.0)).my(px(7.0)).bg(gpui::white().opacity(0.12));
        let target = screen.map_or(1.0 / 60.0, |every| every.as_secs_f32());
        let inks = [
            DynamicColor::BLUE.hsla(Appearance::Dark),
            DynamicColor::ORANGE.hsla(Appearance::Dark),
            gpui::white().opacity(0.35),
        ];
        let film = self.film.as_ref();
        let rate = self.rate.map_or(t("Idle").into(), |rate| format!("{rate:.0}").into());
        let own = cx.weak_entity();
        let watch = canvas(
            |_, _, _| {},
            move |bounds, (), window, _| {
                let point = move |is_pointed: bool, cx: &mut App| {
                    let change = |costs: &mut Self, cx: &mut Context<Self>| {
                        if std::mem::replace(&mut costs.is_pointed, is_pointed) != is_pointed {
                            cx.notify();
                        }
                    };
                    own.update(cx, change).ok();
                };
                let gone = point.clone();
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                    if phase.capture() {
                        point(bounds.contains(&event.position), cx);
                    }
                });
                window.on_mouse_event(move |_: &MouseExitEvent, phase, _, cx| {
                    if phase.capture() {
                        gone(false, cx);
                    }
                });
            },
        );
        div()
            .absolute()
            .top(px(BAR))
            .opacity(self.seen.value as f32)
            .right(px(16.0))
            .w(px(STEP * COLUMNS as f32 - (STEP - COLUMN) + 2.0 * INSET))
            .p(px(INSET))
            .rounded(px(18.0))
            .bg(gpui::black().opacity(0.78))
            .font(Font { features: uiui::text::tabular(), weight: FontWeight::MEDIUM, ..uiui::font() })
            .text_size(px(12.0))
            .line_height(px(18.0))
            .text_color(gpui::white().opacity(0.95))
            .child(watch.absolute().inset_0())
            .children(self.card.clone().map(line))
            .child(line(format!("{:.0} × {:.0}{hertz}", extent.width, extent.height).into()).text_color(quiet))
            .child(rule())
            .child(row("FPS", rate))
            .child(row(t("Frame time"), milliseconds(self.interval)))
            .child(row("CPU", milliseconds(self.work)))
            .child(row("GPU", milliseconds(self.graphics)))
            .child(row(t("Memory"), self.memory.map_or("–".into(), bytes)))
            .children(frame_costs::gpu_memory().map(|memory| row(t("Graphics memory"), bytes(memory))))
            .child(div().pt(px(8.0)).child(graph(self.graph.iter().copied().collect(), target, inks)))
            .children(film.map(|film| {
                div()
                    .child(rule())
                    .children(picture(film).map(line))
                    .children(decoder(&film.numbers).map(|decoder| row(t("Decoder"), decoder)))
                    .child(row(t("Dropped frames"), film.numbers.dropped().to_string().into()))
                    .child(row(t("Buffer"), format!("{:.0} s", film.ahead).into()))
                    .children(film.memory.map(|memory| row(t("Player memory"), bytes(memory))))
            }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    #[test]
    fn only_what_moves_counts() {
        let start = Instant::now();
        let frame = |at: u64, follows| FrameCost {
            at: start + Duration::from_millis(at),
            work: Duration::from_millis(1),
            follows,
        };
        let of = |last, frames: &[FrameCost]| -> Vec<(u32, bool)> {
            let gaps = moving(last, frames).into_iter().map(|(gap, _)| gap);
            gaps.map(|gap| ((gap.time * 1e3).round() as u32, gap.is_urgent)).collect()
        };
        assert_eq!(of(None, &[frame(0, false), frame(250, false)]), [], "its own pictures");
        assert_eq!(of(None, &[frame(0, true), frame(8, true), frame(120, true)]), [(8, true), (112, true)], "late");
        assert_eq!(of(Some(frame(0, true)), &[frame(8, true), frame(258, false)]), [(8, true)], "after the last");
        assert_eq!(of(Some(frame(0, false)), &[frame(42, false)]), [(42, false)], "pictures of a film");
    }

    #[test]
    fn a_late_picture_is_seen_in_the_graph() {
        let gap = |time| Gap { time, is_urgent: true };
        let mut gaps = vec![gap(0.002); 120];
        gaps[40] = gap(0.03);
        let columns: Vec<_> = longest(&gaps).collect();
        assert_eq!((columns.len(), columns[2]), (NEW, gap(0.03)));
        assert_eq!(longest(&[gap(0.016), gap(0.017)]).collect::<Vec<_>>(), [gap(0.016), gap(0.017)]);
        assert_eq!(longest(&[]).count(), 0);
    }

    #[test]
    fn numbers_are_short() {
        assert_eq!([23.976, 24.0, 59.94].map(pace), ["23.976", "24", "59.94"]);
        assert_eq!([331_000_000, 1_240_000_000].map(bytes), ["331 MB", "1.24 GB"]);
        assert_eq!(milliseconds(Some(Duration::from_micros(2083))), "2.08 ms");
        assert_eq!(milliseconds(None), "–");
    }
}
