//! What is spoken and what is written, side by side. The film goes on, so that a choice is heard and seen at once.

use super::Player;
use super::deck::{CELL, EDGE, HIGH, Part};
use super::hint::GAP;
use crate::design::{SMALL_HEADLINE, color};
use crate::form::switch;
use crate::quiet::is_lit;
use crate::spinner::SMALL;
use crate::steer::{spot, walk};
use crate::symbols;
use gpui::{
    Context, Entity, FocusHandle, FontWeight, Role, ScrollHandle, SharedString, Stateful, WeakEntity, Window, div,
    prelude::*, px,
};
use polarity_backend::languages;
use polarity_backend::player::{Track, TrackKind};
use polarity_backend::words::t;
use uiui::colors::DynamicColor;
use uiui::letters::morph;
use uiui::{
    GlassButton, GlassButtonEvent, GlassButtonSize, Menu, MenuItem, MenuSection, Popover, PopoverAlign, PopoverSide,
    Switch, Symbol, Theme, ValueChanged,
};

/// Of the two columns.
const WRITTEN: f32 = 296.0;
const SPOKEN: f32 = 304.0;
const PAD: f32 = 10.0;
const HEADING: f32 = 40.0;
const ROW: f32 = 38.0;
/// A row that says more about something.
const TALL: f32 = 50.0;
/// What is below the lists and doesn't scroll with them.
const FOOT: f32 = 48.0;
/// How many languages of add-ons are shown.
const MOST: usize = 14;
/// Nobody sees that words come this much too early or too late, in seconds.
const STEP: f64 = 0.25;

pub struct Tracks {
    player: WeakEntity<Player>,
    focus: FocusHandle,
    written: ScrollHandle,
    spoken: ScrollHandle,
    /// Chooses the subtitles above the picture.
    second: Entity<GlassButton>,
    voices: Entity<Switch>,
}

/// How a row is.
#[derive(Clone, Copy, PartialEq)]
enum Is {
    Off,
    On,
    /// It is on its way.
    Coming,
    /// It has to be fetched first.
    Elsewhere,
}

/// The languages add-ons have, one of each, with the place of the first of them. The one the user reads goes first,
/// then English.
pub fn offered(all: &[(String, String)], wanted: &str) -> Vec<(String, usize)> {
    let mut found: Vec<(String, usize)> = Vec::new();
    for (index, (language, _)) in all.iter().enumerate() {
        let name = languages::name_of(language);
        if !found.iter().any(|(known, _)| *known == name) {
            found.push((name, index));
        }
    }
    let wanted = languages::name_of(wanted);
    found.sort_by_key(|(name, _)| (*name != wanted, *name != t("English"), name.clone()));
    found.truncate(MOST);
    found
}

fn of(player: &Player, kind: TrackKind) -> impl Iterator<Item = &Track> + Clone {
    player.tracks.iter().filter(move |track| track.kind == kind)
}

/// How high a list of tracks is.
fn high<'a>(tracks: impl Iterator<Item = &'a Track>) -> f32 {
    tracks.map(|track| if track.about.is_some() { TALL } else { ROW }).sum()
}

/// What the subtitles are late by, such as `+0.25 s`.
fn lateness(delay: f64) -> String {
    if delay == 0.0 { t("In time").to_owned() } else { format!("{delay:+} s").replace('-', "−") }
}

impl Tracks {
    pub fn new(player: &Player, window: &mut Window, cx: &mut Context<Self>, own: WeakEntity<Player>) -> Self {
        let second = cx.new(|cx| GlassButton::title(t("Off"), cx).size(GlassButtonSize::Small).opens_menu());
        cx.subscribe_in(&second, window, |tracks, button, event: &GlassButtonEvent, window, cx| {
            if *event == GlassButtonEvent::MenuWanted
                && let Some(player) = tracks.player.upgrade()
            {
                let (menu, host) = (player.read(cx).second_menu(), player.read(cx).host.clone());
                let button = button.clone();
                host.update(cx, |host, cx| host.present_menu(menu, button, window, cx));
            }
        })
        .detach();
        let voices = switch(player.lifts_voices, t("Dialogue Boost"), cx);
        cx.subscribe(&voices, |tracks, _, _: &ValueChanged<bool>, cx| {
            tracks.choose("voices", cx);
        })
        .detach();
        if let Some(player) = own.upgrade() {
            cx.observe(&player, |_, _, cx| cx.notify()).detach();
        }
        Self {
            player: own,
            focus: cx.focus_handle(),
            written: ScrollHandle::new(),
            spoken: ScrollHandle::new(),
            second,
            voices,
        }
    }

    pub fn popover(view: Entity<Self>, player: &Player, window: &Window) -> Popover {
        let room = f32::from(window.viewport_size().height) - (2.0 * EDGE + HIGH + GAP) as f32 - 60.0;
        let elsewhere = offered(&player.offered, &player.settings.subtitle_language).len();
        let elsewhere = if elsewhere > 0 { HEADING - 6.0 + ROW * elsewhere as f32 } else { 0.0 };
        let feet = f32::from(u8::from(player.shows_subtitles())) + f32::from(u8::from(player.can_have_second()));
        let written = high(of(player, TrackKind::Subtitles)) + 2.0 * ROW + elsewhere + FOOT * feet;
        let spoken = high(of(player, TrackKind::Sound)).max(ROW) + FOOT;
        let height = (HEADING + written.max(spoken) + 2.0 * PAD).min(room).min(520.0);
        let extent = gpui::size(px(WRITTEN + SPOKEN), px(height));
        // From the button to the edge of the bar, and as far again as the hints are.
        let gap = (HIGH - CELL) / 2.0 + GAP;
        Popover::new(view, t("Subtitles & Audio"), extent)
            .beside(PopoverSide::Top, PopoverAlign::Center)
            .without_arrow()
            .apart(px(gap as f32))
    }

    fn choose(&self, id: impl Into<SharedString>, cx: &mut Context<Self>) {
        let id = id.into();
        // The player may be the one that asks.
        let player = self.player.clone();
        cx.defer(move |cx| {
            player.update(cx, |player, cx| player.chosen(&id, cx)).ok();
        });
    }

    fn row(
        &self,
        id: impl Into<SharedString>,
        name: impl Into<SharedString>,
        about: Option<SharedString>,
        is: Is,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Stateful<gpui::Div> {
        let (id, name) = (id.into(), name.into());
        let (focus, place) = spot(&id, window, cx);
        let is_lit = is_lit(&focus, window, cx);
        let [label, quiet, hover, press, ground] = [
            DynamicColor::LABEL,
            DynamicColor::SECONDARY_LABEL,
            DynamicColor::TERTIARY_SYSTEM_FILL,
            DynamicColor::SYSTEM_FILL,
            DynamicColor::SYSTEM_BACKGROUND,
        ]
        .map(|own| color(own, window, cx));
        let ink = if is_lit { ground } else { label };
        let tint = cx.global::<Theme>().tint;
        let mark = div().flex_none().w(px(20.0)).flex().items_center().map(|mark| match is {
            Is::On => {
                mark.child(Symbol::CHECKMARK.icon(15.0, if is_lit { DynamicColor::SYSTEM_BACKGROUND } else { tint }))
            }
            Is::Coming => mark.child(SMALL.sized(14.0, ink)),
            Is::Off | Is::Elsewhere => mark,
        });
        let chosen = id.clone();
        div()
            .id(id)
            .role(Role::RadioButton)
            .aria_label(name.clone())
            .aria_selected(is == Is::On)
            .track_focus(&focus)
            .relative()
            .flex_none()
            .h(px(if about.is_some() { TALL } else { ROW }))
            .px(px(10.0))
            .rounded(px(12.0))
            .flex()
            .items_center()
            .gap(px(6.0))
            .text_color(ink)
            .hover(move |style| style.bg(hover))
            .active(move |style| style.bg(press))
            .map(|row| match is_lit {
                true => row.bg(label),
                false => row.focus_visible(move |style| style.border_2().border_color(label)),
            })
            .child(place)
            .child(mark)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .text_size(px(14.0))
                    .line_height(px(18.0))
                    .font_weight(FontWeight::MEDIUM)
                    .child(div().truncate().child(name))
                    .children(about.map(|about| {
                        let ink = if is_lit { ground.opacity(0.7) } else { quiet };
                        let line = div().truncate().text_size(px(12.0)).line_height(px(16.0));
                        line.font_weight(FontWeight::NORMAL).text_color(ink).child(about)
                    })),
            )
            .when(is == Is::Elsewhere, |row| {
                row.child(div().flex_none().child(symbols::TRAY.icon(13.0, DynamicColor::TERTIARY_LABEL)))
            })
            .on_click(cx.listener(move |tracks, _, _, cx| tracks.choose(chosen.clone(), cx)))
    }

    fn track(&self, track: &Track, window: &mut Window, cx: &mut Context<Self>) -> Stateful<gpui::Div> {
        let kind = if track.kind == TrackKind::Sound { "sound" } else { "subtitles" };
        let is = if track.is_on { Is::On } else { Is::Off };
        let about = track.about.clone().map(Into::into);
        self.row(format!("{kind} {}", track.id), track.name.clone(), about, is, window, cx)
    }

    /// Something to set below a list.
    fn foot(name: &'static str, control: impl IntoElement, window: &Window, cx: &Context<Self>) -> gpui::Div {
        let line = color(DynamicColor::SEPARATOR, window, cx);
        div()
            .flex_none()
            .h(px(FOOT))
            .mx(px(10.0))
            .border_t_1()
            .border_color(line)
            .flex()
            .items_center()
            .justify_between()
            .gap(px(12.0))
            .child(div().min_w_0().truncate().child(name))
            .child(control)
    }

    /// How early or late the subtitles are, with a button on each side.
    fn timing(&self, delay: f64, window: &mut Window, cx: &mut Context<Self>) -> gpui::Div {
        let mut tool = |id: &'static str, symbol: Symbol, name: &'static str, window: &mut Window| {
            let own = crate::quiet::tool(id, symbol, name, window, cx);
            own.size(px(30.0)).on_click(cx.listener(move |tracks, _, _, cx| tracks.choose(id, cx)))
        };
        let earlier = tool("earlier", symbols::MINUS, t("Earlier"), window);
        let later = tool("later", Symbol::PLUS, t("Later"), window);
        let words = morph("delay", lateness(delay)).centered();
        let now = div().id("in time").role(Role::Button).aria_label(t("Reset")).w(px(74.0)).flex().justify_center();
        let now = now.child(words).on_click(cx.listener(|tracks, _, _, cx| tracks.choose("in time", cx)));
        div().flex().items_center().child(earlier).child(now).child(later)
    }
}

impl Render for Tracks {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(player) = self.player.upgrade() else { return div().into_any_element() };
        let quiet = color(DynamicColor::SECONDARY_LABEL, window, cx);
        // Glass alone is too clear for this many words.
        let ground = color(DynamicColor::ELEVATED_SYSTEM_BACKGROUND, window, cx).opacity(0.72);
        let heading = |words: &'static str| {
            let style = SMALL_HEADLINE;
            div()
                .flex_none()
                .h(px(HEADING - 8.0))
                .px(px(10.0))
                .flex()
                .items_center()
                .text_size(px(style.size as f32))
                .line_height(px(style.line_height as f32))
                .font_weight(style.weight)
                .text_color(quiet)
                .child(words)
        };
        let state = player.read(cx);
        let (written, spoken): (Vec<_>, Vec<_>) =
            (of(state, TrackKind::Subtitles).cloned().collect(), of(state, TrackKind::Sound).cloned().collect());
        let elsewhere = offered(&state.offered, &state.settings.subtitle_language);
        let (delay, coming) = (state.delay, state.fetching);
        let (shows, has_second) = (state.shows_subtitles(), state.can_have_second());
        let (lifts, passes) = (state.lifts_voices && !state.passes_sound, state.passes_sound);
        let second = written.iter().find(|track| track.is_second).map_or(t("Off").into(), |track| track.name.clone());
        self.second.update(cx, |button, cx| button.set_title(second, cx));
        self.voices.update(cx, |voices, cx| {
            voices.set_on(lifts, true, cx);
            voices.set_enabled(!passes, cx);
        });
        let off = if written.iter().any(|track| track.is_on) { Is::Off } else { Is::On };
        let mut rows = vec![self.row("subtitles off", t("Off"), None, off, window, cx).into_any_element()];
        rows.extend(written.iter().map(|track| self.track(track, window, cx).into_any_element()));
        if !elsewhere.is_empty() {
            rows.push(heading(t("From add-ons")).mt(px(2.0)).into_any_element());
        }
        for (name, index) in elsewhere {
            let is = if coming == Some(index) { Is::Coming } else { Is::Elsewhere };
            rows.push(self.row(format!("add {index}"), name, None, is, window, cx).into_any_element());
        }
        rows.push(self.row("open", t("Open File…"), None, Is::Off, window, cx).into_any_element());
        let mut sounds: Vec<_> = spoken.iter().map(|track| self.track(track, window, cx).into_any_element()).collect();
        if sounds.is_empty() {
            sounds.push(div().h(px(ROW)).px(px(36.0)).text_color(quiet).child(t("No other audio")).into_any_element());
        }
        let timing = shows.then(|| self.timing(delay, window, cx));
        let list = |id: &'static str, scroll: &ScrollHandle, rows: Vec<gpui::AnyElement>| {
            let list = div().id(id).flex_1().min_h_0().overflow_y_scroll().track_scroll(scroll);
            list.flex().flex_col().children(rows)
        };
        let column = |width: f32| div().w(px(width)).h_full().flex().flex_col().p(px(PAD));
        let line = color(DynamicColor::SEPARATOR, window, cx);
        let voices = match passes {
            true => div()
                .text_size(px(12.0))
                .text_color(quiet)
                .child(t("Your receiver decodes the sound"))
                .into_any_element(),
            false => self.voices.clone().into_any_element(),
        };
        div()
            .id("tracks")
            .track_focus(&self.focus)
            .on_key_down(walk(&self.focus, [&self.written, &self.spoken]))
            .size_full()
            .overflow_hidden()
            .bg(ground)
            .flex()
            .text_size(px(14.0))
            .line_height(px(18.0))
            .font_weight(FontWeight::MEDIUM)
            .text_color(color(DynamicColor::LABEL, window, cx))
            .child(
                column(WRITTEN)
                    .child(heading(t("Subtitles")))
                    .child(list("written", &self.written, rows))
                    .children(has_second.then(|| Self::foot(t("Second Subtitles"), self.second.clone(), window, cx)))
                    .children(timing.map(|timing| Self::foot(t("Timing"), timing, window, cx))),
            )
            .child(div().flex_none().w(px(1.0)).my(px(14.0)).bg(line))
            .child(
                column(SPOKEN - 1.0)
                    .child(heading(t("Audio")))
                    .child(list("spoken", &self.spoken, sounds))
                    .child(Self::foot(t("Dialogue Boost"), voices, window, cx)),
            )
            .into_any_element()
    }
}

impl gpui::Focusable for Tracks {
    fn focus_handle(&self, _: &gpui::App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Player {
    /// Whether there are words on the picture.
    pub(super) fn shows_subtitles(&self) -> bool {
        of(self, TrackKind::Subtitles).any(|track| track.is_on)
    }

    /// Whether there are others that could be above it as well.
    fn can_have_second(&self) -> bool {
        self.shows_subtitles() && of(self, TrackKind::Subtitles).count() > 1
    }

    fn second_menu(&self) -> Menu {
        let others = of(self, TrackKind::Subtitles).filter(|track| !track.is_on);
        let off = MenuItem::new("second off", t("Off")).checked(!others.clone().any(|track| track.is_second));
        let items = others.map(|track| {
            let item = MenuItem::new(format!("second {}", track.id), track.name.clone()).checked(track.is_second);
            match &track.about {
                Some(about) => item.subtitle(about.clone()),
                None => item,
            }
        });
        Menu::new().section(MenuSection::new(std::iter::once(off).chain(items)).title(t("Second Subtitles")))
    }

    /// Opens the panel above its button, which may just have gone out of sight.
    pub(super) fn show_tracks(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.stage != super::Stage::Playing {
            return;
        }
        self.wake(cx);
        let own = cx.entity().downgrade();
        cx.on_next_frame(window, move |player, window, cx| {
            let view = cx.new(|cx| Tracks::new(player, window, cx, own.clone()));
            let popover = Tracks::popover(view.clone(), player, window);
            player.tracks_view = Some(view.downgrade());
            let button = player.button(Part::Tracks).clone();
            player.host.update(cx, |host, cx| host.present_popover(popover, button, window, cx));
        });
    }

    /// Makes the panel as high as what is on it now.
    pub(super) fn fit_tracks(&self, window: &Window, cx: &mut Context<Self>) {
        let Some(view) = self.tracks_view.as_ref().and_then(WeakEntity::upgrade) else { return };
        let popover = Tracks::popover(view, self, window);
        self.host.update(cx, |host, cx| host.update_popover(popover, cx));
    }

    /// What `earlier` and `later` do.
    pub(super) fn shift_subtitles(&mut self, by: &str) {
        self.delay = match by {
            "earlier" => self.delay - STEP,
            "later" => self.delay + STEP,
            _ => 0.0,
        };
        if let Some(mpv) = &self.mpv {
            mpv.set("sub-delay", self.delay);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_language_is_offered_once_and_the_own_one_first() {
        let all = ["eng", "ger", "eng", "fre", "nl"].map(|code| (code.to_owned(), format!("{code}.srt")));
        let found = offered(&all, "nl");
        let names: Vec<_> = found.iter().map(|(name, index)| (name.as_str(), *index)).collect();
        assert_eq!(names, [("Dutch", 4), ("English", 0), ("French", 3), ("German", 1)]);
    }

    #[test]
    fn lateness_is_read_at_a_glance() {
        assert_eq!([0.0, 0.25, -1.5].map(lateness), ["In time", "+0.25 s", "−1.5 s"]);
    }
}
