//! The marks of those who give a title a score, beside it. They belong to them. The ones of one colour are from Simple
//! Icons, the others were drawn for the Polarity before this one, and TMDB's logo is its own.

use crate::design::{appearance, raster};
use gpui::{App, Div, canvas, div, prelude::*, px};
use polarity_backend::scores::Judge;
use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use uiui::MenuPicture;
use uiui::colors::DynamicColor;
use uiui::geometry::{rect, size};
use uiui::layer::{Contents, ImageData, Layer};

/// Its letters. They are dark on yellow.
const IMDB: &str = "M4.7954 8.2603v7.3636H2.8899V8.2603h1.9055zm6.5367 0v7.3636H9.6707v-4.9704l-.6711 4.9704H7.813l-.6986-4.8618-.00\
    66 4.8618h-1.668V8.2603h2.468c.0748.4476.1492.9694.2307 1.5734l.2712 1.8713.4407-3.4447h2.4817zm2.9772 1.3289c.0\
    742.0404.122.108.1417.2034.0279.0953.0345.3118.0345.6442v2.8548c0 .4881-.0345.7867-.0955.8954-.0609.1152-.2304.1\
    695-.5018.1695V9.5211c.204 0 .3457.0205.4211.0681zm-.0211 6.0347c.4543 0 .8006-.0265 1.0245-.0742.2304-.0477.420\
    4-.1357.5694-.2648.1556-.1218.2642-.298.3251-.5219.0611-.2238.1021-.6648.1021-1.3224v-2.5832c0-.6986-.0271-1.166\
    8-.0742-1.4039-.041-.237-.1431-.4543-.3126-.6437-.1695-.1973-.4198-.3324-.7456-.421-.3191-.0808-.8542-.1285-1.76\
    94-.1285h-1.4244v7.3636h2.3051zm5.14-1.7827c0 .3523-.0199.5762-.0544.6708-.033.0947-.1894.1424-.3046.1424-.1086 \
    0-.19-.0477-.2238-.1351-.041-.0887-.0609-.2986-.0609-.6238v-1.9469c0-.3324.0199-.5423.0543-.6237.0338-.0808.1086\
    -.122.2171-.122.1153 0 .2709.0412.3114.1425.041.0947.0609.2986.0609.6032v1.8926zm-2.4747-5.5809v7.3636h1.7157l.1\
    152-.4675c.1556.1894.3251.3324.5152.4271.1828.0881.4608.1357.678.1357.3047 0 .5629-.0748.7802-.237.2165-.1562.35\
    89-.3462.4198-.5628.0543-.2173.0887-.543.0887-.9841v-2.0675c0-.4409-.0139-.7324-.0344-.8681-.0199-.1357-.0742-.2\
    781-.1695-.4204-.1021-.1425-.2437-.251-.4272-.3325-.1834-.0742-.3999-.1152-.6576-.1152-.2172 0-.4952.0477-.6846.\
    1285-.1835.0887-.353.2238-.5086.4007V8.2603h-1.8309z";
const TMDB: &str = "M6.62 12a2.291 2.291 0 0 1 2.292-2.295h-.013A2.291 2.291 0 0 1 11.189 12a2.291 2.291 0 0 1-2.29 2.291h.013A2.29\
    1 2.291 0 0 1 6.62 12zm10.72-4.062h4.266a2.291 2.291 0 0 0 2.29-2.291 2.291 2.291 0 0 0-2.29-2.296H17.34a2.291 2\
    .291 0 0 0-2.291 2.296 2.291 2.291 0 0 0 2.29 2.29zM2.688 20.645h8.285a2.291 2.291 0 0 0 2.291-2.292 2.291 2.29\
    1 0 0 0-2.29-2.295H2.687a2.291 2.291 0 0 0-2.291 2.295 2.291 2.291 0 0 0 2.29 2.292zm10.881-6.354h.81l1.894-4.58\
    6H15.19l-1.154 3.008h-.013l-1.135-3.008h-1.154zm4.208 0h1.011V9.705h-1.011zm2.878 0h3.235v-.93h-2.223v-.933h1.99\
    v-.934h-1.99v-.855h2.107v-.934h-3.112zM1.31 7.941h1.01V4.247h1.31v-.895H0v.895h1.31zm3.747 0h1.011V5.959h1.958v1\
    .984h1.011v-4.59h-1.01v1.711H6.061V3.351H5.057zm5.348 0h3.242v-.933H11.41v-.934h1.99v-.933h-1.99v-.856h2.107v-.9\
    34h-3.112zM.162 14.296h1.005v-3.52h.013l1.167 3.52h.765l1.206-3.52h.013v3.52h1.011v-4.59H3.82L2.755 12.7h-.013L1\
    .686 9.705H.156zm14.534 6.353h1.641a3.188 3.188 0 0 0 .98-.149 2.531 2.531 0 0 0 .824-.437 2.123 2.123 0 0 0 .56\
    7-.713 2.193 2.193 0 0 0 .223-.983 2.399 2.399 0 0 0-.218-1.07 1.958 1.958 0 0 0-.586-.716 2.405 2.405 0 0 0-.87\
    3-.392 4.349 4.349 0 0 0-1.046-.13h-1.519zm1.013-3.656h.596a2.26 2.26 0 0 1 .606.08 1.514 1.514 0 0 1 .503.244 1\
    .167 1.167 0 0 1 .34.412 1.28 1.28 0 0 1 .13.587 1.546 1.546 0 0 1-.13.658 1.127 1.127 0 0 1-.347.433 1.41 1.41 \
    0 0 1-.518.238 2.797 2.797 0 0 1-.649.07h-.538zm4.686 3.656h1.88a2.997 2.997 0 0 0 .613-.064 1.735 1.735 0 0 0 .\
    554-.214 1.221 1.221 0 0 0 .402-.39 1.105 1.105 0 0 0 .155-.606 1.188 1.188 0 0 0-.071-.415 1.01 1.01 0 0 0-.204\
    -.34 1.087 1.087 0 0 0-.317-.24 1.297 1.297 0 0 0-.413-.13v-.012a1.203 1.203 0 0 0 .575-.366.962.962 0 0 0 .216-\
    .648 1.081 1.081 0 0 0-.149-.603 1.022 1.022 0 0 0-.389-.354 1.673 1.673 0 0 0-.54-.169 4.463 4.463 0 0 0-.6-.04\
    1h-1.712zm1.011-3.734h.687a1.4 1.4 0 0 1 .24.022.748.748 0 0 1 .22.075.432.432 0 0 1 .16.147.418.418 0 0 1 .061.\
    236.47.47 0 0 1-.055.233.433.433 0 0 1-.146.156.62.62 0 0 1-.204.084 1.058 1.058 0 0 1-.23.026h-.745zm0 1.835h.7\
    65a1.96 1.96 0 0 1 .266.02 1.015 1.015 0 0 1 .26.07.519.519 0 0 1 .204.152.406.406 0 0 1 .08.26.481.481 0 0 1-.0\
    6.253.519.519 0 0 1-.16.168.62.62 0 0 1-.217.09 1.155 1.155 0 0 1-.237.027H21.4z";
const TRAKT: &str = "m15.082 15.107-.73-.73 9.578-9.583a4.499 4.499 0 0 0-.115-.575L13.662 14.382l1.08 1.08-.73.73-1.81-1.81L23.422 3\
    .144c-.075-.15-.155-.3-.25-.44L11.508 14.377l2.154 2.155-.73.73-7.193-7.199.73-.73 4.309 4.31L22.546 1.86A5.618 \
    5.618 0 0 0 18.362 0H5.635A5.637 5.637 0 0 0 0 5.634V18.37A5.632 5.632 0 0 0 5.635 24h12.732C21.477 24 24 21.48 \
    24 18.37V6.19l-8.913 8.918zm-4.314-2.155L6.814 8.988l.73-.73 3.954 3.96zm1.075-1.084-3.954-3.96.73-.73 3.959 3.9\
    6zm9.853 5.688a4.141 4.141 0 0 1-4.14 4.14H6.438a4.144 4.144 0 0 1-4.139-4.14V6.438A4.141 4.141 0 0 1 6.44 2.3h1\
    0.387v1.04H6.438c-1.71 0-3.099 1.39-3.099 3.1V17.55c0 1.71 1.39 3.105 3.1 3.105h11.117c1.71 0 3.1-1.395 3.1-3.10\
    5v-1.754h1.04v1.754z";
const METACRITIC: &str = "M11.99 0A12 12 0 1 0 24 12v-.014A12 12 0 0 0 11.99 0Zm-.055 2.564a9.399 9.399 0 0 1 9.407 9.389v.01a9.399 9.399 \
    0 1 1-9.408-9.399Zm-1.61 17.198 2.046-2.046-3.94-3.94c-.165-.166-.345-.373-.442-.608-.221-.47-.318-1.203.221-1.7\
    42.664-.664 1.548-.387 2.406.47l3.788 3.788 2.046-2.046-3.954-3.954a2.48 2.48 0 0 1-.456-.622c-.263-.539-.25-1.2\
    16.235-1.7.677-.678 1.562-.429 2.544.553l3.677 3.677 2.046-2.046-3.982-3.982c-2.018-2.018-3.912-1.949-5.212-.65-\
    .498.499-.802 1.024-.954 1.618a4.026 4.026 0 0 0-.055 1.686l-.027.028c-.996-.414-2.13-.166-3 .705-1.162 1.161-1.\
    12 2.392-.982 3.11l-.042.043-1.009-.816-1.77 1.77a64.1 64.1 0 0 1 2.213 2.1z";
const MY_ANIME_LIST: &str = "M8.273 7.247v8.423l-2.103-.003v-5.216l-2.03 2.404-1.989-2.458-.02 5.285H.001L0 7.247h2.203l1.865 2.545 2.015-2.5\
    46 2.19.001zm8.628 2.069l.025 6.335h-2.365l-.008-2.871h-2.8c.07.499.21 1.266.417 1.779.155.381.298.751.583 1.128\
    l-1.705 1.125c-.349-.636-.622-1.337-.878-2.082a9.296 9.296 0 0 1-.507-2.179c-.085-.75-.097-1.471.107-2.212a3.90\
    8 3.908 0 0 1 1.161-1.866c.313-.293.749-.5 1.1-.687.351-.187.743-.264 1.107-.359a7.405 7.405 0 0 1 1.191-.183c.3\
    98-.034 1.107-.066 2.39-.028l.545 1.749H14.51c-.593.008-.878.001-1.341.209a2.236 2.236 0 0 0-1.278 1.92l2.663.03\
    3.038-1.81h2.309zm3.992-2.099v6.627l3.107.032-.43 1.775h-4.807V7.187l2.13.03z";
const TOMATO: &str = "<circle cx='8' cy='9' r='6.25' fill='#fa320a'/><path d='M8 3.6c-.9-1.3-2.4-1.6-3.4-1.1 1 .3 1.6.9 1.9 1.6-1.2-.2\
    -2.2.2-2.8 1 1.3-.2 2.4.1 3.1.8.3-.6.7-.9 1.2-1 .5.1.9.4 1.2 1 .7-.7 1.8-1 3.1-.8-.6-.8-1.6-1.2-2.8-1 .4-.8 1-1.\
    3 1.9-1.6-1-.5-2.5-.2-3.4 1.1Z' fill='#00912d'/>";
const SPLASH: &str = "<path d='M8.2 1.5c.7 1.6.4 2.6 1.3 2.8 1 .2 1.6-1.4 3-1.2-.5 1.4-1.6 2-1 2.8.7.8 2.2-.2 3.1.6-1.3.8-2.4.6-2.3 1.\
    6 0 1 1.7 1.3 1.7 2.6-1.4-.3-2-1.4-2.9-.8-.8.6.2 2.2-.6 3.2-.9-1.2-.6-2.5-1.6-2.6-1 0-1.2 1.6-2.6 2 .2-1.5 1.3-2\
    .1.7-2.9-.6-.8-2.2.2-3.4-.5 1.2-.8 2.5-.8 2.5-1.7 0-.9-1.6-1-2.3-2.3 1.5 0 2.2.9 3 .4.8-.6.1-2 .4-3.5 1 .9 1 2.\
    2 1.9 2.1.8-.1.6-1.5 1.8-3.7Z' fill='#0ac855'/>";
const POPCORN: &str = "<circle cx='4.6' cy='5.6' r='2.1' fill='#ffd65c'/><circle cx='8' cy='4.3' r='2.5' fill='#ffe9a3'/>\
    <circle cx='11.4' cy='5.6' r='2.1' fill='#ffd65c'/><path d='M2.8 6.6h10.4l-1.4 8.4H4.2z' fill='#dadae0'/>\
    <path d='M5 6.6h1.7l.4 8.4H5.6zM9.3 6.6H11l-.6 8.4H8.9z' fill='#fa320a'/>";
/// The same, turned over.
const SPILLED: &str = "<g transform='rotate(-35 8 9)'><circle cx='4.6' cy='5.6' r='2.1' fill='#0ac855'/>\
    <circle cx='8' cy='4.3' r='2.5' fill='#0ac855'/><circle cx='11.4' cy='5.6' r='2.1' fill='#0ac855'/>\
    <path d='M2.8 6.6h10.4l-1.4 8.4H4.2z' fill='#dadae0'/>\
    <path d='M5 6.6h1.7l.4 8.4H5.6zM9.3 6.6H11l-.6 8.4H8.9z' fill='#0ac855'/></g>";
const DOTS: &str = "<circle cx='4.5' cy='12' r='4.4' fill='#ff8000'/><circle cx='12' cy='12' r='4.4' fill='#00e054'/>\
    <circle cx='19.5' cy='12' r='4.4' fill='#40bcf4'/>";
/// The same as they are on their own, white where one lies over another.
const LETTERBOXD: &str = "<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 7.5 24 9'><circle cx='4.450' cy='12' r='4.444' fill='#ff8000'/>\
    <circle cx='12' cy='12' r='4.444' fill='#00e054'/><circle cx='19.550' cy='12' r='4.444' fill='#40bcf4'/>\
    <path d='M8.225 9.655a4.444 4.444 0 0 1 0 4.690a4.444 4.444 0 0 1 0-4.690zM15.775 9.655a4.444 4.444 0 0 1 0 4.690a4.444 4.444 0 0 1 0-4.690z' \
    fill='#fff'/></svg>";
const LETTERBOXD_WIDTH: f32 = 24.0 / 9.0;
/// TMDB wants to be named with it, and wants nothing changed about it.
const TMDB_LOGO: &str = include_str!("../art/tmdb.svg");
/// How much wider than high that is.
const TMDB_WIDTH: f32 = 273.42 / 35.52;
/// From here on most who said something about it liked it.
const LIKED: u32 = 60;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct Mark {
    judge: Judge,
    is_liked: bool,
    /// The letters of some are larger where there is room beside them.
    is_wide: bool,
}

impl Mark {
    fn width(self) -> f32 {
        if self.is_wide && self.judge == Judge::Imdb { 1.5 } else { 1.0 }
    }

    fn svg(self) -> String {
        let one = |color: &str, path: &str| (24, format!("<path fill='{color}' d='{path}'/>"));
        let (side, inside) = match (self.judge, self.is_liked) {
            (Judge::Critics, true) => (16, TOMATO.to_owned()),
            (Judge::Critics, false) => (16, SPLASH.to_owned()),
            (Judge::Audience, true) => (16, POPCORN.to_owned()),
            (Judge::Audience, false) => (16, SPILLED.to_owned()),
            (Judge::Letterboxd, _) => (24, DOTS.to_owned()),
            (Judge::Metacritic, _) => one("#ffcc34", METACRITIC),
            (Judge::Imdb, _) => {
                let (wide, high, grown) = if self.is_wide { (36.0, 19.0, 1.62) } else { (24.0, 15.0, 1.1) };
                let turned = format!("translate({} 12) scale({grown}) translate(-12 -12)", wide / 2.0);
                let plate =
                    format!("<rect y='{}' width='{wide}' height='{high}' rx='4' fill='#f5c518'/>", 12.0 - high / 2.0);
                (24, format!("{plate}<path transform='{turned}' d='{IMDB}'/>"))
            }
            (Judge::Trakt, _) => one("#ed1c24", TRAKT),
            (Judge::Tmdb, _) => one("#01b4e4", TMDB),
            (Judge::MyAnimeList, _) => one("#fff", MY_ANIME_LIST),
        };
        format!(
            "<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 {} {side}'>{inside}</svg>",
            side as f32 * self.width()
        )
    }

    /// Too dark to be read on the dark, so it has the colour of text.
    fn is_plain(self) -> bool {
        self.judge == Judge::MyAnimeList
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Drawing {
    Mark(Mark),
    TmdbLogo,
    Letterboxd,
}

impl Drawing {
    fn width(self) -> f32 {
        match self {
            Self::Mark(mark) => mark.width(),
            Self::TmdbLogo => TMDB_WIDTH,
            Self::Letterboxd => LETTERBOXD_WIDTH,
        }
    }

    fn svg(self) -> Cow<'static, str> {
        match self {
            Self::Mark(mark) => mark.svg().into(),
            Self::TmdbLogo => TMDB_LOGO.into(),
            Self::Letterboxd => LETTERBOXD.into(),
        }
    }

    fn drawn(self, wide: u32, high: u32, cx: &App) -> Option<Rc<ImageData>> {
        let known = PICTURES.with_borrow(|all| all.get(&(self, high)).cloned());
        known.unwrap_or_else(|| {
            let made = raster(self.svg().as_bytes(), wide, high, &cx.svg_renderer());
            PICTURES.with_borrow_mut(|all| all.insert((self, high), made.clone()));
            made
        })
    }

    fn view(self, height: f32) -> Div {
        let width = height * self.width();
        let paint = canvas(
            |_, _, _| {},
            move |bounds, (), window, cx| {
                let pixels = |side: f32| (side * window.scale_factor()).round().max(1.0) as u32;
                let (wide, high) = (pixels(width), pixels(height));
                let Some(data) = self.drawn(wide, high, cx) else { return };
                let is_plain = matches!(self, Self::Mark(mark) if mark.is_plain());
                let tint = is_plain.then(|| DynamicColor::LABEL.resolve(appearance(window, cx)));
                let layer = Layer::new();
                layer.set_frame(rect(0.0, 0.0, width.into(), height.into()));
                layer.set_contents(Contents::Image { data, tint });
                uiui::paint(&layer, bounds.origin, window.content_mask().bounds, window);
            },
        );
        div().relative().flex_none().w(px(width)).h(px(height)).child(paint.absolute().inset_0())
    }
}

thread_local! {
    /// One is the same as before only if it is kept.
    static LETTERBOXDS: RefCell<HashMap<u32, MenuPicture>> = RefCell::default();
    static PICTURES: RefCell<HashMap<(Drawing, u32), Option<Rc<ImageData>>>> = RefCell::default();
}

/// The mark of `judge`. With some of them it says what the score, if there is one, means.
pub fn mark(judge: Judge, score: Option<&str>, side: f32) -> Div {
    let percent = score.and_then(|score| score.strip_suffix('%')?.parse::<u32>().ok());
    let is_liked = percent.is_none_or(|percent| percent >= LIKED);
    Drawing::Mark(Mark { judge, is_liked, is_wide: score.is_some() }).view(side)
}

/// The logo of Letterboxd, beside what is brought from there.
pub fn letterboxd(height: f32) -> Div {
    Drawing::Letterboxd.view(height)
}

/// The same for a dialog.
pub fn letterboxd_picture(height: u32, cx: &App) -> Option<MenuPicture> {
    if let Some(known) = LETTERBOXDS.with_borrow(|all| all.get(&height).cloned()) {
        return Some(known);
    }
    // As sharp as any screen shows it.
    let width = height as f32 * LETTERBOXD_WIDTH;
    let data = Drawing::Letterboxd.drawn((2.0 * width).round() as u32, 2 * height, cx)?;
    let picture = MenuPicture::sized(size(width.into(), height.into()), move |_| {
        let layer = Layer::new();
        layer.set_contents(Contents::Image { data: data.clone(), tint: None });
        layer
    });
    LETTERBOXDS.with_borrow_mut(|all| all.insert(height, picture.clone()));
    Some(picture)
}

/// The logo TMDB asks for, beside what it gives.
pub fn tmdb(height: f32) -> Div {
    Drawing::TmdbLogo.view(height)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[gpui::test]
    fn everybody_who_gives_scores_has_a_mark(cx: &mut gpui::TestAppContext) {
        let renderer = cx.update(|cx| cx.svg_renderer());
        for judge in Judge::ALL {
            for is_liked in [true, false] {
                let picture = raster(Mark { judge, is_liked, is_wide: false }.svg().as_bytes(), 48, 48, &renderer);
                let picture = picture.unwrap_or_else(|| panic!("{judge:?} has none"));
                let seen = picture.pixels().as_chunks::<4>().0.iter().filter(|pixel| pixel[3] > 200).count();
                assert!(seen > 300, "only {seen} pixels are seen of {judge:?}");
            }
        }
    }
}
