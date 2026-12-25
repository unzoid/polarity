//! Who watches, as a round picture. The people are from Notionists by Zoish and the faces from Thumbs by
//! DiceBear, both CC0 1.0. They are the ones the current app draws, so a profile looks the same in both.

use crate::design::raster;
use gpui::{App, Div, Pixels, Point, SvgRenderer, Window, canvas, div, prelude::*, px};
use polarity_backend::household::{colors, known_avatar};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use uiui::color::Color;
use uiui::geometry::{Affine, point, rect};
use uiui::layer::{Contents, ImageData, Layer};

macro_rules! drawings {
    ($($id:ident),*) => {
        [$((stringify!($id), include_bytes!(concat!("../art/avatars/", stringify!($id), ".svg")))),*]
    };
}

const DRAWINGS: [(&str, &[u8]); 22] = drawings![
    aurora, ember, lagoon, dusk, moss, tide, coral, graphite, ada, milo, noor, kai, iris, otto, luz, rex, pip, bo,
    zuzu, momo, tok, fig
];

const MAX_DRAWN_ENTRIES: usize = if cfg!(target_os = "macos") { 48 } else { 96 };
const MAX_DRAWN_BYTES: usize = if cfg!(target_os = "macos") { 4 * 1024 * 1024 } else { 12 * 1024 * 1024 };

#[derive(Default)]
struct DrawnCache {
    entries: HashMap<(&'static str, u32), (Option<Rc<ImageData>>, u64)>,
    bytes: usize,
    tick: u64,
}

impl DrawnCache {
    fn byte_len(image: &Option<Rc<ImageData>>) -> usize {
        image.as_ref().map_or(0, |data| data.byte_len())
    }

    fn get(&mut self, key: (&'static str, u32)) -> Option<Option<Rc<ImageData>>> {
        let entry = self.entries.get_mut(&key)?;
        self.tick += 1;
        entry.1 = self.tick;
        Some(entry.0.clone())
    }

    fn insert(&mut self, key: (&'static str, u32), value: Option<Rc<ImageData>>) {
        let added = Self::byte_len(&value);
        self.tick += 1;
        if let Some((old, _)) = self.entries.insert(key, (value, self.tick)) {
            self.bytes = self.bytes.saturating_sub(Self::byte_len(&old));
        }
        self.bytes += added;
        while (self.entries.len() > MAX_DRAWN_ENTRIES || self.bytes > MAX_DRAWN_BYTES) && self.entries.len() > 1 {
            let Some(oldest) =
                self.entries.iter().filter(|(k, _)| **k != key).min_by_key(|(_, (_, used))| *used).map(|(k, _)| *k)
            else {
                break;
            };
            if let Some((old, _)) = self.entries.remove(&oldest) {
                self.bytes = self.bytes.saturating_sub(Self::byte_len(&old));
            }
        }
    }
}

thread_local! {
    /// What was drawn before, by its name and its size in pixels, bounded by LRU eviction.
    static DRAWN: RefCell<DrawnCache> = RefCell::default();
}

fn drawn(id: &'static str, side: u32, renderer: &SvgRenderer) -> Option<Rc<ImageData>> {
    let key = (id, side);
    if let Some(hit) = DRAWN.with_borrow_mut(|all| all.get(key)) {
        return hit;
    }
    let image = (|| {
        let (_, drawing) = DRAWINGS.iter().find(|(own, _)| *own == id)?;
        raster(drawing, side, side, renderer)
    })();
    DRAWN.with_borrow_mut(|all| all.insert(key, image.clone()));
    image
}

fn face_known(id: &'static str, side: f64, scale: f64, window: &Window, cx: &App) -> Layer {
    let [from, to] = colors(id).map(Color::hex);
    let whole = rect(0.0, 0.0, side, side);
    let layer = Layer::new();
    layer.set_frame(whole);
    layer.set_corner_radius(side / 2.0);
    layer.set_masks_to_bounds(true);
    layer.set_contents(Contents::Gradient { colors: [from, to], start: point(0.33, 0.0), end: point(0.67, 1.0) });
    let pixels = (side * f64::from(window.scale_factor())).round().max(1.0) as u32;
    if let Some(data) = drawn(id, pixels, &cx.svg_renderer()) {
        let art = Layer::new();
        art.set_frame(whole);
        art.set_contents(Contents::Image { data, tint: None });
        layer.add_sublayer(&art);
    }
    layer.set_transform(Affine::scale(scale, scale));
    layer
}

/// A picture `side` points wide, and `scale` times as large around its middle.
pub fn face(avatar: &str, side: f64, scale: f64, window: &Window, cx: &App) -> Layer {
    face_known(known_avatar(avatar), side, scale, window, cx)
}

/// How large the picture is that is made smaller while a face is on its way.
const MOVED: f64 = 128.0;

/// Draws a face that moves, which may be between two pixels.
pub fn paint(avatar: &str, middle: Point<Pixels>, side: Pixels, window: &mut Window, cx: &App) {
    let layer = face(avatar, MOVED, 1.0, window, cx);
    let half = px(MOVED as f32 / 2.0);
    let corner = middle - gpui::point(half, half);
    let scale = window.scale_factor();
    // Only whole pixels are taken for a corner, and the rest is a part of the layer.
    let whole = corner.map(|at| px((f32::from(at) * scale).round() / scale));
    let left = [corner.x - whole.x, corner.y - whole.y].map(|at| f64::from(f32::from(at)));
    let part = f64::from(f32::from(side)) / MOVED;
    layer.set_transform(Affine::translation(left[0], left[1]).after(Affine::scale(part, part)));
    uiui::paint(&layer, whole, window.content_mask().bounds, window);
}

pub fn avatar(avatar: &str, side: f32) -> Div {
    let id = known_avatar(avatar);
    let paint = canvas(
        |_, _, _| {},
        move |bounds, (), window, cx| {
            let layer = face_known(id, side.into(), 1.0, window, cx);
            uiui::paint(&layer, bounds.origin, window.content_mask().bounds, window);
        },
    );
    div().relative().flex_none().size(px(side)).child(paint.absolute().inset_0())
}

#[cfg(test)]
mod tests {
    use super::*;
    use polarity_backend::household::avatars;

    #[gpui::test]
    fn every_avatar_has_a_picture(cx: &mut gpui::TestAppContext) {
        let renderer = cx.update(|cx| cx.svg_renderer());
        for (id, _) in avatars() {
            let picture = drawn(id, 48, &renderer).unwrap_or_else(|| panic!("{id} has none"));
            assert_eq!((picture.width, picture.height), (48, 48));
            let pixels = picture.pixels();
            assert!(pixels.as_chunks::<4>().0.iter().any(|pixel| pixel[3] > 40), "nothing is seen of {id}");
            assert!(
                pixels.as_chunks::<4>().0.iter().all(|pixel| pixel[..3].iter().all(|value| *value <= pixel[3])),
                "{id}"
            );
        }
    }
}
