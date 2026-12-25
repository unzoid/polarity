//! Languages as small flags. The drawings are from flag-icons by Panayiotis Lipiridis, MIT.
//! A flag never stands alone for a screen reader: whoever draws one says the name of the language as well.

use crate::design::{color, raster};
use gpui::{App, BorderStyle, Bounds, Div, Window, canvas, div, prelude::*, px, quad, size, transparent_black};
use polarity_backend::languages::normalize_language;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use uiui::MenuPicture;
use uiui::colors::DynamicColor;
use uiui::geometry::{Size, rect};
use uiui::layer::{Contents, ImageData, Layer};

macro_rules! drawings {
    ($($language:literal $country:literal),* $(,)?) => {
        [$(($language, include_bytes!(concat!("../art/flags/", $country, ".svg")))),*]
    };
}

/// The country most people think of with a language.
const DRAWINGS: [(&str, &[u8]); 39] = drawings![
    "en" "gb", "it" "it", "fr" "fr", "de" "de", "es" "es", "pt" "pt", "pt-br" "br", "ru" "ru", "uk" "ua", "pl" "pl",
    "nl" "nl", "sv" "se", "no" "no", "da" "dk", "fi" "fi", "el" "gr", "tr" "tr", "cs" "cz", "sk" "sk", "hu" "hu",
    "ro" "ro", "bg" "bg", "hr" "hr", "sr" "rs", "sl" "si", "lt" "lt", "lv" "lv", "et" "ee", "ja" "jp", "ko" "kr",
    "zh" "cn", "hi" "in", "th" "th", "vi" "vn", "id" "id", "ms" "my", "ar" "sa", "he" "il", "fa" "ir",
];

const WIDTH: f32 = 16.0;
const HEIGHT: f32 = 12.0;
const RADIUS: f32 = 3.0;
/// How large they are in a menu.
const IN_MENU: [f64; 2] = [22.0, 16.5];

/// A drawing by its language, and how wide it is in pixels.
type Drawn = HashMap<(&'static str, u32), Option<Rc<ImageData>>>;

thread_local! {
    static DRAWN: RefCell<Drawn> = RefCell::default();
}

/// The language as it is known here, from a code such as `eng`, `en-US` or `por`.
fn known(code: &str) -> Option<&'static str> {
    let code = normalize_language(code).to_lowercase();
    let find = |wanted: &str| DRAWINGS.iter().map(|(language, _)| *language).find(|language| *language == wanted);
    find(&code).or_else(|| find(code.split(['-', '_']).next()?))
}

pub fn has_flag(code: &str) -> bool {
    known(code).is_some()
}

fn drawn(language: &'static str, wide: u32, high: u32, cx: &App) -> Option<Rc<ImageData>> {
    let draw = || {
        let (_, drawing) = DRAWINGS.iter().find(|(own, _)| *own == language)?;
        raster(drawing, wide, high, &cx.svg_renderer())
    };
    DRAWN.with_borrow_mut(|all| all.entry((language, wide)).or_insert_with(draw).clone())
}

/// The same for the row of a menu, a little larger.
pub fn picture(code: &str, cx: &App) -> Option<MenuPicture> {
    let [width, height] = IN_MENU;
    // As sharp as any screen shows it.
    let data = drawn(known(code)?, (2.0 * width) as u32, (2.0 * height) as u32, cx)?;
    Some(MenuPicture::sized(Size { width, height }, move |appearance| {
        let edge = Layer::new();
        edge.set_corner_radius(f64::from(RADIUS) + 0.5);
        edge.set_background(DynamicColor::LABEL.with_alpha(0.16).resolve(appearance));
        let picture = Layer::new();
        picture.set_frame(rect(0.5, 0.5, width - 1.0, height - 1.0));
        picture.set_corner_radius(f64::from(RADIUS));
        picture.set_masks_to_bounds(true);
        picture.set_contents(Contents::Image { data: data.clone(), tint: None });
        edge.add_sublayer(&picture);
        edge
    }))
}

/// Nothing for a language without a country.
pub fn flag(code: &str, window: &Window, cx: &App) -> Option<Div> {
    let language = known(code)?;
    // Some are white up to their edge.
    let edge = color(DynamicColor::LABEL, window, cx).opacity(0.16);
    let paint = canvas(
        |_, _, _| {},
        move |bounds, (), window, cx| {
            let scale = window.scale_factor();
            let [wide, high] = [WIDTH, HEIGHT].map(|side| (side * scale).round().max(1.0) as u32);
            let Some(data) = drawn(language, wide, high, cx) else { return };
            let layer = Layer::new();
            layer.set_frame(rect(0.0, 0.0, f64::from(wide as f32 / scale), f64::from(high as f32 / scale)));
            layer.set_corner_radius(f64::from(RADIUS));
            layer.set_masks_to_bounds(true);
            layer.set_contents(Contents::Image { data, tint: None });
            // Between two pixels its outline would be seen beside it.
            let corner = bounds.origin.map(|at| px((f32::from(at) * scale).round() / scale));
            uiui::paint(&layer, corner, window.content_mask().bounds, window);
            let whole = Bounds::new(corner, size(px(wide as f32 / scale), px(high as f32 / scale)));
            window.paint_quad(quad(whole, px(RADIUS), transparent_black(), px(1.0 / scale), edge, BorderStyle::Solid));
        },
    );
    Some(div().relative().flex_none().w(px(WIDTH)).h(px(HEIGHT)).child(paint.absolute().inset_0()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_and_short_codes_have_the_same_flag() {
        assert_eq!(["eng", "en-US", "ger", "nld", "jpn"].map(known), ["en", "en", "de", "nl", "ja"].map(Some));
        assert_eq!([known("pt-BR"), known("por")], [Some("pt-br"), Some("pt")]);
        assert_eq!([known("multi"), known("")], [None, None]);
    }

    #[gpui::test]
    fn every_flag_can_be_drawn(cx: &mut gpui::TestAppContext) {
        let renderer = cx.update(|cx| cx.svg_renderer());
        for (language, drawing) in DRAWINGS {
            let image = raster(drawing, 36, 27, &renderer).unwrap_or_else(|| panic!("{language} is not drawn"));
            assert!(image.byte_len() == 36 * 27 * 4, "{language}");
        }
    }
}
