//! The small covers of the user's lists that menus show beside their names. They are kept, since a menu is drawn
//! at once and does not wait for pictures.

use crate::card::{POSTER_RADIUS, hand};
use crate::design::rounded;
use crate::store::{Playlist, Store};
use crate::symbols;
use futures::future::join_all;
use gpui::{Context, Task};
use polarity_backend::pictures::{Fit, sizes};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use uiui::MenuPicture;
use uiui::colors::DynamicColor;
use uiui::geometry::{Affine, Rect, Size, point, rect, size};
use uiui::glass::Appearance;
use uiui::layer::{ImageData, Layer};

/// The posters are drawn as large as on a card, and then this much smaller.
const PART: f64 = 0.25;
/// How large a poster is before that.
const POSTER: [f64; 2] = [72.0, 108.0];
/// As sharp as any screen shows them.
const FINE: f64 = 2.0;

/// The pictures of one, and where they are from.
struct Cover {
    urls: Vec<Vec<String>>,
    drawn: MenuPicture,
    _work: Option<Task<()>>,
}

#[derive(Default)]
pub struct Covers(HashMap<String, Cover>);

impl Covers {
    pub fn of(&self, list: &str) -> MenuPicture {
        self.0.get(list).map_or_else(|| MenuPicture::new(empty), |cover| cover.drawn.clone())
    }
}

/// The posters the cover of a list is made of.
fn urls(entries: &[crate::shelf::Entry]) -> Vec<Vec<String>> {
    entries.iter().take(3).map(|entry| entry.title.posters()).collect()
}

impl Store {
    /// Gets the covers of the lists that changed.
    pub fn refresh_covers(&mut self, cx: &mut Context<Self>) {
        let playlists = self.playlists().clone();
        let all = playlists.iter().map(|Playlist { id, entries, .. }| (id.as_str(), entries.as_slice()));
        let all: Vec<_> = all
            .chain([(crate::playlists::KEEP, self.mine())])
            .map(|(id, entries)| (id.to_owned(), urls(entries)))
            .collect();
        let there: HashSet<_> = all.iter().map(|(id, _)| id.as_str()).collect();
        self.covers.0.retain(|id, _| there.contains(id.as_str()));
        for (id, urls) in &all {
            if self.covers.0.get(id).is_some_and(|cover| cover.urls == *urls) {
                continue;
            }
            // Until the new pictures are there the old ones are shown.
            let drawn = self.covers.of(id);
            let work = (!urls.is_empty()).then(|| self.load_cover(id.clone(), urls, cx));
            let drawn = if work.is_some() { drawn } else { MenuPicture::new(empty) };
            self.covers.0.insert(id.clone(), Cover { urls: urls.clone(), drawn, _work: work });
        }
    }

    fn load_cover(&self, id: String, urls: &[Vec<String>], cx: &mut Context<Self>) -> Task<()> {
        let [width, height] = POSTER.map(|side| (side * PART * FINE).round() as u32);
        let fit = Fit::Cover { width, height };
        // The smallest there is has more than enough.
        let small = |urls: &Vec<String>| urls.iter().map(|url| sizes(url).swap_remove(0).1).collect::<Vec<_>>();
        let wanted: Vec<_> = urls.iter().map(small).collect();
        let pictures = self.backend.pictures.clone();
        let work = async move {
            join_all(wanted.into_iter().map(|urls| {
                let pictures = pictures.clone();
                async move {
                    for url in urls {
                        if let Ok(picture) = pictures.load(&url, fit).await {
                            return Some(picture);
                        }
                    }
                    None
                }
            }))
            .await
        };
        let work = self.backend.spawn(work);
        cx.spawn(async move |store, cx| {
            let Ok(pictures) = work.await else { return };
            store
                .update(cx, |store, _| {
                    let posters: Vec<_> = pictures
                        .into_iter()
                        .map(|picture| {
                            let picture = picture?;
                            let (width, height) = (picture.width, picture.height);
                            Some((Rc::new(ImageData { width, height, pixels: picture.pixels }), 1.0))
                        })
                        .collect();
                    if let Some(cover) = store.covers.0.get_mut(&id) {
                        cover.drawn = MenuPicture::new(move |appearance| draw(&posters, appearance));
                    }
                })
                .ok();
        })
    }
}

fn draw(posters: &[Option<(Rc<ImageData>, f64)>], appearance: Appearance) -> Layer {
    let whole = Rect::from_size(MenuPicture::SIZE);
    let extent = size(whole.size.width / PART, whole.size.height / PART);
    let [width, height] = POSTER;
    let front = rect((extent.width - width) / 2.0, (extent.height - height) / 2.0, width, height);
    let fan = hand(posters, front, 0.0, appearance);
    fan.set_anchor_point(point(0.0, 0.0));
    fan.set_bounds(Rect::from_size(extent));
    fan.set_position(point(0.0, 0.0));
    fan.set_transform(Affine::scale(PART, PART));
    fan
}

/// A card without a picture, for a list with nothing on it, or nothing that is there yet.
fn empty(appearance: Appearance) -> Layer {
    let whole = Layer::new();
    let [width, height] = POSTER.map(|side| side * PART);
    let Size { width: room, height: high } = MenuPicture::SIZE;
    let card = rect((room - width) / 2.0, (high - height) / 2.0, width, height);
    let [clip, inside] = rounded(card, POSTER_RADIUS * PART);
    inside.set_background(DynamicColor::SYSTEM_FILL.resolve(appearance));
    let mark = symbols::LIST.mark(8.0, DynamicColor::SECONDARY_LABEL.resolve(appearance), FINE);
    mark.set_position(point(width / 2.0, height / 2.0));
    inside.add_sublayer(&mark);
    whole.add_sublayer(&clip);
    whole
}
