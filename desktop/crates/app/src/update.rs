//! Asks whether a newer version may come, and shows how far it is.

use crate::card::arrived;
use crate::design::{Words, color, glide};
use crate::downloads;
use crate::form::small;
use crate::store::{Arrival, Store};
use gpui::{App, Context, Div, Entity, EventEmitter, FontWeight, SharedString, Window, canvas, div, prelude::*, px};
use polarity_backend::channel::{OWN, VERSION};
use polarity_backend::pictures::{Fit, ICON};
use polarity_backend::say;
use polarity_backend::updates::Fetched;
use polarity_backend::words::t;
use uiui::colors::DynamicColor;
use uiui::flow::flow;
use uiui::geometry::rect;
use uiui::layer::{Contents, Layer};
use uiui::text::TextStyle;
use uiui::{Dialog, DialogAction, DialogContent, Theme};

const WIDTH: f32 = 420.0;
/// From the edge of what a dialog shows to its words, which are further in.
const INSET: f32 = 14.0;
const ROOM: f32 = 10.0;
const FACE: f32 = 52.0;
const BETWEEN: f32 = 14.0;
/// Between the version and what is below it.
const GAP: f32 = 18.0;
const BAR: f32 = 6.0;
const DOT: f32 = 5.0;
const LINES_APART: f32 = 8.0;
const NAME: TextStyle = TextStyle::BODY.weight(FontWeight::SEMIBOLD);
const NOTE: TextStyle = TextStyle::SUBHEADLINE;

const DOWNLOAD: &str = "update download";
const RESTART: &str = "update restart";
const CLOSE: &str = "update close";

/// What it says to the window.
pub enum Told {
    /// It shows something else now.
    Turned,
    Restart,
    Done,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    Offered,
    Coming,
    Here,
    Failed,
}

impl Step {
    fn of(arrival: &Arrival) -> Self {
        match arrival {
            Arrival::Offered => Self::Offered,
            Arrival::Coming(_) => Self::Coming,
            Arrival::Here(_) => Self::Here,
            Arrival::Failed => Self::Failed,
        }
    }
}

pub struct Updating {
    store: Entity<Store>,
    version: SharedString,
    notes: Vec<SharedString>,
    /// The page with all versions is opened in place of a download.
    is_by_hand: bool,
    step: Step,
    fetched: Fetched,
}

impl EventEmitter<Told> for Updating {}

impl Updating {
    /// `None` if there is nothing newer.
    pub fn new(store: Entity<Store>, cx: &mut App) -> Option<Entity<Self>> {
        let (release, arrival) = store.read(cx).newer.as_ref()?;
        let version = release.version.to_string().into();
        let notes = release.notes.iter().map(|note| note.clone().into()).collect();
        let (is_by_hand, step) = (release.is_by_hand(), Step::of(arrival));
        Some(cx.new(|cx| {
            cx.observe(&store, |update: &mut Self, _, cx| update.look(cx)).detach();
            let mut update = Self { store, version, notes, is_by_hand, step, fetched: Fetched::default() };
            update.look(cx);
            update
        }))
    }

    fn look(&mut self, cx: &mut Context<Self>) {
        let Some((_, arrival)) = &self.store.read(cx).newer else { return };
        let step = Step::of(arrival);
        if let Arrival::Coming(fetched) = *arrival
            && self.fetched != fetched
        {
            self.fetched = fetched;
            cx.notify();
        }
        if std::mem::replace(&mut self.step, step) != step {
            cx.notify();
            cx.emit(Told::Turned);
        }
    }

    /// Does what was chosen on the dialog.
    pub fn act(&mut self, act: &str, cx: &mut Context<Self>) {
        match act {
            DOWNLOAD if self.is_by_hand => {
                cx.open_url(OWN.page);
                cx.emit(Told::Done);
            }
            DOWNLOAD => self.store.update(cx, Store::fetch_update),
            RESTART => cx.emit(Told::Restart),
            _ => cx.emit(Told::Done),
        }
    }

    fn notes(&self, window: &Window) -> Vec<Words> {
        let width = WIDTH - 2.0 * 16.0 - 2.0 * INSET - FACE - BETWEEN;
        self.notes.iter().map(|note| Words::new(note, NOTE, DynamicColor::LABEL, width, usize::MAX, window)).collect()
    }

    /// How high it is, which depends on what is written.
    fn height(&self, window: &Window) -> f32 {
        let below = match self.step {
            Step::Offered if !self.notes.is_empty() => {
                let notes = self.notes(window);
                let high: f32 = notes.iter().map(|note| note.height).sum();
                GAP + high + (notes.len() - 1) as f32 * LINES_APART
            }
            Step::Coming => GAP + BAR,
            _ => 0.0,
        };
        FACE + below + 2.0 * ROOM
    }

    pub fn dialog(own: &Entity<Self>, window: &Window, cx: &App) -> Dialog {
        let update = own.read(cx);
        let close = |label| DialogAction::new(CLOSE, label).cancels();
        let (title, message, actions) = match update.step {
            Step::Offered => {
                let download = DialogAction::new(DOWNLOAD, t("Download")).preferred();
                let download = if update.is_by_hand { download } else { download.keeps_open() };
                (t("Update Available"), "", vec![close(t("Not Now")), download])
            }
            Step::Coming => (t("Downloading…"), t("You can go on watching meanwhile."), vec![close(t("Hide"))]),
            Step::Here => {
                let restart = DialogAction::new(RESTART, t("Restart")).preferred();
                let about = t("Polarity closes for a moment and opens again.");
                (t("Restart to Update"), about, vec![close(t("Later")), restart])
            }
            Step::Failed => {
                let again = DialogAction::new(DOWNLOAD, t("Try Again")).preferred().keeps_open();
                (t("The update did not arrive"), "", vec![close(t("Close")), again])
            }
        };
        Dialog {
            picture: None,
            title: title.into(),
            message: message.into(),
            actions,
            content: Some(DialogContent::new(own.clone(), px(update.height(window)))),
            width: Some(px(WIDTH)),
        }
    }

    /// Such as `43 MB of 96 MB`.
    fn state(&self) -> String {
        match (self.step, self.fetched) {
            (Step::Offered, _) => say!("You have {}", VERSION),
            (Step::Coming, Fetched { got: 0, whole: None }) => t("Starting…").to_owned(),
            (Step::Coming, Fetched { got, whole: None }) => downloads::size(got),
            (Step::Coming, Fetched { got, whole: Some(whole) }) => {
                say!("{} of {}", downloads::size(got), downloads::size(whole))
            }
            (Step::Here, _) => t("Ready to install").to_owned(),
            (Step::Failed, _) => t("The download stopped").to_owned(),
        }
    }
}

/// The icon of the app.
fn face(store: &Entity<Store>, window: &mut Window, cx: &mut App) -> Div {
    let side = (FACE * window.scale_factor()).round() as u32;
    let icon = store.update(cx, |store, cx| store.picture(ICON, Fit::Icon { side }, cx));
    let icon = match icon {
        crate::store::Shown::Ready { data, since } => {
            let seen = arrived(since, cx.background_executor().now());
            if seen < 1.0 {
                window.request_animation_frame();
            }
            Some((data, seen))
        }
        _ => None,
    };
    let picture = icon.map(|(data, seen)| {
        canvas(
            |_, _, _| {},
            move |bounds, (), window, _| {
                let layer = Layer::new();
                layer.set_frame(rect(0.0, 0.0, FACE.into(), FACE.into()));
                layer.set_contents(Contents::Image { data, tint: None });
                layer.set_opacity(seen);
                uiui::paint(&layer, bounds.origin, window.content_mask().bounds, window);
            },
        )
        .size_full()
    });
    div().flex_none().w(px(FACE)).h(px(FACE)).children(picture)
}

impl Render for Updating {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tint = color(cx.global::<Theme>().tint, window, cx);
        // Numbers change in place, as they run too fast to turn into each other.
        let state = flow("state").keeps_size().item(("state", self.step as usize), small(self.state(), window, cx));
        let head = div().h(px(FACE)).flex().items_center().gap(px(BETWEEN)).child(face(&self.store, window, cx)).child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(2.0))
                .child(
                    div()
                        .text_size(px(NAME.size as f32))
                        .line_height(px(NAME.line_height as f32))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(format!("Polarity {}", self.version)),
                )
                .child(state),
        );
        let below = match self.step {
            Step::Offered if !self.notes.is_empty() => {
                let notes = self.notes(window).into_iter().map(|note| {
                    let high = NOTE.line_height as f32;
                    let dot = div().w(px(DOT)).h(px(DOT)).rounded_full().bg(tint);
                    // The dots stand below the middle of the icon.
                    let dot =
                        div().w(px(FACE)).h(px(high)).flex_none().flex().items_center().justify_center().child(dot);
                    div().flex().gap(px(BETWEEN)).child(dot).child(div().flex_1().min_w_0().child(note.element()))
                });
                Some(("notes", div().w_full().pt(px(GAP)).flex().flex_col().gap(px(LINES_APART)).children(notes)))
            }
            Step::Coming => {
                let part = glide("part", self.fetched.part(), window, cx).clamp(0.0, 1.0) as f32;
                let track = color(DynamicColor::TERTIARY_SYSTEM_FILL, window, cx);
                // It is round from its first point on.
                let bar = div().h_full().min_w(px(BAR)).w(gpui::relative(part)).rounded_full().bg(tint);
                let track = div().w_full().h(px(BAR)).rounded_full().bg(track).child(bar);
                Some(("bar", div().w_full().pt(px(GAP)).child(track)))
            }
            _ => None,
        };
        let below = flow("below").w_full().keeps_size().items(below);
        div().size_full().px(px(INSET)).py(px(ROOM)).child(head).child(below)
    }
}
