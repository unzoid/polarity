//! The window: the bar at its top, the page below it, and what opens over both.

use crate::avatar::avatar;
use crate::bin::{Bin, Emptied, Throw};
use crate::board::Letter;
use crate::brand::WORDMARK;
use crate::browse::{Browse, Leave};
use crate::card::{Origin, zoom_of};
use crate::categories::{self, Categories};
use crate::costs::Costs;
use crate::design::{BAR, Grid, PAGE_TITLE, SHEET_EDGE, appearance, color, glide, heading, sheet};
use crate::detail::{Close, Detail, Wish};
use crate::dial::{self, Stand};
use crate::downloads;
use crate::faces::Carried;
use crate::friends::{self, Friends, Joins, People};
use crate::glow::Glow;
use crate::go::{Go, Watch};
use crate::keys::{self, Act, Group};
use crate::library_page::Library;
use crate::login::{self, Login};
use crate::news::{News, Told};
use crate::opinion::{Done, Opinion};
use crate::pad::{self, Does, Place};
use crate::page::{Page, Tab};
use crate::party::{self, Given, Leave as Leaves, Room, Together};
use crate::pen::{self, Pen, Put};
use crate::person::{self, Portrait};
use crate::player::{Arrived, Closed, Gone, Player};
use crate::playlists::{self, Name, Named, Naming};
use crate::preheat::{self, ActiveLayer, FrameContext, PreheatOverlay};
use crate::quiet::{TOOL, is_lit, tool_bare, tool_with};
use crate::search::{Again, Search, Wrote};
use crate::settings::{self, Settings};
use crate::shelf::Entry;
use crate::store::{Arrival, Store};
use crate::update::{self, Updating};
use crate::viewer::{self, Form};
use crate::who::{Said, Who};
use crate::{home, symbols, title_bar, tv};
use gpui::{
    AnyView, Context, ElementId, Entity, FocusHandle, Focusable, InputEvent as _, KeyDownEvent, MouseButton,
    NavigationDirection, Pixels, Point, SharedString, Task, Window, canvas, div, prelude::*, px,
};
use polarity_backend::addons;
use polarity_backend::backend::Backend;
use polarity_backend::channel::OWN;
use polarity_backend::downloads::{Download, State, fraction};
use polarity_backend::files;
use polarity_backend::household::Viewer;
use polarity_backend::library::Progress;
use polarity_backend::link::Link;
use polarity_backend::marks::Part;
use polarity_backend::memory;
use polarity_backend::party::Media;
use polarity_backend::say;
use polarity_backend::title::{Kind, Person, Title};
use polarity_backend::updates::Then;
use polarity_backend::words::t;
use polarity_backend::youtube;
use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::mpsc::UnboundedReceiver;
use uiui::animation::{Animated, Spring, ease};
use uiui::color::Color;
use uiui::colors::DynamicColor;
use uiui::filter::Filter;
use uiui::flow::{CROSSES, crossing, flow};
use uiui::geometry::{point, rect};
use uiui::glass::Appearance;
use uiui::layer::{BackdropLayer, Contents, Layer};
use uiui::{
    Dialog, DialogAction, GlassPanel, GlassTabs, Menu, MenuItem, Presentation, PresentationHost, PresentationResult,
    Symbol, TextField, TextFieldEvent, TextFieldStyle, ValueChanged, Zoom,
};

/// How long the bar shows that a download is here.
const FETCHED: Duration = Duration::from_millis(2200);
/// How long a search waits for the next letter.
const TYPING: Duration = Duration::from_millis(260);
const FIELD: f32 = 300.0;
/// From the left end of the field to where its words may begin.
const WORDS: f32 = 20.0;
/// From the edge of a television to the profile, whose picture ends where the page does.
const TV_INSET: f32 = 32.0;
/// How many letters of the name of an add-on are shown to somebody who has to decide.
const LONGEST_NAME: usize = 60;
/// How many titles can lie on each other. Another one takes the place of the last.
const DEEPEST: usize = 4;
/// What becomes of what was here before somebody signed in.
const TAKE_IT: &str = "take it along";
const WATCH_IT: &str = "watch the link";
const BROWSE_IT: &str = "browse the link";
const GET_IT: &str = "get yt-dlp";
const FOR_ALL: &str = "watch it with all";
const JUST_ME: &str = "watch it alone";
const ADD_IT: &str = "add the add-on";

/// The face of whoever was chosen, on its way into the bar.
struct Flown {
    avatar: &'static str,
    from: gpui::Bounds<Pixels>,
    /// Across, and down with its size, which is there a little earlier. That makes a bow.
    ways: [Animated; 2],
    at: Option<Instant>,
    /// The page it was on is still there.
    is_early: bool,
}

pub struct Shell {
    store: Entity<Store>,
    host: Entity<PresentationHost>,
    /// The keyboard on the screen, while somebody writes with a controller.
    pen: Option<Entity<Pen>>,
    together: Entity<Together>,
    people: Option<Entity<People>>,
    /// The sheet of the watch party, while it is open.
    room: Option<gpui::WeakEntity<Room>>,
    friends: Option<gpui::WeakEntity<Friends>>,
    /// In-flight catalog lookup for following what the watch party put on.
    party_going: Option<Task<()>>,
    /// Video opened from `go_together` into `Detail`/`Sources` before playback begins; if cancelled, mark away.
    party_pending_video: Option<String>,
    /// True while an async `if_allowed` check is launching playback for a pending watch-party video.
    party_starting: bool,
    focus: FocusHandle,
    /// It is there while the window is hidden.
    #[cfg(windows)]
    tray: Option<crate::tray::Tray>,
    tabs: Entity<GlassTabs>,
    /// What they lead to.
    shown_tabs: Vec<Tab>,
    field: Entity<TextField>,
    /// What the field lies on.
    glass: GlassPanel,
    tab: Tab,
    /// One for each tab but the last, which is the library; created on first visit.
    pages: [Option<Entity<Page>>; 4],
    library: Option<Entity<Library>>,
    /// Lists that were opened from a page, the last one on top.
    browsing: Vec<Entity<Browse>>,
    search: Option<Entity<Search>>,
    household_version: u64,
    searching: bool,
    /// How far the field has grown out of its icon.
    grown: Animated,
    grew: Option<Instant>,
    typing: Option<Task<()>>,
    /// The card whose menu is open.
    asked: Option<Entry>,
    /// The download that goes away if the user means it.
    dropping: Option<String>,
    /// The dialog that is open asks for a list.
    naming: Option<Entity<Name>>,
    /// The question whether something may go away.
    bin: Option<Entity<Bin>>,
    /// The categories of the page, while one is chosen.
    categories: Option<Entity<Categories>>,
    /// The address from a watch party that is asked about.
    offered: Option<Media>,
    /// What the user wants to watch while the party sees something else, and the card it comes from.
    wanted: Option<(Rc<Watch>, Option<SharedString>)>,
    /// What another program asked for, until somebody can see it.
    waiting: Option<Link>,
    /// The add-on from a link that is asked about.
    adding: Option<String>,
    /// What fills the window, and in which colors.
    drawn: Option<(ElementId, &'static str)>,
    /// They take the place of the page, and nothing on it is lost.
    settings: Option<Entity<Settings>>,
    /// What was to be played when somebody went to add an add-on.
    interrupted: Option<Rc<Title>>,
    player: Option<Entity<Player>>,
    /// One whose picture is still on its way back to the page.
    leaving: Option<Entity<Player>>,
    /// Asks who watches, and shows nothing else until somebody said so.
    who: Option<Entity<Who>>,
    flown: Option<Flown>,
    /// Where the face in the bar is.
    face: Rc<Cell<Option<gpui::Bounds<Pixels>>>>,
    /// Somebody signs in, and sees nothing else meanwhile.
    login: Option<Entity<Login>>,
    /// Somebody did since the app was opened.
    is_known: bool,
    /// Whose colours the window has.
    dressed: Option<String>,
    /// Somebody just signed in, and there may be something from before.
    offers: bool,
    /// What is new is told, or waits until nothing else is asked.
    news: Option<Entity<News>>,
    tells_news: bool,
    /// Asks about a newer version.
    updating: Option<Entity<Updating>>,
    /// Puts it in the place of this one.
    updates: Option<Task<()>>,
    /// Something lies over the page, or is on its way out.
    covered: bool,
    glow: Glow,
    /// The downloads that were on their way when the bar was drawn last, and when the last of them was here.
    fetching: Vec<String>,
    fetched: Option<Instant>,
    /// When the window opened.
    epoch: Instant,
    dims: Dims,
    /// What all this costs, if somebody wants to see it.
    costs: Option<Entity<Costs>>,
    /// Toggleable predictive preheat visual overlay HUD (`Ctrl+Alt+P` / `Cmd+Alt+P`).
    preheat_overlay: Option<Entity<PreheatOverlay>>,
    /// The profile and the search in the bar of a television, which the arrows go to.
    beside_tabs: [FocusHandle; 2],
}

impl Shell {
    pub fn new(
        backend: Arc<Backend>,
        pictures: Option<polarity_backend::pictures::Opening>,
        tab: Option<Tab>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let tab = tab.unwrap_or_else(|| Tab::first(&backend.core.settings().start_page));
        let store = cx.new(|cx| Store::new(backend, pictures, cx));
        let host = cx.new(PresentationHost::new);
        host.update(cx, |host, cx| host.set_safe_area(gpui::Edges { top: px(SHEET_EDGE), ..Default::default() }, cx));
        // Only the page one is on lies on glass.
        let shown_tabs = Tab::shown(store.read(cx).backend.with_memory(|memory| memory.shows_anime));
        let tab = if shown_tabs.contains(&tab) { tab } else { Tab::Home };
        let tabs = Self::tabs(&shown_tabs, tab, window, cx);
        let field = cx.new(|cx| TextField::new(t("Films, shows, anime"), cx).style(TextFieldStyle::Bare));
        cx.subscribe_in(&field, window, |shell, _, event: &TextFieldEvent, window, cx| match event {
            TextFieldEvent::Changed => shell.typed(false, cx),
            TextFieldEvent::Submitted => {
                shell.keep_words(cx);
                shell.typed(true, cx);
            }
            TextFieldEvent::Cancelled => shell.end_search(window, cx),
        })
        .detach();
        cx.subscribe_in(&host, window, |shell, _, result: &PresentationResult, window, cx| {
            let asked = shell.asked.take();
            if let Some(name) = shell.naming.clone() {
                return match result {
                    PresentationResult::Action(id) => name.update(cx, |name, cx| name.act(id, window, cx)),
                    PresentationResult::Cancelled => shell.naming = None,
                };
            }
            if let Some(news) = shell.news.clone().filter(|_| !shell.tells_news) {
                match result {
                    PresentationResult::Action(id) => news.update(cx, |news, cx| news.act(id, cx)),
                    PresentationResult::Cancelled => {
                        shell.news = None;
                        shell.offer(window, cx);
                    }
                }
                return;
            }
            if let Some(update) = shell.updating.clone() {
                match result {
                    PresentationResult::Action(id) => update.update(cx, |update, cx| update.act(id, cx)),
                    PresentationResult::Cancelled => shell.updating = None,
                }
                return;
            }
            match (result, asked) {
                (PresentationResult::Action(id), Some(entry)) => shell.act(id, &entry, window, cx),
                (PresentationResult::Action(id), _) if id == downloads::DROP_FOR_GOOD => shell.drop_download(cx),
                (PresentationResult::Action(id), None) if id == "settings" => {
                    shell.open_settings(settings::Part::default(), window, cx)
                }
                (PresentationResult::Action(id), None) if id == TAKE_IT => {
                    let store = shell.store.read(cx);
                    let work = store.backend.spawn(store.backend.clone().take_along());
                    let store = shell.store.clone();
                    cx.spawn(async move |_, cx| {
                        if let Ok(Err(words)) = work.await {
                            tracing::warn!("nothing came along: {words}");
                        }
                        store.update(cx, |store, cx| store.refresh_own(cx));
                    })
                    .detach();
                }
                (PresentationResult::Action(id), None) if id == WATCH_IT || id == GET_IT => {
                    if id == GET_IT {
                        youtube::agree();
                    }
                    if let Some(watch) = shell.offered.take().and_then(|media| Watch::link(&media)) {
                        shell.play(Rc::new(watch), None, window, cx);
                    }
                }
                (PresentationResult::Action(id), None) if id == BROWSE_IT => {
                    if let Some(url) = shell.offered.take().and_then(|media| media.url) {
                        cx.open_url(&url);
                    }
                }
                (PresentationResult::Action(id), None) if id == FOR_ALL || id == JUST_ME => {
                    if let Some((watch, card)) = shell.wanted.take() {
                        let video = watch.video.clone();
                        shell.together.update(cx, |together, _| {
                            if id == FOR_ALL { together.lead_to(video, None) } else { together.is_apart = true }
                        });
                        shell.launch(watch, card, window, cx);
                    }
                }
                (PresentationResult::Action(id), None) if id == ADD_IT => shell.add_addon(window, cx),
                (PresentationResult::Action(id), None) if id == "party" => shell.open_room(None, window, cx),
                (PresentationResult::Action(id), None) if id == "friends" => shell.open_friends(window, cx),
                (PresentationResult::Action(id), None) if id == "who" => shell.ask_who(true, window, cx),
                (PresentationResult::Action(id), None) if id == "sign in" => shell.sign_in(window, cx),
                (PresentationResult::Action(id), None) if id == "tv" => tv::set(!tv::is_on(cx), window, cx),
                (PresentationResult::Action(id), None) if id == "open" => shell.ask_for_file(window, cx),
                (PresentationResult::Action(id), None) if id == "update" => shell.restart(window, cx),
                (PresentationResult::Action(id), None) if id == "newer" => return shell.show_update(window, cx),
                _ => {}
            }
            shell.offer(window, cx);
        })
        .detach();
        cx.subscribe_in(&store, window, |shell, _, go: &Go, window, cx| shell.go(go, window, cx)).detach();
        cx.observe_in(&store, window, |shell, store, window, cx| {
            let hh_ver = store.read(cx).household_version;
            let hh_changed = hh_ver != shell.household_version;
            if hh_changed {
                shell.household_version = hh_ver;
                shell.meet(window, cx);
            }
            let is_film = shell.player.as_ref().is_some_and(|player| !player.read(cx).is_over_page());
            if is_film {
                return;
            }
            if !hh_changed && (shell.who.is_some() || shell.login.is_some()) {
                return;
            }
            if matches!(store.read(cx).newer, Some((_, Arrival::Offered))) {
                shell.offer(window, cx);
            }
            if shell.settings.is_none()
                && let Some(content) = shell.content()
            {
                gpui::App::notify(cx, content.entity_id());
            }
            cx.notify();
        })
        .detach();
        let own = cx.entity().downgrade();
        window.on_window_should_close(cx, move |window, cx| {
            own.update(cx, |shell, cx| {
                shell.save(window, cx);
                !shell.stay(window, cx)
            })
            .unwrap_or(true)
        });
        cx.observe(&host, |shell, _, cx| {
            shell.reconcile_party_pending(cx);
            cx.notify();
        })
        .detach();
        let mut pages: [Option<Entity<Page>>; 4] = [None, None, None, None];
        let mut library = None;
        if tab == Tab::Library {
            library = Some(cx.new(|cx| Library::new(store.clone(), &host, window, cx)));
        } else {
            pages[tab as usize] = Some(cx.new(|cx| Page::new(tab, store.clone(), cx)));
        }
        cx.observe_window_activation(window, |shell, window, cx| {
            let is_in_front = window.is_window_active();
            shell.store.update(cx, |store, _| store.is_in_front = is_in_front);
        })
        .detach();
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        cx.on_focus_lost(window, |shell, window, cx| {
            let front = || shell.player.as_ref().map_or_else(|| shell.focus.clone(), |player| player.read(cx).focus());
            let focus = window.focus_lost_restore_target(cx).unwrap_or_else(front);
            window.focus(&focus, cx);
        })
        .detach();
        cx.observe_window_bounds(window, |_, window, cx| tv::follow(window, cx)).detach();
        cx.observe_global::<tv::Tv>(|shell, cx| {
            let is_on = tv::is_on(cx);
            shell.store.read(cx).backend.remember(|memory| memory.is_tv = is_on);
            if let Some(search) = &shell.search {
                search.update(cx, |search, cx| search.show_letters(is_on, cx));
            }
            if is_on {
                shell.start_at_top(cx);
            }
            cx.notify();
        })
        .detach();
        if store.read(cx).backend.with_memory(|memory| memory.is_tv) {
            cx.defer_in(window, |_, window, cx| tv::set(true, window, cx));
        }
        cx.spawn_in(window, async move |shell, cx| {
            cx.background_executor().timer(Duration::from_millis(500)).await;
            shell
                .update_in(cx, |shell, window, cx| {
                    shell.ensure_people(window, cx);
                })
                .ok();
        })
        .detach();
        let together = cx.new(|cx| Together::new(store.clone(), cx));
        cx.observe_in(&together, window, |shell, together, window, cx| {
            if together.read(cx).party.is_none() {
                (shell.party_going, shell.party_pending_video, shell.party_starting) = (None, None, false);
            }
            let is_open = shell.is_room_open(cx);
            if let Some(words) = together.update(cx, |together, _| if is_open { None } else { together.over.take() }) {
                let dialog = Dialog {
                    title: t("The Watch Party Is Over").into(),
                    message: words,
                    actions: vec![DialogAction::new("ok", t("OK")).preferred()],
                    ..Dialog::default()
                };
                shell.layers(cx).update(cx, |host, cx| host.present_dialog(dialog, window, cx));
            }
            cx.notify();
        })
        .detach();
        let household_version = store.read(cx).household_version;
        let mut shell = Self {
            store,
            host,
            pen: None,
            together,
            people: None,
            room: None,
            friends: None,
            party_going: None,
            party_pending_video: None,
            party_starting: false,
            focus,
            tabs,
            shown_tabs,
            field,
            glass: GlassPanel::capsule(),
            tab,
            pages,
            library,
            browsing: Vec::new(),
            search: None,
            household_version,
            searching: false,
            grown: Animated::default(),
            grew: None,
            typing: None,
            asked: None,
            dropping: None,
            naming: None,
            bin: None,
            categories: None,
            offered: None,
            wanted: None,
            waiting: None,
            adding: None,
            drawn: None,
            settings: None,
            interrupted: None,
            player: None,
            leaving: None,
            #[cfg(windows)]
            tray: None,
            who: None,
            flown: None,
            face: Rc::default(),
            login: None,
            is_known: false,
            dressed: None,
            offers: false,
            news: None,
            tells_news: false,
            updating: None,
            updates: None,
            covered: false,
            glow: Glow::default(),
            fetching: Vec::new(),
            fetched: None,
            epoch: cx.background_executor().now(),
            dims: Dims::default(),
            costs: None,
            preheat_overlay: None,
            beside_tabs: [cx.focus_handle().tab_stop(true), cx.focus_handle().tab_stop(true)],
        };
        shell.dressed = shell.now(cx);
        shell.meet(window, cx);
        let backend = &shell.store.read(cx).backend;
        let (knows, came_over) = backend.with_memory(|memory| (memory.knows_news, memory.came_over.is_some()));
        if !knows && (backend.import_pending() || came_over || backend.older().is_some()) {
            shell.tell_news(window, cx);
        }
        shell
    }

    fn now(&self, cx: &gpui::App) -> Option<String> {
        self.store.read(cx).household.as_ref().and_then(|household| household.now.clone())
    }

    /// Everybody has colours of their own. They come once it is clear who watches, and not before.
    fn dress(&mut self, cx: &mut Context<Self>) {
        let now = self.now(cx);
        if self.dressed != now {
            self.dressed = now;
            let backend = self.store.read(cx).backend.clone();
            crate::design::dress(&backend.core.settings(), &backend.memory(), None, cx);
        }
    }

    /// Asks who watches if that is not clear, and lets go of it once it is.
    fn meet(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let household = self.store.read(cx).household.clone();
        let Some(household) = household.filter(|household| household.email.is_some()) else {
            (self.is_known, self.offers) = (false, true);
            self.dress(cx);
            self.offer(window, cx);
            if self.who.take().is_some() {
                window.focus(&self.focus, cx);
                cx.notify();
            }
            return;
        };
        self.end_login(window, cx);
        if !self.is_known && household.asks_who() {
            if self.who.is_none() {
                self.ask_who(false, window, cx);
            }
        } else if !self.is_known {
            self.welcome(window, cx);
        }
    }

    fn sign_in(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let login = cx.new(|cx| Login::new(self.store.clone(), cx));
        cx.subscribe_in(&login, window, |shell, _, _: &login::Left, window, cx| {
            // Whatever they were to sign in for is not wanted any more.
            shell.waiting = None;
            shell.end_login(window, cx)
        })
        .detach();
        self.login = Some(login);
        cx.notify();
    }

    fn end_login(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.login.take().is_some() {
            self.pen = None;
            window.focus(&self.focus, cx);
            self.offer(window, cx);
            cx.notify();
        }
    }

    fn ask_who(&mut self, is_in: bool, window: &mut Window, cx: &mut Context<Self>) {
        let who = cx.new(|cx| Who::new(self.store.clone(), is_in, cx));
        cx.subscribe_in(&who, window, |shell, _, said: &Said, window, cx| match said {
            Said::Opened => shell.welcome(window, cx),
            Said::Never => {
                shell.who = None;
                window.focus(&shell.focus, cx);
                cx.notify();
            }
            Said::Add => {
                let carried = shell.who.clone().and_then(|who| who.update(cx, |who, cx| who.carry(window, cx)));
                shell.edit_viewer(None, carried, window, cx);
            }
            Said::SignOut => {
                let backend = shell.store.read(cx).backend.clone();
                backend.spawn(backend.clone().leave_household());
            }
        })
        .detach();
        window.focus(&who.focus_handle(cx), cx);
        self.who = Some(who);
        cx.notify();
    }

    /// Shows the app to somebody who may see it. Their face goes along into the bar.
    fn welcome(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.flown.as_ref().is_some_and(|flown| flown.is_early) {
            return;
        }
        // There is no bar above the settings.
        let who = self.who.clone().filter(|_| self.settings.is_none() && !cx.reduce_motion());
        let face = who.and_then(|who| who.update(cx, |who, cx| who.give_face(cx)));
        let Some((avatar, from)) = face else { return self.go_in(window, cx) };
        let ways = [Animated { target: 1.0, ..Animated::at(0.0) }; 2];
        self.flown = Some(Flown { avatar, from, ways, at: None, is_early: true });
        cx.notify();
        // The page is drawn once without the face, as it fades from what was drawn last.
        cx.on_next_frame(window, |_, window, cx| {
            cx.on_next_frame(window, |shell, window, cx| {
                if let Some(flown) = &mut shell.flown {
                    flown.is_early = false;
                }
                shell.go_in(window, cx);
            });
        });
    }

    /// Shows the app, and asks what becomes of what was here before.
    fn go_in(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let was_new = !std::mem::replace(&mut self.is_known, true);
        self.dress(cx);
        if self.who.take().is_some() {
            self.browsing.clear();
            self.end_search(window, cx);
            window.focus(&self.focus, cx);
            if tv::is_on(cx) {
                self.start_at_top(cx);
            }
        }
        let store = self.store.read(cx);
        self.offers &= was_new && store.backend.has_own_things();
        self.offer(window, cx);
        cx.notify();
    }

    /// Asks what becomes of what was here before somebody signed in, once nothing else is asked.
    fn offer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.offers && self.is_known && self.host.read(cx).current().is_none() {
            self.offers = false;
            let store = self.store.read(cx);
            let name = store
                .household
                .as_ref()
                .and_then(|household| household.viewer())
                .map(|viewer| viewer.name.clone())
                .unwrap_or_default();
            let dialog = Dialog {
                title: say!("Add what was here before to {name}?"; name = name).into(),
                message: t("Your list, progress, add-ons and keys from before you signed in. They stay here as well.")
                    .into(),
                actions: vec![
                    DialogAction::new("not now", t("Not Now")).cancels(),
                    DialogAction::new(TAKE_IT, t("Add")).preferred(),
                ],
                ..Dialog::default()
            };
            self.host.update(cx, |host, cx| host.present_dialog(dialog, window, cx));
        } else if self.tells_news && self.is_quiet(cx) {
            self.tells_news = false;
            let Some(news) = &self.news else { return };
            let dialog = News::dialog(news, window, cx);
            self.host.update(cx, |host, cx| host.present_dialog(dialog, window, cx));
            self.store.read(cx).backend.remember(|memory| memory.knows_news = true);
        } else if self.waiting.is_some() && self.is_seen(cx) {
            if let Some(link) = self.waiting.take() {
                self.follow_link(link, window, cx);
            }
        } else if self.is_quiet(cx) && self.settings.is_none() && !self.searching {
            // Once for each version. After that it is in the menu.
            let store = self.store.read(cx);
            let Some((release, Arrival::Offered)) = &store.newer else { return };
            let version = release.version.to_string();
            if store.backend.with_memory(|memory| memory.asked_version != version) {
                store.backend.remember(|memory| memory.asked_version = version);
                self.show_update(window, cx);
            }
        }
    }

    /// Asks whether the newer version may come, or shows how far it is.
    fn show_update(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(update) = Updating::new(self.store.clone(), cx) else { return };
        cx.subscribe_in(&update, window, |shell, update, told: &update::Told, window, cx| {
            if shell.updating.as_ref() != Some(update) {
                return;
            }
            match told {
                update::Told::Turned => {
                    let dialog = Updating::dialog(update, window, cx);
                    shell.host.update(cx, |host, cx| host.turn_dialog(dialog, window, cx));
                }
                update::Told::Restart => shell.restart(window, cx),
                update::Told::Done => shell.updating = None,
            }
        })
        .detach();
        let dialog = Updating::dialog(&update, window, cx);
        self.updating = Some(update);
        self.host.update(cx, |host, cx| host.present_dialog(dialog, window, cx));
    }

    /// Whether somebody sees the app and is not asked something. What they opened may be there.
    fn is_seen(&self, cx: &gpui::App) -> bool {
        let is_in = self.is_known || self.now(cx).is_none();
        let is_covered = self.who.is_some() || self.login.is_some() || self.player.is_some();
        is_in && !is_covered && !matches!(self.host.read(cx).current(), Some(Presentation::Dialog(_)))
    }

    /// Whether nothing is open either.
    fn is_quiet(&self, cx: &gpui::App) -> bool {
        self.is_seen(cx) && self.host.read(cx).current().is_none()
    }

    /// Says what is new. The older app may have something that is not here yet.
    fn tell_news(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let backend = self.store.read(cx).backend.clone();
        let older = cx.background_spawn(async move {
            let file = backend.older()?;
            let brought = backend.could_bring(&file).unwrap_or_default();
            Some((file, brought))
        });
        cx.spawn_in(window, async move |shell, cx| {
            let older = older.await;
            shell
                .update_in(cx, |shell, window, cx| {
                    let news = cx.new(|cx| News::new(older, shell.store.clone(), cx));
                    cx.subscribe_in(&news, window, |shell, news, told: &Told, window, cx| match told {
                        Told::Turned => {
                            let dialog = News::dialog(news, window, cx);
                            shell.host.update(cx, |host, cx| host.turn_dialog(dialog, window, cx));
                        }
                        Told::Done => {
                            shell.news = None;
                            shell.offer(window, cx);
                        }
                    })
                    .detach();
                    (shell.news, shell.tells_news) = (Some(news), true);
                    shell.offer(window, cx);
                })
                .ok();
        })
        .detach();
    }

    /// What holds the sheets and menus of what is on the screen. A film has its own while open.
    fn layers(&self, cx: &gpui::App) -> Entity<PresentationHost> {
        self.player
            .as_ref()
            .filter(|player| !player.read(cx).is_closing())
            .map_or(&self.host, |player| &player.read(cx).host)
            .clone()
    }

    fn is_room_open_on(&self, host: &Entity<PresentationHost>, cx: &gpui::App) -> bool {
        let Some(room) = self.room.as_ref().and_then(gpui::WeakEntity::upgrade) else {
            return false;
        };
        let id = room.entity_id();
        host.read(cx)
            .open()
            .any(|presentation| matches!(presentation, Presentation::Tray(tray) if tray.content.entity_id() == id))
    }

    fn is_room_open(&self, cx: &gpui::App) -> bool {
        self.is_room_open_on(&self.layers(cx), cx)
    }

    /// Shows who is in the watch party, or its door. Somebody may have an address to watch with others.
    fn open_room(&mut self, given: Option<Given>, window: &mut Window, cx: &mut Context<Self>) {
        let player = self.player.as_ref().map(Entity::downgrade);
        let (together, store, host) = (self.together.clone(), self.store.clone(), self.layers(cx));
        let room = cx.new(|cx| Room::new(player, given.clone(), together, store, host.clone(), window, cx));
        let below = host.clone();
        cx.subscribe_in(&room, window, move |shell, _, leave: &Leaves, window, cx| {
            shell.room = None;
            match leave {
                Leaves::Close => below.update(cx, |host, cx| host.dismiss(cx)),
                Leaves::SignIn => {
                    below.update(cx, |host, cx| host.dismiss(cx));
                    if let Some(player) = shell.player.clone() {
                        player.update(cx, |player, cx| player.close(window, cx));
                    }
                    shell.waiting = given.clone().map(|Given { address, at }| Link::Together(address, at));
                    shell.sign_in(window, cx);
                }
            }
        })
        .detach();
        self.room = Some(room.downgrade());
        let tray = Room::tray(room, cx);
        host.update(cx, |host, cx| {
            match host.current() {
                // The friends.
                Some(Presentation::Sheet(_)) => return host.turn_to_tray(tray, window, cx),
                // The party with another link in it.
                Some(Presentation::Tray(_)) => host.dismiss(cx),
                _ => {}
            }
            host.present_tray(tray, None, window, cx);
        });
    }

    fn tabs(shown: &[Tab], tab: Tab, window: &mut Window, cx: &mut Context<Self>) -> Entity<GlassTabs> {
        let tabs = cx.new(|cx| {
            let at = shown.iter().position(|own| *own == tab);
            let mut tabs = GlassTabs::new(shown.iter().map(|tab| tab.title()), at, cx);
            tabs.set_bare(true, cx);
            tabs
        });
        cx.subscribe_in(&tabs, window, |shell, _, ValueChanged(index): &ValueChanged<usize>, window, cx| {
            if let Some(tab) = shell.shown_tabs.get(*index) {
                shell.show_tab(*tab, window, cx);
            }
        })
        .detach();
        tabs
    }

    /// Anime can be turned off, and on again.
    fn match_tabs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let shown = Tab::shown(self.store.read(cx).backend.with_memory(|memory| memory.shows_anime));
        if shown == self.shown_tabs {
            return;
        }
        if !shown.contains(&self.tab) {
            self.tab = Tab::Home;
        }
        self.tabs = Self::tabs(&shown, self.tab, window, cx);
        self.shown_tabs = shown;
    }

    /// Begins or ends counting what everything costs, as the settings say.
    fn match_costs(&mut self, window: &Window, cx: &mut Context<Self>) -> Option<Entity<Costs>> {
        if !self.store.read(cx).backend.with_memory(|memory| memory.shows_costs) {
            self.costs = None;
            return None;
        }
        let costs = self.costs.get_or_insert_with(|| cx.new(|cx| Costs::new(window, cx))).clone();
        let player = self.player.as_ref().map(Entity::downgrade);
        costs.update(cx, |costs, _| costs.player = player);
        Some(costs)
    }

    fn match_preheat_overlay(&mut self, cx: &mut Context<Self>) -> Option<Entity<PreheatOverlay>> {
        if !preheat::is_overlay_enabled(cx) {
            if self.preheat_overlay.take().is_some() {
                preheat::set_overlay_view(None, cx);
            }
            return None;
        }
        Some(
            self.preheat_overlay
                .get_or_insert_with(|| cx.new(|cx| PreheatOverlay::new(self.store.clone(), cx)))
                .clone(),
        )
    }

    fn place_of_tab(&self, tab: Tab) -> Option<usize> {
        self.shown_tabs.iter().position(|own| *own == tab)
    }

    fn ensure_page(&mut self, tab: Tab, cx: &mut Context<Self>) -> Option<Entity<Page>> {
        if tab == Tab::Library {
            return None;
        }
        let slot = &mut self.pages[tab as usize];
        if slot.is_none() {
            let store = self.store.clone();
            *slot = Some(cx.new(|cx| Page::new(tab, store, cx)));
        }
        slot.clone()
    }

    fn ensure_library(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Entity<Library> {
        if let Some(library) = &self.library {
            return library.clone();
        }
        let (store, host) = (self.store.clone(), self.host.clone());
        let library = cx.new(|cx| Library::new(store, &host, window, cx));
        self.library = Some(library.clone());
        library
    }

    fn ensure_search(&mut self, cx: &mut Context<Self>) -> Entity<Search> {
        if let Some(search) = &self.search {
            return search.clone();
        }
        let store = self.store.clone();
        let search = cx.new(|cx| Search::new(store, cx));
        cx.subscribe(&search, |shell, _, Again(words): &Again, cx| {
            shell.field.update(cx, |field, cx| field.set_text(words.clone(), cx));
            shell.typed(true, cx);
        })
        .detach();
        cx.subscribe(&search, |shell, _, Wrote(letter): &Wrote, cx| shell.write(*letter, cx)).detach();
        self.search = Some(search.clone());
        search
    }

    fn ensure_people(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Entity<People> {
        if let Some(people) = &self.people {
            return people.clone();
        }
        let store = self.store.clone();
        let people = cx.new(|cx| People::new(store, cx));
        cx.observe(&people, |_, _, cx| cx.notify()).detach();
        cx.subscribe_in(&people, window, |shell, _, Joins(party): &Joins, window, cx| shell.join(party, window, cx))
            .detach();
        self.people = Some(people.clone());
        people
    }

    /// Shows who of the friends is there.
    fn open_friends(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let people = self.ensure_people(window, cx);
        let (store, host) = (self.store.clone(), self.layers(cx));
        let friends = cx.new(|cx| Friends::new(people, store, host.clone(), window, cx));
        let below = host.clone();
        cx.subscribe_in(&friends, window, move |shell, _, leave: &friends::Leave, window, cx| match leave {
            friends::Leave::Close => below.update(cx, |host, cx| host.dismiss(cx)),
            friends::Leave::Turn => shell.open_friends(window, cx),
            friends::Leave::Join(party) => shell.join(party, window, cx),
        })
        .detach();
        self.friends = Some(friends.downgrade());
        let sheet = Friends::sheet(friends, cx);
        host.update(cx, |host, cx| host.turn_sheet(sheet, window, cx));
    }

    /// Goes to a party of a friend.
    fn join(&mut self, party: &str, window: &mut Window, cx: &mut Context<Self>) {
        let backend = self.store.read(cx).backend.clone();
        backend.drop_invite(party);
        if let Err(words) = backend.join_party(party) {
            tracing::info!("not in that party: {words}");
        }
        self.together.update(cx, |together, _| together.over = None);
        // It says there whether they have to wait at the door.
        if !self.is_room_open(cx) {
            self.open_room(None, window, cx);
        }
    }

    /// Goes to what the others in the watch party see.
    fn go_together(&mut self, media: &Media, window: &mut Window, cx: &mut Context<Self>) {
        self.party_going = None;
        if let Some(player) = self.player.clone() {
            if player.update(cx, |player, cx| player.follow(media, window, cx)) {
                return;
            }
            // The room tray may have been presented on the closing player's host; detach it so
            // `ask_about_link` does not skip the dialog for a tray that is disappearing with the player.
            if !self.is_room_open_on(&self.host, cx) {
                self.room = None;
            }
            player.update(cx, |player, cx| player.close(window, cx));
        }
        let backend = self.store.read(cx).backend.clone();
        if media.url.is_some() {
            self.party_pending_video = None;
            return self.ask_about_link(media, window, cx);
        }
        backend.come_along();
        let (kind, id, video) = (media.kind, media.id.clone(), media.video.clone());
        let asking = backend.spawn({
            let backend = backend.clone();
            async move {
                let title = backend.catalog.title_of(kind, &id).await?;
                let may_see = backend.catalog.may_see(&title).await;
                anyhow::Ok((title, may_see))
            }
        });
        self.party_going = Some(cx.spawn_in(window, async move |shell, cx| match asking.await {
            Ok(Ok((title, may_see))) => {
                shell
                    .update_in(cx, |shell, window, cx| {
                        shell.party_going = None;
                        let still_wanted = shell
                            .together
                            .read(cx)
                            .party
                            .as_ref()
                            .and_then(|party| party.media.as_ref())
                            .is_some_and(|media| media.video == video);
                        if !still_wanted {
                            return;
                        }
                        if !may_see {
                            shell.party_pending_video = None;
                            shell.party_starting = false;
                            shell.store.read(cx).backend.stay_out();
                            return shell.refuse_title(window, cx);
                        }
                        shell.party_pending_video = None;
                        shell.show_title(&Rc::new(title), Wish::Look, Zoom::in_place(), window, cx);
                        let mut picking = false;
                        if let Some(detail) = shell.details(cx).last() {
                            detail.update(cx, |detail, cx| detail.play_episode(video.clone(), window, cx));
                            picking = detail.read(cx).is_picking_sources();
                        }
                        let has_active_player =
                            shell.player.as_ref().is_some_and(|player| !player.read(cx).is_closing());
                        if picking && !has_active_player && !shell.party_starting {
                            shell.party_pending_video = Some(video);
                        } else if !has_active_player && !shell.party_starting {
                            shell.store.read(cx).backend.stay_out();
                        }
                    })
                    .ok();
            }
            Ok(Err(error)) => {
                tracing::warn!("nobody knows what the others see: {error:#}");
                shell
                    .update(cx, |shell, cx| {
                        shell.party_going = None;
                        shell.party_pending_video = None;
                        shell.store.read(cx).backend.stay_out();
                    })
                    .ok();
            }
            Err(_) => {
                shell
                    .update(cx, |shell, cx| {
                        shell.party_going = None;
                        shell.party_pending_video = None;
                        shell.store.read(cx).backend.stay_out();
                    })
                    .ok();
            }
        }));
    }

    /// Whoever has a server sees who opens something there, so an address of somebody else is not opened by itself.
    fn ask_about_link(&mut self, media: &Media, window: &mut Window, cx: &mut Context<Self>) {
        let store = self.store.read(cx);
        store.backend.stay_out();
        // Only skip the dialog when the Watch Party tray is actually open on the shell host (not a closing player).
        if self.is_room_open_on(&self.host, cx) {
            return;
        }
        let Some(giver) = self.together.read(cx).party.as_ref().and_then(|party| party.giver.clone()) else {
            return;
        };
        let label = media.label.clone().unwrap_or_default();
        self.offered = Some(media.clone());
        if media.is_of_youtube() && !store.backend.plays_youtube() {
            let size = store.backend.youtube_needs();
            let dialog = Dialog {
                title: t("Download yt-dlp?").into(),
                message: format!("{label}\n\n{}", youtube::offer(size)).into(),
                actions: vec![
                    DialogAction::new("not now", t("Not Now")).cancels(),
                    DialogAction::new(BROWSE_IT, t("Open in Browser")),
                    DialogAction::new(GET_IT, t("Download")).preferred(),
                ],
                ..Dialog::default()
            };
            return self.host.update(cx, |host, cx| host.present_dialog(dialog, window, cx));
        }
        let dialog = Dialog {
            title: say!("Watch a link from {name}?"; name = giver).into(),
            message: if media.is_of_youtube() {
                label.into()
            } else {
                say!("{}\n\nWhoever runs that server can see your IP address.", label).into()
            },
            actions: vec![
                DialogAction::new("not now", t("Not Now")).cancels(),
                DialogAction::new(WATCH_IT, t("Watch")).preferred(),
            ],
            ..Dialog::default()
        };
        self.host.update(cx, |host, cx| host.present_dialog(dialog, window, cx));
    }

    /// Opens the sheet about somebody who watches, or about somebody new. It grows out of what is `carried` there.
    fn edit_viewer(
        &mut self,
        viewer: Option<Viewer>,
        carried: Option<Carried>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let form = cx.new(|cx| Form::new(viewer, carried, self.store.clone(), self.host.clone(), window, cx));
        cx.subscribe(&form, |shell, _, _: &viewer::Done, cx| shell.host.update(cx, |host, cx| host.dismiss(cx)))
            .detach();
        let sheet = Form::sheet(form, cx);
        self.host.update(cx, |host, cx| host.present_sheet(sheet, window, cx));
    }

    /// Whoever sits on a couch begins at the first button of the page.
    fn start_at_top(&self, cx: &mut Context<Self>) {
        if let Some(page) = self.page() {
            page.update(cx, |page, cx| page.start_at_top(cx));
        }
    }

    /// Where a controller is.
    pub fn pad_place(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Place {
        if self.pen.is_some() {
            return Place::Pen;
        }
        if let Some(player) = self.player.clone() {
            return player.update(cx, |player, cx| player.pad_place(window, cx));
        }
        let is_tv = tv::is_on(cx);
        if self.host.read(cx).current().is_some() {
            Place::Over
        } else if self.who.is_none()
            && self.login.is_none()
            && self.settings.is_none()
            && self.searching
            && self.search.as_ref().is_some_and(|search| search.read(cx).is_writing(window, cx))
        {
            Place::Board { is_tv }
        } else {
            Place::Page { is_tv }
        }
    }

    /// The buttons that do the work of other ones.
    pub fn buttons(&self, cx: &gpui::App) -> pad::Changed {
        self.store.read(cx).backend.with_memory(|memory| memory.buttons.clone())
    }

    /// Shows letters for a field, to those who have no keyboard.
    pub fn write_in(&mut self, field: Entity<TextField>, window: &mut Window, cx: &mut Context<Self>) {
        let pen = cx.new(|cx| Pen::new(field, cx));
        window.focus(&pen.focus_handle(cx), cx);
        cx.subscribe_in(&pen, window, |shell, pen, put: &Put, window, cx| {
            shell.pen = None;
            window.focus(&pen.read(cx).field.focus_handle(cx), cx);
            if put.is_done {
                window.defer(cx, |window, cx| {
                    let keystroke = gpui::Keystroke { key: "enter".into(), ..Default::default() };
                    window.dispatch_event(
                        KeyDownEvent { keystroke, is_held: false, prefer_character_input: false }.to_platform_input(),
                        cx,
                    );
                });
            }
            cx.notify();
        })
        .detach();
        self.pen = Some(pen);
        cx.notify();
    }

    /// Does what a button of a controller is for, if no key does the same.
    pub fn pad(&mut self, does: Does, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(pen) = self.pen.clone() {
            let press = match does {
                Does::Erase => pen::Press::Letter(Letter::Erase),
                Does::Space => pen::Press::Letter(Letter::Of(' ')),
                Does::Done => pen::Press::Done,
                _ => return,
            };
            return pen.update(cx, |pen, cx| pen.press(press, window, cx));
        }
        if let Some(player) = self.player.clone() {
            return player.update(cx, |player, cx| player.pad(does, window, cx));
        }
        match does {
            _ if self.who.is_some() || self.login.is_some() || self.categories.is_some() => {}
            Does::Act(Act::Settings) => self.switch_settings(window, cx),
            Does::Profile => self.show_profile(window, cx),
            Does::Erase => self.write(Letter::Erase, cx),
            // The settings are in the place of all else.
            _ if self.settings.is_some() => {}
            Does::Tab { is_next } => {
                let count = self.shown_tabs.len();
                let next = self.place_of_tab(self.tab).unwrap_or(0) + if is_next { 1 } else { count - 1 };
                self.show_tab(self.shown_tabs[next % count], window, cx);
            }
            Does::Search => {
                self.start_search(window, cx);
                let search = self.ensure_search(cx);
                search.update(cx, |search, cx| search.show_letters(true, cx));
                window.focus(&self.focus, cx);
                // The letters can be gone to once they were drawn.
                cx.on_next_frame(window, |_, window, cx| {
                    cx.on_next_frame(window, |shell, window, cx| {
                        if let Some(search) = &shell.search {
                            search.update(cx, |search, cx| search.key("down", window, cx));
                        }
                    });
                });
            }
            _ => {}
        }
    }

    fn write(&mut self, letter: Letter, cx: &mut Context<Self>) {
        let mut words = self.field.read(cx).text().to_owned();
        letter.write(&mut words);
        self.field.update(cx, |field, cx| field.set_text(words, cx));
        self.typed(false, cx);
    }

    fn switch_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.settings.is_some() {
            self.back(window, cx);
        } else {
            self.open_settings(settings::Part::default(), window, cx);
        }
    }

    fn show_profile(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let is_tv = tv::is_on(cx);
        let open = MenuItem::new("open", t("Open File…")).symbol(symbols::FILM);
        let tv = MenuItem::new("tv", if is_tv { t("Leave TV Mode") } else { t("TV Mode") }).symbol(symbols::TV);
        let mut last = vec![MenuItem::new("settings", t("Settings")).symbol(symbols::GEAR)];
        match &self.store.read(cx).household {
            Some(household) if household.asks_who() => {
                last.insert(0, MenuItem::new("who", t("Switch Profile…")).symbol(Symbol::PERSON_CIRCLE))
            }
            Some(household) if household.email.is_none() => {
                last.insert(0, MenuItem::new("sign in", t("Sign In…")).symbol(Symbol::PERSON_CIRCLE))
            }
            _ => {}
        }
        last.extend(self.store.read(cx).newer.as_ref().map(|(_, arrival)| match arrival {
            Arrival::Offered | Arrival::Failed => {
                MenuItem::new("newer", t("Update Available…")).symbol(symbols::SPARKLE)
            }
            Arrival::Coming(_) => MenuItem::new("newer", t("Downloading…")).symbol(symbols::TRAY),
            Arrival::Here(_) => MenuItem::new("update", t("Restart to Update")).symbol(Symbol::RESET),
        }));
        let mut first = vec![open, tv];
        if self.store.read(cx).household.is_some() {
            first.push(party::item());
        }
        if let Some(people) = &self.people
            && people.read(cx).circle.is_some()
        {
            first.push(friends::item(people.read(cx).askers()));
        }
        let menu = Menu::new().section(first).section(last);
        // The menu hangs from the outer corner of the button.
        let wide = window.viewport_size().width;
        let across = if is_tv { px(TV_INSET) } else { wide - px(beside_bar().max(title_bar::after())) };
        let across = if window.is_right_to_left() { wide - across } else { across };
        let corner = gpui::point(across, px((BAR + TOOL) / 2.0 + 6.0));
        self.host.update(cx, |host, cx| host.present_menu(menu, corner, window, cx));
    }

    /// Writes down what is lost when the window closes.
    fn save(&self, window: &Window, cx: &mut Context<Self>) {
        let mut place = place(window, cx);
        if let Some(player) = &self.player {
            player.update(cx, |player, cx| {
                player.save(cx);
                player.keep_small_place(window, cx);
                place = player.whole_place().or(place.take());
            });
        }
        self.store.read(cx).backend.remember(|memory| memory.window = place.or(memory.window.take()));
    }

    /// Makes room for the newer version, which opens as soon as it is in place.
    fn restart(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(update) = self.store.read(cx).update().cloned() else {
            self.save(window, cx);
            return cx.restart();
        };
        if self.updates.is_some() {
            return;
        }
        let installing = cx.background_spawn(async move { update.install() });
        self.updates = Some(cx.spawn_in(window, async move |shell, cx| {
            let installed = installing.await;
            shell
                .update_in(cx, |shell, window, cx| {
                    shell.updates = None;
                    shell.save(window, cx);
                    match installed {
                        Ok(Then::Quit) => cx.quit(),
                        Ok(Then::Restart) => cx.restart(),
                        Err(error) => {
                            tracing::error!("the update is not in its place: {error:#}");
                            cx.open_url(OWN.page);
                        }
                    }
                })
                .ok();
        }));
    }

    /// What fills the window below the bar.
    fn content(&self) -> Option<AnyView> {
        if let Some(settings) = &self.settings {
            Some(settings.clone().into())
        } else if self.searching {
            self.search.as_ref().cloned().map(Into::into)
        } else if let Some(browse) = self.browsing.last() {
            Some(browse.clone().into())
        } else if let Some(page) = self.page() {
            Some(page.clone().into())
        } else {
            self.library.as_ref().cloned().map(Into::into)
        }
    }

    fn ensure_content(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyView {
        if let Some(settings) = &self.settings {
            settings.clone().into()
        } else if self.searching {
            self.ensure_search(cx).into()
        } else if let Some(browse) = self.browsing.last() {
            browse.clone().into()
        } else if let Some(page) = self.ensure_page(self.tab, cx) {
            page.into()
        } else {
            self.ensure_library(window, cx).into()
        }
    }

    fn page(&self) -> Option<&Entity<Page>> {
        self.pages.get(self.tab as usize).and_then(Option::as_ref)
    }

    fn show_tab(&mut self, tab: Tab, window: &mut Window, cx: &mut Context<Self>) {
        let Some(place) = self.place_of_tab(tab) else { return };
        if self.tab == tab && self.browsing.is_empty() && !self.searching {
            match self.page().cloned() {
                Some(page) => page.update(cx, |page, cx| page.scroll_up(cx)),
                None => {
                    if let Some(library) = &self.library {
                        library.update(cx, |library, cx| library.scroll_up(cx));
                    }
                }
            }
        }
        self.tab = tab;
        if tab == Tab::Library {
            self.ensure_library(window, cx);
        } else {
            self.ensure_page(tab, cx);
        }
        self.browsing.clear();
        self.tabs.update(cx, |tabs, cx| tabs.choose(Some(place), cx));
        self.end_search(window, cx);
        if tv::is_on(cx) && !self.tabs.focus_handle(cx).is_focused(window) {
            self.start_at_top(cx);
        }
        cx.notify();
    }

    fn go(&mut self, go: &Go, window: &mut Window, cx: &mut Context<Self>) {
        // What was found was what the words were for.
        if self.searching && matches!(go, Go::Title(..) | Go::Play(_) | Go::Resume(..)) {
            self.keep_words(cx);
        }
        match go {
            Go::List { title, list } => {
                let (store, host) = (self.store.clone(), self.host.clone());
                let browse = cx.new(|cx| Browse::new(title.clone(), list.clone(), store, &host, window, cx));
                cx.subscribe_in(&browse, window, |shell, _, _: &Leave, window, cx| {
                    shell.back(window, cx);
                })
                .detach();
                self.browsing.push(browse);
                window.focus(&self.focus, cx);
                cx.notify();
            }
            Go::Categories => self.show_categories(window, cx),
            Go::Library(part) => {
                let library = self.ensure_library(window, cx);
                library.update(cx, |library, cx| library.show(*part, cx));
                self.show_tab(Tab::Library, window, cx);
            }
            Go::Title(title, zoom) => {
                preheat::on_click_title(title, &self.store, window, cx);
                self.open_title(title, Wish::Look, zoom.clone(), window, cx);
            }
            Go::Person(person, zoom) => self.open_person(person, zoom.clone(), window, cx),
            Go::Menu(entry, at) => self.show_menu(entry, *at, window, cx),
            Go::Play(title) => {
                preheat::on_click_title(title, &self.store, window, cx);
                self.open_title(title, Wish::Play, Zoom::in_place(), window, cx);
            }
            Go::Downloaded(title, download) => {
                match Watch::downloaded(title.clone(), download, &self.store.read(cx).backend) {
                    Some(watch) => self.play(Rc::new(watch), Some(download.id.clone().into()), window, cx),
                    None => {
                        let zoom = zoom_of(&SharedString::from(download.id.clone()).into(), window, cx);
                        self.open_title(title, Wish::Look, zoom, window, cx)
                    }
                }
            }
            Go::Drop(download) => {
                self.dropping = Some(download.id.clone());
                let dialog = downloads::about_dropping(download);
                self.host.update(cx, |host, cx| host.present_dialog(dialog, window, cx));
            }
            Go::Resume(title, progress) => {
                preheat::on_click_title(title, &self.store, window, cx);
                match Watch::resume(title.clone(), progress, &self.store.read(cx).backend) {
                    Some(watch) => self.play(Rc::new(watch), Some(title.id.clone().into()), window, cx),
                    None => {
                        let zoom = zoom_of(&SharedString::from(title.id.clone()).into(), window, cx);
                        self.open_title(title, Wish::Play, zoom, window, cx)
                    }
                }
            }
            Go::Watch(watch) => self.play(watch.clone(), None, window, cx),
            Go::Name(naming) => self.ask_for_name(naming.clone(), window, cx),
            Go::Throw(throw) => self.ask_to_throw(throw.clone(), window, cx),
            Go::Party => self.open_room(None, window, cx),
            Go::Together(media) => self.go_together(media, window, cx),
            Go::Addons => {
                self.interrupted = self.details(cx).last().map(|detail| detail.read(cx).title());
                self.host.update(cx, |host, cx| {
                    while host.current().is_some() {
                        host.dismiss(cx);
                    }
                });
                self.open_settings(settings::Part::Addons, window, cx);
            }
        }
    }

    fn drop_download(&mut self, cx: &mut Context<Self>) {
        if let Some(video) = self.dropping.take() {
            self.store.read(cx).backend.core.download_delete(&video);
            self.store.update(cx, Store::refresh_downloads);
        }
    }

    fn ask_for_name(&mut self, naming: Naming, window: &mut Window, cx: &mut Context<Self>) {
        let name = cx.new(|cx| Name::new(naming, self.store.clone(), cx));
        cx.subscribe_in(&name, window, |shell, name, event: &Named, window, cx| match event {
            Named::Turned => {
                let dialog = Name::dialog(name, cx);
                shell.host.update(cx, |host, cx| host.turn_dialog(dialog, window, cx));
            }
            Named::Done => shell.naming = None,
            Named::Made => {
                shell.naming = None;
                // They were chosen for the list until now, so that one could turn back from its name.
                if let Some(library) = &shell.library {
                    library.update(cx, |library, cx| library.stop(cx));
                }
            }
            Named::Brought(list) => {
                shell.naming = None;
                shell.host.update(cx, |host, cx| host.dismiss(cx));
                if let Some(library) = shell.library.as_ref().filter(|_| shell.tab == Tab::Library) {
                    library.update(cx, |library, cx| library.open_list(list.clone(), cx));
                }
            }
        })
        .detach();
        let dialog = Name::dialog(&name, cx);
        self.naming = Some(name);
        self.host.update(cx, |host, cx| host.present_dialog(dialog, window, cx));
    }

    fn ask_to_throw(&mut self, throw: Rc<Throw>, window: &mut Window, cx: &mut Context<Self>) {
        let bin = cx.new(|cx| Bin::new(throw, window, cx));
        cx.subscribe_in(&bin, window, |shell, _, _: &Emptied, window, cx| {
            shell.bin = None;
            window.focus(&shell.focus, cx);
            cx.notify();
        })
        .detach();
        self.bin = Some(bin);
        cx.notify();
    }

    fn show_categories(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(page) = self.page().cloned().filter(|_| self.categories.is_none()) else { return };
        let (names, chosen) = (page.read(cx).categories(), page.read(cx).category());
        let categories = cx.new(|cx| Categories::new(names, chosen, window, cx));
        cx.subscribe_in(&categories, window, move |shell, _, told: &categories::Told, window, cx| match told {
            categories::Told::Chosen(name) => {
                page.update(cx, |page, cx| page.choose(*name, cx));
            }
            categories::Told::Gone => {
                shell.categories = None;
                window.focus(&shell.focus, cx);
                cx.notify();
            }
        })
        .detach();
        self.categories = Some(categories);
        cx.notify();
    }

    fn ask_for_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let chosen = cx.prompt_for_paths(crate::files_to_open());
        cx.spawn_in(window, async move |shell, cx| {
            let Ok(Ok(Some(paths))) = chosen.await else { return };
            shell.update_in(cx, |shell, window, cx| shell.open_files(&paths, window, cx)).ok();
        })
        .detach();
    }

    /// Plays the first film among some files, or adds subtitles to the one that plays.
    pub fn open_files(&mut self, paths: &[PathBuf], window: &mut Window, cx: &mut Context<Self>) {
        if let Some(film) = paths.iter().find(|path| files::is_film(path)) {
            let mut watch = Watch::file(film);
            watch.from = self.store.read(cx).backend.left_at(&watch.id, &watch.video);
            self.play(Rc::new(watch), None, window, cx);
        }
        if let Some(player) = &self.player {
            player.update(cx, |player, _| player.add_subtitles(paths));
        }
    }

    /// Opens what another program asked for. Only a film comes at once, and nobody leaves one for the others.
    pub fn open_link(&mut self, link: Link, window: &mut Window, cx: &mut Context<Self>) {
        match link {
            Link::Window => {}
            Link::File(path) => self.open_files(&[path], window, cx),
            link => {
                self.waiting = Some(link);
                self.offer(window, cx);
            }
        }
    }

    fn follow_link(&mut self, link: Link, window: &mut Window, cx: &mut Context<Self>) {
        let backend = self.store.read(cx).backend.clone();
        match link {
            Link::Window | Link::File(_) => {}
            Link::Addon(address) => self.ask_about_addon(address, window, cx),
            Link::Together(..) | Link::Device(_) if self.store.read(cx).household.is_none() => {
                tracing::info!("there are no accounts here");
            }
            Link::Together(address, at) => self.open_room(Some(Given { address, at }), window, cx),
            Link::Device(code) if self.store.read(cx).viewer().is_none() => {
                self.waiting = Some(Link::Device(code));
                self.sign_in(window, cx);
            }
            Link::Device(code) => {
                self.open_settings(settings::Part::Account, window, cx);
                if let Some(settings) = &self.settings {
                    settings.update(cx, |settings, cx| settings.look_at_device(&code, cx));
                }
            }
            Link::Title(kind, id) => {
                let asking = backend.spawn({
                    let backend = backend.clone();
                    async move { backend.catalog.title_of(kind, &id).await }
                });
                cx.spawn_in(window, async move |shell, cx| match asking.await {
                    Ok(Ok(title)) => {
                        shell
                            .update_in(cx, |shell, window, cx| {
                                shell.open_title(&Rc::new(title), Wish::Look, Zoom::in_place(), window, cx);
                            })
                            .ok();
                    }
                    Ok(Err(error)) => tracing::warn!("nobody knows that title: {error:#}"),
                    Err(_) => {}
                })
                .detach();
            }
        }
    }

    /// Asks whether an add-on that a website offers may come.
    fn ask_about_addon(&mut self, address: String, window: &mut Window, cx: &mut Context<Self>) {
        let backend = self.store.read(cx).backend.clone();
        let asking = backend.spawn({
            let (backend, address) = (backend.clone(), address.clone());
            async move { backend.core.addon_preview(&address).await }
        });
        cx.spawn_in(window, async move |shell, cx| {
            let Ok(answer) = asking.await else { return };
            shell
                .update_in(cx, |shell, window, cx| {
                    let dialog = match answer {
                        Ok(addon) => {
                            let host = addons::host(&address).unwrap_or_default();
                            // Whoever made it may call it as they like.
                            let name: String = addon.name.trim().chars().take(LONGEST_NAME).collect();
                            shell.adding = Some(address);
                            Dialog {
                                title: say!("Add {name}?"; name = name).into(),
                                message: say!(
                                    "From {host}. Others make add-ons, so only add those you trust.";
                                    host = host
                                )
                                .into(),
                                actions: vec![
                                    DialogAction::new("not now", t("Not Now")).cancels(),
                                    DialogAction::new(ADD_IT, t("Add")).preferred(),
                                ],
                                ..Dialog::default()
                            }
                        }
                        Err(error) => {
                            tracing::info!("the add-on of a link did not answer: {error}");
                            Dialog {
                                title: t("No add-on answered at this link.").into(),
                                actions: vec![DialogAction::new("ok", t("OK")).preferred()],
                                ..Dialog::default()
                            }
                        }
                    };
                    shell.host.update(cx, |host, cx| host.present_dialog(dialog, window, cx));
                })
                .ok();
        })
        .detach();
    }

    /// Adds it where all the others are.
    fn add_addon(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(address) = self.adding.take() else { return };
        self.host.update(cx, |host, cx| {
            while host.current().is_some() {
                host.dismiss(cx);
            }
        });
        self.open_settings(settings::Part::Addons, window, cx);
        if let Some(settings) = &self.settings {
            settings.update(cx, |settings, cx| settings.add_from(&address, window, cx));
        }
    }

    /// Opens what is handed over from now on: by another app like this one, and `asked` by the system.
    pub fn hear_links(&self, mut asked: UnboundedReceiver<Link>, window: &Window, cx: &mut Context<Self>) {
        let mut links = self.store.read(cx).backend.links();
        cx.spawn_in(window, async move |shell, cx| {
            while let Some(link) =
                tokio::select! { link = links.recv() => link, Some(link) = asked.recv() => Some(link) }
            {
                let opened = shell.update_in(cx, |shell, window, cx| {
                    shell.come_back(window);
                    shell.open_link(link, window, cx);
                });
                if opened.is_err() {
                    return;
                }
            }
        })
        .detach();
    }

    /// Hides the window instead of closing it, if somebody wants that. A film ends all the same.
    #[cfg_attr(target_os = "linux", expect(unused_variables, reason = "there is no place for it to go"))]
    fn stay(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        #[cfg(not(target_os = "linux"))]
        if self.store.read(cx).backend.with_memory(|memory| memory.stays_open) {
            #[cfg(windows)]
            match crate::tray::Tray::new(window, cx) {
                Ok(tray) => self.tray = Some(tray),
                Err(error) => {
                    tracing::warn!("nothing beside the clock, so the app ends: {error:#}");
                    return false;
                }
            }
            if let Some(player) = self.player.clone() {
                player.update(cx, |player, cx| player.end(window, cx));
            }
            #[cfg(windows)]
            crate::tray::hide(window);
            #[cfg(target_os = "macos")]
            cx.hide();
            return true;
        }
        false
    }

    /// Shows the window again, wherever it is.
    pub fn come_back(&mut self, window: &Window) {
        #[cfg(windows)]
        if self.tray.take().is_some() {
            crate::tray::show(window);
        }
        window.activate_window();
    }

    /// The titles that are open, the one on top last.
    fn details(&self, cx: &gpui::App) -> Vec<Entity<Detail>> {
        let open = self.host.read(cx).open().filter_map(|presentation| match presentation {
            Presentation::Sheet(sheet) => sheet.content.clone().downcast::<Detail>().ok(),
            _ => None,
        });
        open.collect()
    }

    /// What can be done with a title without opening it.
    fn show_menu(&mut self, entry: &Entry, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let backend = &self.store.read(cx).backend;
        let (title, id) = (&entry.title, entry.id());
        let stop = MenuItem::new("stop", t("Remove from Continue Watching")).symbol(Symbol::XMARK);
        let play =
            MenuItem::new("play", if entry.going.is_some() { t("Continue") } else { t("Play") }).symbol(symbols::PLAY);
        let look = MenuItem::new("look", t("Details")).symbol(symbols::INFO);
        let sources = MenuItem::new("sources", t("Choose Source")).symbol(symbols::STACK);
        if let Some(download) = &entry.download {
            let first = if download.state == State::Done { vec![play, look] } else { vec![look] };
            // The title leads to the episode that is next, and that may be another one.
            let items = downloads::items(download).into_iter();
            let items: Vec<_> =
                items.filter(|item| title.kind == Kind::Movie || item.id != downloads::CHOOSE).collect();
            let menu = Menu::new().section(first).section(items);
            self.asked = Some(entry.clone());
            return self.host.update(cx, |host, cx| host.present_menu(menu, at, window, cx));
        }
        let mut own = vec![if backend.is_kept(&id) {
            MenuItem::new("drop", t("Remove from My List")).symbol(Symbol::CHECKMARK)
        } else {
            MenuItem::new("keep", t("Add to My List")).symbol(Symbol::PLUS)
        }];
        // Which episode of a show is meant is only clear when one was begun.
        if title.kind == Kind::Movie || entry.going.is_some() {
            let threshold = backend.core.settings().watched_fraction();
            let mut known = backend.core.progress_for(&id).into_iter();
            own.push(if title.kind == Kind::Movie && known.any(|progress| progress.finished(threshold)) {
                MenuItem::new("unwatched", t("Mark as Unwatched")).symbol(Symbol::RESET)
            } else {
                MenuItem::new("watched", t("Mark as Watched")).symbol(symbols::EYE)
            });
        }
        if entry.going.is_some() {
            own.push(stop.clone());
        }
        own.push(MenuItem::new("rate", t("Rate…")).symbol(symbols::STAR));
        own.push(playlists::item(self.store.read(cx), &id));
        self.asked = Some(entry.clone());
        let menu = if title.is_file() {
            Menu::new().section([play]).section([stop])
        } else {
            Menu::new().section([play, look, sources]).section(own)
        };
        self.host.update(cx, |host, cx| host.present_menu(menu, at, window, cx));
    }

    fn act(&mut self, id: &str, entry: &Entry, window: &mut Window, cx: &mut Context<Self>) {
        let title = &entry.title;
        // The menu was that of a card.
        let card = ElementId::from(entry.key.clone());
        match id {
            "play" => match (&entry.going, &entry.download) {
                (Some(going), _) => self.go(&Go::Resume(title.clone(), going.clone()), window, cx),
                (_, Some(download)) => self.go(&Go::Downloaded(title.clone(), download.clone()), window, cx),
                _ => {
                    preheat::on_click_title(title, &self.store, window, cx);
                    self.open_title(title, Wish::Play, zoom_of(&card, window, cx), window, cx)
                }
            },
            _ if entry.download.as_ref().is_some_and(|download| downloads::act(id, &download.id, &self.store, cx)) => {}
            "look" => self.open_title(title, Wish::Look, zoom_of(&card, window, cx), window, cx),
            downloads::CHOOSE => self.open_title(title, Wish::Save, zoom_of(&card, window, cx), window, cx),
            "sources" => self.open_title(title, Wish::Choose, zoom_of(&card, window, cx), window, cx),
            "rate" => {
                self.ask_opinion(title.clone(), entry.going.as_ref().map(|going| going.meta_id.clone()), window, cx)
            }
            "stop" => self.store.update(cx, |store, cx| store.stop_going_on(&entry.id(), cx)),
            _ => {
                // Titles of TMDB are kept by an id that may have to be asked for first.
                let (backend, store) = (self.store.read(cx).backend.clone(), self.store.clone());
                let (title, going, act) = (title.clone(), entry.going.clone(), id.to_owned());
                let (catalog, own) = (backend.catalog.clone(), Title::clone(&title));
                let known = going.as_ref().map(|going| going.meta_id.clone());
                let asking = backend.spawn(async move { catalog.id_of(&own).await });
                cx.spawn(async move |_, cx| {
                    let found = asking.await.unwrap_or_else(|_| title.id.clone());
                    let id = known.unwrap_or(found);
                    if playlists::is_about_lists(&act) {
                        cx.update(|cx| playlists::act(&act, &title, &id, &store, cx));
                        return;
                    }
                    store.update(cx, |store, cx| {
                        change(&store.backend, &act, &title, &id, going.as_deref());
                        store.refresh_own(cx);
                    });
                })
                .detach();
            }
        }
    }

    /// Does `then` if whoever watches may see the title.
    fn if_allowed(
        &mut self,
        title: &Title,
        then: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let backend = self.store.read(cx).backend.clone();
        if !backend.catalog.has_limit() {
            return then(self, window, cx);
        }
        let title = title.clone();
        let asking = backend.spawn({
            let backend = backend.clone();
            async move { backend.catalog.may_see(&title).await }
        });
        cx.spawn_in(window, async move |shell, cx| {
            let Ok(may_see) = asking.await else { return };
            shell
                .update_in(
                    cx,
                    |shell, window, cx| if may_see { then(shell, window, cx) } else { shell.refuse_title(window, cx) },
                )
                .ok();
        })
        .detach();
    }

    fn reconcile_party_pending(&mut self, cx: &mut Context<Self>) {
        if self.party_pending_video.is_none() || self.party_starting {
            return;
        }
        let has_active_player = self.player.as_ref().is_some_and(|player| !player.read(cx).is_closing());
        if has_active_player {
            self.party_pending_video = None;
            return;
        }
        let is_picking_sources = self.details(cx).iter().any(|detail| detail.read(cx).is_picking_sources());
        if should_stay_out_for_pending(true, false, is_picking_sources) {
            self.party_pending_video = None;
            self.store.read(cx).backend.stay_out();
        }
    }

    fn refuse_title(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.together.update(cx, |together, _| together.is_apart = false);
        if std::mem::take(&mut self.party_starting) || self.party_pending_video.take().is_some() {
            self.store.read(cx).backend.stay_out();
        }
        let dialog = Dialog {
            title: t("Not for This Profile").into(),
            message: t("It is above the age limit of this profile, or nobody knows its age.").into(),
            actions: vec![DialogAction::new("ok", t("OK")).preferred()],
            ..Dialog::default()
        };
        self.host.update(cx, |host, cx| host.present_dialog(dialog, window, cx));
    }

    /// Plays something. If there is a card with this key, the film comes out of that.
    fn play(&mut self, watch: Rc<Watch>, card: Option<SharedString>, window: &mut Window, cx: &mut Context<Self>) {
        if self.asks_for_all(&watch, cx) {
            self.wanted = Some((watch, card));
            let dialog = Dialog {
                title: t("Put This On for Everyone?").into(),
                message: t("The others are watching something else.").into(),
                actions: vec![
                    DialogAction::new("not now", t("Not Now")).cancels(),
                    DialogAction::new(JUST_ME, t("Just Me")),
                    DialogAction::new(FOR_ALL, t("For Everyone")).preferred(),
                ],
                ..Dialog::default()
            };
            return self.host.update(cx, |host, cx| host.present_dialog(dialog, window, cx));
        }
        self.launch(watch, card, window, cx);
    }

    /// Whether it is for the user to say who sees `watch`. If not, the party knows it by now.
    fn asks_for_all(&self, watch: &Watch, cx: &mut Context<Self>) -> bool {
        let may_lead = self.store.read(cx).backend.may_lead();
        self.together.update(cx, |together, _| {
            let party = together.party.as_ref().filter(|_| together.is_open());
            let Some(party) = party.filter(|_| !together.leads_to(&watch.video)) else { return false };
            let is_same = party.media.as_ref().is_some_and(|media| media.video == watch.video);
            let is_shared = watch.has_sources() || watch.is_link;
            if is_same || !is_shared || !may_lead {
                together.is_apart = !is_same;
                return false;
            }
            if party.guests.len() < 2 {
                together.lead_to(watch.video.clone(), None);
                return false;
            }
            true
        })
    }

    fn launch(&mut self, watch: Rc<Watch>, card: Option<SharedString>, window: &mut Window, cx: &mut Context<Self>) {
        if self.party_pending_video.as_deref() == Some(watch.video.as_str()) {
            self.party_starting = true;
        }
        let title = watch.title.clone();
        self.if_allowed(&title, |shell, window, cx| shell.start(watch, card, window, cx), window, cx);
    }

    /// Everything else waits behind the film as it was.
    fn start(&mut self, watch: Rc<Watch>, card: Option<SharedString>, window: &mut Window, cx: &mut Context<Self>) {
        self.leaving = None;
        self.party_going = None;
        self.party_pending_video = None;
        self.party_starting = false;
        let is_there = self.player.as_ref().is_some_and(|before| !before.read(cx).is_over_page());
        if let Some(before) = self.player.take() {
            before.update(cx, |player, cx| player.end(window, cx));
        }
        let origin = card.filter(|_| !is_there).and_then(|card| Origin::of(&card.into(), window, cx));
        let (store, title) = (self.store.clone(), watch.title.clone());
        let together = self.together.clone();
        let player = cx.new(|cx| Player::new(watch, origin, is_there, together, store, window, cx));
        cx.subscribe_in(&player, window, move |shell, player, closed: &Closed, window, cx| {
            // Another one took its place.
            if shell.player.as_ref() != Some(player) {
                return;
            }
            if let Some((title, id, video)) = player.read(cx).shown().filter(|_| !closed.failed) {
                shell.ask_after(title, id, video, window, cx);
            }
            shell.leaving = shell.player.take();
            shell.together.update(cx, |together, _| together.is_apart = false);
            if !shell.is_room_open_on(&shell.host, cx) {
                shell.room = None;
            }
            window.focus(&shell.focus, cx);
            match shell.details(cx).last() {
                Some(detail) => {
                    // The sheet below it is on top again, so it has the keys.
                    window.focus(&detail.focus_handle(cx), cx);
                    detail.update(cx, |detail, cx| detail.played(closed.failed, cx))
                }
                None if closed.wants_others && !player.read(cx).is_link() => {
                    shell.open_title(&title, Wish::Choose, Zoom::in_place(), window, cx)
                }
                None => {}
            }
            shell.offer(window, cx);
            cx.notify();
        })
        .detach();
        cx.subscribe(&player, |_, _, _: &Arrived, cx| cx.notify()).detach();
        cx.subscribe(&player, |shell, player, _: &Gone, cx| {
            shell.leaving.take_if(|leaving| *leaving == player);
            cx.notify();
        })
        .detach();
        self.player = Some(player);
        cx.notify();
    }

    /// Asks how something was whose end was just seen, if nobody said so before.
    fn ask_after(&mut self, title: Rc<Title>, id: String, video: String, window: &mut Window, cx: &mut Context<Self>) {
        let backend = self.store.read(cx).backend.clone();
        if !backend.with_memory(|memory| memory.asks_rating) {
            return;
        }
        let asking = backend.spawn(backend.clone().unrated(title.kind, id.clone(), video));
        cx.spawn_in(window, async move |shell, cx| {
            let Some((part, parts)) = asking.await.ok().flatten() else { return };
            let name = part.name(&parts).unwrap_or_else(|| title.name.clone());
            shell
                .update_in(cx, |shell, window, cx| {
                    // Something else plays by now.
                    if shell.player.is_none() {
                        shell.show_opinion(
                            title,
                            id,
                            vec![part],
                            say!("How was {name}?"; name = name).into(),
                            window,
                            cx,
                        );
                    }
                })
                .ok();
        })
        .detach();
    }

    /// The same whenever the user wants to say it. What the title is kept by may have to be asked for first.
    fn ask_opinion(&mut self, title: Rc<Title>, known: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        let backend = self.store.read(cx).backend.clone();
        let own = Title::clone(&title);
        let asking = backend.spawn({
            let backend = backend.clone();
            async move {
                let id = match known {
                    Some(id) => id,
                    None => backend.catalog.id_of(&own).await,
                };
                (id.clone(), backend.parts(own.kind, id).await)
            }
        });
        cx.spawn_in(window, async move |shell, cx| {
            let Some((id, parts)) = asking.await.ok().filter(|(_, parts)| !parts.is_empty()) else { return };
            let name = title.name.clone().into();
            shell.update_in(cx, |shell, window, cx| shell.show_opinion(title, id, parts, name, window, cx)).ok();
        })
        .detach();
    }

    fn show_opinion(
        &mut self,
        title: Rc<Title>,
        id: String,
        parts: Vec<Part>,
        name: SharedString,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let first =
            title.season.and_then(|season| parts.iter().position(|part| part.season == Some(season))).unwrap_or(0);
        let view = cx.new(|cx| Opinion::new(self.store.clone(), title, id, Rc::new(parts), first, window, cx));
        cx.subscribe(&view, |shell, _, _: &Done, cx| shell.host.update(cx, |host, cx| host.dismiss(cx))).detach();
        let sheet = Opinion::sheet(view, name, window, cx);
        self.host.update(cx, |host, cx| host.present_sheet(sheet, window, cx));
    }

    fn open_title(&mut self, title: &Rc<Title>, wish: Wish, zoom: Zoom, window: &mut Window, cx: &mut Context<Self>) {
        // There is nothing to know about a file, and nobody to ask.
        if title.is_file() {
            return;
        }
        let own = title.clone();
        self.if_allowed(title, move |shell, window, cx| shell.show_title(&own, wish, zoom, window, cx), window, cx);
    }

    /// Shows a title on a sheet, above that of the title it was found on.
    fn show_title(&mut self, title: &Rc<Title>, wish: Wish, zoom: Zoom, window: &mut Window, cx: &mut Context<Self>) {
        let open = self.details(cx);
        if let Some(last) = open.last().filter(|_| open.len() >= DEEPEST) {
            // Somebody may be on top of it.
            if !matches!(self.host.read(cx).current(), Some(Presentation::Sheet(sheet)) if sheet.content.entity_id() == last.entity_id())
            {
                self.host.update(cx, |host, cx| host.dismiss(cx));
            }
            return last.update(cx, |detail, cx| detail.show(title.clone(), wish, window, cx));
        }
        let (store, host) = (self.store.clone(), self.host.clone());
        let detail = cx.new(|cx| Detail::new(title.clone(), wish, zoom.clone(), store, host, window, cx));
        cx.subscribe(&detail, |shell, _, _: &Close, cx| shell.host.update(cx, |host, cx| host.dismiss(cx))).detach();
        cx.observe(&detail, |shell, _, cx| shell.reconcile_party_pending(cx)).detach();
        let focus = detail.focus_handle(cx);
        let sheet = sheet(detail, title.name.clone(), focus, zoom, window);
        self.host.update(cx, |host, cx| host.present_sheet(sheet, window, cx));
    }

    fn open_person(&mut self, person: &Rc<Person>, zoom: Zoom, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = person.tmdb_id else { return };
        let portrait = cx.new(|cx| Portrait::new(person.clone(), id, zoom.clone(), self.store.clone(), window, cx));
        cx.subscribe(&portrait, |shell, _, _: &person::Close, cx| shell.host.update(cx, |host, cx| host.dismiss(cx)))
            .detach();
        let focus = portrait.focus_handle(cx);
        let sheet = sheet(portrait, person.name.clone(), focus, zoom, window);
        self.host.update(cx, |host, cx| host.present_sheet(sheet, window, cx));
    }

    /// Returns whether there was anything to go back from.
    fn back(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.settings.take().is_some() {
            if let Some(title) = self.interrupted.take()
                && self.store.read(cx).backend.has_source_addons()
            {
                self.open_title(&title, Wish::Choose, Zoom::in_place(), window, cx);
                cx.notify();
                return true;
            }
        } else if self.searching {
            self.end_search(window, cx);
        } else if self.browsing.is_empty()
            && self.tab == Tab::Library
            && self.library.as_ref().is_some_and(|library| library.update(cx, |library, cx| library.stop(cx)))
        {
            return true;
        } else if self.browsing.is_empty()
            && self.page().cloned().is_some_and(|page| page.update(cx, |page, cx| page.choose(None, cx)))
        {
            // It is the whole page again.
        } else if self.browsing.pop().is_some()
            || self.tab == Tab::Library
                && self.library.as_ref().is_some_and(|library| library.update(cx, |library, cx| library.back(cx)))
        {
            cx.notify();
        } else {
            return false;
        }
        window.focus(&self.focus, cx);
        cx.notify();
        true
    }

    fn start_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.searching {
            self.searching = true;
            let is_tv = tv::is_on(cx);
            let search = self.ensure_search(cx);
            // A field that has not closed yet turns around with all that was in it.
            let begins = self.grown.value <= 0.0;
            if begins {
                self.field.update(cx, |field, cx| field.set_text("", cx));
            }
            search.update(cx, |search, cx| {
                if begins {
                    search.open(cx);
                }
                search.show_letters(is_tv, cx);
            });
            self.tabs.update(cx, |tabs, cx| tabs.choose(None, cx));
            cx.notify();
        }
        self.field.update(cx, |field, cx| field.select_all(cx));
        let focus = self.field.focus_handle(cx);
        window.focus(&focus, cx);
        cx.notify();
    }

    fn end_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.searching {
            self.searching = false;
            self.typing = None;
            self.glow.forget();
            let place = self.place_of_tab(self.tab);
            self.tabs.update(cx, |tabs, cx| tabs.choose(place, cx));
            window.focus(&self.focus, cx);
            cx.notify();
        }
    }

    /// Remembers what was searched for.
    fn keep_words(&self, cx: &mut Context<Self>) {
        let words = self.field.read(cx).text().to_owned();
        self.store.read(cx).backend.remember(|memory| memory.searched(&words));
    }

    fn typed(&mut self, at_once: bool, cx: &mut Context<Self>) {
        let words = self.field.read(cx).text().to_owned();
        let search = self.ensure_search(cx);
        if at_once || words.trim().is_empty() {
            self.typing = None;
            search.update(cx, |search, cx| search.set_words(&words, cx));
        } else {
            self.typing = Some(cx.spawn(async move |shell, cx| {
                cx.background_executor().timer(TYPING).await;
                search.update(cx, |search, cx| search.set_words(&words, cx));
                shell
                    .update(cx, |shell, cx| {
                        shell.typing = None;
                        cx.notify();
                    })
                    .ok();
            }));
        }
    }

    fn open_settings(&mut self, part: settings::Part, window: &mut Window, cx: &mut Context<Self>) {
        let (store, host) = (self.store.clone(), self.host.clone());
        let settings = cx.new(|cx| Settings::new(part, store, host, window, cx));
        cx.subscribe_in(&settings, window, |shell, _, _: &settings::Close, window, cx| {
            shell.back(window, cx);
        })
        .detach();
        cx.subscribe_in(&settings, window, |shell, _, _: &settings::Restart, window, cx| shell.restart(window, cx))
            .detach();
        cx.subscribe_in(&settings, window, |shell, _, _: &settings::Newer, window, cx| shell.show_update(window, cx))
            .detach();
        cx.subscribe_in(&settings, window, |shell, _, _: &settings::News, window, cx| shell.tell_news(window, cx))
            .detach();
        cx.subscribe_in(&settings, window, |shell, _, settings::Turned(part): &settings::Turned, window, cx| {
            // All of it is made anew, with what somebody else has set.
            shell.open_settings(*part, window, cx);
        })
        .detach();
        cx.subscribe_in(&settings, window, |shell, _, about: &home::About, window, cx| {
            let (viewer, carried) = match about {
                home::About::SignIn => return shell.sign_in(window, cx),
                home::About::New => (None, None),
                home::About::Known(viewer, faces) => {
                    let id = viewer.id.clone().into();
                    (Some(viewer.clone()), Carried::new(faces, id, None, viewer::HEAD, window, cx))
                }
            };
            shell.edit_viewer(viewer, carried, window, cx);
        })
        .detach();
        self.settings = Some(settings);
        // The cards are gone with the page, so nothing can go back into one.
        self.host.update(cx, |host, cx| host.let_go_of_sheets(cx));
        window.focus(&self.focus, cx);
        cx.notify();
    }

    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let (key, modifiers) = (event.keystroke.key.as_str(), event.keystroke.modifiers);
        if key.eq_ignore_ascii_case("p")
            && modifiers.alt
            && (modifiers.control || modifiers.platform)
            && !modifiers.shift
        {
            preheat::toggle_overlay(window, cx);
            cx.stop_propagation();
            cx.notify();
            return;
        }
        // Whatever is open has the keys. Those that become text there still come by.
        if self.host.read(cx).current().is_some() || self.bin.is_some() || self.categories.is_some() {
            return;
        }
        let plain = !modifiers.modified();
        if self.who.is_some() || self.login.is_some() {
            let is_done = match key {
                "tab" if !modifiers.control && !modifiers.alt => {
                    if modifiers.shift {
                        window.focus_prev(cx)
                    } else {
                        window.focus_next(cx)
                    }
                    true
                }
                "f11" => {
                    if tv::is_on(cx) {
                        tv::set(false, window, cx)
                    } else {
                        window.toggle_fullscreen()
                    }
                    true
                }
                _ if !plain => false,
                _ => match (&self.login, &self.who) {
                    (Some(login), _) => login.clone().update(cx, |login, cx| login.key(event, window, cx)),
                    (None, Some(who)) => who.clone().update(cx, |who, cx| who.key(event, window, cx)),
                    (None, None) => false,
                },
            };
            if is_done {
                cx.stop_propagation();
            }
            return;
        }
        let writes = self.field.focus_handle(cx).is_focused(window);
        // The settings have fields of their own.
        let is_text = |stroke: &str| keys::is_writing(stroke) && (writes || self.settings.is_some());
        let act = Some(keys::stroke(&event.keystroke)).filter(|stroke| !is_text(stroke)).and_then(|stroke| {
            self.store.read(cx).backend.with_memory(|memory| keys::act(&stroke, Group::App, &memory.keys))
        });
        let done = match key {
            "tab" if !modifiers.control && !modifiers.alt => {
                if modifiers.shift {
                    window.focus_prev(cx)
                } else {
                    window.focus_next(cx)
                }
                true
            }
            "f11" if tv::is_on(cx) => {
                tv::set(false, window, cx);
                true
            }
            "f11" => {
                window.toggle_fullscreen();
                true
            }
            "left" if modifiers.alt => self.back(window, cx),
            // A row that is picked up is put down first.
            "escape"
                if plain && self.settings.clone().is_some_and(|settings| settings.update(cx, crate::order::let_go)) =>
            {
                true
            }
            "escape" if plain => self.back(window, cx),
            _ if act == Some(Act::Search) => {
                match self.settings.clone() {
                    Some(settings) => settings.update(cx, |settings, cx| settings.find(window, cx)),
                    None => self.start_search(window, cx),
                }
                true
            }
            _ if act == Some(Act::Settings) => {
                self.switch_settings(window, cx);
                true
            }
            _ if act == Some(Act::Tv) => {
                tv::set(!tv::is_on(cx), window, cx);
                true
            }
            // The page below has no keys while the settings are in its place.
            _ if self.settings.is_some() => {
                plain
                    && self
                        .settings
                        .clone()
                        .is_some_and(|settings| settings.update(cx, |settings, cx| settings.key(event, window, cx)))
            }
            _ if act == Some(Act::Open) => {
                self.ask_for_file(window, cx);
                true
            }
            _ if let Some(tab) = act.and_then(tab_of) => {
                self.show_tab(tab, window, cx);
                true
            }
            // Out of the field one gets to what was found.
            _ if plain && (!writes || key == "down") => {
                if self.searching {
                    self.search
                        .as_ref()
                        .is_some_and(|search| search.update(cx, |search, cx| search.key(key, window, cx)))
                } else if let Some(browse) = self.browsing.last() {
                    browse.update(cx, |browse, cx| browse.key(key, window, cx))
                } else if let Some(page) = self.page().cloned() {
                    page.update(cx, |page, cx| page.key(key, window, cx))
                } else if let Some(library) = self.library.clone() {
                    library.update(cx, |library, cx| library.key(key, window, cx))
                } else {
                    false
                }
            }
            _ => false,
        };
        let done = done || plain && tv::is_on(cx) && self.step_in_bar(key, window, cx);
        // Above a page there is only the bar.
        let done = done
            || key == "up" && plain && !writes && self.settings.is_none() && {
                let tabs = self.tabs.focus_handle(cx);
                window.focus(&tabs, cx);
                true
            };
        if done {
            cx.stop_propagation();
        }
    }

    /// Goes from the tabs to what is beside them, and back.
    fn step_in_bar(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let [profile, search] = &self.beside_tabs;
        let tabs = self.tabs.focus_handle(cx);
        let next = match key {
            "left" if tabs.is_focused(window) => search,
            "left" if search.is_focused(window) => profile,
            "right" if profile.is_focused(window) => search,
            "right" if search.is_focused(window) => &tabs,
            _ => return false,
        };
        window.focus(next, cx);
        true
    }

    /// The search is an icon that grows into a field. The icon is the same one all the time, so nothing jumps
    /// when it is a button again.
    fn finder(&mut self, room: f32, window: &mut Window, cx: &mut Context<Self>) -> gpui::AnyElement {
        let now = cx.background_executor().now();
        let time = self.grew.map_or(0.0, |grew| now.saturating_duration_since(grew).as_secs_f64().min(0.05));
        self.grown.target = if self.searching { 1.0 } else { 0.0 };
        if cx.reduce_motion() {
            self.grown = Animated::at(self.grown.target);
        }
        // It swings a little past its width when it opens. Closing, it arrives with some speed left, because the
        // icon would creep over the last pixels otherwise.
        let spring = if self.searching { Spring::from_response(0.44, 0.74) } else { Spring::from_response(0.36, 0.84) };
        self.grown.advance(spring, time);
        if !self.searching && self.grown.value <= 0.0 {
            self.grown.set(0.0);
        }
        self.grew = self.grown.settle(0.001, 0.01).then_some(now);
        if self.grew.is_some() {
            window.request_animation_frame();
        }
        let icon = |ink: DynamicColor| {
            let place = div().absolute().top_0().left_0().size(px(TOOL)).flex().items_center().justify_center();
            place.child(Symbol::MAGNIFYING_GLASS.icon(14.0, ink))
        };
        if self.grown.value <= 0.0 && !self.searching {
            let start = cx.listener(|shell, _: &gpui::ClickEvent, window, cx| shell.start_search(window, cx));
            let focus = &self.beside_tabs[1];
            let ink = if is_lit(focus, window, cx) { DynamicColor::SYSTEM_BACKGROUND } else { DynamicColor::LABEL };
            return tool_bare(focus, "search", t("Search"), window, cx)
                .relative()
                .child(icon(ink))
                .on_click(start)
                .into_any_element();
        }
        let grown = self.grown.value.max(0.0);
        self.glass.set_opacity(ease(4.0 * grown));
        // The words come once there is room for them, and are gone before the room is.
        let seen = ease(((grown - 0.3) / 0.6).clamp(0.0, 1.0)) as f32;
        let (described, busy) =
            self.search.as_ref().map_or((false, false), |search| search.update(cx, |search, cx| search.looks_for(cx)));
        self.glow.follow(described, busy || self.typing.is_some(), now);
        if self.glow.moves(now) {
            window.request_animation_frame();
        }
        let still = cx.reduce_motion();
        let width = crate::design::snap(f64::from(TOOL) + f64::from(room - TOOL) * grown, window) as f32;
        let field = self.field.focus_handle(cx);
        div()
            .id("finder")
            .relative()
            .h(px(TOOL))
            .w(px(width))
            .on_mouse_down(MouseButton::Left, move |_, window, cx| window.focus(&field, cx))
            // Before the field in it hears of that, which would only take the focus.
            .capture_any_mouse_down(cx.listener(|shell, event: &gpui::MouseDownEvent, window, cx| {
                if !shell.searching && event.button == MouseButton::Left {
                    shell.start_search(window, cx);
                    cx.stop_propagation();
                }
            }))
            .child(self.glass.element())
            .children(self.glow.beam(still, now))
            .child(
                div().absolute().inset_0().left(px(WORDS)).overflow_hidden().child(
                    // They follow the icon out of its place.
                    div()
                        .relative()
                        .left(px(-10.0 * (1.0 - seen)))
                        .h_full()
                        .w(px(room - WORDS))
                        .opacity(seen)
                        .child(self.field.clone()),
                ),
            )
            .child(icon(DynamicColor::LABEL).opacity(1.0 - 0.4 * seen))
            .children(self.glow.ring(still, now))
            .into_any_element()
    }

    /// The face in the bar, which waits for the one that is on its way there.
    fn own_face(&self, own: &str, side: f32) -> gpui::Div {
        let face = self.face.clone();
        let place = canvas(move |bounds, _, _| face.set(Some(bounds)), |_, (), _, _| {}).absolute().inset_0();
        div().relative().child(place).child(avatar(own, side).when(self.flown.is_some(), |view| view.invisible()))
    }

    fn fly(&mut self, window: &Window, cx: &gpui::App) -> Option<impl IntoElement + use<>> {
        let flown = self.flown.as_mut()?;
        let mut is_there = false;
        if !flown.is_early {
            let now = cx.background_executor().now();
            let time =
                flown.at.replace(now).map_or(0.0, |at| now.saturating_duration_since(at).as_secs_f64().min(0.05));
            let mut moves = false;
            for (way, response) in flown.ways.iter_mut().zip([0.5, 0.4]) {
                way.advance(Spring::from_response(response, 0.92), time);
                moves |= way.settle(0.0005, 0.005);
            }
            is_there = !moves;
            window.request_animation_frame();
        }
        let [across, down] = flown.ways.map(|way| way.value as f32);
        let (own, from, face) = (flown.avatar, flown.from, self.face.clone());
        // The one in the bar is seen from the next frame on.
        self.flown = self.flown.take().filter(|_| !is_there);
        let paint = canvas(
            |_, _, _| {},
            move |_, (), window, cx| {
                let to = face.get().unwrap_or(from);
                let side = from.size.width + (to.size.width - from.size.width) * down;
                let (first, last) = (from.center(), to.center());
                let middle = gpui::point(first.x + (last.x - first.x) * across, first.y + (last.y - first.y) * down);
                crate::avatar::paint(own, middle, side, window, cx);
            },
        );
        Some(paint.absolute().inset_0())
    }

    /// Who watches, with a mark that there is more below.
    fn profile_on_tv(&self, window: &mut Window, cx: &mut Context<Self>) -> gpui::Stateful<gpui::Div> {
        let focus = &self.beside_tabs[0];
        let is_lit = is_lit(focus, window, cx);
        let light = color(DynamicColor::LABEL, window, cx);
        let ink = if is_lit { DynamicColor::SYSTEM_BACKGROUND } else { DynamicColor::LABEL };
        div()
            .id("profile")
            .role(gpui::Role::Button)
            .aria_label(t("Profile"))
            .track_focus(focus)
            .h(px(TOOL))
            .px(px(8.0))
            .rounded_full()
            .flex()
            .items_center()
            .gap(px(4.0))
            .when(is_lit, |view| view.bg(light))
            .map(|view| match self.store.read(cx).viewer() {
                Some(viewer) => view.child(self.own_face(viewer.avatar, 26.0)),
                None => view.child(Symbol::PERSON_CIRCLE.icon(19.0, ink)),
            })
            .child(symbols::BELOW.icon(8.0, ink))
    }

    /// How all downloads that are on their way are doing, and for a moment that they are here.
    fn fetching(&mut self, now: Instant, cx: &mut Context<Self>) -> Option<Stand> {
        let store = self.store.read(cx);
        let own = || store.downloads().iter().filter_map(|entry| entry.download.as_deref());
        let going: Vec<_> = own().filter(|download| download.state == State::Downloading).collect();
        if !going.is_empty() {
            let of = |download: &Download| download.total.unwrap_or(0) as f64;
            let all: f64 = going.iter().map(|download| of(download)).sum();
            let here: f64 = going.iter().map(|download| fraction(download) * of(download)).sum();
            let ids = going.iter().map(|download| download.id.clone()).collect();
            (self.fetching, self.fetched) = (ids, None);
            return Some(if here > 0.0 { Stand::Going(here / all) } else { Stand::Waits });
        }
        let before = std::mem::take(&mut self.fetching);
        if own().any(|download| download.state == State::Done && before.contains(&download.id)) {
            self.fetched = Some(now);
            cx.spawn(async move |shell, cx| {
                cx.background_executor().timer(FETCHED).await;
                shell.update(cx, |_, cx| cx.notify()).ok();
            })
            .detach();
        }
        self.fetched.filter(|at| now.saturating_duration_since(*at) < FETCHED).map(|_| Stand::Done)
    }

    fn bar(&mut self, grid: &Grid, offset: f64, window: &mut Window, cx: &mut Context<Self>) -> gpui::Div {
        let veil = self.dims.at((offset / 40.0).clamp(0.0, 1.0), window, cx);
        let finder = self.finder(FIELD.min(grid.width - 640.0).max(180.0), window, cx);
        let veil = canvas(|_, _, _| {}, move |bounds, (), window, cx| paint_veil(veil, bounds.origin, window, cx))
            .absolute()
            .inset_0();
        let bar = div().absolute().top_0().left_0().w_full().h(px(BAR)).child(veil);
        let show_profile = cx.listener(|shell, _: &gpui::ClickEvent, window, cx| shell.show_profile(window, cx));
        if tv::is_on(cx) {
            let profile = self.profile_on_tv(window, cx).on_click(show_profile);
            let side = || div().absolute().top_0().h_full().flex().items_center();
            let middle = side().left_0().w_full().justify_center().gap(px(6.0)).child(finder).child(self.tabs.clone());
            return bar
                .child(middle)
                .child(side().left(px(TV_INSET)).child(profile))
                .child(side().right(px(grid.margin)).child(WORDMARK.element(20.0, DynamicColor::LABEL)));
        }
        let stand = self.fetching(cx.background_executor().now(), cx);
        let is_there = glide("fetching", f64::from(u8::from(stand.is_some())), window, cx).clamp(0.0, 1.0) as f32;
        let fetching = (is_there > 0.0).then(|| {
            let own = dial::button("all downloads".into(), stand.unwrap_or(Stand::Done), window, cx)
                .aria_label(t("Downloads"))
                .on_click(cx.listener(|shell, _, _, cx| {
                    let part = crate::library_page::Part::Downloads;
                    shell.store.update(cx, |_, cx| cx.emit(Go::Library(part)));
                }));
            // It makes room for itself, and gives that back.
            div().occlude().flex_none().w(px(dial::BUTTON * is_there)).opacity(is_there).child(own)
        });
        let profile = match self.store.read(cx).viewer() {
            Some(viewer) => tool_bare(&self.beside_tabs[0], "profile", t("Profile"), window, cx)
                .child(self.own_face(viewer.avatar, 24.0)),
            None => tool_with(&self.beside_tabs[0], "profile", Symbol::PERSON_CIRCLE, t("Profile"), window, cx),
        };
        let profile = profile.on_click(show_profile);
        bar.child(title_bar::drags("drag").absolute().inset_0())
            .child(
                div()
                    .absolute()
                    .left(px(grid.margin.max(title_bar::before())))
                    .h_full()
                    .flex()
                    .items_center()
                    .gap(px(18.0))
                    .child(div().relative().top(px(2.0)).child(WORDMARK.element(20.0, DynamicColor::LABEL)))
                    .child(div().occlude().child(self.tabs.clone())),
            )
            .child(
                div()
                    .absolute()
                    .right(px(beside_bar().max(title_bar::after())))
                    .h_full()
                    .flex()
                    .items_center()
                    .gap(px(4.0))
                    .children(fetching)
                    .child(div().occlude().child(finder))
                    .child(div().occlude().child(profile)),
            )
    }
}

/// What is beside the bar at its right end.
fn beside_bar() -> f32 {
    12.0 + if title_bar::is_bare() { 0.0 } else { title_bar::BUTTONS }
}

/// Whether a pending watch-party `go_together` flow has been cancelled and should call `stay_out()`.
/// True whenever `Sources` closes without starting playback, even if `Detail` remains open.
fn should_stay_out_for_pending(has_pending: bool, has_active_player: bool, is_picking_sources: bool) -> bool {
    has_pending && !has_active_player && !is_picking_sources
}

/// The page an act goes to.
fn tab_of(act: Act) -> Option<Tab> {
    match act {
        Act::Home => Some(Tab::Home),
        Act::Movies => Some(Tab::Movies),
        Act::Shows => Some(Tab::Shows),
        Act::Anime => Some(Tab::Anime),
        Act::Library => Some(Tab::Library),
        _ => None,
    }
}

/// What the title of a card is kept by, as far as that is known.
/// Does what was chosen in the menu of a card with what the user keeps.
fn change(backend: &Arc<Backend>, act: &str, title: &Title, id: &str, going: Option<&Progress>) {
    match (act, going) {
        ("keep" | "drop", _) if backend.is_kept(id) != (act == "keep") => backend.toggle_planned(title, id),
        ("watched", Some(going)) => {
            backend.finish_watching(going);
            backend.tell_seen(title, id, vec![going.video_id.clone()]);
        }
        ("watched", None) => {
            backend.mark(title, id, None, true);
            backend.tell_seen(title, id, vec![id.to_owned()]);
        }
        ("unwatched", _) => {
            let was_seen = backend.done(id).contains(id);
            backend.mark(title, id, None, false);
            backend.tell_unseen(title.kind, id, if was_seen { std::slice::from_ref(&id) } else { &[] });
        }
        _ => {}
    }
}

/// Where the window is, or was before it filled the screen.
pub fn place(window: &Window, cx: &gpui::App) -> Option<memory::Place> {
    let screen = window.display(cx)?.uuid().ok()?.to_string();
    let bounds = window.window_bounds();
    let is_maximized = matches!(bounds, gpui::WindowBounds::Maximized(_));
    let gpui::Bounds { origin, size } = bounds.get_bounds();
    let [x, y, width, height] = [origin.x, origin.y, size.width, size.height].map(f32::from);
    Some(memory::Place { screen, x, y, width, height, is_maximized })
}

/// How much of the veil below the bar is seen. Each page has its own, which comes and goes with it.
#[derive(Default)]
struct Dims {
    page: Option<gpui::EntityId>,
    before: f64,
    now: f64,
    turned: Option<Instant>,
}

impl Dims {
    fn at(&mut self, own: f64, window: &Window, cx: &gpui::App) -> f64 {
        let now = cx.background_executor().now();
        let time = self.turned.map_or(f64::MAX, |turned| now.saturating_duration_since(turned).as_secs_f64());
        if time >= CROSSES || cx.reduce_motion() {
            self.turned = None;
            self.now = own;
        } else {
            window.request_animation_frame();
            let [left, come] = crossing(time);
            self.now = self.before * left + own * come;
        }
        self.now
    }
}

/// What goes on below the bar gets dimmer and loses its shapes towards the edge, so that the bar can be read.
fn paint_veil(seen: f64, origin: gpui::Point<gpui::Pixels>, window: &mut Window, cx: &gpui::App) {
    if seen <= 0.0 {
        return;
    }
    let appearance = crate::design::appearance(window, cx);
    let ground: Color = DynamicColor::SYSTEM_BACKGROUND.resolve(appearance);
    // Most pictures are dark, and dark words need more to stand out from them.
    let (wide, near) = if appearance == Appearance::Dark { (0.6, 0.5) } else { (0.78, 0.7) };
    let width = f64::from(f32::from(window.viewport_size().width));
    let veil = Layer::new();
    veil.set_frame(rect(0.0, 0.0, width, f64::from(BAR) + 36.0));
    // Each blur adds to those below it, and none has an edge where it ends.
    for (below, radius) in [(28.0, 1.5), (16.0, 4.0), (6.0, 9.0)] {
        let frame = rect(0.0, 0.0, width, f64::from(BAR) + below);
        let blur = BackdropLayer::new();
        blur.set_frame(frame);
        blur.set_scale(0.5);
        blur.set_filters(vec![Filter::Blur { radius }]);
        let mask = Layer::new();
        mask.set_frame(frame);
        mask.set_contents(Contents::Gradient {
            colors: [Color::BLACK, Color::BLACK.with_alpha(0.0)],
            start: point(0.5, 0.55),
            end: point(0.5, 1.0),
        });
        blur.set_mask(Some(mask));
        veil.add_sublayer(&blur);
    }
    for (height, alpha) in [(f64::from(BAR) + 36.0, wide), (f64::from(BAR) + 4.0, near)] {
        veil.add_sublayer(&crate::design::fade(
            rect(0.0, 0.0, width, height),
            ground.with_alpha(alpha),
            ground.with_alpha(0.0),
        ));
    }
    veil.set_opacity(seen);
    uiui::paint(&veil, origin, gpui::Bounds::new(Default::default(), window.viewport_size()), window);
}

impl Shell {
    /// The page with the bar above it.
    fn pages(&mut self, window: &mut Window, cx: &mut Context<Self>) -> gpui::AnyElement {
        let grid = Grid::of(window.viewport_size().width.into());
        let now = cx.background_executor().now();
        let covered = self.host.read(cx).current().is_some() || self.player.is_some();
        let watched = !covered && !self.searching && self.browsing.is_empty() && window.is_window_active();
        // A page below something is drawn again only when it changes. That leaves more time for what moves.
        let is_below = covered || self.host.read(cx).is_animating();
        let was_below = std::mem::replace(&mut self.covered, is_below);
        self.store.update(cx, |store, cx| {
            store.set_viewport(window.viewport_size(), window.scale_factor(), cx);
            store.grid = Some(grid);
            store.is_watched = watched;
            // Such a page does not ask for its pictures, but still needs them.
            if !is_below && !was_below {
                store.tidy(now);
            } else if is_below && !was_below {
                store.evict_pictures(now);
            }
        });
        let content = self.ensure_content(window, cx);
        let key = ("page", content.entity_id());
        if self.dims.page.replace(content.entity_id()).is_some_and(|before| before != content.entity_id()) {
            self.dims = Dims { page: self.dims.page, before: self.dims.now, now: 0.0, turned: Some(now) };
        }
        let content = if is_below && was_below {
            content.cached(gpui::StyleRefinement::default().size_full()).into_any_element()
        } else {
            content.into_any_element()
        };
        let offset = if self.searching {
            self.search.as_ref().map_or(0.0, |search| search.read(cx).offset())
        } else if let Some(browse) = self.browsing.last() {
            browse.read(cx).offset()
        } else {
            self.page().map_or_else(
                || self.library.as_ref().map_or(0.0, |library| library.read(cx).offset()),
                |page| page.read(cx).offset(),
            )
        };
        let aurora = self.glow.aurora(cx.reduce_motion(), now, self.epoch);
        div()
            .size_full()
            .relative()
            .overflow_hidden()
            .children(aurora)
            .child(flow("page").size_full().keeps_size().crosses().item(key, div().size_full().child(content)))
            .child(self.bar(&grid, offset, window, cx))
            .into_any_element()
    }
}

impl Render for Shell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(frames) = cx.try_global::<crate::Frames>() {
            frames.0.borrow_mut().push(std::time::SystemTime::now());
        }
        self.match_tabs(window, cx);
        let is_film = self.player.as_ref().is_some_and(|player| !player.read(cx).is_over_page());
        let is_shut = !is_film && (self.login.is_some() || self.who.is_some());
        let (key, content) = if is_film {
            (("film", cx.entity_id()), div().into_any_element())
        } else if let Some(login) = &self.login {
            (("login", login.entity_id()), login.clone().into_any_element())
        } else if let Some(who) = &self.who {
            (("who", who.entity_id()), who.clone().into_any_element())
        } else if let Some(settings) = &self.settings {
            self.covered = false;
            self.store.update(cx, |store, _| store.is_watched = false);
            (("settings", settings.entity_id()), settings.clone().into_any_element())
        } else {
            (("pages", cx.entity_id()), self.pages(window, cx))
        };
        // Other colors come over the old ones, as another page does.
        let look = match (appearance(window, cx), tv::is_on(cx)) {
            (Appearance::Dark, false) => "dark",
            (Appearance::Light, false) => "light",
            (Appearance::Dark, true) => "dark tv",
            (Appearance::Light, true) => "light tv",
        };
        let key = (ElementId::from(key), look);
        if !is_film && self.drawn.replace(key.clone()).is_some_and(|before| before != key) {
            self.host.update(cx, |host, cx| host.end_closing(cx));
        }
        let ground = color(DynamicColor::SYSTEM_BACKGROUND, window, cx);
        // A small window is only for the film.
        let is_small = self.player.as_ref().is_some_and(|player| player.read(cx).is_small());
        let costs = self.match_costs(window, cx).filter(|_| !is_small);
        // A menu can be read also where they are.
        let host = self.host.read(cx);
        let is_below = !is_film && (host.current().is_some() || host.is_animating());
        let active_layer = if is_film
            || is_shut
            || self.settings.is_some()
            || self.bin.is_some()
            || self.categories.is_some()
            || self.pen.is_some()
            || host.is_animating()
        {
            ActiveLayer::Suppressed
        } else {
            match host.current() {
                None => ActiveLayer::Page,
                Some(Presentation::Sheet(sheet)) => {
                    let is_detail_cards = sheet
                        .content
                        .clone()
                        .downcast::<Detail>()
                        .ok()
                        .is_some_and(|detail| !detail.read(cx).is_picking_sources());
                    let is_portrait = sheet.content.clone().downcast::<Portrait>().is_ok();
                    if is_detail_cards || is_portrait { ActiveLayer::Sheet } else { ActiveLayer::Suppressed }
                }
                Some(_) => ActiveLayer::Suppressed,
            }
        };
        let preheat_ctx = FrameContext {
            active_layer,
            is_resizing: self.store.read(cx).is_resizing(),
            is_focused: window.is_window_active(),
            viewport: window.viewport_size(),
        };
        preheat::update_frame_context(preheat_ctx, cx);
        let preheat_overlay = (!is_film && !is_small).then(|| self.match_preheat_overlay(cx)).flatten();
        let (below, costs) = if is_below { (costs, None) } else { (None, costs) };
        // What is open over the page goes and comes with it.
        let content = div()
            .size_full()
            .relative()
            .child(content)
            .children(below)
            .when(!is_film, |view| view.child(preheat::sheet_barrier_canvas()).child(self.host.clone()));
        // Below a film nothing is drawn, and what was there is there again at once.
        let content = (!is_film).then(|| flow("window").size_full().keeps_size().crosses().item(key, content));
        // Nothing else is ever dragged in here.
        let drop = cx.has_active_drag().then(|| {
            div().size_full().flex().items_center().justify_center().bg(gpui::black().opacity(0.8)).child(heading(
                t("Drop to Play"),
                PAGE_TITLE,
                DynamicColor::LABEL.map(|_, _| Color::WHITE),
                window,
            ))
        });
        let over = |id: &'static str| flow(id).absolute().inset_0().keeps_size();
        let notes = (!is_shut && !is_small).then(|| self.together.read(cx).notes(self.is_room_open(cx)));
        // Whoever asks is on the sheet of the friends while that is there.
        let is_with_friends = self.friends.as_ref().is_some_and(|friends| friends.upgrade().is_some());
        let has_invite = !is_with_friends && self.people.as_ref().is_some_and(|people| people.read(cx).is_asked());
        // The others make room as it comes, and close up as it goes.
        let below = glide("invited", if has_invite { 52.0 } else { 0.0 }, window, cx) as f32;
        let asks = (!is_shut && !is_small && !self.is_room_open(cx))
            .then(|| Together::asks(&self.together, below, window, cx));
        let invite = self
            .people
            .as_ref()
            .filter(|_| !is_shut && !is_small)
            .map(|people| People::invite(people, has_invite, window, cx));
        let pen = self.pen.clone().map(|pen| (("pen", pen.entity_id()), div().size_full().child(pen)));
        // The window can be moved by its bar also while a sheet lies over it.
        let has_sheet = !is_film
            && !is_shut
            && (self.bin.is_some()
                || self.categories.is_some()
                || matches!(self.host.read(cx).current(), Some(Presentation::Sheet(_) | Presentation::Tray(_))));
        let strip = has_sheet.then(|| title_bar::drags("strip").absolute().top_0().left_0().w_full().h(px(SHEET_EDGE)));
        let has_buttons = !is_film && !tv::is_on(cx) && !title_bar::is_bare();
        let flown = self.fly(window, cx);
        let film = self.player.clone().or(self.leaving.clone());
        let dark = film.as_ref().map_or(0.0, |film| film.read(cx).covers_corner());
        div()
            .id("window")
            .size_full()
            .relative()
            .font(uiui::font())
            .text_size(px(17.0))
            .line_height(px(22.0))
            .text_color(color(DynamicColor::LABEL, window, cx))
            .on_drop(cx.listener(|shell, dropped: &gpui::ExternalPaths, window, cx| {
                shell.open_files(dropped.paths(), window, cx)
            }))
            // A film is below what is drawn, and has no ground and keys of its own.
            .when(!is_film, |root| root.bg(ground).track_focus(&self.focus).on_key_down(cx.listener(Self::key)))
            .when(!is_film && !is_shut, |root| {
                root.on_mouse_down(
                    MouseButton::Navigate(NavigationDirection::Back),
                    cx.listener(|shell, _, window, cx| {
                        shell.back(window, cx);
                    }),
                )
            })
            .child(preheat::capture_canvas(self.store.clone()))
            .children(film.as_ref().filter(|_| is_film).and_then(|film| film.read(cx).backdrop()))
            .children(content)
            // It is one and the same below the pages, over them and without them.
            .children(film.map(|film| div().absolute().inset_0().child(film)))
            .children(self.bin.clone().filter(|_| !is_film).map(|bin| div().absolute().inset_0().child(bin)))
            .children(self.categories.clone().filter(|_| !is_film).map(|all| div().absolute().inset_0().child(all)))
            .children(notes)
            .children(asks)
            .children(invite)
            .child(over("pen over all").items(pen))
            .children(strip)
            .when(has_buttons, |root| root.child(title_bar::buttons(dark, [0.0; 2], window, cx)))
            .child(over("drop").items(drop.map(|drop| ("drop", drop))))
            .children(flown)
            .children(costs)
            .children(preheat_overlay)
            .children(title_bar::edges(window))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn party_pending_video_clears_when_sources_cancelled_even_if_detail_stays_open() {
        // Still actively picking a source inside Detail -> keep waiting.
        assert!(!should_stay_out_for_pending(true, false, true));
        // Sources dismissed back to Detail (`is_picking_sources == false`) without starting playback -> stay_out!
        assert!(should_stay_out_for_pending(true, false, false));
        // Playback already started -> never call stay_out.
        assert!(!should_stay_out_for_pending(true, true, false));
        // Nothing pending -> no-op.
        assert!(!should_stay_out_for_pending(false, false, false));
    }
}
