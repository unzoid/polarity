//! UiUi for GPUI. A port of <https://github.com/ktiays/UiUi> (MIT, Copyright (c) 2026 ktiays).

pub mod animation;
pub mod colors;
pub mod flow;
pub mod glass;

mod activity;
mod artwork;
mod button_group;
mod control;
mod glass_button;
mod glass_panel;
mod glass_tabs;
mod ink;
mod lens;
pub mod letters;
pub mod mark;
mod menu;
mod morph;
mod presentation;
mod press;
mod progress;
mod segmented_control;
mod select;
mod slider;
mod switch;
mod symbol;
mod tab_bar;
#[cfg(test)]
mod testing;
pub mod text;
mod text_field;

use std::cell::{Cell, RefCell};

pub use activity::{ActivityIndicatorView, ActivityIndicatorViewStyle};
pub use artwork::Artwork;
pub use button_group::{Axis, GlassButtonGroup, GlassMorph};
pub use control::{Theme, ValueChanged};
pub use glass_button::{GlassButton, GlassButtonEvent, GlassButtonSize};
pub use glass_panel::GlassPanel;
pub use glass_tabs::GlassTabs;
pub use menu::{Menu, MenuItem, MenuLayout, MenuPicture, MenuSection};
pub use presentation::{
    Detent, Dialog, DialogAction, DialogContent, Popover, PopoverAlign, PopoverSide, Presentation, PresentationHost,
    PresentationResult, Sheet, Source, Tray, Zoom,
};
pub use progress::{ProgressView, ProgressViewStyle};
pub use segmented_control::{Segment, SegmentedControl, SegmentedControlStyle};
pub use select::{Select, SelectOption};
pub use slider::{Slider, SliderStyle};
pub use switch::Switch;
pub use symbol::{Drawing, Symbol, arc};
pub use tab_bar::{TabBar, TabBarItem};
pub use text_field::{TextField, TextFieldEvent, TextFieldStyle};

/// Call once, before opening windows. Registers Inter and draws text the way UiUi does, in shades
/// of gray. Text on glass moves and changes colour, and colour fringes are fitted to one background.
pub fn init(cx: &mut gpui::App) -> anyhow::Result<()> {
    cx.text_system().add_fonts(inter_fonts())?;
    cx.set_text_rendering_mode(gpui::TextRenderingMode::Grayscale);
    Ok(())
}

pub fn inter_fonts() -> Vec<std::borrow::Cow<'static, [u8]>> {
    use std::borrow::Cow;
    vec![
        Cow::Borrowed(include_bytes!("../fonts/Inter-Regular.ttf")),
        Cow::Borrowed(include_bytes!("../fonts/Inter-Medium.ttf")),
        Cow::Borrowed(include_bytes!("../fonts/Inter-SemiBold.ttf")),
        Cow::Borrowed(include_bytes!("../fonts/Inter-Bold.ttf")),
    ]
}

pub const INTER: &str = "Inter";

thread_local! {
    /// The fonts for letters Inter lacks, and the family that is written in if that is another one.
    static FALLBACKS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    static OWN: Cell<Option<&'static str>> = const { Cell::new(None) };
    static FONT: RefCell<gpui::Font> = RefCell::new(gpui::font(INTER));
    static TURN: Cell<u32> = const { Cell::new(0) };
    static DEEP: Cell<bool> = const { Cell::new(false) };
}

/// The fonts for letters Inter lacks, the best one first. Without them the system chooses, and what it
/// chooses for signs that Chinese and Japanese share goes by its own language. Call it before opening windows.
pub fn set_fallbacks(names: &[&str]) {
    FALLBACKS.replace(names.iter().map(|name| (*name).to_owned()).collect());
    choose_font();
}

/// Writes everything in `family` from now on, one that was added to the text system, or in Inter. The windows have
/// to be drawn again after that.
pub fn set_font(family: Option<&'static str>) {
    if OWN.replace(family) != family {
        choose_font();
    }
}

/// Makes the grays that things lie on darker in the dark appearance, for displays that turn black pixels off. The
/// windows have to be drawn again after that.
pub fn set_deep(is_deep: bool) {
    DEEP.set(is_deep);
}

pub(crate) fn is_deep() -> bool {
    DEEP.get()
}

fn choose_font() {
    let own = OWN.get();
    let mut names: Vec<_> = own.map(|_| INTER.to_owned()).into_iter().collect();
    names.extend(FALLBACKS.with_borrow(Clone::clone));
    let fallbacks = (!names.is_empty()).then(|| gpui::FontFallbacks::from_fonts(names));
    FONT.replace(gpui::Font { fallbacks, ..gpui::font(own.unwrap_or(INTER)) });
    TURN.set(TURN.get().wrapping_add(1));
}

/// The font of the app, with those for the letters it lacks.
pub fn font() -> gpui::Font {
    FONT.with_borrow(Clone::clone)
}

/// Another number after each change of the font, for text that is kept.
pub fn font_turn() -> u32 {
    TURN.get()
}

#[cfg(target_os = "macos")]
pub use uiui_render::prepare_first_window;
pub use uiui_render::{Below, Light, color, filter, geometry, layer, paint, set_below, set_idle_reclaim_hook};

#[cfg(test)]
mod tests {
    use super::*;

    fn table<'a>(face: &'a [u8], name: &[u8; 4]) -> Option<&'a [u8]> {
        let word = |at: usize| u32::from_be_bytes(face[at..at + 4].try_into().unwrap()) as usize;
        let count = u16::from_be_bytes(face[4..6].try_into().unwrap()) as usize;
        let entry = (0..count).map(|index| 12 + 16 * index).find(|&at| face[at..at + 4] == name[..])?;
        Some(&face[word(entry + 8)..][..word(entry + 12)])
    }

    /// Hints pull outlines onto whole pixels, which makes letters uneven at the sizes of a control.
    #[test]
    fn inter_keeps_its_own_shapes_at_every_size() {
        for (index, face) in inter_fonts().iter().enumerate() {
            assert!(table(face, b"glyf").is_some(), "face {index} has no TrueType outlines");
            for hints in [b"fpgm", b"prep", b"cvt "] {
                assert!(table(face, hints).is_none(), "face {index} is hinted");
            }
            let gasp = table(face, b"gasp").expect("a gasp table");
            // One range for all sizes, with smoothing in both directions and without grid fitting.
            assert_eq!(gasp, [0, 1, 0, 1, 0xff, 0xff, 0, 0x0a], "face {index}");
        }
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn every_weight_of_inter_is_the_bundled_face_and_drawn_in_shades_of_gray() {
        use gpui::{FontRun, FontWeight, RenderGlyphParams, point, px};

        let system = gpui_platform::current_text_system();
        let faces = inter_fonts();
        system.add_fonts(faces.clone()).expect("register Inter TTF faces");

        let weights = [FontWeight::NORMAL, FontWeight::MEDIUM, FontWeight::SEMIBOLD, FontWeight::BOLD];
        for (weight, expected) in weights.into_iter().zip(&faces) {
            let mut font = gpui::font(INTER);
            font.weight = weight;
            let font_id = system.font_id(&font).expect("resolve Inter weight");
            let data = system.font_data(font_id).expect("read resolved font data");
            assert_eq!(data.index, 0);
            assert!(
                data.data.as_ref().as_ref() == expected.as_ref(),
                "DirectWrite did not pick the bundled Inter for {weight:?}"
            );

            let line = system.layout_line("Dialog Reset levels", px(14.0), &[FontRun { len: 19, font_id }]);
            assert_eq!(line.runs.len(), 1);
            assert_eq!(line.runs[0].font_id, font_id);

            let glyph = line.runs[0].glyphs[0].id;
            let params = RenderGlyphParams {
                font_id,
                glyph_id: glyph,
                font_size: px(14.0),
                subpixel_variant: point(0, 0),
                scale_factor: 1.0,
                is_emoji: false,
                subpixel_rendering: false,
                dilation: 0,
            };
            let bounds = system.glyph_raster_bounds(&params).expect("bounds of the glyph");
            let (size, coverage) = system.rasterize_glyph(&params, bounds).expect("the glyph drawn");
            assert_eq!(coverage.len(), size.width.0 as usize * size.height.0 as usize, "one shade for each pixel");
            assert!(coverage.contains(&255), "{weight:?} has solid stems");
            assert!(coverage.iter().any(|&shade| (1..255).contains(&shade)), "{weight:?} has soft edges");
        }
    }
}
