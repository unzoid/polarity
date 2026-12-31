//! Lists the user makes and names: what the menus of titles say about them, and the dialog or tray that asks for a
//! name or for a list on Letterboxd.

use crate::bring::{explain, outcome};
use crate::design::{HEADLINE, button, color};
use crate::go::Go;
use crate::logos::letterboxd_picture;
use crate::spinner::SMALL;
use crate::steer::reach;
use crate::store::{Playlist, Store};
use crate::symbols;
use futures::StreamExt as _;
use futures::channel::mpsc;
use gpui::{App, Context, Div, Entity, EventEmitter, Focusable as _, SharedString, Task, Window, div, prelude::*, px};
use polarity_backend::import::Brought;
use polarity_backend::say;
use polarity_backend::title::Title;
use polarity_backend::words::t;
use std::collections::HashSet;
use std::rc::Rc;
use uiui::colors::DynamicColor;
use uiui::flow::flow;
use uiui::letters::morph;
use uiui::{
    Dialog, DialogAction, DialogContent, GlassButton, GlassButtonSize, Menu, MenuItem, Symbol, TextField,
    TextFieldEvent, Tray,
};

/// What a name is for.
#[derive(Clone, Debug)]
pub enum Naming {
    /// A new list, with these titles on it. Each is kept by the id beside it.
    New(Vec<(Rc<Title>, String)>),
    Again {
        list: String,
        name: SharedString,
    },
}

const INTO: &str = "into ";
pub const NEW: &str = "new playlist";

/// What My List is called among them.
pub const KEEP: &str = "keep";

fn has(list: &Playlist, id: &str) -> bool {
    list.entries.iter().any(|entry| entry.title.id == id)
}

/// Whether the user put the title somewhere.
pub fn is_on_any(store: &Store, id: &str) -> bool {
    store.backend.is_kept(id) || store.playlists().iter().any(|list| has(list, id))
}

/// The lists of the user for a title that is kept by `id`. Those it is on have a mark.
fn own(store: &Store, id: &str) -> Vec<MenuItem> {
    store
        .playlists()
        .iter()
        .map(|list| {
            MenuItem::new(format!("{INTO}{}", list.id), list.name.clone())
                .picture(store.covers.of(&list.id))
                .checked(has(list, id))
        })
        .collect()
}

fn new() -> MenuItem {
    MenuItem::new(NEW, t("New Playlist…")).symbol(Symbol::PLUS)
}

/// Everything a title can be put on.
pub fn menu(store: &Store, id: &str) -> Menu {
    let kept = MenuItem::new(KEEP, t("My List")).picture(store.covers.of(KEEP)).checked(store.backend.is_kept(id));
    Menu::new().section(std::iter::once(kept).chain(own(store, id))).section([new()])
}

/// The menu item for the playlists of a title.
pub fn item(store: &Store, id: &str) -> MenuItem {
    let lists = own(store, id);
    let menu = if lists.is_empty() { Menu::new() } else { Menu::new().section(lists) };
    MenuItem::new("playlists", t("Add to Playlist")).symbol(symbols::LIST).submenu(menu.section([new()]))
}

/// Does what was chosen among those. Returns whether `act` was one of them.
pub fn act(act: &str, title: &Rc<Title>, id: &str, store: &Entity<Store>, cx: &mut App) -> bool {
    if act == NEW {
        store.update(cx, |_, cx| cx.emit(Go::Name(Naming::New(vec![(title.clone(), id.to_owned())]))));
    } else if let Some(list) = act.strip_prefix(INTO) {
        store.update(cx, |store, cx| {
            store.backend.toggle_in_playlist(list, title, id);
            store.refresh_own(cx);
        });
    } else {
        return false;
    }
    true
}

pub fn is_about_lists(act: &str) -> bool {
    act == NEW || act.starts_with(INTO)
}

/// Where several titles can be put at once. Those they are all on have a mark.
pub fn menu_for(titles: &[(Rc<Title>, String)], store: &Store) -> Menu {
    let all_are = |is_on: &dyn Fn(&str) -> bool| !titles.is_empty() && titles.iter().all(|(_, id)| is_on(id));
    let kept = MenuItem::new(KEEP, t("My List"))
        .picture(store.covers.of(KEEP))
        .checked(all_are(&|id| store.backend.is_kept(id)));
    let own = store.playlists().iter().map(|list| {
        MenuItem::new(format!("{INTO}{}", list.id), list.name.clone())
            .picture(store.covers.of(&list.id))
            .checked(all_are(&|id| has(list, id)))
    });
    Menu::new().section(std::iter::once(kept).chain(own)).section([new()])
}

/// Puts them where was chosen, and tells whether any was not there yet. None is taken off again by that.
pub fn put(act: &str, titles: Vec<(Rc<Title>, String)>, store: &Entity<Store>, cx: &mut App) -> bool {
    if act == NEW {
        store.update(cx, |_, cx| cx.emit(Go::Name(Naming::New(titles))));
        return false;
    }
    let list = act.strip_prefix(INTO).unwrap_or(KEEP);
    let is_new = {
        let store = store.read(cx);
        let known = store.playlists().iter().find(|known| known.id == list);
        titles.iter().any(|(_, id)| known.map_or_else(|| !store.backend.is_kept(id), |known| !has(known, id)))
    };
    store.update(cx, |store, cx| {
        if let Some(list) = act.strip_prefix(INTO) {
            let titles: Vec<_> = titles.iter().map(|(title, id)| (&**title, id.as_str())).collect();
            store.backend.add_to_playlist(list, &titles);
        } else {
            // The one that was added last is shown first.
            for (title, id) in titles.iter().rev().filter(|(_, id)| !store.backend.is_kept(id)) {
                store.backend.toggle_planned(title, id);
            }
        }
        store.refresh_own(cx);
    });
    is_new
}

/// What the dialog about a list says to the window.
pub enum Named {
    /// It asks for something else now.
    Turned,
    /// There is nothing more to ask.
    Done,
    /// The same, and there is a new list with what was chosen for it.
    Made,
    /// A list came from elsewhere, and all of it was found.
    Brought(String),
}

/// What it asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    Name,
    /// The link of a list on Letterboxd.
    Link,
    /// Its titles are looked up.
    Looking,
    /// It is here, but for some titles.
    Missing,
}

/// Asks for the name of a list, or where to get one.
pub struct Name {
    naming: Naming,
    step: Step,
    name: Entity<TextField>,
    link: Entity<TextField>,
    store: Entity<Store>,
    /// What went wrong, or came of it.
    told: Option<SharedString>,
    /// How many titles were looked up, and of how many.
    far: Option<(usize, usize)>,
    /// Whether something is written.
    can_go_on: bool,
    work: Option<Task<()>>,
    /// What it has when it is a tray, which a dialog brings itself.
    tray: Option<Own>,
}

/// The buttons of a tray, and whether the field of a new step still has to get the focus.
struct Own {
    close: Entity<GlassButton>,
    create: Entity<GlassButton>,
    elsewhere: Entity<GlassButton>,
    import: Entity<GlassButton>,
    ok: Entity<GlassButton>,
    is_fresh: bool,
}

impl EventEmitter<Named> for Name {}

const HEIGHT: f32 = 36.0;
const WIDTH: f32 = 360.0;
const INSET: f32 = 24.0;
const DONE: &str = "name done";
const FROM_ELSEWHERE: &str = "name elsewhere";
const LOOK_UP: &str = "name look up";
const CANCEL: &str = "name cancel";

impl Name {
    pub fn new(naming: Naming, store: Entity<Store>, cx: &mut Context<Self>) -> Self {
        let before = match &naming {
            Naming::New(_) => SharedString::default(),
            Naming::Again { name, .. } => name.clone(),
        };
        let can_go_on = !before.trim().is_empty();
        let name = cx.new(|cx| TextField::new(t("Name"), cx));
        name.update(cx, |field, cx| {
            field.set_text(before, cx);
            field.select_all(cx);
        });
        let link = cx.new(|cx| TextField::new("letterboxd.com/…/list/…", cx));
        for field in [&name, &link] {
            cx.subscribe(field, |name, _, event: &TextFieldEvent, cx| {
                if *event == TextFieldEvent::Changed {
                    name.look(cx);
                }
            })
            .detach();
        }
        Self { naming, step: Step::Name, name, link, store, told: None, far: None, can_go_on, work: None, tray: None }
    }

    /// Asks for the name of a new list on a tray, which brings its own buttons.
    pub fn in_tray(store: Entity<Store>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let wide = |title: &'static str, prominent: bool| {
            move |cx: &mut Context<GlassButton>| {
                let button = GlassButton::title(title, cx).wide();
                if prominent { button.prominent() } else { button.bare() }
            }
        };
        let tray = Own {
            close: button(
                |cx| GlassButton::symbol(Symbol::XMARK, t("Close"), cx).size(GlassButtonSize::Small),
                window,
                cx,
                |_, _, cx| cx.emit(Named::Done),
            ),
            create: button(wide(t("Create"), true), window, cx, |name: &mut Self, window, cx| {
                name.act(DONE, window, cx)
            }),
            elsewhere: button(
                |cx| {
                    let button = GlassButton::title(t("Import from Letterboxd…"), cx).wide().bare();
                    match letterboxd_picture(11, cx) {
                        Some(logo) => button.with_picture(logo),
                        None => button,
                    }
                },
                window,
                cx,
                |name: &mut Self, window, cx| {
                    name.act(FROM_ELSEWHERE, window, cx);
                },
            ),
            import: button(wide(t("Import"), true), window, cx, |name: &mut Self, window, cx| {
                name.act(LOOK_UP, window, cx);
            }),
            ok: button(wide(t("OK"), true), window, cx, |_, _, cx| cx.emit(Named::Done)),
            is_fresh: true,
        };
        let own = Self { tray: Some(tray), ..Self::new(Naming::New(Vec::new()), store, cx) };
        for field in [&own.name, &own.link] {
            cx.subscribe_in(field, window, |name, _, event: &TextFieldEvent, window, cx| match event {
                TextFieldEvent::Submitted if name.can_go_on => {
                    name.act(if name.step == Step::Name { DONE } else { LOOK_UP }, window, cx);
                }
                TextFieldEvent::Cancelled => cx.emit(Named::Done),
                _ => {}
            })
            .detach();
        }
        own
    }

    pub fn tray(own: &Entity<Self>, cx: &App) -> Tray {
        let focus = own.read(cx).name.focus_handle(cx);
        Tray::new(own.clone(), t("New Playlist"), px(WIDTH)).focus(focus)
    }

    fn written(&self, cx: &App) -> String {
        let field = if self.step == Step::Name { &self.name } else { &self.link };
        field.read(cx).text().trim().to_owned()
    }

    fn look(&mut self, cx: &mut Context<Self>) {
        let can_go_on = !self.written(cx).is_empty();
        // What was wrong with a link is not true of another one.
        let had_told = self.told.take().is_some();
        if std::mem::replace(&mut self.can_go_on, can_go_on) != can_go_on || had_told {
            self.tell(cx);
        }
    }

    fn turn(&mut self, step: Step, told: Option<SharedString>, cx: &mut Context<Self>) {
        (self.step, self.told) = (step, told);
        self.can_go_on = !self.written(cx).is_empty();
        if let Some(tray) = &mut self.tray {
            tray.is_fresh = true;
        }
        self.tell(cx);
    }

    /// Shows what changed: a tray draws it again, a dialog is turned by the window.
    fn tell(&mut self, cx: &mut Context<Self>) {
        cx.notify();
        if self.tray.is_none() {
            cx.emit(Named::Turned);
        }
    }

    /// Does what was chosen on the dialog.
    pub fn act(&mut self, act: &str, window: &mut Window, cx: &mut Context<Self>) {
        match act {
            DONE => {
                let name = self.written(cx);
                let naming = self.naming.clone();
                self.store.update(cx, |store, cx| {
                    match &naming {
                        Naming::New(titles) => {
                            let titles: Vec<_> = titles.iter().map(|(title, id)| (&**title, id.as_str())).collect();
                            store.backend.new_playlist(&name, &titles);
                        }
                        Naming::Again { list, .. } => {
                            if let Err(error) = store.backend.core.playlist_rename(list, &name) {
                                tracing::error!("the playlist has its old name: {error}");
                            }
                        }
                    }
                    store.refresh_own(cx);
                });
                cx.emit(if matches!(naming, Naming::New(_)) { Named::Made } else { Named::Done });
            }
            FROM_ELSEWHERE => self.turn(Step::Link, None, cx),
            LOOK_UP => self.look_up(window, cx),
            _ => cx.emit(Named::Done),
        }
    }

    fn look_up(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let link = self.written(cx);
        let backend = self.store.read(cx).backend.clone();
        let before: HashSet<_> = self.store.read(cx).playlists().iter().map(|list| list.id.clone()).collect();
        let (tells, mut told) = mpsc::unbounded();
        let work =
            backend.spawn(backend.clone().import_list(link, move |done, all| drop(tells.unbounded_send((done, all)))));
        self.far = None;
        self.turn(Step::Looking, None, cx);
        self.work = Some(cx.spawn_in(window, async move |name, cx| {
            while let Some(far) = told.next().await {
                let told = name.update(cx, |name, cx| {
                    name.far = Some(far);
                    cx.notify();
                });
                if told.is_err() {
                    return;
                }
            }
            let Ok(answer) = work.await else { return };
            name.update(cx, |name, cx| match answer {
                Ok(brought) => {
                    name.store.update(cx, Store::refresh_own);
                    name.arrive(&brought, &before, cx);
                }
                Err(problem) => name.turn(Step::Link, Some(explain(problem)), cx),
            })
            .ok();
        }));
    }

    fn arrive(&mut self, brought: &Brought, before: &HashSet<String>, cx: &mut Context<Self>) {
        let store = self.store.read(cx);
        let new = store.playlists().iter().find(|list| !before.contains(&list.id)).map(|list| list.id.clone());
        match new {
            Some(new) if brought.missing.is_empty() => cx.emit(Named::Brought(new)),
            _ => self.turn(Step::Missing, Some(outcome(brought).into()), cx),
        }
    }

    pub fn dialog(own: &Entity<Self>, cx: &App) -> Dialog {
        let Self { naming, step, name, link, told, can_go_on, .. } = own.read(cx);
        let cancel = DialogAction::new(CANCEL, t("Cancel")).cancels();
        let main = |id: &'static str, label: &'static str| {
            let action = DialogAction::new(id, label).preferred();
            if *can_go_on { action } else { action.disabled() }
        };
        let content = |field: Option<&Entity<TextField>>| {
            let content = DialogContent::new(own.clone(), px(HEIGHT));
            Some(match field {
                Some(field) => content.focus(field.focus_handle(cx)),
                None => content,
            })
        };
        let about = || t("The link to a list that everybody can see. It becomes a playlist.").into();
        match (step, naming) {
            (Step::Name, Naming::New(titles)) => {
                let mut actions = vec![cancel, main(DONE, t("Create"))];
                // A list from elsewhere has titles of its own.
                if titles.is_empty() {
                    let action = DialogAction::new(FROM_ELSEWHERE, t("Import from Letterboxd…")).keeps_open();
                    actions.push(DialogAction { picture: letterboxd_picture(11, cx), ..action });
                }
                let title = t("New Playlist").into();
                Dialog { title, actions, content: content(Some(name)), ..Dialog::default() }
            }
            (Step::Name, Naming::Again { .. }) => Dialog {
                title: t("Rename Playlist").into(),
                actions: vec![cancel, main(DONE, t("Rename"))],
                content: content(Some(name)),
                ..Dialog::default()
            },
            (Step::Link, _) => Dialog {
                picture: letterboxd_picture(18, cx),
                title: t("Import from Letterboxd").into(),
                message: told.clone().unwrap_or_else(about),
                actions: vec![cancel, main(LOOK_UP, t("Import")).keeps_open()],
                content: content(Some(link)),
                ..Dialog::default()
            },
            (Step::Looking, _) => Dialog {
                picture: letterboxd_picture(18, cx),
                title: t("Import from Letterboxd").into(),
                message: about(),
                actions: vec![cancel, main(LOOK_UP, t("Import")).disabled()],
                content: content(None),
                ..Dialog::default()
            },
            (Step::Missing, _) => Dialog {
                picture: letterboxd_picture(18, cx),
                title: t("Import from Letterboxd").into(),
                message: told.clone().unwrap_or_default(),
                actions: vec![DialogAction::new(CANCEL, t("OK")).preferred().cancels()],
                ..Dialog::default()
            },
        }
    }
}

impl Name {
    /// The field, or how far the titles of a list were looked up.
    fn content(&self, window: &Window, cx: &App) -> impl IntoElement + use<> {
        let content = match self.step {
            Step::Name => ("name", self.name.clone().into_any_element()),
            Step::Link => ("link", self.link.clone().into_any_element()),
            Step::Looking | Step::Missing => {
                let words = match self.far {
                    Some((done, all)) => say!("{done} of {all} looked up"; done = done, all = all),
                    None => t("One moment…").to_owned(),
                };
                let row = div()
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .gap(px(10.0))
                    .text_size(px(15.0))
                    .child(SMALL.sized(18.0, color(DynamicColor::SECONDARY_LABEL, window, cx)))
                    .child(words);
                ("looking", row.into_any_element())
            }
        };
        flow("name of a list").size_full().keeps_size().item(content.0, div().w_full().h(px(HEIGHT)).child(content.1))
    }

    /// All of a tray: its title, what it asks for and what can be done.
    fn on_tray(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<Div> {
        let (step, can_go_on, told) = (self.step, self.can_go_on, self.told.clone());
        if std::mem::take(&mut self.tray.as_mut()?.is_fresh) {
            let field = if step == Step::Name { &self.name } else { &self.link };
            window.focus(&field.focus_handle(cx), cx);
        }
        let tray = self.tray.as_ref()?;
        let about = || SharedString::from(t("The link to a list that everybody can see. It becomes a playlist."));
        let (key, words, buttons) = match step {
            Step::Name => ("name", None, vec![("create", &tray.create), ("elsewhere", &tray.elsewhere)]),
            Step::Link | Step::Looking => {
                ("link", Some(told.clone().unwrap_or_else(about)), vec![("import", &tray.import)])
            }
            Step::Missing => ("missing", told.clone(), vec![("ok", &tray.ok)]),
        };
        tray.create.update(cx, |button, cx| button.set_enabled(can_go_on, cx));
        tray.import.update(cx, |button, cx| button.set_enabled(can_go_on && step == Step::Link, cx));
        let title = if step == Step::Name { t("New Playlist") } else { t("Import from Letterboxd") };
        let secondary = color(DynamicColor::SECONDARY_LABEL, window, cx);
        let words = words
            .map(|words| div().w_full().text_size(px(15.0)).line_height(px(21.0)).text_color(secondary).child(words));
        let buttons: Vec<_> =
            buttons.into_iter().map(|(key, button)| (key, reach(button, window, cx).w_full())).collect();
        let close = reach(&tray.close, window, cx);
        let field = (step != Step::Missing).then(|| div().w_full().h(px(HEIGHT)).child(self.content(window, cx)));
        let body = div().w_full().flex().flex_col().gap(px(12.0)).children(words).children(field);
        let head = div()
            .relative()
            .w_full()
            .h(px(34.0))
            .child(div().absolute().left_0().top(px(6.0)).child(morph("title", title).style(HEADLINE)))
            .child(div().absolute().right_0().top_0().child(close));
        let actions = flow("actions").keeps_size().w_full().gap(px(8.0)).pt(px(20.0)).items(buttons);
        let step = flow("step").keeps_size().w_full().pt(px(12.0)).item(key, body);
        Some(div().w_full().p(px(INSET)).flex().flex_col().child(head).child(step).child(actions))
    }
}

impl Render for Name {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        match self.on_tray(window, cx) {
            Some(tray) => tray.into_any_element(),
            None => self.content(window, cx).into_any_element(),
        }
    }
}
