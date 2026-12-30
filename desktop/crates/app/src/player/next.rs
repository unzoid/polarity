//! What comes after an episode, on a card over its credits. A ring around it tells when it begins by itself.

use super::{Beside, Player, Way};
use crate::design::{Stills, looks, plate_at, push, rounded};
use crate::symbols;
use gpui::{Context, FontWeight, PathBuilder, Role, SharedString, Window, canvas, div, point, prelude::*, px};
use polarity_backend::pictures::Fit;
use polarity_backend::title::Title;
use polarity_backend::words::t;
use uiui::color::Color;
use uiui::colors::DynamicColor;
use uiui::geometry::rect;
use uiui::layer::{Contents, Layer};

pub const WIDE: f32 = 348.0;
pub const HIGH: f32 = 96.0;
const INSET: f32 = 10.0;
pub const RADIUS: f32 = 26.0;
/// The picture has the shape of a film.
const PICTURE: [f32; 2] = [135.0, 76.0];
const RING: f32 = 18.0;

/// What the card says.
#[derive(Clone, Debug, PartialEq)]
pub struct Next {
    name: SharedString,
    place: Option<SharedString>,
    art: Vec<String>,
    /// Its picture is out of focus, as it could tell too much.
    is_dim: bool,
}

impl Next {
    pub fn of(player: &Player) -> Option<Self> {
        Some(match player.beside(Way::Next)? {
            Beside::Episode(video) => {
                let place = SharedString::from(format!("S{} E{}", video.season, video.episode));
                let title = &player.watch.title;
                let still = video.thumbnail.iter().filter(|_| looks().stills != Stills::Hidden);
                let is_dim = looks().stills == Stills::Dim;
                let (name, place) = match video.title.trim() {
                    "" => (place, None),
                    name => (name.to_owned().into(), Some(place)),
                };
                Self { name, place, art: still.chain(title.wide.first()).cloned().collect(), is_dim }
            }
            Beside::File(file) => {
                Self { name: Title::of_file(&file).name.into(), place: None, art: Vec::new(), is_dim: false }
            }
        })
    }
}

/// A circle that is closed as far as `part`, beginning at its top.
fn ring(at: gpui::Point<gpui::Pixels>, radius: f32, part: f32, thick: f32, color: gpui::Hsla, window: &mut Window) {
    let on = |part: f32| {
        let turn = part * std::f32::consts::TAU;
        at + point(px(radius * turn.sin()), px(-radius * turn.cos()))
    };
    let mut line = PathBuilder::stroke(px(thick));
    line.move_to(on(0.0));
    // Short straight pieces are round at this size.
    let pieces = (part * 72.0).ceil().max(1.0) as usize;
    for piece in 1..=pieces {
        line.line_to(on(part * piece as f32 / pieces as f32));
    }
    if let Ok(line) = line.build() {
        window.paint_path(line, color);
    }
}

impl Player {
    /// The card, as far as the credits are over. `begins` if the episode starts by itself then.
    pub(super) fn next_card(
        &mut self,
        next: &Next,
        over: f64,
        begins: bool,
        seen: f64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let scale = window.scale_factor();
        let [wide, high] = PICTURE.map(|side| (side * scale).round() as u32);
        let art = self.store.update(cx, |store, cx| {
            let fit = if next.is_dim { Fit::Blurred } else { Fit::Cover { width: wide, height: high } };
            store.first_picture(&next.art, fit, cx).data().cloned()
        });
        self.next_glass.set_opacity(seen);
        let (pushed, held) = push("next", window, cx);
        // The disc goes in below the mouse, and its ring with it.
        let small = 1.0 - 0.12 * pushed as f32;
        let picture = canvas(
            |_, _, _| {},
            move |bounds, (), window, cx| {
                let frame = rect(0.0, 0.0, PICTURE[0].into(), PICTURE[1].into());
                let [clip, inside] = rounded(frame, f64::from(RADIUS - INSET));
                clip.set_background(Color::WHITE.with_alpha(0.1));
                if let Some(art) = &art {
                    let own = Layer::new();
                    own.set_frame(frame);
                    own.set_contents(Contents::Image { data: art.clone(), tint: None });
                    inside.add_sublayer(&own);
                }
                clip.set_opacity(seen);
                uiui::paint(&clip, bounds.origin, window.content_mask().bounds, window);
                let middle = bounds.center();
                let light = |alpha: f64| gpui::white().opacity((alpha * seen) as f32);
                let round = RING * small;
                let plate = gpui::Bounds::centered_at(middle, gpui::size(px(2.0 * round), px(2.0 * round)));
                let dark = (0.55 + 0.15 * pushed) * seen;
                window.paint_quad(gpui::fill(plate, gpui::black().opacity(dark as f32)).corner_radii(px(round)));
                if begins {
                    ring(middle, round - 2.5, 1.0, 2.5, light(0.25), window);
                    ring(middle, round - 2.5, over.clamp(0.0, 1.0) as f32, 2.5, light(1.0), window);
                }
                let size = f64::from(13.0 * small);
                let icon = symbols::PLAY.mark(size, Color::WHITE.with_alpha(seen as f32), window.scale_factor().into());
                icon.set_position(uiui::geometry::point(0.5, 0.0));
                uiui::paint(&icon, middle, window.content_mask().bounds, window);
                let _ = cx;
            },
        )
        .size_full();
        let words = |size: f32, line: f32| div().text_size(px(size)).line_height(px(line));
        let hover = plate_at(DynamicColor::TERTIARY_SYSTEM_FILL, f64::from(RADIUS));
        held.by(div().id("next"))
            .group("next")
            .role(Role::Button)
            .aria_label(t("Next Episode"))
            .relative()
            .w(px(WIDE))
            .h(px(HIGH))
            .child(self.next_glass.element())
            .child(
                div()
                    .id("light")
                    .absolute()
                    .inset_0()
                    .opacity(0.0)
                    .group_hover("next", |style| style.opacity(1.0))
                    .child(
                        canvas(|_, _, _| {}, move |bounds, (), window, cx| hover(bounds, seen as f32, window, cx))
                            .size_full(),
                    ),
            )
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .p(px(INSET))
                    .flex()
                    .items_center()
                    .gap(px(14.0))
                    .opacity(seen as f32)
                    .text_color(gpui::white())
                    .child(div().flex_none().w(px(PICTURE[0])).h(px(PICTURE[1])).child(picture))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .pr(px(6.0))
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .child(words(12.0, 16.0).text_color(gpui::white().opacity(0.66)).child(t("Next Episode")))
                            .child(
                                words(15.0, 19.0)
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .line_clamp(2)
                                    .child(next.name.clone()),
                            )
                            .children(
                                next.place.clone().map(|place| {
                                    words(12.0, 16.0).text_color(gpui::white().opacity(0.66)).child(place)
                                }),
                            ),
                    ),
            )
            .on_click(cx.listener(|player, _, window, cx| player.go(Way::Next, window, cx)))
    }
}
