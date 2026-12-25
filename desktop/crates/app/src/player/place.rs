//! Moves the subtitles on the film itself. It stands still meanwhile, and only the words are there with two buttons.

use super::{Player, Stage};
use crate::design::button;
use crate::placer::{Placed, Placer};
use crate::symbols;
use gpui::{Context, Entity, FontWeight, KeyDownEvent, Window, div, prelude::*, px};
use polarity_backend::player::TrackKind;
use polarity_backend::say;
use polarity_backend::spots::{Kind, Room, Spots};
use polarity_backend::words::t;
use uiui::animation::{Animated, Spring};
use uiui::glass::Appearance;
use uiui::{GlassButton, GlassPanel};

/// How many lines stand for the words, so that they don't cover the film.
const MOST_LINES: usize = 2;

pub(super) struct Placement {
    placer: Entity<Placer>,
    glass: GlassPanel,
    reset: Entity<GlassButton>,
    done: Entity<GlassButton>,
    /// Where they were before.
    before: Spots,
    /// The film goes on afterwards.
    goes_on: bool,
    /// How much of the buttons is seen. They are away while something is dragged.
    seen: Animated,
}

impl Player {
    pub(super) fn is_placing(&self) -> bool {
        self.placement.is_some()
    }

    pub(super) fn begin_placing(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(mpv) = self.mpv.as_ref().filter(|_| self.stage == Stage::Playing && !self.is_small()) else { return };
        if self.is_placing() || !self.shows_subtitles() {
            return;
        }
        let mut model = mpv.placing();
        (model.room, model.hides) = (Room::default(), false);
        let is_of = |index: usize| {
            let mut tracks = self.tracks.iter().filter(|track| track.kind == TrackKind::Subtitles);
            tracks.find(|track| if index == 0 { track.is_on } else { track.is_second })
        };
        let mut said = model.words();
        for (index, lines) in said.iter_mut().enumerate() {
            let track = is_of(index);
            match track {
                Some(track) if lines.is_empty() => *lines = vec![say!("{name} subtitles"; name = track.name)],
                Some(_) => lines.truncate(MOST_LINES),
                None => model.kinds[index] = Kind::None,
            }
        }
        // The list of tracks can come before mpv says which kind they are.
        if model.kinds[0] == Kind::None {
            model.kinds[0] = Kind::Plain;
        }
        mpv.place(|placing| placing.hides = true);
        let goes_on = !self.paused && self.seat.is_none();
        if goes_on {
            mpv.set("pause", true);
            self.turn(true, cx);
        }
        let before = model.spots;
        let placer = cx.new(|_| Placer::over_film(model, said, &self.settings));
        cx.subscribe(&placer, |player, _, _: &Placed, cx| player.keep_places(cx)).detach();
        cx.observe(&placer, |_, _, cx| cx.notify()).detach();
        let reset = button(
            |cx| GlassButton::title(t("Reset"), cx).with_symbol(symbols::RETURN).appearance(Appearance::Dark),
            window,
            cx,
            |player: &mut Self, _, cx| {
                if let Some(placement) = &player.placement {
                    placement.placer.clone().update(cx, |placer, cx| placer.reset(cx));
                }
            },
        );
        let done = button(
            |cx| GlassButton::title(t("Done"), cx).prominent().appearance(Appearance::Dark),
            window,
            cx,
            |player: &mut Self, _, cx| player.end_placing(true, cx),
        );
        let glass = GlassPanel::rounded(26.0).over_film();
        self.placement = Some(Placement { placer, glass, reset, done, before, goes_on, seen: Animated::default() });
        (self.is_awake, self.is_quiet, self.hiding, self.over, self.over_time) = (false, false, None, None, None);
        window.focus(&self.focus, cx);
        cx.notify();
    }

    fn keep_places(&mut self, cx: &mut Context<Self>) {
        let Some(placement) = &self.placement else { return };
        let spots = placement.placer.read(cx).spots();
        self.store.read(cx).backend.remember(|memory| memory.spots = spots);
    }

    /// Shows the film again, with the words where they are now or where they were.
    pub(super) fn end_placing(&mut self, keeps: bool, cx: &mut Context<Self>) {
        let Some(placement) = self.placement.take() else { return };
        let spots = if keeps { placement.placer.read(cx).spots() } else { placement.before };
        self.store.read(cx).backend.remember(|memory| memory.spots = spots);
        if let Some(mpv) = &self.mpv {
            mpv.place(|placing| (placing.spots, placing.hides) = (spots, false));
            if placement.goes_on {
                mpv.set("pause", false);
                self.turn(false, cx);
            }
        }
        cx.notify();
    }

    pub(super) fn place_with_key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        let Some(placement) = &self.placement else { return };
        let placer = placement.placer.clone();
        match event.keystroke.key.as_str() {
            "escape" | "backspace" => self.end_placing(false, cx),
            "enter" => self.end_placing(true, cx),
            "tab" => placer.update(cx, |placer, cx| placer.next(cx)),
            _ => {
                placer.update(cx, |placer, cx| placer.key(event, cx));
            }
        }
    }

    /// Goes on with what moves, and says whether anything does.
    pub(super) fn move_placement(&mut self, since: f64, still: bool, cx: &mut Context<Self>) -> bool {
        let Some(placement) = &mut self.placement else { return false };
        placement.seen.target = f64::from(!placement.placer.read(cx).is_dragging());
        if still {
            placement.seen.set(placement.seen.target);
        } else {
            placement.seen.advance(Spring::from_response(0.2, 1.0), since);
        }
        let moves = placement.seen.settle(0.002, 0.02);
        let seen = placement.seen.value.clamp(0.0, 1.0);
        placement.glass.set_opacity(seen);
        for button in [&placement.reset, &placement.done] {
            button.update(cx, |button, cx| button.set_opacity(seen, cx));
        }
        moves
    }

    pub(super) fn placement_view(&self) -> Option<gpui::Div> {
        let placement = self.placement.as_ref()?;
        let seen = placement.seen.value.clamp(0.0, 1.0) as f32;
        let words = div()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(3.0))
            .opacity(seen)
            .text_color(gpui::white())
            .child(
                div()
                    .text_size(px(15.0))
                    .line_height(px(20.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(t("Drag the subtitles where you want them")),
            )
            .child(
                div()
                    .text_size(px(13.0))
                    .line_height(px(18.0))
                    .text_color(gpui::white().opacity(0.72))
                    .child(t("They snap to lines and to each other. Hold Alt to place them freely.")),
            );
        let buttons = div().flex().gap(px(10.0)).child(placement.reset.clone()).child(placement.done.clone());
        let panel = div()
            .relative()
            .px(px(24.0))
            .py(px(18.0))
            .flex()
            .flex_col()
            .items_center()
            .gap(px(14.0))
            .child(placement.glass.element())
            .child(words)
            .child(buttons)
            .when(seen > 0.5, |panel| panel.occlude());
        let panel = div().absolute().inset_0().flex().items_center().justify_center().child(panel);
        Some(div().absolute().inset_0().occlude().child(placement.placer.clone()).child(panel))
    }
}
