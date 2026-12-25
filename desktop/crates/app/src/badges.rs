//! What a title's picture tells at first sight, such as that a season is new. One small plate at most, and only on the
//! large picture of a page, at the top of a title, on a few cards of the first page and on the one somebody points at.

use crate::design::{paragraph, raster, text_at};
use gpui::{App, FontWeight, Window};
use polarity_backend::badges::Badge;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use uiui::color::{Color, rgba};
use uiui::geometry::{Affine, Rect, point, rect, size};
use uiui::layer::{Contents, CornerCurve, ImageData, Layer};
use uiui::text::TextStyle;

const WORDS: TextStyle = TextStyle::FOOTNOTE.weight(FontWeight::SEMIBOLD);
/// How high a plate is, and how much smaller all of it is on a card.
pub const HIGH: f64 = 30.0;
const ON_CARD: f64 = 0.84;
/// Dark enough for white words on a white picture, and without a colour of its own beside the icon.
const GROUND: Color = rgba(0.085, 0.085, 0.09, 0.88);
/// The corner of the plate goes around that of the icon.
const CORNER: f64 = 9.5;
const ICON: f64 = 20.0;
const BEFORE: f64 = 6.0;
const BETWEEN: f64 = 6.0;
const AFTER: f64 = 10.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Icon {
    Megaphone,
    Calendar,
    Ten,
    Laurel,
}

fn icon(badge: Badge) -> Icon {
    match badge {
        Badge::New(_) => Icon::Megaphone,
        Badge::Soon(_) => Icon::Calendar,
        Badge::Top(..) => Icon::Ten,
        Badge::Won(_) => Icon::Laurel,
    }
}

/// The leaves of one branch, from its foot to its tip.
fn branch() -> String {
    let leaves = [(6.9, 18.6, -62.0), (4.3, 15.6, -34.0), (3.2, 11.9, -8.0), (3.9, 8.1, 18.0), (6.2, 5.0, 42.0)];
    leaves
        .iter()
        .map(|(x, y, turn)| {
            format!(r#"<ellipse cx="{x}" cy="{y}" rx="1.55" ry="2.7" transform="rotate({turn} {x} {y})"/>"#)
        })
        .collect()
}

/// Blue, with one part of it in white.
fn svg(icon: Icon) -> String {
    let inside = match icon {
        Icon::Megaphone => r##"
            <path fill="#fff" d="M7.300 14.600h4.100l1.300 4.300a1.700 1.700 0 0 1-1.630 2.200h-1.270a1.700 1.700 0 0 1-1.630-1.200z"/>
            <path fill="url(#ink)" d="M17.100 3.300a1.300 1.300 0 0 1 1.900 1.160v12.480a1.300 1.300 0 0 1-1.900 1.160c-2.500-1.300-5-2.100-7.700-2.100H6.600a4.500 4.500 0 0 1 0-9h2.800c2.700 0 5.200-2.400 7.700-3.700z"/>
            <path fill="none" stroke="#fff" stroke-width="1.900" stroke-linecap="round" d="M21.600 8.700v4"/>"##
            .to_owned(),
        Icon::Calendar => r##"
            <path fill="url(#ink)" d="M6.800 4.400h10.400a3.800 3.800 0 0 1 3.800 3.800v9.200a3.800 3.800 0 0 1-3.800 3.800H6.800A3.800 3.800 0 0 1 3 17.400V8.200a3.800 3.800 0 0 1 3.800-3.800z"/>
            <path fill="#fff" d="M7 10h10a1.400 1.400 0 0 1 1.400 1.400v5.400a1.800 1.800 0 0 1-1.800 1.800H7.400a1.800 1.800 0 0 1-1.800-1.800v-5.400A1.400 1.400 0 0 1 7 10z"/>
            <path fill="none" stroke="#fff" stroke-width="2" stroke-linecap="round" d="M8.100 3.200v3M15.900 3.200v3"/>
            <path fill="url(#ink)" d="M10.900 11.700l3.900 2.150a.52.52 0 0 1 0 .9l-3.900 2.150a.52.52 0 0 1-.77-.45v-4.300a.52.52 0 0 1 .77-.45z"/>"##
            .to_owned(),
        Icon::Ten => r##"
            <path fill="url(#ink)" d="M6.600 2h10.800A4.600 4.600 0 0 1 22 6.600v10.800a4.600 4.600 0 0 1-4.600 4.600H6.600A4.600 4.600 0 0 1 2 17.400V6.600A4.600 4.600 0 0 1 6.600 2z"/>
            <g fill="none" stroke="#fff" stroke-linecap="round" stroke-linejoin="round">
                <path stroke-width="1.350" d="M5.700 5.900h3M7.200 5.900v3.300M12 5.800a1.450 1.750 0 0 1 0 3.500 1.450 1.750 0 0 1 0-3.500zM15.500 9.200V5.900h1.350a1.100 1.100 0 0 1 0 2.200H15.500"/>
                <path stroke-width="2.300" d="M6.600 13.400l2.200-1.200v6.600M15 12.200a2.600 3.300 0 0 1 0 6.600 2.600 3.300 0 0 1 0-6.600z"/>
            </g>"##
            .to_owned(),
        Icon::Laurel => format!(
            r##"<g fill="url(#ink)">{leaves}<g transform="translate(24 0) scale(-1 1)">{leaves}</g></g>
            <path fill="#fff" d="M12 7.200l1.380 2.900 3.180.42-2.330 2.210.59 3.160L12 14.340l-2.820 1.550.59-3.160-2.330-2.210 3.180-.42z"/>"##,
            leaves = branch(),
        ),
    };
    format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><defs><linearGradient id="ink" gradientUnits="userSpaceOnUse" x1="4" y1="2" x2="19" y2="22"><stop offset="0" stop-color="#6fd6ff"/><stop offset="0.5" stop-color="#2a97ff"/><stop offset="1" stop-color="#3a63ff"/></linearGradient></defs>{inside}</svg>"##
    )
}

thread_local! {
    /// What was drawn before, in its size in pixels.
    static ICONS: RefCell<HashMap<(Icon, u32), Option<Rc<ImageData>>>> = RefCell::default();
}

fn drawn(icon: Icon, pixels: u32, cx: &App) -> Option<Rc<ImageData>> {
    if let Some(known) = ICONS.with_borrow(|all| all.get(&(icon, pixels)).cloned()) {
        return known;
    }
    let made = raster(svg(icon).as_bytes(), pixels, pixels, &cx.svg_renderer());
    ICONS.with_borrow_mut(|all| all.insert((icon, pixels), made.clone()));
    made
}

/// The plate, `right` from where one ends to read on something as wide as `whole`, and `top` below its upper edge. `None`
/// if there is no room for it.
pub fn plate(
    badge: Badge,
    whole: f64,
    right: f64,
    top: f64,
    on_card: bool,
    window: &Window,
    cx: &App,
) -> Option<Layer> {
    let part = if on_card { ON_CARD } else { 1.0 };
    let words = paragraph(&badge.words().into(), WORDS, 1e4, 1, window);
    let extent = size((BEFORE + ICON + BETWEEN + words.width() + AFTER).ceil(), HIGH);
    let is_mirrored = gpui::is_right_to_left();
    let wide = extent.width * part;
    if wide > whole - 2.0 * right {
        return None;
    }
    let left = if is_mirrored { right } else { whole - right - wide };
    let plate = Layer::new();
    plate.set_bounds(Rect::from_size(extent));
    plate.set_anchor_point(point(0.0, 0.0));
    plate.set_position(point(left, top));
    plate.set_transform(Affine::scale(part, part));
    let ground = Layer::new();
    ground.set_frame(Rect::from_size(extent));
    ground.set_corner_radius(CORNER);
    ground.set_corner_curve(CornerCurve::Continuous);
    ground.set_background(GROUND);
    plate.add_sublayer(&ground);
    let across = |x: f64, wide: f64| if is_mirrored { extent.width - x - wide } else { x };
    let pixels = (ICON * part * f64::from(window.scale_factor())).round() as u32;
    if let Some(data) = drawn(icon(badge), pixels, cx) {
        let icon = Layer::new();
        icon.set_frame(rect(across(BEFORE, ICON), (HIGH - ICON) / 2.0, ICON, ICON));
        icon.set_contents(Contents::Image { data, tint: None });
        plate.add_sublayer(&icon);
    }
    let x = across(BEFORE + ICON + BETWEEN, words.width());
    plate.add_sublayer(&text_at(&words, x, (HIGH - WORDS.line_height) / 2.0, Color::WHITE, window));
    Some(plate)
}
