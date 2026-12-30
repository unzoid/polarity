//! The round pictures of who watches here, which the sheet about one of them grows out of and goes back into.

use crate::avatar::face;
use crate::design::{appearance, begin};
use gpui::{App, Bounds, Entity, IntoElement, Pixels, SharedString, Window, canvas, div, prelude::*};
use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::time::{Duration, Instant};
use uiui::Zoom;
use uiui::animation::ease;
use uiui::colors::DynamicColor;
use uiui::geometry::{Affine, point, rect};
use uiui::layer::Layer;

/// Longer than that without being drawn, and it is not on the page any more.
const GONE: Duration = Duration::from_millis(1500);
/// How large a face is drawn that is made smaller on its way.
const DRAWN: f64 = 128.0;
/// Which part of the way the plus takes to become a face.
const TURNS: [f64; 2] = [0.1, 0.6];
/// How large the face is as it comes out of the plus.
const SMALL: f64 = 0.5;

#[derive(Clone, Copy)]
struct Place {
    at: Bounds<Pixels>,
    /// How bright the plus is there.
    light: f64,
    drawn: Instant,
}

/// The faces on one page, and the plus for somebody new.
#[derive(Default)]
pub struct Faces {
    places: HashMap<SharedString, Place>,
    /// Those that a sheet stands for, so there is nothing to see in their place.
    lent: HashSet<SharedString>,
    /// The plus that a sheet came out of, and who is there for it since.
    came: Option<[SharedString; 2]>,
}

impl Faces {
    /// Takes note of where one was drawn.
    pub fn note(&mut self, id: &SharedString, at: Bounds<Pixels>, light: f64, drawn: Instant) {
        self.places.insert(id.clone(), Place { at, light, drawn });
    }

    /// Whether a sheet stands for this one.
    pub fn hides(&self, id: &str) -> bool {
        match &self.came {
            Some([plus, _]) if plus == id => false,
            Some([plus, new]) if new == id => self.lent.contains(plus),
            _ => self.lent.contains(id),
        }
    }

    /// Somebody `new` is there now. A sheet that came out of the `plus` goes to their place.
    pub fn welcome(&mut self, plus: SharedString, new: SharedString) {
        if self.lent.contains(&plus) {
            self.came = Some([plus, new]);
        }
    }

    /// Only these are there now.
    pub fn retain(&mut self, is_there: impl Fn(&str) -> bool) {
        self.places.retain(|id, _| is_there(id));
    }
}

/// A picture that tells `faces` where it is.
pub fn lent_face(faces: &Entity<Faces>, id: SharedString, picture: impl IntoElement, cx: &App) -> gpui::Div {
    let (own, is_hidden) = (faces.clone(), faces.read(cx).hides(&id));
    let place = canvas(
        |_, _, _| {},
        move |at, (), _, cx| {
            let now = cx.background_executor().now();
            own.update(cx, |faces, _| faces.note(&id, at, 0.0, now));
        },
    );
    div()
        .relative()
        .flex_none()
        .child(place.absolute().inset_0())
        .child(div().when(is_hidden, |view| view.invisible()).child(picture))
}

/// The face on its way between the page and the sheet, which may become another one meanwhile.
pub struct Carried {
    pub zoom: Zoom,
    holder: Layer,
    side: f64,
    avatar: Option<&'static str>,
}

impl Carried {
    /// Out of the picture `id`, to a place on a sheet that is `width` wide. There it is `side` large and `inset` away
    /// from two edges. `plus` is what is seen instead when nobody has that face yet, at its darkest and at its
    /// brightest, and how large it is.
    pub fn new(
        faces: &Entity<Faces>,
        id: SharedString,
        plus: Option<([Layer; 2], f64)>,
        [width, side, inset]: [f64; 3],
        window: &Window,
        cx: &mut App,
    ) -> Option<Self> {
        let place = *faces.read(cx).places.get(&id)?;
        let own = f64::from(f32::from(place.at.size.width));
        faces.update(cx, |faces, _| faces.came = None);

        let whole = rect(0.0, 0.0, own, own);
        let [picture, disc, holder] = std::array::from_fn(|_| Layer::new());
        for layer in [&picture, &disc, &holder] {
            layer.set_frame(whole);
        }
        disc.set_anchor_point(point(0.0, 0.0));
        picture.add_sublayer(&disc);
        let is_new = plus.is_some();
        let lit = plus.map(|(looks, large)| {
            let ground = DynamicColor::SYSTEM_BACKGROUND.resolve(appearance(window, cx));
            let [_, lit] = looks.map(|look| {
                let all = Layer::new();
                all.set_frame(rect(0.0, 0.0, large, large));
                all.set_corner_radius(large / 2.0);
                all.set_background(ground);
                all.add_sublayer(&look);
                all.set_anchor_point(point(0.0, 0.0));
                all.set_position(point(0.0, 0.0));
                all.set_transform(Affine::scale(own / large, own / large));
                disc.add_sublayer(&all);
                all
            });
            lit
        });
        disc.add_sublayer(&holder);

        let (light, is_known) = (Rc::new(Cell::new(place.light)), Rc::new(Cell::new(!is_new)));
        let goes_to = {
            let (faces, id, light, is_known) = (faces.downgrade(), id.clone(), light.clone(), is_known.clone());
            move |cx: &App| {
                let faces = faces.upgrade()?;
                let faces = faces.read(cx);
                let came = faces.came.as_ref().filter(|_| is_new).map(|[_, new]| new);
                let place = faces.places.get(came.unwrap_or(&id))?;
                light.set(place.light);
                is_known.set(!is_new || came.is_some());
                let since = cx.background_executor().now().saturating_duration_since(place.drawn);
                (since < GONE).then_some(place.at)
            }
        };
        let lend = {
            let faces = faces.downgrade();
            move |is_lent: bool, cx: &mut App| {
                let lend = |faces: &mut Faces| {
                    if is_lent { faces.lent.insert(id.clone()) } else { faces.lent.remove(&id) }
                };
                faces
                    .update(cx, |faces, cx| {
                        if lend(faces) {
                            cx.notify()
                        }
                    })
                    .ok();
            }
        };
        let left = begin(inset, side, width);
        let face = holder.clone();
        let zoom = Zoom::new(picture, own / 2.0, goes_to, lend).following(move |way, _, _| {
            let mix = |from: f64, to: f64| from + (to - from) * way;
            // What it is drawn on is as wide as the sheet is by then.
            let scale = mix(own, width) / own;
            // It is small enough for its place before the sheet is large, so that it hardly covers what is around it.
            let early = 1.0 - (1.0 - way).powi(2);
            let part = (own + (side - own) * early) / own / scale;
            disc.set_transform(Affine::scale(part, part));
            disc.set_position(point(mix(0.0, left) / scale, mix(0.0, inset) / scale));
            if let Some(lit) = &lit {
                lit.set_opacity(light.get());
            }
            let there =
                if is_known.get() { 1.0 } else { ease(((way - TURNS[0]) / (TURNS[1] - TURNS[0])).clamp(0.0, 1.0)) };
            face.set_opacity(there);
            let large = SMALL + (1.0 - SMALL) * there;
            face.set_transform(Affine::scale(large, large));
        });
        Some(Self { zoom, holder, side: own, avatar: None })
    }

    /// Has it look like that from now on.
    pub fn show(&mut self, avatar: &'static str, window: &Window, cx: &App) {
        if self.avatar.replace(avatar) == Some(avatar) {
            return;
        }
        let picture = face(avatar, DRAWN, 1.0, window, cx);
        picture.set_anchor_point(point(0.0, 0.0));
        picture.set_position(point(0.0, 0.0));
        picture.set_transform(Affine::scale(self.side / DRAWN, self.side / DRAWN));
        self.holder.sublayers().iter().for_each(Layer::remove_from_superlayer);
        self.holder.add_sublayer(&picture);
    }
}
