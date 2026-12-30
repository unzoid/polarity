//! Somebody who made films, and which ones, on a sheet above that of the title they were found on.

use crate::card::pixels;
use crate::design::{
    COLUMNS, SHEET_INSET, SMALL_GAP, TITLE, appearance, begin, button, color, day, glide, paragraph, sheet_height,
    sheet_width,
};
use crate::detail::{SIDEWAYS, name_bar_shared};
use crate::empty::{self, Empty};
use crate::reading::{Reading, paint_words};
use crate::scroll::{Scroll, Scrolls, scroll_bar, ways};
use crate::shelf::{Entry, title_card};
use crate::spinner::SMALL;
use crate::steer::{reach, steer};
use crate::store::{Shown, Store, plain_words};
use gpui::{
    App, Bounds, Context, Entity, EventEmitter, FocusHandle, Focusable, KeyDownEvent, Pixels, SharedString, Task,
    Window, canvas, div, prelude::*, px,
};
use polarity_backend::catalog::works;
use polarity_backend::say;
use polarity_backend::title::{Person, PersonPage};
use polarity_backend::words::t;
use std::rc::Rc;
use std::time::{Duration, Instant};
use uiui::colors::DynamicColor;
use uiui::flow::flow;
use uiui::geometry::{Affine, point, rect, size};
use uiui::glass::Appearance;
use uiui::layer::{Contents, ImageData, Layer};
use uiui::text::{Paragraph, TextStyle};
use uiui::{GlassButton, GlassButtonSize, GlassTabs, Symbol, ValueChanged, Zoom};

const PORTRAIT: f32 = 112.0;
const TOP: f32 = 36.0;

pub struct Close;

pub struct Portrait {
    store: Entity<Store>,
    /// As the title told of them.
    person: Rc<Person>,
    /// What the sheet came out of.
    zoom: Zoom,
    name: SharedString,
    has_page: bool,
    photo: Option<String>,
    biography: Option<SharedString>,
    facts: Vec<SharedString>,
    name_cache: Option<(u32, u32, Rc<Paragraph>, f32)>,
    facts_cache: Option<(u32, u32, Vec<(Rc<Paragraph>, f32)>)>,
    works: Vec<(&'static str, Vec<Entry>)>,
    part: usize,
    /// Where the films of another part come from.
    way: f64,
    parts: Option<Entity<GlassTabs>>,
    failed: Option<SharedString>,
    reading: Reading,
    scroll: Scroll,
    focus: FocusHandle,
    close: Entity<GlassButton>,
    _asking: Option<Task<()>>,
}

impl EventEmitter<Close> for Portrait {}

impl Scrolls for Portrait {
    fn scroll(&mut self) -> &mut Scroll {
        &mut self.scroll
    }
}

impl Focusable for Portrait {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

/// A round picture of somebody on a page, which the sheet about them grows out of.
#[derive(Default)]
pub struct Disc {
    place: Bounds<Pixels>,
    drawn: Option<Instant>,
    /// The sheet stands for it, so there is nothing to see here.
    lent: bool,
}

/// Longer than that without being drawn, and it is not on the page any more.
const GONE: Duration = Duration::from_millis(1500);

fn round(photo: Option<Rc<ImageData>>, side: f64, appearance: Appearance) -> Layer {
    let whole = rect(0.0, 0.0, side, side);
    let disc = Layer::new();
    disc.set_frame(whole);
    disc.set_corner_radius(side / 2.0);
    disc.set_masks_to_bounds(true);
    disc.set_background(DynamicColor::TERTIARY_SYSTEM_FILL.resolve(appearance));
    if let Some(data) = photo {
        let picture = Layer::new();
        picture.set_frame(whole);
        picture.set_contents(Contents::Image { data, tint: None });
        disc.add_sublayer(&picture);
    }
    disc
}

/// The picture on the page, which tells `disc` where it is.
pub fn lent_disc(
    disc: &Entity<Disc>,
    photo: Option<&str>,
    side: f32,
    store: &Entity<Store>,
    window: &mut Window,
    cx: &mut App,
) -> impl IntoElement + use<> {
    let own = disc.clone();
    let lent = disc.read(cx).lent;
    let place = canvas(
        |_, _, _| {},
        move |place, (), _, cx| {
            let drawn = Some(cx.background_executor().now());
            own.update(cx, |disc, _| (disc.place, disc.drawn) = (place, drawn));
        },
    );
    let picture = self::disc(photo, side, store, window, cx);
    div()
        .relative()
        .child(place.absolute().inset_0())
        .child(div().when(lent, |picture| picture.invisible()).child(picture))
}

/// Has the sheet about somebody grow out of their picture, which goes to its place at the top of the sheet.
pub fn zoom_of_disc(
    disc: &Entity<Disc>,
    photo: Option<&str>,
    side: f32,
    store: &Entity<Store>,
    window: &Window,
    cx: &mut App,
) -> Zoom {
    let photo = photo.map_or(Shown::Missing, |url| {
        let large = pixels(size(PORTRAIT.into(), PORTRAIT.into()), window.scale_factor());
        store.update(cx, |store, cx| store.picture(url, large, cx))
    });
    let (own, width, large) = (f64::from(side), f64::from(sheet_width(window)), f64::from(PORTRAIT));
    let (picture, face) = (Layer::new(), round(photo.data().cloned(), own, appearance(window, cx)));
    picture.set_frame(rect(0.0, 0.0, own, own));
    face.set_anchor_point(point(0.0, 0.0));
    picture.add_sublayer(&face);
    let left = begin(SHEET_INSET.into(), large, width);
    let (place, lend) = (disc.clone(), disc.clone());
    Zoom::new(
        picture,
        own / 2.0,
        move |cx| {
            let (disc, now) = (place.read(cx), cx.background_executor().now());
            disc.drawn.filter(|drawn| now.saturating_duration_since(*drawn) < GONE).map(|_| disc.place)
        },
        move |lent, cx| {
            lend.update(cx, |disc, cx| {
                disc.lent = lent;
                cx.notify();
            })
        },
    )
    .following(move |way, _, scrolled| {
        let mix = |from: f64, to: f64| from + (to - from) * way;
        // What it is drawn on is as wide as the sheet is by then.
        let scale = mix(own, width) / own;
        let part = mix(own, large) / own / scale;
        face.set_transform(Affine::scale(part, part));
        face.set_position(point(mix(0.0, left) / scale, mix(0.0, f64::from(TOP) - scrolled) / scale));
    })
}

/// A round picture of somebody.
fn disc(
    photo: Option<&str>,
    side: f32,
    store: &Entity<Store>,
    window: &mut Window,
    cx: &mut App,
) -> impl IntoElement + use<> {
    let extent = size(side.into(), side.into());
    let photo = photo.map_or(Shown::Missing, |url| {
        store.update(cx, |store, cx| store.picture(url, pixels(extent, window.scale_factor()), cx))
    });
    let photo = photo.data().cloned();
    canvas(
        |_, _, _| {},
        move |bounds, (), window, cx| {
            let disc = round(photo, extent.width, appearance(window, cx));
            uiui::paint(&disc, bounds.origin, window.content_mask().bounds, window);
        },
    )
    .flex_none()
    .size(px(side))
}

impl Portrait {
    pub fn new(
        person: Rc<Person>,
        id: u64,
        zoom: Zoom,
        store: Entity<Store>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let close = button(
            |cx| GlassButton::symbol(Symbol::XMARK, t("Close"), cx).size(GlassButtonSize::Medium),
            window,
            cx,
            |_, _, cx| cx.emit(Close),
        );
        cx.observe(&store, |_, _, cx| cx.notify()).detach();
        let backend = store.read(cx).backend.clone();
        let name: SharedString = person.name.clone().into();
        let mut portrait = Self {
            store,
            person,
            zoom,
            name,
            has_page: false,
            photo: None,
            biography: None,
            facts: Vec::new(),
            name_cache: None,
            facts_cache: None,
            works: Vec::new(),
            part: 0,
            way: 0.0,
            parts: None,
            failed: None,
            reading: Reading::default(),
            scroll: Scroll::default(),
            focus: cx.focus_handle(),
            close,
            _asking: None,
        };
        let known = backend.catalog.remembered_person(id);
        let is_fresh = known.as_ref().is_some_and(|(_, fresh)| *fresh);
        if let Some((page, _)) = known {
            portrait.learn(page, cx);
        }
        if !is_fresh {
            let catalog = backend.catalog.clone();
            let asking = backend.spawn(async move { catalog.person(id).await });
            portrait._asking = Some(cx.spawn(async move |portrait, cx| {
                let Ok(page) = asking.await else { return };
                portrait
                    .update(cx, |portrait, cx| {
                        match page {
                            Ok(page) => portrait.learn(page, cx),
                            Err(error) if !portrait.has_page => {
                                tracing::info!("no more about somebody: {error:#}");
                                portrait.failed = Some(plain_words(&error));
                            }
                            Err(_) => {}
                        }
                        cx.notify();
                    })
                    .ok();
            }));
        }
        portrait
    }

    fn learn(&mut self, page: PersonPage, cx: &mut Context<Self>) {
        let entry =
            |(title, part): (_, Option<String>)| Entry { note: part.map(Into::into), ..Entry::of(Rc::new(title)) };
        let before: Vec<_> = self.works.iter().map(|(name, _)| *name).collect();
        self.works =
            works(&page).into_iter().map(|(name, titles)| (name, titles.into_iter().map(entry).collect())).collect();
        self.photo = page.photo;
        self.biography = page.biography.map(Into::into);
        let born = match (page.born.as_deref().and_then(day), &page.birthplace) {
            (Some(day), Some(place)) => Some(say!("Born {day} in {place}"; day = day, place = place)),
            (Some(day), None) => Some(say!("Born {day}"; day = day)),
            (None, Some(place)) => Some(say!("Born in {place}"; place = place)),
            (None, None) => None,
        };
        let died = page.died.as_deref().and_then(day).map(|day| say!("Died {day}"; day = day));
        self.facts = born.into_iter().chain(died).map(Into::into).collect();
        self.facts_cache = None;
        self.has_page = true;
        let names: Vec<_> = self.works.iter().map(|(name, _)| *name).collect();
        // What was remembered is seen before all of it comes, and somebody may have chosen a part by then.
        if names == before {
            return;
        }
        let chosen = before.get(self.part).and_then(|chosen| names.iter().position(|name| name == chosen));
        self.part = chosen.unwrap_or(self.part.min(names.len().saturating_sub(1)));
        let part = self.part;
        self.parts = (names.len() > 1).then(|| {
            let parts = cx.new(|cx| GlassTabs::new(names, Some(part), cx));
            cx.subscribe(&parts, |portrait, _, ValueChanged(index): &ValueChanged<usize>, cx| {
                portrait.way = if *index < portrait.part { -SIDEWAYS } else { SIDEWAYS };
                portrait.part = *index;
                cx.notify();
            })
            .detach();
            parts
        });
    }

    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let is_plain = !event.keystroke.modifiers.modified();
        if is_plain && steer(&mut self.scroll, &event.keystroke.key, &self.focus, window, cx) {
            cx.stop_propagation();
            cx.notify();
        }
    }
}

impl Render for Portrait {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.scroll.advance(cx.background_executor().now()) {
            window.request_animation_frame();
        }
        let (width, height) = (sheet_width(window), sheet_height(window));
        let room = width - 2.0 * SHEET_INSET;
        let scale = window.scale_factor();
        let offset = self.scroll.offset(scale);
        self.zoom.scrolled(offset.into());
        let store = self.store.clone();
        let place = |y: f32| div().absolute().left(px(SHEET_INSET)).w(px(room)).top(px(y - offset));
        let mut views = Vec::new();

        let photo = self.photo.as_deref().or(self.person.photo.as_deref());
        // The button to close is at the right.
        let beside = room - PORTRAIT - 22.0 - 40.0;
        let (beside_bits, scale_bits) = (beside.to_bits(), crate::design::lettering(window));
        if self.name_cache.as_ref().is_none_or(|(w, s, _, _)| *w != beside_bits || *s != scale_bits) {
            let p = Rc::new(paragraph(&self.name, TITLE, beside.into(), 2, window));
            let h = p.line_count() as f32 * TITLE.line_height as f32;
            self.name_cache = Some((beside_bits, scale_bits, p, h));
        }
        if self.facts_cache.as_ref().is_none_or(|(w, s, _)| *w != beside_bits || *s != scale_bits) {
            let shaped = self
                .facts
                .iter()
                .map(|fact| {
                    let p = Rc::new(paragraph(fact, TextStyle::FOOTNOTE, beside.into(), 2, window));
                    let h = p.line_count() as f32 * TextStyle::FOOTNOTE.line_height as f32;
                    (p, h)
                })
                .collect();
            self.facts_cache = Some((beside_bits, scale_bits, shaped));
        }
        let (_, _, name_p, name_h) = self.name_cache.as_ref().expect("populated above");
        let name = paint_words(Rc::clone(name_p), *name_h, DynamicColor::LABEL);
        let facts: Vec<_> = self
            .facts_cache
            .as_ref()
            .expect("populated above")
            .2
            .iter()
            .map(|(p, h)| paint_words(Rc::clone(p), *h, DynamicColor::SECONDARY_LABEL))
            .collect();
        // The name goes up as far as they need when they come.
        let known = self.facts_cache.as_ref().map_or(0.0, |(_, _, all)| all.iter().map(|(_, high)| 3.0 + high).sum());
        let room_of_facts = glide("facts", f64::from(known), window, cx).max(0.0) as f32;
        let seen = if known > 0.0 { (room_of_facts / known).min(1.0) } else { 0.0 };
        let facts = facts.into_iter().map(|fact| div().pt(px(3.0)).child(fact));
        let facts = div().h(px(room_of_facts)).overflow_hidden().opacity(seen).children(facts);
        let words = div().w(px(beside)).flex().flex_col().child(name).child(facts);
        let head = place(TOP).h(px(PORTRAIT)).flex().items_center().gap(px(22.0));
        // On its way the sheet has the picture it came out of.
        let own = disc(photo, PORTRAIT, &store, window, cx);
        let own = div().when(self.zoom.is_seen(), |own| own.invisible()).child(own);
        views.push(head.child(own).child(words).into_any_element());
        let mut y = TOP + PORTRAIT + 24.0;
        let head = std::mem::take(&mut views);

        if let Some(biography) = self.biography.clone() {
            let (view, own) =
                self.reading.view(biography, room, window, cx, |portrait: &mut Self| &mut portrait.reading);
            views.push(place(y).child(view).into_any_element());
            y += own + 26.0;
        }
        if let Some(parts) = &self.parts {
            views.push(place(y).flex().child(reach(parts, window, cx)).into_any_element());
            y += 36.0 + 18.0;
        }
        let above = std::mem::take(&mut views);
        let entries = self.works.get(self.part).map_or(&[][..], |(_, entries)| entries);
        if entries.is_empty() {
            let secondary = color(DynamicColor::SECONDARY_LABEL, window, cx);
            let view = place(y + 30.0).flex().justify_center().text_size(px(15.0)).text_color(secondary);
            views.push(
                match (self.has_page, &self.failed) {
                    (false, None) => view.child(SMALL.element(secondary)),
                    (_, Some(failed)) => view.child(failed.clone()),
                    (true, None) => view.child(
                        Empty::new(&empty::SCREEN, t("No titles"))
                            .line(t("No films or shows are known."))
                            .small()
                            .view(window, cx),
                    ),
                }
                .into_any_element(),
            );
            y += 180.0;
        }
        let own = ((room - (COLUMNS - 1) as f32 * SMALL_GAP) / COLUMNS as f32).floor();
        let extent = size(own.into(), f64::from((own * 9.0 / 16.0).round()));
        let step = extent.height as f32 + SMALL_GAP;
        for (index, entry) in entries.iter().enumerate() {
            let at = y + (index / COLUMNS) as f32 * step;
            if at - offset < height + 40.0 && at - offset + step > -40.0 {
                let card = title_card(entry, extent, &store, window, cx);
                let x = (index % COLUMNS) as f32 * (own + SMALL_GAP);
                views.push(place(at).left(px(SHEET_INSET + x)).w(px(own)).child(card).into_any_element());
            }
        }
        y += (entries.len().div_ceil(COLUMNS) as f32 * step - SMALL_GAP).max(0.0);
        self.scroll.set_limit(f64::from(y + SHEET_INSET - height).max(0.0));

        let sheet = || div().size_full().relative();
        let layer = |id: &'static str| flow(id).absolute().inset_0().keeps_size();
        let below = layer("below").way(self.way, 0.0).item(self.part, sheet().children(views));
        let shown = if self.has_page { "page" } else { "wait" };
        let below = layer("page").item(shown, sheet().child(below).children(above));

        let seen = ((offset - TOP) / 24.0).clamp(0.0, 1.0);
        let name_seen = ((offset - TOP - PORTRAIT / 2.0) / 24.0).clamp(0.0, 1.0);
        let bar = (seen > 0.0).then(|| name_bar_shared(self.name.clone(), seen, name_seen, window, cx));
        div()
            .id("person")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .size_full()
            .relative()
            .overflow_hidden()
            .on_scroll(cx.listener(|portrait, event: &gpui::ScrollEvent, _, cx| {
                let ([_, down], exact) = ways(&event.delta);
                if portrait.scroll.wheel(down, exact, cx.background_executor().now()) {
                    cx.notify();
                }
            }))
            .child(below)
            .children(head)
            .children(bar)
            .child(div().absolute().top(px(16.0)).right(px(16.0)).child(reach(&self.close, window, cx)))
            .child(scroll_bar(&mut self.scroll, [76.0, 24.0], window, cx))
    }
}
