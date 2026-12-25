//! Watch parties, as the window shows them: a sheet with who is there and what they say, and what is said for a
//! moment beside a film.

use crate::avatar::avatar;
use crate::design::{TITLE, button, color, glass, heading, plate};
use crate::empty::{self, Empty};
use crate::form::{answers, small, telling};
use crate::go::{Go, Watch};
use crate::steer::{reach, spot, walk};
use crate::store::Store;
use crate::symbols;
use gpui::{
    AnyElement, App, ClickEvent, ClipboardItem, Context, Div, Entity, EventEmitter, FocusHandle, Focusable, FontWeight,
    Role, ScrollHandle, SharedString, Stateful, Task, Window, div, prelude::*, px,
};
use polarity_backend::party::{FACES, Guest, LETTERS, Media, Party, Rule, Said, Stands};
use polarity_backend::say;
use polarity_backend::words::t;
use std::rc::Rc;
use std::time::{Duration, Instant};
use uiui::colors::DynamicColor;
use uiui::flow::flow;
use uiui::letters::morph;
use uiui::{
    GlassButton, GlassButtonEvent, GlassButtonSize, Menu, MenuItem, PresentationHost, PresentationResult, Sheet,
    TextField, TextFieldEvent, TextFieldStyle,
};

const SMALL: [f32; 2] = [420.0, 252.0];
const WIDE: [f32; 2] = [780.0, 560.0];
const PEOPLE: f32 = 320.0;
/// How long somebody's words stay beside a film.
const STAY: Duration = Duration::from_secs(6);
/// The letters of the app have a heart as well, but not in colour.
const EMOJI: &str = if cfg!(windows) {
    "Segoe UI Emoji"
} else if cfg!(target_os = "macos") {
    "Apple Color Emoji"
} else {
    "Noto Color Emoji"
};
/// No more than this many words and faces at once.
const MOST: usize = 5;
/// How long the list takes to make room for new words.
const GROWS: Duration = Duration::from_millis(600);

/// The party the user is in, if any.
pub struct Together {
    store: Entity<Store>,
    pub party: Option<Party>,
    /// What somebody said just now.
    fresh: Vec<Said>,
    /// The one that was said last.
    heard: Option<String>,
    /// The video this window went to last because of the party.
    followed: Option<String>,
    /// Why it is over, until somebody read that.
    pub over: Option<SharedString>,
    _hearing: Task<()>,
}

impl Together {
    pub fn new(store: Entity<Store>, cx: &mut Context<Self>) -> Self {
        let backend = store.read(cx).backend.clone();
        let hearing = cx.spawn(async move |own, cx| {
            loop {
                backend.party_changed().await;
                let (party, over) = (backend.party(), backend.party_over());
                if own.update(cx, |own: &mut Self, cx| own.hear(party, over, cx)).is_err() {
                    return;
                }
            }
        });
        Self { store, party: None, fresh: Vec::new(), heard: None, followed: None, over: None, _hearing: hearing }
    }

    fn hear(&mut self, party: Option<Party>, over: Option<String>, cx: &mut Context<Self>) {
        // Most of what comes in is only that the others are still there.
        if self.party == party && over.is_none() {
            return;
        }
        let is_new = self.party.is_none();
        self.party = party;
        self.over = over.map(Into::into).or(self.over.take());
        let Some(party) = &self.party else {
            (self.fresh, self.heard, self.followed) = (Vec::new(), None, None);
            return cx.notify();
        };
        if let Some(last) = party.chat.last().filter(|last| self.heard.as_ref() != Some(&last.id)) {
            self.heard = Some(last.id.clone());
            if !last.is_me && !is_new {
                let id = last.id.clone();
                self.fresh.push(last.clone());
                cx.spawn(async move |own, cx| {
                    cx.background_executor().timer(STAY).await;
                    own.update(cx, |own, cx| {
                        own.fresh.retain(|said| said.id != id);
                        cx.notify();
                    })
                    .ok();
                })
                .detach();
            }
        }
        let media = party.media.clone().filter(|_| party.stands != Stands::Knocking);
        if let Some(media) = media.filter(|media| self.followed.as_ref() != Some(&media.video)) {
            self.followed = Some(media.video.clone());
            self.store.update(cx, |_, cx| cx.emit(Go::Together(media)));
        }
        cx.notify();
    }

    /// Whether somebody is let in, and not only waits at the door.
    pub fn is_open(&self) -> bool {
        self.party.as_ref().is_some_and(|party| party.stands != Stands::Knocking && party.media.is_some())
    }

    /// Begins one with what plays here.
    pub fn begin(&mut self, media: &Media, position: f64, is_paused: bool, cx: &mut Context<Self>) {
        (self.followed, self.over) = (Some(media.video.clone()), None);
        self.store.read(cx).backend.start_party(media, position, is_paused);
        let party = self.store.read(cx).backend.party();
        self.hear(party, None, cx);
    }

    /// What is to be seen for a moment. `is_open` is whether the sheet is, where the words are anyway.
    pub fn notes(&self, is_open: bool) -> AnyElement {
        let party_notes = self.party.as_ref().map(|party| party.notes.as_slice()).unwrap_or_default();
        let fresh = if is_open { &[][..] } else { self.fresh.as_slice() };
        let total = party_notes.len() + fresh.len();
        if total == 0 {
            return flow("notes")
                .absolute()
                .top(px(crate::design::BAR + 12.0))
                .right(px(24.0))
                .items_end()
                .gap(px(8.0))
                .hugs(1.0)
                .comes_from(32.0, 0.0)
                .into_any_element();
        }
        let first = total.saturating_sub(MOST);
        let [ink, soft] = [gpui::white(), gpui::white().opacity(0.7)];
        let from_party = party_notes
            .iter()
            .skip(first)
            .map(|note| (note.id.clone(), note.who.clone(), note.words.clone(), note.is_face));
        let from_fresh = fresh
            .iter()
            .skip(first.saturating_sub(party_notes.len()))
            .map(|said| (said.id.clone(), Some((said.name.clone(), said.avatar.clone())), said.words.clone(), false));
        let rows = from_party.chain(from_fresh).map(|(id, who, text, is_face)| {
            let (name, face) = who.map_or((None, None), |(name, face)| (Some(name), Some(face)));
            let words = div()
                .min_w_0()
                .line_clamp(3)
                .text_size(px(if is_face { 22.0 } else { 14.0 }))
                .line_height(px(if is_face { 26.0 } else { 19.0 }));
            let view = div()
                .max_w(px(320.0))
                .py(px(7.0))
                .pl(px(if name.is_some() { 7.0 } else { 14.0 }))
                .pr(px(14.0))
                .rounded(px(20.0))
                .bg(gpui::black().opacity(0.72))
                .flex()
                .items_center()
                .gap(px(9.0))
                .text_color(ink)
                .children(face.map(|face| avatar(&face, 26.0)))
                .children(name.map(|name| {
                    div().flex_none().text_size(px(14.0)).font_weight(FontWeight::MEDIUM).text_color(soft).child(name)
                }))
                .child(words.when(is_face, |view| view.font_family(EMOJI)).child(text));
            (SharedString::from(id), view)
        });
        // They come from the edge they are at, and those above make room.
        flow("notes")
            .absolute()
            .top(px(crate::design::BAR + 12.0))
            .right(px(24.0))
            .items_end()
            .gap(px(8.0))
            .hugs(1.0)
            .comes_from(32.0, 0.0)
            .items(rows)
            .into_any_element()
    }
}

/// The sheet is done.
pub enum Leave {
    Close,
    /// It needs another size.
    Turn,
    /// To where somebody signs in.
    SignIn,
    /// To the friends, to ask some of them.
    Friends,
}

/// What plays here, which a party can begin with.
#[derive(Clone)]
pub struct Shown {
    pub media: Media,
    pub position: f64,
    pub is_paused: bool,
}

/// The address of a film that somebody wants to see with others, and where they are in it.
#[derive(Clone)]
pub struct Given {
    pub address: String,
    pub at: u32,
}

pub struct Room {
    store: Entity<Store>,
    together: Entity<Together>,
    party: Option<Rc<Party>>,
    has_friends: bool,
    host: Entity<PresentationHost>,
    shown: Option<Shown>,
    given: Option<Given>,
    focus: FocusHandle,
    code: Entity<TextField>,
    words: Entity<TextField>,
    told: Option<SharedString>,
    is_wide: bool,
    is_done: bool,
    /// The last words, and when they came. The list stays at its end while it makes room for them.
    heard: Option<(String, Instant)>,
    list: ScrollHandle,
    /// The same for who is there.
    guests: ScrollHandle,
    join: Entity<GlassButton>,
    join_state: (&'static str, bool, bool),
    begin: Entity<GlassButton>,
    copy: Entity<GlassButton>,
    go: Entity<GlassButton>,
    go_title: &'static str,
    /// The one for an address inside a party, once somebody wants to give one.
    link: Entity<TextField>,
    gives_link: bool,
    /// An address that is looked at.
    looking: Option<Task<()>>,
    rules: Entity<GlassButton>,
    leave: Entity<GlassButton>,
    leave_small: bool,
    end: Entity<GlassButton>,
    sign_in: Entity<GlassButton>,
    close: Entity<GlassButton>,
}

impl EventEmitter<Leave> for Room {}

impl Focusable for Room {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

/// Whether somebody wrote an address, and not the code of a party.
fn is_link(text: &str) -> bool {
    text.contains("://") || text.contains('.')
}

/// Words that can be pressed.
pub fn quiet(
    id: SharedString,
    words: &'static str,
    ink: DynamicColor,
    window: &mut Window,
    cx: &mut App,
) -> Stateful<Div> {
    let (focus, place) = spot(&id, window, cx);
    let (ring, hover) = (crate::design::focus(window, cx), color(DynamicColor::TERTIARY_SYSTEM_FILL, window, cx));
    div()
        .id(id)
        .role(Role::Button)
        .aria_label(words)
        .track_focus(&focus)
        .relative()
        .flex_none()
        .px(px(9.0))
        .py(px(3.0))
        .rounded_full()
        .border_2()
        .focus_visible(move |style| style.border_color(ring))
        .hover(move |style| style.bg(hover))
        .text_size(px(13.0))
        .line_height(px(18.0))
        .font_weight(FontWeight::MEDIUM)
        .text_color(color(ink, window, cx))
        .child(place)
        .child(morph("words", words))
}

impl Room {
    pub fn new(
        shown: Option<Shown>,
        given: Option<Given>,
        together: Entity<Together>,
        store: Entity<Store>,
        host: Entity<PresentationHost>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let party = together.read(cx).party.as_ref().cloned().map(Rc::new);
        let is_wide = together.read(cx).is_open();
        let has_friends = store.read(cx).backend.friends().is_some_and(|circle| circle.is_on == Some(true));
        cx.observe(&together, |room, together, cx| {
            let (party, is_open) = {
                let together = together.read(cx);
                (together.party.as_ref().cloned().map(Rc::new), together.is_open())
            };
            room.party = party;
            if is_open != room.is_wide && !std::mem::replace(&mut room.is_done, true) {
                cx.emit(Leave::Turn);
            }
            cx.notify();
        })
        .detach();
        let code = cx.new(|cx| TextField::new(t("Code or link"), cx));
        cx.subscribe_in(&code, window, |room, _, event: &TextFieldEvent, window, cx| match event {
            TextFieldEvent::Submitted => room.join(window, cx),
            TextFieldEvent::Cancelled => cx.emit(Leave::Close),
            TextFieldEvent::Changed => {
                room.told = None;
                cx.notify();
            }
        })
        .detach();
        let link = cx.new(|cx| TextField::new(t("Link to a video"), cx));
        cx.subscribe(&link, |room, link, event: &TextFieldEvent, cx| match event {
            TextFieldEvent::Submitted => {
                let text = link.read(cx).text().to_owned();
                room.look_at(text, cx);
            }
            TextFieldEvent::Cancelled => {
                (room.gives_link, room.told, room.looking) = (false, None, None);
                cx.notify();
            }
            TextFieldEvent::Changed => {
                room.told = None;
                cx.notify();
            }
        })
        .detach();
        let words = cx.new(|cx| TextField::new(t("Say something"), cx).style(TextFieldStyle::default()));
        cx.subscribe(&words, |room, words, event: &TextFieldEvent, cx| match event {
            TextFieldEvent::Submitted => {
                if room.store.read(cx).backend.say_to_party(words.read(cx).text()) {
                    words.update(cx, |words, cx| words.set_text("", cx));
                }
            }
            TextFieldEvent::Cancelled => cx.emit(Leave::Close),
            TextFieldEvent::Changed => {}
        })
        .detach();
        // Nothing is watched before they pressed the button beside it.
        if let Some(given) = &given {
            let field = if is_wide { &link } else { &code };
            field.update(cx, |field, cx| field.set_text(given.address.clone(), cx));
        }
        let rules = cx.new(|cx| GlassButton::title(t("Rules"), cx).size(GlassButtonSize::Small).opens_menu());
        cx.subscribe_in(&rules, window, |room, button, event: &GlassButtonEvent, window, cx| {
            if *event == GlassButtonEvent::MenuWanted {
                let (menu, button) = (room.rules_menu(cx), button.clone());
                room.host.update(cx, |host, cx| host.present_menu(menu, button, window, cx));
            }
        })
        .detach();
        cx.subscribe(&host, |room, _, result: &PresentationResult, cx| {
            if let PresentationResult::Action(id) = result {
                room.act(id, cx);
            }
        })
        .detach();
        Self {
            focus: cx.focus_handle(),
            code,
            words,
            link,
            gives_link: is_wide && given.is_some(),
            looking: None,
            told: None,
            is_wide,
            is_done: false,
            heard: None,
            list: ScrollHandle::new(),
            guests: ScrollHandle::new(),
            join: button(
                |cx| GlassButton::title(t("Join"), cx).size(GlassButtonSize::Small),
                window,
                cx,
                |room: &mut Self, window, cx| room.join(window, cx),
            ),
            join_state: (t("Join"), true, false),
            begin: button(
                |cx| GlassButton::title(t("Start Party"), cx).prominent(),
                window,
                cx,
                |room: &mut Self, _, cx| room.begin(cx),
            ),
            copy: button(
                |cx| GlassButton::title(t("Copy"), cx).size(GlassButtonSize::Small),
                window,
                cx,
                |room: &mut Self, _, cx| room.copy(cx),
            ),
            go: button(
                |cx| GlassButton::title(t("Watch"), cx).size(GlassButtonSize::Small),
                window,
                cx,
                |room: &mut Self, _, cx| room.go(cx),
            ),
            go_title: t("Watch"),
            leave: button(
                |cx| GlassButton::title(t("Leave"), cx),
                window,
                cx,
                |room: &mut Self, _, cx| {
                    room.is_done = true;
                    room.store.read(cx).backend.leave_party();
                    cx.emit(Leave::Close);
                },
            ),
            leave_small: false,
            end: button(
                |cx| GlassButton::title(t("End for Everyone"), cx).size(GlassButtonSize::Small),
                window,
                cx,
                |room: &mut Self, _, cx| {
                    room.is_done = true;
                    room.store.read(cx).backend.end_party();
                    cx.emit(Leave::Close);
                },
            ),
            sign_in: button(
                |cx| GlassButton::title(t("Sign In…"), cx).prominent(),
                window,
                cx,
                |_: &mut Self, _, cx| cx.emit(Leave::SignIn),
            ),
            close: button(
                |cx| GlassButton::title(t("Close"), cx),
                window,
                cx,
                |_: &mut Self, _, cx| cx.emit(Leave::Close),
            ),
            rules,
            shown,
            given,
            together,
            party,
            has_friends,
            store,
            host,
        }
    }

    pub fn sheet(view: Entity<Self>, cx: &App) -> Sheet {
        let room = view.read(cx);
        let is_in = room.is_wide;
        let focus = if is_in { room.words.focus_handle(cx) } else { room.code.focus_handle(cx) };
        let [width, height] = if is_in { WIDE } else { SMALL };
        Sheet::new(view, t("Watch Party")).size(gpui::size(px(width), px(height))).focus(focus)
    }

    fn join(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let code = self.code.read(cx).text().to_owned();
        if is_link(&code) {
            return self.look_at(code, cx);
        }
        let backend = self.store.read(cx).backend.clone();
        match backend.join_party(&code) {
            Ok(()) => {
                window.focus(&self.focus, cx);
                self.told = None;
                self.together.update(cx, |together, _| together.over = None);
            }
            Err(words) => self.told = Some(words.into()),
        }
        cx.notify();
    }

    /// Watches an address with the others, once it is known that there is a film.
    fn look_at(&mut self, text: String, cx: &mut Context<Self>) {
        let backend = self.store.read(cx).backend.clone();
        let at = self.given.as_ref().filter(|given| given.address == text.trim()).map_or(0, |given| given.at);
        let asking = backend.spawn(backend.clone().look_at_link(text));
        self.told = None;
        self.looking = Some(cx.spawn(async move |room, cx| {
            let Ok(found) = asking.await else { return };
            room.update(cx, |room, cx| {
                room.looking = None;
                match found {
                    Ok(media) => room.give(&media, at.into(), cx),
                    Err(words) => room.told = Some(words.into()),
                }
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    fn give(&mut self, media: &Media, at: f64, cx: &mut Context<Self>) {
        let Some(mut watch) = Watch::link(media) else { return };
        watch.from = Some(at).filter(|at| *at > 0.0);
        self.is_done = true;
        if self.together.read(cx).party.is_none() {
            self.together.update(cx, |together, cx| together.begin(media, at, false, cx));
        }
        cx.emit(Leave::Close);
        self.store.update(cx, |_, cx| cx.emit(Go::Watch(Rc::new(watch))));
    }

    fn begin(&mut self, cx: &mut Context<Self>) {
        if let Some(Shown { media, position, is_paused }) = &self.shown {
            self.together.update(cx, |together, cx| together.begin(media, *position, *is_paused, cx));
        }
    }

    fn copy(&mut self, cx: &mut Context<Self>) {
        let Some(code) = self.together.read(cx).party.as_ref().map(|party| party.code.clone()) else { return };
        cx.write_to_clipboard(ClipboardItem::new_string(code));
        self.copy.update(cx, |copy, cx| copy.tell(t("Copied"), cx));
    }

    fn is_there(&self, party: &Party) -> bool {
        self.shown.as_ref().zip(party.media.as_ref()).is_some_and(|(shown, media)| shown.media.video == media.video)
    }

    /// To what the others watch, or to where they are in it.
    fn go(&mut self, cx: &mut Context<Self>) {
        let Some(party) = self.together.read(cx).party.clone() else { return };
        if self.is_there(&party) {
            self.store.read(cx).backend.come_together();
        } else if let Some(media) = party.media {
            cx.emit(Leave::Close);
            self.store.update(cx, |_, cx| cx.emit(Go::Together(media)));
        }
    }

    fn rules_menu(&self, cx: &App) -> Menu {
        let rules = self.together.read(cx).party.as_ref().map(|party| party.rules.clone()).unwrap_or_default();
        Menu::new().section(Rule::ALL.map(|rule| {
            MenuItem::new(format!("rule {rule:?}"), rule.name()).checked(rules.contains(&rule)).keeps_open()
        }))
    }

    fn act(&mut self, id: &str, cx: &mut Context<Self>) {
        let backend = self.store.read(cx).backend.clone();
        if let Some(rule) = Rule::ALL.into_iter().find(|rule| id == format!("rule {rule:?}")) {
            let is_on = self.together.read(cx).party.as_ref().is_some_and(|party| party.rules.contains(&rule));
            backend.set_rule(rule, !is_on);
            let party = backend.party();
            self.together.update(cx, |together, cx| together.hear(party, None, cx));
            let menu = self.rules_menu(cx);
            self.host.update(cx, |host, cx| host.update_menu(menu, cx));
        } else if let Some(guest) = id.strip_prefix("host is ") {
            backend.make_host(guest);
        } else if let Some(guest) = id.strip_prefix("put out ") {
            backend.put_out(guest);
        }
    }

    fn guest(&self, guest: &Guest, party: &Party, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let [secondary, hover] =
            [DynamicColor::SECONDARY_LABEL, DynamicColor::TERTIARY_SYSTEM_FILL].map(|ink| color(ink, window, cx));
        let name = if guest.is_me { say!("{} (you)", guest.name) } else { guest.name.clone() };
        let does = if guest.is_host { say!("Host · {}", guest.does) } else { guest.does.clone() };
        let row = div()
            .flex()
            .items_center()
            .gap(px(11.0))
            .py(px(6.0))
            .px(px(8.0))
            .rounded(px(12.0))
            .border_2()
            .child(avatar(&guest.avatar, 34.0))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .truncate()
                            .text_size(px(15.0))
                            .line_height(px(19.0))
                            .font_weight(FontWeight::MEDIUM)
                            .child(name),
                    )
                    .child(
                        div()
                            .truncate()
                            .text_size(px(13.0))
                            .line_height(px(17.0))
                            .text_color(secondary)
                            .child(morph("does", does)),
                    ),
            );
        if !party.is_host || guest.is_me {
            return row.into_any_element();
        }
        // The host can do more about somebody.
        let (id, own, ring) =
            (SharedString::from(format!("guest {}", guest.id)), guest.id.clone(), crate::design::focus(window, cx));
        let (focus, place) = spot(&id, window, cx);
        row.id(id)
            .role(Role::Button)
            .aria_label(guest.name.clone())
            .track_focus(&focus)
            .relative()
            .focus_visible(move |style| style.border_color(ring))
            .hover(move |style| style.bg(hover))
            .child(place)
            .child(uiui::Symbol::ELLIPSIS.icon(14.0, DynamicColor::SECONDARY_LABEL))
            .on_click(cx.listener(move |room, event: &ClickEvent, window, cx| {
                let menu = Menu::new().section([
                    MenuItem::new(format!("host is {own}"), t("Make Host")),
                    MenuItem::new(format!("put out {own}"), t("Remove from Party")).destructive(),
                ]);
                room.host.update(cx, |host, cx| host.present_menu(menu, event.position(), window, cx));
            }))
            .into_any_element()
    }

    fn knocker(&self, guest: &Guest, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let answer = |is_welcome: bool, id: String| {
            cx.listener(move |room: &mut Self, _: &ClickEvent, _, cx| {
                room.store.read(cx).backend.let_in(&id, is_welcome);
                cx.notify();
            })
        };
        let [yes, no] = [answer(true, guest.id.clone()), answer(false, guest.id.clone())];
        div()
            .flex()
            .items_center()
            .gap(px(4.0))
            .py(px(6.0))
            .px(px(8.0))
            .child(avatar(&guest.avatar, 34.0))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .pl(px(7.0))
                    .truncate()
                    .text_size(px(15.0))
                    .font_weight(FontWeight::MEDIUM)
                    .child(guest.name.clone()),
            )
            .child(
                quiet(format!("refuse {}", guest.id).into(), t("Not Now"), DynamicColor::SECONDARY_LABEL, window, cx)
                    .on_click(no),
            )
            .child(
                quiet(format!("welcome {}", guest.id).into(), t("Let In"), cx.global::<uiui::Theme>().tint, window, cx)
                    .on_click(yes),
            )
    }

    fn people(&mut self, party: &Party, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let secondary = color(DynamicColor::SECONDARY_LABEL, window, cx);
        let code = div()
            .flex()
            .items_center()
            .justify_between()
            .child(div().child(small(t("Code for the others"), window, cx)).child(
                div().text_size(px(26.0)).line_height(px(32.0)).font_weight(FontWeight::BOLD).child(party.code.clone()),
            ))
            .child(reach(&self.copy, window, cx));
        let is_there = self.is_there(party);
        let may_give = party.is_host || !party.rules.contains(&Rule::HostOnly);
        let has_friends = self.has_friends;
        let friends = has_friends.then(|| {
            let ask = quiet("ask friends".into(), t("Invite Friends…"), cx.global::<uiui::Theme>().tint, window, cx);
            ask.on_click(cx.listener(|_, _, _, cx| cx.emit(Leave::Friends)))
        });
        let about = self.told.clone().or_else(|| self.looking.is_some().then(|| t("Looking at the link…").into()));
        let state: SharedString = match &party.stands {
            Stands::Lost(Some(words)) => words.clone().into(),
            Stands::Lost(None) => t("Connecting again…").into(),
            Stands::Connecting => t("Connecting…").into(),
            _ if party.media.as_ref().is_some_and(Media::is_page) => t("This app does not open YouTube").into(),
            _ if party.is_paused => t("Paused").into(),
            _ => t("Playing").into(),
        };
        let label = party.media.as_ref().map(|media| media.label.clone().unwrap_or_else(|| t("Something").into()));
        let label = label.unwrap_or_else(|| t("Nothing yet").into());
        let go_title = if !is_there {
            t("Watch")
        } else if party.is_host {
            t("Sync")
        } else {
            t("Catch Up")
        };
        if self.go_title != go_title {
            self.go_title = go_title;
            self.go.update(cx, |go, cx| go.set_title(go_title, cx));
        }
        let now = div()
            .relative()
            .p(px(14.0))
            .flex()
            .items_center()
            .justify_between()
            .gap(px(12.0))
            .child(plate(DynamicColor::QUATERNARY_SYSTEM_FILL, 14.0))
            .child(
                div()
                    .relative()
                    .min_w_0()
                    .child(
                        div()
                            .truncate()
                            .text_size(px(15.0))
                            .line_height(px(19.0))
                            .font_weight(FontWeight::MEDIUM)
                            .child(morph("label", label)),
                    )
                    .child(
                        div()
                            .text_size(px(13.0))
                            .line_height(px(17.0))
                            .text_color(secondary)
                            .child(morph("state", state)),
                    ),
            )
            .child(flow("go").flex_none().hugs(1.0).items(
                party.media.as_ref().is_some_and(|media| !media.is_page()).then(|| ("go", reach(&self.go, window, cx))),
            ));
        let wanting = (!party.knockers.is_empty()).then(|| {
            (
                SharedString::from("want to join"),
                div().px(px(8.0)).child(small(t("Want to join"), window, cx)).into_any_element(),
            )
        });
        let knockers: Vec<_> = party
            .knockers
            .iter()
            .map(|guest| {
                (
                    SharedString::from(format!("at the door {}", guest.id)),
                    self.knocker(guest, window, cx).into_any_element(),
                )
            })
            .collect();
        let guests: Vec<_> = party
            .guests
            .iter()
            .map(|guest| (SharedString::from(guest.id.clone()), self.guest(guest, party, window, cx)))
            .collect();
        let own = [
            party.is_host.then_some(("rules", &self.rules)),
            Some(("leave", &self.leave)),
            party.is_host.then_some(("end", &self.end)),
        ];
        let last = flow("last")
            .hugs(0.0)
            .flex_row()
            .gap(px(8.0))
            .items(own.into_iter().flatten().map(|(key, one)| (key, reach(one, window, cx))));
        div()
            .w(px(PEOPLE))
            .flex_none()
            .h_full()
            .flex()
            .flex_col()
            .gap(px(16.0))
            .child(code)
            .child(now)
            .children((may_give || has_friends).then(|| {
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .when(self.gives_link, |view| {
                        let link = div()
                            .w_full()
                            .child(reach(&self.link, window, cx))
                            .child(telling("about", about, 8.0, window, cx));
                        view.child(flow("link").item("field", link))
                    })
                    .when(!self.gives_link, |view| {
                        let open =
                            quiet("give link".into(), t("Watch a Link…"), cx.global::<uiui::Theme>().tint, window, cx);
                        let open = open.on_click(cx.listener(|room, _, window, cx| {
                            room.gives_link = true;
                            window.focus(&room.link.focus_handle(cx), cx);
                            cx.notify();
                        }));
                        view.child(
                            flow("link")
                                .item("ways", div().flex().ml(px(-9.0)).mt(px(-6.0)).child(open).children(friends)),
                        )
                    })
            }))
            .child(
                div()
                    .id("people")
                    .flex_1()
                    .min_h_0()
                    .mx(px(-8.0))
                    .overflow_y_scroll()
                    .track_scroll(&self.guests)
                    .child(flow("who").w_full().items(wanting).items(knockers).items(guests)),
            )
            .child(last)
    }

    fn chat(&mut self, party: &Party, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let (now, last) = (cx.background_executor().now(), party.chat.last().map(|said| &said.id));
        if self.heard.as_ref().map(|(heard, _)| heard) != last {
            self.heard = last.map(|last| (last.clone(), now));
        }
        if self.heard.as_ref().is_some_and(|(_, since)| now.saturating_duration_since(*since) < GROWS) {
            self.list.scroll_to_bottom();
        }
        let secondary = color(DynamicColor::SECONDARY_LABEL, window, cx);
        let mut last = None;
        let lines: Vec<_> = party
            .chat
            .iter()
            .map(|said| {
                let is_new = last.replace((&said.name, said.is_me)) != Some((&said.name, said.is_me));
                let line = div()
                    .w_full()
                    .flex()
                    .gap(px(10.0))
                    .pt(px(if is_new { 12.0 } else { 2.0 }))
                    .child(div().flex_none().w(px(26.0)).when(is_new, |view| view.child(avatar(&said.avatar, 26.0))))
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .when(is_new, |view| {
                                view.child(
                                    div()
                                        .truncate()
                                        .text_size(px(13.0))
                                        .line_height(px(17.0))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(secondary)
                                        .child(said.name.clone()),
                                )
                            })
                            .child(div().text_size(px(15.0)).line_height(px(20.0)).child(said.words.clone())),
                    );
                (SharedString::from(said.id.clone()), line)
            })
            .collect();
        let hover = color(DynamicColor::TERTIARY_SYSTEM_FILL, window, cx);
        let ring = crate::design::focus(window, cx);
        let faces: Vec<_> = FACES
            .iter()
            .map(|face| {
                let id = SharedString::from(format!("say {face}"));
                let (focus, place) = spot(&id, window, cx);
                div()
                    .id(id)
                    .role(Role::Button)
                    .aria_label(*face)
                    .track_focus(&focus)
                    .relative()
                    .size(px(38.0))
                    .rounded_full()
                    .border_2()
                    .focus_visible(move |style| style.border_color(ring))
                    .hover(move |style| style.bg(hover))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(20.0))
                    .font_family(EMOJI)
                    .child(place)
                    .child(*face)
                    .on_click(cx.listener(move |room, _, _, cx| {
                        room.store.read(cx).backend.show_face(face);
                    }))
            })
            .collect();
        let quiet = flow("quiet").keeps_size().items(lines.is_empty().then(|| {
            let nothing = Empty::new(&empty::CHAT, t("No messages yet")).line(t("Nobody said anything yet"));
            ("quiet", nothing.small().view(window, cx))
        }));
        div()
            .relative()
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .w_full()
                    .bottom(px(92.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(quiet),
            )
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(
                div()
                    .id("chat")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.list)
                    .child(flow("lines").w_full().items(lines)),
            )
            .child(div().flex().justify_between().children(faces))
            .child(reach(&self.words, window, cx))
    }

    /// What somebody sees who is in no party.
    fn door(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let store = self.store.read(cx);
        let is_in = store.viewer().is_some();
        let party = self.party.clone();
        let is_waiting = party.is_some();
        let over = self.together.read(cx).over.clone();
        let letters = self.code.read(cx).text().chars().filter(char::is_ascii_alphanumeric).count();
        let is_link = is_link(self.code.read(cx).text());
        let is_busy = self.looking.is_some();
        let is_ready = !is_busy && (is_link || letters == LETTERS);
        let join_title = if is_link { t("Watch") } else { t("Join") };
        let next_join = (join_title, is_ready, is_busy);
        if self.join_state != next_join {
            let (was_title, was_ready, was_busy) = std::mem::replace(&mut self.join_state, next_join);
            self.join.update(cx, |join, cx| {
                if was_title != join_title {
                    join.set_title(join_title, cx);
                }
                if was_ready != is_ready {
                    join.set_enabled(is_ready, cx);
                }
                if was_busy != is_busy {
                    join.set_busy(is_busy, cx);
                }
            });
        }
        let about: SharedString = match (party.as_deref(), &self.told, over) {
            _ if !is_in => t("Everyone sees the same at the same time, each from a source of their own. You need an account for it, so that the others know who you are.").into(),
            (Some(party), ..) if party.stands == Stands::Knocking => t("The host has to let you in.").into(),
            (Some(_), ..) => t("Looking for the party…").into(),
            (_, Some(told), _) => told.clone(),
            (.., Some(over)) => over,
            _ if self.shown.is_some() => t("Start one with what plays now or with a link to a video, or join another with its code.").into(),
            _ => t("Join with the code somebody gave you. To start one, paste a link to a video, or play something and choose Watch Party there.").into(),
        };
        let last = match (is_in, is_waiting) {
            (false, _) => vec![("close", &self.close), ("sign in", &self.sign_in)],
            (true, true) => vec![("leave", &self.leave)],
            _ if self.shown.is_some() => vec![("close", &self.close), ("begin", &self.begin)],
            _ => vec![("close", &self.close)],
        };
        let last: Vec<_> =
            last.into_iter().map(|(key, one)| (key, reach(one, window, cx).into_any_element())).collect();
        let code = (is_in && !is_waiting).then(|| {
            let code = div().w_full().flex().items_center().gap(px(8.0));
            ("code", code.child(reach(&self.code, window, cx).flex_1()).child(glass(&self.join, window, cx)))
        });
        div()
            .size_full()
            .p(px(24.0))
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(heading(t("Watch Party"), TITLE, DynamicColor::LABEL, window))
            .child(telling("about", Some(about), 0.0, window, cx))
            .child(div().flex_1())
            .child(flow("code").keeps_size().items(code))
            .child(answers(last))
    }
}

impl Render for Room {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let party = self.party.clone().filter(|_| self.is_wide);
        // At the door it is the one button, and in the room one of three.
        let is_small = party.is_some();
        if self.leave_small != is_small {
            self.leave_small = is_small;
            let size = if is_small { GlassButtonSize::Small } else { GlassButtonSize::Regular };
            self.leave.update(cx, |leave, cx| leave.set_size(size, cx));
        }
        let content = match party {
            Some(party) => {
                let line = color(DynamicColor::SEPARATOR, window, cx);
                div()
                    .size_full()
                    .p(px(24.0))
                    .flex()
                    .gap(px(24.0))
                    .child(self.people(&party, window, cx))
                    .child(div().w(px(1.0)).h_full().bg(line))
                    .child(self.chat(&party, window, cx))
            }
            None => self.door(window, cx),
        };
        div().size_full().track_focus(&self.focus).on_key_down(walk(&self.focus, Some(&self.guests))).child(content)
    }
}

/// In the menu of who watches, and in that of a film.
pub fn item() -> MenuItem {
    MenuItem::new("party", t("Watch Party…")).symbol(symbols::PEOPLE)
}
