//! What is seen where there is nothing yet: a drawing in thin lines, what is not there, and a few words about it.

use crate::design::{appearance, color, raster};
use gpui::{App, ElementId, Entity, FontWeight, SharedString, Window, canvas, div, prelude::*, px};
use polarity_backend::words::t;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Instant;
use uiui::GlassButton;
use uiui::animation::Spring;
use uiui::colors::DynamicColor;
use uiui::geometry::{Affine, rect};
use uiui::layer::{Contents, ImageData, Layer};
use uiui::text::TextStyle;

/// One thing in lines, and copies of a part of it that go away from it and get weaker. They come out of it when it is
/// seen first. All of it is in a square of 96, with 16 more around it for the copies.
#[derive(Debug, PartialEq, Eq, Hash)]
pub struct Drawn {
    lines: &'static str,
    /// Lines that are drawn dashed.
    dashed: &'static str,
    copied: &'static str,
    /// Nothing of the copies is seen in here.
    hides: &'static str,
    /// From one copy to the next: the way, the turn in degrees and the growth in hundredths, both around `about`.
    step: [i32; 2],
    turn: i32,
    grows: i32,
    about: [i32; 2],
    /// Every other copy goes the other way.
    both_ways: bool,
}

const PLAIN: Drawn = Drawn {
    lines: "",
    dashed: "",
    copied: "",
    hides: "",
    step: [0, 0],
    turn: 0,
    grows: 0,
    about: [48, 48],
    both_ways: false,
};

const CARD: &str = "M37 22h22a7 7 0 0 1 7 7v36a7 7 0 0 1-7 7H37a7 7 0 0 1-7-7V29a7 7 0 0 1 7-7z";
const RING: &str = "M48 23a25 25 0 1 1 0 50 25 25 0 0 1 0-50z";
const WIDE: &str = "M23 34h50a8 8 0 0 1 8 8v28a8 8 0 0 1-8 8H23a8 8 0 0 1-8-8V42a8 8 0 0 1 8-8z";
const LENS: &str = "M41 25a19 19 0 1 1 0 38 19 19 0 0 1 0-38z";
const HEAD: &str =
    "M48 24a12.500 12.500 0 1 1 0 25 12.500 12.500 0 0 1 0-25zM25 76c1-12.500 10-19 23-19s22 6.500 23 19z";
const PAGE: &str = "M30 30h36a8 8 0 0 1 8 8v32a8 8 0 0 1-8 8H30a8 8 0 0 1-8-8V38a8 8 0 0 1 8-8z";
const PIECE: &str = "M29 38h10.500a8 8 0 1 1 13 0H63a5 5 0 0 1 5 5v10.500a8 8 0 1 1 0 13V77a5 5 0 0 1-5 5H29a5 5 0 0 1-5-5V66.500\
                     a8 8 0 1 0 0-13V43a5 5 0 0 1 5-5z";
const BUBBLE: &str =
    "M30 28h36a11 11 0 0 1 11 11v16a11 11 0 0 1-11 11H46L33 76V66h-3a11 11 0 0 1-11-11V39a11 11 0 0 1 11-11z";
const STAR: &str = "M48 21.500l8 16.900 18.500 2.500-13.500 12.900 3.300 18.400L48 63.300l-16.300 8.900L35 53.800 21.500 40.900l18.500-2.500z";
const BODY: &str = "M32 46h32a7 7 0 0 1 7 7v18a7 7 0 0 1-7 7H32a7 7 0 0 1-7-7V53a7 7 0 0 1 7-7z";

/// Posters like a hand of cards, with room for one more.
pub const LIST: Drawn = Drawn {
    lines: "M37 22h22a7 7 0 0 1 7 7v36a7 7 0 0 1-7 7H37a7 7 0 0 1-7-7V29a7 7 0 0 1 7-7zM48 40v14M41 47h14",
    copied: CARD,
    hides: CARD,
    turn: 13,
    about: [48, 96],
    both_ways: true,
    ..PLAIN
};
pub const GOING: Drawn = Drawn {
    lines: "M48 23a25 25 0 1 1-25 25M42.500 38.800v18.400a1.500 1.500 0 0 0 2.300 1.300l14.200-9.200a1.500 1.500 0 0 0 0-2.600L44.800 37.500a1.500 1.500 0 0 0-2.300 1.300z",
    copied: "M23 48a25 25 0 0 1 25-25",
    grows: 24,
    ..PLAIN
};
pub const CALENDAR: Drawn = Drawn {
    lines: "M30 30h36a8 8 0 0 1 8 8v32a8 8 0 0 1-8 8H30a8 8 0 0 1-8-8V38a8 8 0 0 1 8-8zM22 44h52M35 24v11M61 24v11M36 56h.1M48 56h.1M60 56h.1M36 67h.1M48 67h.1",
    copied: PAGE,
    hides: PAGE,
    step: [8, -7],
    ..PLAIN
};
pub const HISTORY: Drawn = Drawn {
    lines: "M48 23a25 25 0 1 1 0 50 25 25 0 0 1 0-50zM48 33v15.500l10 6",
    copied: RING,
    hides: RING,
    step: [-10, 0],
    ..PLAIN
};
pub const PLAYLISTS: Drawn = Drawn {
    lines: "M23 34h50a8 8 0 0 1 8 8v28a8 8 0 0 1-8 8H23a8 8 0 0 1-8-8V42a8 8 0 0 1 8-8zM27 49.500v13a1 1 0 0 0 1.600.8l9-6.500a1 1 0 0 0 0-1.600l-9-6.500a1 1 0 0 0-1.600.8zM50 50h19M50 62h12",
    copied: "M23 34h50",
    step: [0, -9],
    grows: -16,
    about: [48, 34],
    ..PLAIN
};
/// Something falls into place.
pub const DOWNLOADS: Drawn = Drawn {
    lines: "M35 50l13 13 13-13M20 62v8a10 10 0 0 0 10 10h36a10 10 0 0 0 10-10v-8",
    copied: "M35 50l13 13 13-13",
    step: [0, -14],
    ..PLAIN
};
/// A place that waits for a title.
pub const PLACE: Drawn = Drawn {
    lines: "M48 48v16M40 56h16",
    dashed: WIDE,
    copied: "M23 34h50",
    step: [0, -9],
    grows: -16,
    about: [48, 34],
    ..PLAIN
};
pub const FILTER: Drawn = Drawn {
    lines: "M25 45h46L54 63v14l-12 6V63z",
    copied: "M36 34a1.200 1.200 0 1 0 0 .1zM60 31a1.200 1.200 0 1 0 0 .1zM49 25a1.200 1.200 0 1 0 0 .1z",
    step: [0, -11],
    ..PLAIN
};
pub const SEARCH: Drawn = Drawn {
    lines: "M41 25a19 19 0 1 1 0 38 19 19 0 0 1 0-38zM55 58l18 18",
    copied: LENS,
    hides: LENS,
    step: [10, -4],
    ..PLAIN
};
/// A signal that gets weaker.
pub const SIGNAL: Drawn = Drawn {
    lines: "M48 75h.1M37.500 63.500a14.800 14.800 0 0 1 21 0",
    copied: "M37.500 63.500a14.800 14.800 0 0 1 21 0",
    grows: 88,
    about: [48, 74],
    ..PLAIN
};
pub const PUZZLE: Drawn = Drawn { lines: PIECE, copied: PIECE, hides: PIECE, step: [9, -8], ..PLAIN };
pub const SOURCES: Drawn =
    Drawn { lines: "M48 24l28 14-28 14-28-14z", copied: "M20 38l28 14 28-14", step: [0, 12], ..PLAIN };
pub const SCREEN: Drawn = Drawn {
    lines: "M23 34h50a8 8 0 0 1 8 8v28a8 8 0 0 1-8 8H23a8 8 0 0 1-8-8V42a8 8 0 0 1 8-8zM42 48.500v15a1 1 0 0 0 1.600.8l11-7.500a1 1 0 0 0 0-1.600l-11-7.500a1 1 0 0 0-1.600.8z",
    copied: WIDE,
    hides: WIDE,
    step: [7, -8],
    ..PLAIN
};
pub const RATING: Drawn = Drawn { lines: STAR, copied: STAR, hides: STAR, grows: 24, about: [48, 49], ..PLAIN };
pub const FRIENDS: Drawn = Drawn {
    lines: HEAD,
    copied: HEAD,
    hides: HEAD,
    step: [13, 0],
    grows: -10,
    about: [48, 76],
    both_ways: true,
    ..PLAIN
};
pub const WORDS: Drawn = Drawn {
    lines: "M30 30h36a8 8 0 0 1 8 8v32a8 8 0 0 1-8 8H30a8 8 0 0 1-8-8V38a8 8 0 0 1 8-8zM34 45h28M34 54.500h28M34 64h16",
    copied: PAGE,
    hides: PAGE,
    step: [6, -8],
    ..PLAIN
};
pub const CHAT: Drawn = Drawn {
    lines: "M30 28h36a11 11 0 0 1 11 11v16a11 11 0 0 1-11 11H46L33 76V66h-3a11 11 0 0 1-11-11V39a11 11 0 0 1 11-11zM37 47.500h.1M48 47.500h.1M59 47.500h.1",
    copied: BUBBLE,
    hides: BUBBLE,
    step: [8, -8],
    ..PLAIN
};
pub const LIMIT: Drawn = Drawn {
    lines: "M32 46h32a7 7 0 0 1 7 7v18a7 7 0 0 1-7 7H32a7 7 0 0 1-7-7V53a7 7 0 0 1 7-7zM48 58v8M35.500 46V36.500a12.500 12.500 0 0 1 25 0V46",
    copied: "M35.500 46V36.500a12.500 12.500 0 0 1 25 0V46",
    hides: BODY,
    step: [0, -5],
    grows: 26,
    about: [48, 46],
    ..PLAIN
};

/// How many units the drawing has around the square, and how large it is with them.
const AROUND: f64 = 16.0;
const WHOLE: f64 = 128.0;
/// How wide its lines are.
const LINE: f64 = 2.6;
/// How strong each copy is.
const COPIES: [f64; 3] = [0.5, 0.24, 0.09];

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Piece {
    Whole,
    /// The one with this number, whose lines are as thin as all others once it is as large as it gets.
    Copy(usize),
    /// White where copies are seen.
    Outside,
}

impl Drawn {
    fn svg(&self, piece: Piece) -> String {
        let wide = match piece {
            Piece::Copy(copy) => LINE / self.grown(self.side(copy).0),
            _ => LINE,
        };
        let of = |lines: &str, more: &str| {
            format!(
                r##"<path d="{lines}" fill="none" stroke="#fff" stroke-width="{wide:.3}" stroke-linecap="round" stroke-linejoin="round"{more}/>"##
            )
        };
        let inside = match piece {
            Piece::Whole if self.dashed.is_empty() => of(self.lines, ""),
            Piece::Whole => of(self.lines, "") + &of(self.dashed, r#" stroke-dasharray="5.2 6.4""#),
            Piece::Copy(_) => of(self.copied, ""),
            Piece::Outside => format!(
                r##"<path fill="#fff" fill-rule="evenodd" d="M-16-16h128v128h-128z{hides}"/>"##,
                hides = self.hides
            ),
        };
        format!(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="-16 -16 128 128">{inside}</svg>"#)
    }

    /// How many steps a copy is away, and on which side.
    fn side(&self, copy: usize) -> (f64, f64) {
        match self.both_ways {
            true => ((copy / 2 + 1) as f64, if copy.is_multiple_of(2) { 1.0 } else { -1.0 }),
            false => ((copy + 1) as f64, 1.0),
        }
    }

    fn grown(&self, far: f64) -> f64 {
        (1.0 + f64::from(self.grows) / 100.0 * far).max(0.05)
    }

    /// Where a copy is once they are `come` of the way out.
    fn place(&self, copy: usize, come: f64) -> Affine {
        let (far, side) = self.side(copy);
        let far = far * come;
        let [x, y] = self.about.map(|at| f64::from(at) - 48.0);
        let grown = self.grown(far);
        Affine::translation(x + f64::from(self.step[0]) * far * side, y + f64::from(self.step[1]) * far)
            .after(Affine::rotation((f64::from(self.turn) * far * side).to_radians()))
            .after(Affine::scale(grown, grown))
            .after(Affine::translation(-x, -y))
    }

    fn strength(&self, copy: usize) -> f64 {
        match self.both_ways {
            true => [0.5, 0.5, 0.18, 0.18][copy],
            false => COPIES[copy],
        }
    }

    fn copies(&self) -> usize {
        if self.both_ways { 4 } else { COPIES.len() }
    }
}

thread_local! {
    /// What was drawn before, in its size in pixels.
    static PICTURES: RefCell<HashMap<(&'static Drawn, Piece, u32), Option<Rc<ImageData>>>> = RefCell::default();
}

/// How the copies come out.
fn comes() -> Spring {
    Spring::from_response(0.7, 0.72)
}

fn layer(drawn: &'static Drawn, side: f64, ink: uiui::color::Color, come: f64, window: &Window, cx: &App) -> Layer {
    let whole = rect(0.0, 0.0, side, side);
    let pixels = (side * f64::from(window.scale_factor())).round().max(1.0) as u32;
    let picture = |piece: Piece| {
        let known = PICTURES.with_borrow(|all| all.get(&(drawn, piece, pixels)).cloned());
        known.unwrap_or_else(|| {
            let made = raster(drawn.svg(piece).as_bytes(), pixels, pixels, &cx.svg_renderer());
            PICTURES.with_borrow_mut(|all| all.insert((drawn, piece, pixels), made.clone()));
            made
        })
    };
    let of = |piece: Piece, tint| {
        let layer = Layer::new();
        layer.set_frame(whole);
        if let Some(data) = picture(piece) {
            layer.set_contents(Contents::Image { data, tint });
        }
        layer
    };
    let root = Layer::new();
    root.set_frame(whole);
    let behind = Layer::new();
    behind.set_frame(whole);
    let unit = side / WHOLE;
    for copy in 0..drawn.copies() {
        let own = of(Piece::Copy(copy), Some(ink));
        // The units of the drawing become points.
        let place =
            Affine::scale(unit, unit).after(drawn.place(copy, come)).after(Affine::scale(1.0 / unit, 1.0 / unit));
        own.set_transform(place);
        own.set_opacity(drawn.strength(copy) * come.clamp(0.0, 1.0));
        behind.add_sublayer(&own);
    }
    if !drawn.hides.is_empty() {
        behind.set_mask(Some(of(Piece::Outside, None)));
    }
    root.add_sublayer(&behind);
    root.add_sublayer(&of(Piece::Whole, Some(ink)));
    root
}

/// The drawing, `side` points wide without what is around it.
fn picture(drawn: &'static Drawn, side: f32, window: &mut Window, cx: &mut App) -> gpui::Div {
    let now = cx.background_executor().now();
    let since = window.use_keyed_state(ElementId::from("drawn since"), cx, |_, _| now);
    let time = now.saturating_duration_since(*since.read(cx) as Instant).as_secs_f64();
    let is_done = cx.reduce_motion() || time > 1.6;
    if !is_done {
        window.request_animation_frame();
    }
    let come = if is_done { 1.0 } else { comes().value(1.0, 0.0, (time - 0.08).max(0.0)) };
    let whole = side * (WHOLE / (WHOLE - 2.0 * AROUND)) as f32;
    let around = px((whole - side) / 2.0);
    let paint = canvas(
        |_, _, _| {},
        move |bounds, (), window, cx| {
            let ink = DynamicColor::LABEL.resolve(appearance(window, cx));
            let layer = layer(drawn, whole.into(), ink.with_alpha(0.46), come, window, cx);
            uiui::paint(&layer, bounds.origin, window.content_mask().bounds, window);
        },
    );
    div().relative().flex_none().size(px(side)).child(paint.absolute().inset(-around))
}

/// What there is to say where nothing is.
#[derive(Clone)]
pub struct Empty {
    drawn: &'static Drawn,
    title: SharedString,
    line: Option<SharedString>,
    button: Option<Entity<GlassButton>>,
    side: f32,
}

impl Empty {
    pub fn new(drawn: &'static Drawn, title: impl Into<SharedString>) -> Self {
        Self { drawn, title: title.into(), line: None, button: None, side: 112.0 }
    }

    /// Something could not be loaded.
    pub fn failed(why: SharedString) -> Self {
        Self::new(&SIGNAL, t("That did not load")).line(why)
    }

    pub fn line(mut self, line: impl Into<SharedString>) -> Self {
        self.line = Some(line.into());
        self
    }

    pub fn button(mut self, button: Option<Entity<GlassButton>>) -> Self {
        self.button = button;
        self
    }

    /// For a narrow place.
    pub fn small(mut self) -> Self {
        self.side = 64.0;
        self
    }

    /// What tells it from another one.
    pub fn key(&self) -> SharedString {
        self.line.clone().unwrap_or_else(|| self.title.clone())
    }

    /// As high as it needs to be.
    pub fn view(self, window: &mut Window, cx: &mut App) -> gpui::Div {
        let [ink, light] = [DynamicColor::LABEL, DynamicColor::SECONDARY_LABEL].map(|ink| color(ink, window, cx));
        let is_small = self.side < 80.0;
        let [title, line] = match is_small {
            true => [TextStyle::SUBHEADLINE, TextStyle::FOOTNOTE],
            false => [TextStyle::BODY, TextStyle::SUBHEADLINE],
        };
        let words = |style: TextStyle, ink| {
            div()
                .text_size(px(style.size as f32))
                .line_height(px(style.line_height as f32))
                .text_color(ink)
                .text_center()
        };
        let key = ElementId::from(self.key());
        let drawing = window.with_id(key, |window| picture(self.drawn, self.side, window, cx));
        div()
            .w_full()
            .flex()
            .flex_col()
            .items_center()
            .child(drawing)
            .child(
                words(title, ink)
                    .mt(px(if is_small { 10.0 } else { 16.0 }))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(self.title),
            )
            .children(self.line.map(|text| words(line, light).mt(px(4.0)).max_w(px(440.0)).child(text)))
            .children(self.button.map(|button| div().mt(px(20.0)).child(button)))
    }

    /// In the middle of a place so high.
    pub fn within(self, height: f32, window: &mut Window, cx: &mut App) -> gpui::Div {
        div().w_full().h(px(height)).flex().items_center().justify_center().child(self.view(window, cx))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [(&str, &Drawn); 18] = [
        ("list", &LIST),
        ("going", &GOING),
        ("calendar", &CALENDAR),
        ("history", &HISTORY),
        ("playlists", &PLAYLISTS),
        ("downloads", &DOWNLOADS),
        ("place", &PLACE),
        ("filter", &FILTER),
        ("search", &SEARCH),
        ("signal", &SIGNAL),
        ("puzzle", &PUZZLE),
        ("sources", &SOURCES),
        ("screen", &SCREEN),
        ("rating", &RATING),
        ("friends", &FRIENDS),
        ("words", &WORDS),
        ("chat", &CHAT),
        ("limit", &LIMIT),
    ];

    #[gpui::test]
    fn every_drawing_can_be_drawn(cx: &mut gpui::TestAppContext) {
        let renderer = cx.update(|cx| cx.svg_renderer());
        for (name, drawn) in ALL {
            for piece in [Piece::Whole, Piece::Copy(0), Piece::Outside] {
                let picture =
                    raster(drawn.svg(piece).as_bytes(), 128, 128, &renderer).unwrap_or_else(|| panic!("{name}"));
                assert!(
                    picture.pixels.as_chunks::<4>().0.iter().any(|pixel| pixel[3] > 200),
                    "nothing is seen of {name}"
                );
                let edge = (0..128).flat_map(|at| [at, 127 * 128 + at, at * 128, at * 128 + 127]);
                let is_cut = piece != Piece::Outside && edge.into_iter().any(|at| picture.pixels[at * 4 + 3] > 0);
                assert!(!is_cut, "{name} goes over the edge");
            }
        }
    }

    /// Writes a sheet with all of them to the file in `DRAWN`, as it is seen in the end.
    #[gpui::test]
    fn a_sheet_of_all(cx: &mut gpui::TestAppContext) {
        let Some(file) = std::env::var_os("DRAWN") else { return };
        let mut all = String::new();
        for (index, (name, drawn)) in ALL.iter().enumerate() {
            let (x, y) = (index % 6 * 150 + 27, index / 6 * 170 + 27);
            let inner = |piece: Piece| {
                let svg = drawn.svg(piece);
                svg[svg.find('>').unwrap() + 1..svg.len() - 6].to_owned()
            };
            all += &format!(
                r#"<g transform="translate({x} {y})"><mask id="m{index}">{}</mask><g mask="url(#m{index})">"#,
                inner(Piece::Outside)
            );
            for copy in 0..drawn.copies() {
                let (far, side) = drawn.side(copy);
                let grown = drawn.grown(far);
                let [ax, ay] = drawn.about;
                all += &format!(
                    r#"<g opacity="{}" transform="translate({} {}) rotate({}) scale({grown}) translate({} {})">{}</g>"#,
                    drawn.strength(copy),
                    f64::from(ax) + f64::from(drawn.step[0]) * far * side,
                    f64::from(ay) + f64::from(drawn.step[1]) * far,
                    f64::from(drawn.turn) * far * side,
                    -ax,
                    -ay,
                    inner(Piece::Copy(copy))
                );
            }
            all += &format!("</g>{}</g><!-- {name} -->", inner(Piece::Whole));
        }
        let sheet = format!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 900 510"><rect width="900" height="510" fill="#111"/><g opacity=".5">{all}</g></svg>"##
        );
        let renderer = cx.update(|cx| cx.svg_renderer());
        let picture = raster(sheet.as_bytes(), 1800, 1020, &renderer).unwrap();
        std::fs::write(file, &picture.pixels).unwrap();
    }
}
