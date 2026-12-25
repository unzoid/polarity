//! The rows of the first page: which of them are there, in which order, and what they are called.

use crate::form::{INSET, Piece, small, switch};
use crate::order::{self, GAP, GRIP, Ordered, Own, Row, Spot, Which};
use crate::page::HOME;
use crate::settings::Settings;
use crate::steer::reach;
use gpui::{Context, Div, Entity, Window, div, prelude::*, px};
use polarity_backend::memory::arranged;
use polarity_backend::words::t;
use uiui::{Switch, TextField, TextFieldEvent, ValueChanged};

/// The row whose switch is a setting that other apps know as well.
pub const GOING: &str = "going";

pub struct HomeRow {
    id: &'static str,
    title: &'static str,
    on: Entity<Switch>,
    name: Entity<TextField>,
    place: Spot,
}

impl Own for HomeRow {
    fn key(&self) -> &str {
        self.id
    }

    fn spot(&self) -> &Spot {
        &self.place
    }
}

pub struct HomeRows;

impl HomeRows {
    pub fn list(settings: &Settings, window: &mut Window, cx: &mut Context<Settings>) -> Ordered<HomeRow> {
        let ids = HOME.map(|(id, _)| id);
        let own = settings.store.read(cx).backend.with_memory(|memory| memory.home.clone());
        let shows_going = settings.shows_going();
        let rows = arranged(&ids, &own).into_iter().filter_map(|row| {
            let (id, title) = HOME.into_iter().find(|(id, _)| *id == row.id)?;
            let title = t(title);
            let is_on = if id == GOING { shows_going } else { !row.is_hidden };
            let on = switch(is_on, title, cx);
            cx.subscribe(&on, move |settings, _, ValueChanged(on): &ValueChanged<bool>, cx| {
                if id == GOING {
                    settings.show_going(*on, cx);
                }
                Self::keep(settings, cx);
            })
            .detach();
            let name = cx.new(|cx| TextField::new(title, cx));
            name.update(cx, |field, cx| field.set_text(row.name.as_deref().unwrap_or_default(), cx));
            cx.subscribe_in(&name, window, |settings, _, event: &TextFieldEvent, _, cx| {
                if matches!(event, TextFieldEvent::Changed) {
                    Self::keep(settings, cx);
                    cx.notify();
                }
            })
            .detach();
            Some(HomeRow { id, title, on, name, place: Spot::default() })
        });
        Ordered::of(rows.collect())
    }

    /// Writes down how they are now.
    pub fn keep(settings: &Settings, cx: &mut Context<Settings>) {
        let rows = settings.home_rows.all.iter().map(|row| {
            let name = row.name.read(cx).text().trim().to_owned();
            polarity_backend::memory::HomeRow {
                id: row.id.to_owned(),
                name: Some(name).filter(|name| !name.is_empty() && name != row.title),
                is_hidden: row.id != GOING && !row.on.read(cx).is_on(),
            }
        });
        let rows: Vec<_> = rows.collect();
        settings.remember(|memory| memory.home = rows, cx);
    }

    pub fn view(settings: &Settings, window: &mut Window, cx: &mut Context<Settings>) -> Piece {
        let order = &settings.home_rows;
        let shows_anime = settings.store.read(cx).backend.with_memory(|memory| memory.shows_anime);
        let (own, gone): (Vec<_>, Vec<_>) =
            order.all.iter().partition(|row| shows_anime || !row.id.starts_with("anime"));
        gone.iter().for_each(|row| row.place.set(Default::default()));
        let row = |own: &HomeRow| {
            let name = own.name.read(cx).text().trim().to_owned();
            let is_named = !name.is_empty() && name != own.title;
            let row = Row {
                name: if is_named { name.into() } else { own.title.into() },
                about: is_named.then(|| own.title.into()),
                mark: None,
                control: reach(&own.on, window, cx).into_any_element(),
                high: 52.0,
            };
            order::row(Which::Home, order, own, row, |window, cx| Self::details(own, window, cx), window, cx)
        };
        let rows: Vec<_> = own.into_iter().map(row).collect();
        let note = Some(t("Drag them to change their order. Open one to give it another name.").into());
        order::card(Which::Home, t("Rows on Home"), order, rows, note, window, cx)
    }

    fn details(row: &HomeRow, window: &mut Window, cx: &mut Context<Settings>) -> Div {
        div()
            .pl(px(INSET + GRIP + GAP))
            .pr(px(INSET))
            .pt(px(2.0))
            .pb(px(14.0))
            .flex()
            .items_center()
            .gap(px(GAP))
            .child(small(t("Name"), window, cx).flex_none())
            .child(div().flex_1().min_w_0().child(reach(&row.name, window, cx)))
    }

    pub fn names() -> impl Iterator<Item = &'static str> {
        std::iter::once(t("Rows on Home")).chain(HOME.map(|(_, title)| t(title)))
    }
}
