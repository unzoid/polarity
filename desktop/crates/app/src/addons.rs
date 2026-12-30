//! The add-ons: each a row that opens to tell more, in an order one can change by dragging them.

use crate::card::arrived;
use crate::design::{appearance, button, color, glass};
use crate::form::{INSET, Piece, small, switch};
use crate::order::{self, GAP, GRIP, Own, Row, Spot, Which};
use crate::settings::Settings;
use crate::steer::reach;
use crate::store::{Shown, Store};
use crate::symbols;
use gpui::{App, ClipboardItem, Context, Div, Entity, SharedString, Window, canvas, div, prelude::*, px};
use polarity_backend::addons::{self, Brings};
use polarity_backend::pictures::Fit;
use polarity_backend::say;
use polarity_backend::words::{self, t};
use std::rc::Rc;
use uiui::colors::DynamicColor;
use uiui::geometry::rect;
use uiui::layer::{Contents, CornerCurve, Layer};
use uiui::{GlassButton, GlassButtonSize, Switch, Symbol, ValueChanged};

const ICON: f32 = 32.0;

/// An add-on with what turns it on and what takes it away.
pub struct Addon {
    pub link: String,
    pub name: SharedString,
    pub about: Option<SharedString>,
    brings: SharedString,
    facts: Vec<(&'static str, SharedString)>,
    holds_key: bool,
    icons: Vec<String>,
    on: Entity<Switch>,
    copy: Entity<GlassButton>,
    setup: Option<Entity<GlassButton>>,
    remove: Entity<GlassButton>,
    /// Where its row is seen.
    place: Spot,
}

impl Own for Addon {
    fn key(&self) -> &str {
        &self.link
    }

    fn spot(&self) -> &Spot {
        &self.place
    }
}

fn word(brings: Brings) -> &'static str {
    match brings {
        Brings::Sources => t("Sources"),
        Brings::Subtitles => t("Subtitles"),
        Brings::Catalogs => t("Lists"),
        Brings::Details => t("Details"),
    }
}

fn kind(name: &str) -> SharedString {
    match name {
        "movie" => t("Films").into(),
        "series" => t("Shows").into(),
        "anime" => t("Anime").into(),
        other => {
            let mut letters = other.chars();
            letters
                .next()
                .map(|first| first.to_uppercase().chain(letters).collect::<String>())
                .unwrap_or_default()
                .into()
        }
    }
}

/// Reads again which there are.
pub fn list(settings: &mut Settings, window: &mut Window, cx: &mut Context<Settings>) {
    let installed = settings.store.read(cx).backend.core.addons();
    let mut before = std::mem::take(&mut settings.addons.all);
    let all = installed.into_iter().map(|addon| {
        if let Some(at) = before.iter().position(|known| known.link == addon.manifest_url) {
            return before.swap_remove(at);
        }
        let (link, manifest) = (addon.manifest_url, addon.manifest);
        let name = SharedString::from(manifest.name.clone());
        let on = switch(!addon.disabled, name.clone(), cx);
        let own = link.clone();
        cx.subscribe(&on, move |settings, _, ValueChanged(on): &ValueChanged<bool>, cx| {
            if let Err(error) = settings.store.read(cx).backend.core.addon_set_disabled(&own, !on) {
                tracing::error!("the add-on was not changed: {error}");
            }
            cx.notify();
        })
        .detach();
        let own = link.clone();
        let copy = button(
            |cx| GlassButton::title(t("Copy Link"), cx).with_symbol(Symbol::COPY).size(GlassButtonSize::Small),
            window,
            cx,
            move |settings: &mut Settings, _, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(own.clone()));
                if let Some(addon) = settings.addons.all.iter().find(|addon| addon.link == own) {
                    addon.copy.clone().update(cx, |copy, cx| copy.tell(t("Copied"), cx));
                }
            },
        );
        let setup = addons::setup(&link, &manifest).map(|page| {
            let new = |cx: &mut Context<GlassButton>| {
                GlassButton::title(t("Set Up"), cx).with_symbol(symbols::GEAR).size(GlassButtonSize::Small)
            };
            button(new, window, cx, move |_: &mut Settings, _, cx| cx.open_url(&page))
        });
        let own = link.clone();
        let label = say!("Remove {name}"; name = name);
        let remove = button(
            |cx| GlassButton::symbol(Symbol::TRASH, label, cx).size(GlassButtonSize::Small),
            window,
            cx,
            move |settings: &mut Settings, window, cx| {
                if let Err(error) = settings.store.read(cx).backend.core.clone().addon_remove(&own) {
                    tracing::error!("the add-on was not removed: {error}");
                }
                list(settings, window, cx);
            },
        );
        let words = |all: Vec<SharedString>| SharedString::from(words::joined(&all, words::comma()));
        let brings = words(addons::brings(&manifest).into_iter().map(|brings| word(brings).into()).collect());
        let mut shelves: Vec<SharedString> = Vec::new();
        for shelf in &manifest.catalogs {
            let name = SharedString::from(shelf.name.clone().unwrap_or_else(|| shelf.id.clone()));
            if !shelves.contains(&name) {
                shelves.push(name);
            }
        }
        let facts = [
            (t("For"), words(manifest.types.iter().map(|name| kind(name)).collect())),
            (t("Lists"), words(shelves)),
            (t("Address"), addons::host(&link).unwrap_or_default().into()),
            (t("Version"), manifest.version.clone().into()),
        ];
        Addon {
            name,
            about: manifest
                .description
                .as_deref()
                .map(str::trim)
                .filter(|text| !text.is_empty())
                .map(|text| text.to_owned().into()),
            brings,
            facts: facts.into_iter().filter(|(_, fact)| !fact.is_empty()).collect(),
            holds_key: addons::holds_key(&link),
            icons: addons::icons(&link, &manifest),
            on,
            copy,
            setup,
            remove,
            place: Rc::default(),
            link,
        }
    });
    let all: Vec<_> = all.collect();
    settings.addons.all = all;
    cx.notify();
}

/// Writes down the order they are in now.
pub fn keep(settings: &Settings, cx: &App) {
    let links: Vec<_> = settings.addons.all.iter().map(|addon| addon.link.clone()).collect();
    if let Err(error) = addons::order(&settings.store.read(cx).backend.core, &links) {
        tracing::error!("the order was not kept: {error}");
    }
}

/// The picture of an add-on, or a piece of a puzzle.
fn icon(addon: &Addon, store: &Entity<Store>, window: &mut Window, cx: &mut App) -> impl IntoElement + use<> {
    let side = (ICON * window.scale_factor()).round() as u32;
    let shown = store.update(cx, |store, cx| store.first_picture(&addon.icons, Fit::Icon { side }, cx));
    let is_missing = matches!(shown, Shown::Missing);
    div()
        .relative()
        .flex_none()
        .size(px(ICON))
        .child(
            canvas(
                |_, _, _| {},
                move |bounds, (), window, cx| {
                    let whole = rect(0.0, 0.0, ICON.into(), ICON.into());
                    let tile = Layer::new();
                    tile.set_frame(whole);
                    tile.set_corner_radius(8.0);
                    tile.set_corner_curve(CornerCurve::Continuous);
                    tile.set_masks_to_bounds(true);
                    tile.set_background(DynamicColor::TERTIARY_SYSTEM_FILL.resolve(appearance(window, cx)));
                    if let Shown::Ready { data, since } = shown {
                        let come = arrived(since, cx.background_executor().now());
                        let picture = Layer::new();
                        picture.set_frame(whole);
                        picture.set_contents(Contents::Image { data, tint: None });
                        picture.set_opacity(come);
                        tile.add_sublayer(&picture);
                        if come < 1.0 {
                            window.request_animation_frame();
                        }
                    }
                    uiui::paint(&tile, bounds.origin, window.content_mask().bounds, window);
                },
            )
            .size_full(),
        )
        .when(is_missing, |view| {
            view.child(
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(symbols::PUZZLE.icon(17.0, DynamicColor::SECONDARY_LABEL)),
            )
        })
}

fn details(addon: &Addon, grips: f32, window: &mut Window, cx: &mut Context<Settings>) -> Div {
    let facts = addon.facts.iter().map(|(label, fact)| {
        let label = small(*label, window, cx).flex_none().w(px(96.0));
        div().flex().child(label).child(small(fact.clone(), window, cx).flex_1().min_w_0().text_color(color(
            DynamicColor::LABEL,
            window,
            cx,
        )))
    });
    let facts: Vec<_> = facts.collect();
    let key = addon
        .holds_key
        .then(|| small(t("The link has a key of yours in it. Whoever gets it can use your account."), window, cx));
    div()
        .pl(px(INSET + (GRIP + GAP) * grips + GAP + ICON))
        .pr(px(INSET))
        .pt(px(2.0))
        .pb(px(14.0))
        .flex()
        .flex_col()
        .gap(px(12.0))
        .children(addon.about.clone().map(|about| small(about, window, cx)))
        .child(div().flex().flex_col().gap(px(4.0)).children(facts))
        .children(key)
        .child(
            div()
                .pt(px(2.0))
                .flex()
                .items_center()
                .gap(px(8.0))
                .child(glass(&addon.copy, window, cx))
                .children(addon.setup.as_ref().map(|setup| glass(setup, window, cx)))
                .child(div().flex_1())
                .child(glass(&addon.remove, window, cx)),
        )
}

/// The card with all of them.
pub fn view(settings: &Settings, window: &mut Window, cx: &mut Context<Settings>) -> Option<Piece> {
    let order = &settings.addons;
    if order.all.is_empty() {
        return None;
    }
    let grips = order::grips(Which::Addons, order.all.len(), window, cx);
    let row = |addon: &Addon| {
        let row = Row {
            name: addon.name.clone(),
            about: Some(addon.brings.clone()),
            mark: Some(icon(addon, &settings.store, window, cx).into_any_element()),
            control: reach(&addon.on, window, cx).into_any_element(),
            high: 62.0,
        };
        order::row(Which::Addons, order, addon, row, |window, cx| details(addon, grips, window, cx), window, cx)
    };
    let rows: Vec<_> = order.all.iter().map(row).collect();
    let note = (rows.len() > 1).then(|| t("Drag them to change their order.").into());
    Some(order::card(Which::Addons, t("Installed"), order, rows, note, window, cx))
}
