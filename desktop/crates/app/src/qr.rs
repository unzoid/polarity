//! A link as a square that a phone can read.

use gpui::{IntoElement, canvas, div, fill, point, prelude::*, px, size};
use qrcodegen::{QrCode, QrCodeEcc};
use std::cell::RefCell;
use std::rc::Rc;

/// Phones find it by the empty edge around it, which is this many of its squares wide.
const EDGE: i32 = 3;
const CACHE_CAP: usize = 4;

struct CachedQr {
    size: i32,
    /// Pre-merged horizontal dark runs: `(y, first_x, len)`.
    runs: Vec<(i32, i32, i32)>,
}

thread_local! {
    static CACHE: RefCell<Vec<(String, Rc<CachedQr>)>> = const { RefCell::new(Vec::new()) };
}

fn encoded(link: &str) -> Option<Rc<CachedQr>> {
    CACHE.with(|cache| {
        let mut cache = cache.borrow_mut();
        if let Some(pos) = cache.iter().position(|(key, _)| key == link) {
            let entry = cache.remove(pos);
            let qr = entry.1.clone();
            cache.push(entry);
            return Some(qr);
        }
        let code = QrCode::encode_text(link, QrCodeEcc::Medium).ok()?;
        let size = code.size();
        let mut runs = Vec::new();
        for y in 0..size {
            let mut x = 0;
            while x < size {
                let first = x;
                while x < size && code.get_module(x, y) {
                    x += 1;
                }
                if x > first {
                    runs.push((y, first, x - first));
                }
                x += 1;
            }
        }
        let qr = Rc::new(CachedQr { size, runs });
        if cache.len() == CACHE_CAP {
            cache.remove(0);
        }
        cache.push((link.to_owned(), qr.clone()));
        Some(qr)
    })
}

/// Dark on white whatever the theme is, because that is what phones look for.
pub fn code(link: &str, side: f32) -> Option<impl IntoElement + use<>> {
    let code = encoded(link)?;
    let squares = canvas(
        |_, _, _| {},
        move |bounds, (), window, _| {
            let scale = window.scale_factor();
            let count = code.size + 2 * EDGE;
            // Each square is as large as the others, to the pixel.
            let one = (f32::from(bounds.size.width) * scale / count as f32).floor().max(1.0) / scale;
            let start = (f32::from(bounds.size.width) - one * code.size as f32) / 2.0;
            let start = (start * scale).round() / scale;
            for &(y, first, len) in &code.runs {
                let at = bounds.origin + point(px(start + first as f32 * one), px(start + y as f32 * one));
                window.paint_quad(fill(gpui::Bounds::new(at, size(px(len as f32 * one), px(one))), gpui::black()));
            }
        },
    );
    Some(div().flex_none().size(px(side)).rounded(px(side * 0.08)).bg(gpui::white()).child(squares.size_full()))
}
