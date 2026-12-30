//! Watch parties, as the window shows them: a sheet with who is there and what they say, and what is said for a
//! moment beside a film.

use crate::avatar::avatar;
use crate::card;
use crate::design::{HEADLINE, button, color, glass, plate, rounded};
use crate::downloads::Percent;
use crate::form::{small, telling};
use crate::friends;
use crate::go::{Go, Watch};
use crate::player::Player;
use crate::quiet::{chip, plain_chip};
use crate::steer::{reach, spot, walk};
use crate::store::Store;
use crate::symbols;
use futures::StreamExt as _;
use gpui::{
    AnyElement, App, ClickEvent, ClipboardItem, Context, Div, Entity, EventEmitter, FocusHandle, Focusable, FontWeight,
    Role, ScrollHandle, SharedString, Stateful, Task, WeakEntity, Window, canvas, div, prelude::*, px,
};
use polarity_backend::friends::{Bond, Circle};
use polarity_backend::party::{FACES, Guest, LETTERS, Lead, Media, Party, Rule, Said, Stands};
use polarity_backend::say;
use polarity_backend::words::t;
use polarity_backend::youtube;
use std::collections::HashSet;
use std::rc::Rc;
use std::time::{Duration, Instant};
use uiui::colors::DynamicColor;
use uiui::flow::{Flow, flow};
use uiui::geometry::{rect, size};
use uiui::layer::Layer;
use uiui::letters::morph;
use uiui::{
    GlassButton, GlassButtonEvent, GlassButtonSize, Menu, MenuItem, PresentationHost, PresentationResult, Symbol,
    TextField, TextFieldEvent, TextFieldStyle, Tray,
};

const WIDTH: f32 = 420.0;
const INSET: f32 = 24.0;
/// How many signs of how it stands fit on one line, however wide the letters are.
const SHORT: usize = 30;
/// The picture of what is watched.
const PICTURE: [f32; 2] = [80.0, 45.0];
const FACE: f32 = 52.0;
/// Five people are beside each other, the first and the last as near to the edge as all else.
const PERSON: [f32; 2] = [80.0, 98.0];
const PEOPLE_EDGE: f32 = -14.0;
/// How high the words of the others get at most, and at least in a small window.
const CHAT: [f32; 2] = [90.0, 280.0];
/// How high all is but the words and the people.
const REST: f32 = 330.0;
/// How often is looked whether this player is behind the others, and how many seconds are worth telling.
const LOOKS: Duration = Duration::from_secs(1);
const BEHIND: f64 = 2.0;
/// A film that stands still for less than this goes on before anybody asks why.
const WAITS: Duration = Duration::from_millis(1500);
/// How far a version can be moved to be where the others are, in seconds.
const SHIFTS: [f64; 4] = [-10.0, -1.0, 1.0, 10.0];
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

/// Returns all unseen incoming chat messages from other peers since `last_heard` and the updated
/// last-seen message id, so bursts of messages arriving between wakeups are never dropped.
fn new_chat_messages<'a>(chat: &'a [Said], last_heard: Option<&str>, is_new: bool) -> (Vec<&'a Said>, Option<String>) {
    if chat.is_empty() {
        return (Vec::new(), last_heard.map(str::to_owned));
    }
    let latest = chat.last().map(|said| said.id.clone());
    if is_new {
        return (Vec::new(), latest);
    }
    let unseen = match last_heard {
        Some(last) => match chat.iter().rposition(|said| said.id == last) {
            Some(index) => &chat[index + 1..],
            None => &chat[chat.len().saturating_sub(MOST)..],
        },
        None => &chat[chat.len().saturating_sub(MOST)..],
    };
    let incoming = unseen.iter().filter(|said| !said.is_me).collect();
    (incoming, latest)
}

/// Message shown in [`Room::door`] when not yet seated in a live room with media.
fn door_message(
    is_in: bool,
    party: Option<&Party>,
    told: Option<&SharedString>,
    over: Option<&SharedString>,
    has_film: bool,
) -> SharedString {
    if !is_in {
        return t("Everyone sees the same at the same time, each from a source of their own. You need an account for it, so that the others know who you are.").into();
    }
    if let Some(party) = party {
        return match &party.stands {
            Stands::Lost(Some(words)) => words.clone().into(),
            Stands::Lost(None) => t("Connecting again…").into(),
            Stands::Knocking => t("The host has to let you in.").into(),
            Stands::Connecting | Stands::Live => t("Looking for the party…").into(),
        };
    }
    if let Some(told) = told {
        return told.clone();
    }
    if let Some(over) = over {
        return over.clone();
    }
    if has_film {
        t("Start one with what plays now or with a link to a video, or join another with its code.").into()
    } else {
        t("Join with the code somebody gave you. To start one, paste a link to a video, or play something and choose Watch Party there.").into()
    }
}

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
    /// The user sees something else on their own, and does not go along with the others.
    pub is_apart: bool,
    /// The video to put on for everybody, and where it begins if not where the user is in it.
    wish: Option<(String, Option<f64>)>,
    /// Since when everybody waits for somebody.
    waits_since: Option<Instant>,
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
        Self {
            store,
            party: None,
            fresh: Vec::new(),
            heard: None,
            followed: None,
            is_apart: false,
            wish: None,
            waits_since: None,
            over: None,
            _hearing: hearing,
        }
    }

    /// The player is to put `video` on for everybody, from `at` or else from where the user is in it.
    pub fn lead_to(&mut self, video: String, at: Option<f64>) {
        (self.wish, self.is_apart) = (Some((video, at)), false);
    }

    pub fn leads_to(&self, video: &str) -> bool {
        self.wish.as_ref().is_some_and(|(wish, _)| wish == video)
    }

    /// What a player that shows `video` and is at `now` wants from the party.
    pub fn lead(&mut self, video: &str, now: f64) -> Lead {
        match self.wish.take_if(|(wish, _)| wish == video) {
            Some((_, at)) => Lead::Leads(at.unwrap_or(now)),
            None if self.is_apart => Lead::Apart,
            None => Lead::Follows,
        }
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
            (self.is_apart, self.wish, self.waits_since) = (false, None, None);
            return cx.notify();
        };
        if party.waits_for.is_empty() {
            self.waits_since = None;
        } else if self.waits_since.is_none() {
            self.waits_since = Some(Instant::now());
            cx.spawn(async move |own, cx| {
                cx.background_executor().timer(WAITS).await;
                own.update(cx, |_, cx| cx.notify()).ok();
            })
            .detach();
        }
        let (incoming, next_heard) = new_chat_messages(&party.chat, self.heard.as_deref(), is_new);
        self.heard = next_heard;
        let incoming: Vec<Said> = incoming
            .into_iter()
            .filter(|said| !self.fresh.iter().any(|existing| existing.id == said.id))
            .cloned()
            .collect();
        if !incoming.is_empty() {
            let ids: Vec<String> = incoming.iter().map(|said| said.id.clone()).collect();
            self.fresh.extend(incoming);
            cx.spawn(async move |own, cx| {
                cx.background_executor().timer(STAY).await;
                own.update(cx, |own, cx| {
                    own.fresh.retain(|said| !ids.iter().any(|id| id == &said.id));
                    cx.notify();
                })
                .ok();
            })
            .detach();
        }
        let media = party.media.clone().filter(|_| party.stands != Stands::Knocking);
        if let Some(media) = media.filter(|media| self.followed.as_ref() != Some(&media.video)) {
            self.followed = Some(media.video.clone());
            if !self.is_apart {
                self.store.update(cx, |_, cx| cx.emit(Go::Together(media)));
            }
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

    /// What the user can do something about without opening the sheet: who wants to come in, and who is waited for.
    pub fn asks(together: &Entity<Self>, below: f32, window: &mut Window, cx: &mut App) -> AnyElement {
        let own = together.read(cx);
        let backend = own.store.read(cx).backend.clone();
        let party = own.party.clone();
        let is_long = own.waits_since.is_some_and(|since| since.elapsed() >= WAITS);
        let mut rows: Vec<(SharedString, Div)> = Vec::new();
        if let Some(party) = party {
            for guest in party.knockers.iter().filter(|_| party.is_host).take(3) {
                let mut act = |words: &'static str, is_welcome: bool| {
                    let ink = gpui::white().opacity(if is_welcome { 1.0 } else { 0.7 });
                    let (id, backend) = (guest.id.clone(), backend.clone());
                    friends::answer(format!("{words} {id}").into(), words, ink, window, cx)
                        .on_click(move |_, _, _| backend.let_in(&id, is_welcome))
                };
                let answers = [act(t("Not Now"), false), act(t("Let In"), true)];
                let words = say!("{} wants to join", guest.name);
                rows.push((guest.id.clone().into(), friends::asked(Some(&guest.avatar), words, answers)));
            }
            if is_long && !party.waits_for.is_empty() {
                let go = party.is_host.then(|| {
                    friends::answer("start anyway".into(), t("Start Anyway"), gpui::white(), window, cx)
                        .on_click(move |_, _, _| backend.start_anyway())
                });
                let words = say!("Waiting for {}", party.waits_for.join(", "));
                rows.push(("waits".into(), friends::asked(None, words, go)));
            }
        }
        flow("asks")
            .absolute()
            .top(px(crate::design::BAR + 12.0 + below))
            .left_0()
            .w_full()
            .items_center()
            .gap(px(8.0))
            .comes_from(0.0, -28.0)
            .items(rows)
            .into_any_element()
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

/// The card is done.
pub enum Leave {
    Close,
    /// To where somebody signs in.
    SignIn,
}

/// What lies over the room until somebody goes back.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Step {
    Invite,
    Link,
}

/// What plays here, which a party can begin with.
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
    circle: Option<Circle>,
    /// Who was asked into the party from here.
    invited: HashSet<String>,
    host: Entity<PresentationHost>,
    player: Option<WeakEntity<Player>>,
    given: Option<Given>,
    step: Option<Step>,
    /// Where the next step comes from.
    way: f64,
    focus: FocusHandle,
    code: Entity<TextField>,
    words: Entity<TextField>,
    link: Entity<TextField>,
    told: Option<SharedString>,
    was_open: bool,
    is_done: bool,
    /// How many seconds this player is behind the others.
    behind: Option<u32>,
    /// The last words, and when they came. The list stays at its end while it makes room for them.
    heard: Option<(String, Instant)>,
    /// Whether the end of what is said stays in sight as more is said.
    follows: bool,
    list: ScrollHandle,
    /// The same for who is there.
    guests: ScrollHandle,
    join: Entity<GlassButton>,
    join_state: (&'static str, bool, bool),
    begin: Entity<GlassButton>,
    copy: Entity<GlassButton>,
    watch: Entity<GlassButton>,
    /// An address that is looked at.
    looking: Option<Task<()>>,
    /// The app has to fetch something first, and asks for that.
    offers: bool,
    leave: Entity<GlassButton>,
    sign_in: Entity<GlassButton>,
    back: Entity<GlassButton>,
    more: Entity<GlassButton>,
    close: Entity<GlassButton>,
    _looks: Task<()>,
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
    let ring = crate::design::focus(window, cx);
    let [hover, press] =
        [DynamicColor::TERTIARY_SYSTEM_FILL, DynamicColor::SYSTEM_FILL].map(|fill| color(fill, window, cx));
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
        .active(move |style| style.bg(press))
        .text_size(px(13.0))
        .line_height(px(18.0))
        .font_weight(FontWeight::MEDIUM)
        .text_color(color(ink, window, cx))
        .child(place)
        .child(morph("words", words))
}

impl Room {
    pub fn new(
        player: Option<WeakEntity<Player>>,
        given: Option<Given>,
        together: Entity<Together>,
        store: Entity<Store>,
        host: Entity<PresentationHost>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let party = together.read(cx).party.clone().map(Rc::new);
        let is_open = together.read(cx).is_open();
        let circle = store.read(cx).backend.friends();
        cx.observe(&together, |room, together, cx| {
            // What was there stays on the card while it goes.
            if !room.is_done {
                room.party = together.read(cx).party.clone().map(Rc::new);
                cx.notify();
            }
        })
        .detach();
        cx.observe(&store, |_, _, cx| cx.notify()).detach();
        let code = cx.new(|cx| TextField::new(t("Code or link"), cx));
        cx.subscribe_in(&code, window, |room, _, event: &TextFieldEvent, window, cx| match event {
            TextFieldEvent::Submitted => room.join(window, cx),
            TextFieldEvent::Cancelled => cx.emit(Leave::Close),
            TextFieldEvent::Changed => {
                (room.told, room.offers) = (None, false);
                cx.notify();
            }
        })
        .detach();
        let link = cx.new(|cx| TextField::new(t("Link to a video"), cx));
        cx.subscribe_in(&link, window, |room, _, event: &TextFieldEvent, window, cx| match event {
            TextFieldEvent::Submitted => room.watch_link(cx),
            TextFieldEvent::Cancelled => room.go_to(None, window, cx),
            TextFieldEvent::Changed => {
                (room.told, room.offers) = (None, false);
                cx.notify();
            }
        })
        .detach();
        let words = cx.new(|cx| TextField::new(t("Say something"), cx).style(TextFieldStyle::Bare));
        cx.subscribe(&words, |room, words, event: &TextFieldEvent, cx| match event {
            TextFieldEvent::Submitted => {
                if room.store.read(cx).backend.say_to_party(words.read(cx).text()) {
                    words.update(cx, |words, cx| words.set_text("", cx));
                }
            }
            TextFieldEvent::Cancelled => cx.emit(Leave::Close),
            TextFieldEvent::Changed => cx.notify(),
        })
        .detach();
        // Nothing is watched before they pressed the button beside it.
        if let Some(given) = &given {
            let field = if is_open { &link } else { &code };
            field.update(cx, |field, cx| field.set_text(given.address.clone(), cx));
        }
        let more = cx.new(|cx| {
            GlassButton::symbol(Symbol::ELLIPSIS, t("Options"), cx).size(GlassButtonSize::Small).opens_menu()
        });
        cx.subscribe_in(&more, window, |room, button, event: &GlassButtonEvent, window, cx| {
            if *event == GlassButtonEvent::MenuWanted {
                let (menu, button) = (room.menu(cx), button.clone());
                room.host.update(cx, |host, cx| host.present_menu(menu, button, window, cx));
            }
        })
        .detach();
        cx.subscribe_in(&host, window, |room, _, result: &PresentationResult, window, cx| {
            if let PresentationResult::Action(id) = result {
                room.act(id, window, cx);
            }
        })
        .detach();
        let looks = cx.spawn(async move |room, cx| {
            while room.update(cx, |room: &mut Self, cx| room.look(cx)).is_ok() {
                cx.background_executor().timer(LOOKS).await;
            }
        });
        Self {
            focus: cx.focus_handle(),
            code,
            words,
            link,
            step: (is_open && given.is_some()).then_some(Step::Link),
            way: 0.0,
            looking: None,
            offers: false,
            told: None,
            was_open: is_open,
            is_done: false,
            behind: None,
            invited: HashSet::new(),
            heard: None,
            follows: true,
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
                |cx| GlassButton::title(t("Start Party"), cx).prominent().wide(),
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
            watch: button(
                |cx| GlassButton::title(t("Watch"), cx).prominent().wide(),
                window,
                cx,
                |room: &mut Self, _, cx| room.watch_link(cx),
            ),
            leave: button(
                |cx| GlassButton::title(t("Leave"), cx).wide(),
                window,
                cx,
                |room: &mut Self, _, cx| room.leave(false, cx),
            ),
            sign_in: button(
                |cx| GlassButton::title(t("Sign In…"), cx).prominent().wide(),
                window,
                cx,
                |_: &mut Self, _, cx| cx.emit(Leave::SignIn),
            ),
            back: button(
                |cx| GlassButton::symbol(symbols::BACK, t("Back"), cx).size(GlassButtonSize::Small),
                window,
                cx,
                |room: &mut Self, window, cx| room.go_to(None, window, cx),
            ),
            close: button(
                |cx| GlassButton::symbol(Symbol::XMARK, t("Close"), cx).size(GlassButtonSize::Small),
                window,
                cx,
                |_: &mut Self, _, cx| cx.emit(Leave::Close),
            ),
            more,
            player,
            given,
            together,
            party,
            circle,
            store,
            host,
            _looks: looks,
        }
    }

    pub fn tray(view: Entity<Self>, cx: &App) -> Tray {
        let room = view.read(cx);
        let focus = match room.step {
            Some(Step::Link) => room.link.focus_handle(cx),
            _ if room.was_open => room.words.focus_handle(cx),
            _ => room.code.focus_handle(cx),
        };
        Tray::new(view, t("Watch Party"), px(WIDTH)).focus(focus)
    }

    /// What plays here now.
    fn shown(&self, cx: &App) -> Option<Shown> {
        let player = self.player.as_ref()?.upgrade()?;
        let player = player.read(cx);
        let now = player.moment();
        Some(Shown { media: player.media()?, position: now.position, is_paused: now.is_paused })
    }

    /// Sees what nobody tells: how far this player is behind, and who of the friends is there.
    fn look(&mut self, cx: &mut Context<Self>) {
        let backend = self.store.read(cx).backend.clone();
        let behind = self.shown(cx).and_then(|shown| Some(backend.party_is_at(&shown.media.video)? - shown.position));
        let behind = behind.filter(|gap| *gap > BEHIND).map(|gap| gap.round() as u32);
        let circle = backend.friends();
        if (behind, &circle) != (self.behind, &self.circle) {
            (self.behind, self.circle) = (behind, circle);
            cx.notify();
        }
    }

    fn go_to(&mut self, step: Option<Step>, window: &mut Window, cx: &mut Context<Self>) {
        self.way = if step.is_some() { 24.0 } else { -24.0 };
        (self.step, self.told, self.looking, self.offers) = (step, None, None, false);
        let focus = match step {
            Some(Step::Link) => self.link.focus_handle(cx),
            Some(Step::Invite) => self.focus.clone(),
            None => self.words.focus_handle(cx),
        };
        window.focus(&focus, cx);
        cx.notify();
    }

    fn watch_link(&mut self, cx: &mut Context<Self>) {
        let text = self.link.read(cx).text().to_owned();
        if self.looking.is_none() && !text.trim().is_empty() {
            self.look_at(text, cx);
        }
    }

    fn leave(&mut self, for_all: bool, cx: &mut Context<Self>) {
        self.is_done = true;
        let backend = &self.store.read(cx).backend;
        if for_all {
            backend.end_party()
        } else {
            backend.leave_party()
        }
        cx.emit(Leave::Close);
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
        let needs = youtube::is_link(&text) && !backend.plays_youtube();
        let size = backend.youtube_needs();
        if needs && !std::mem::take(&mut self.offers) {
            (self.offers, self.told) = (true, Some(youtube::offer(size).into()));
            return cx.notify();
        }
        self.told = None;
        let (tell, mut heard) = futures::channel::mpsc::unbounded();
        let asking = backend.spawn({
            let backend = backend.clone();
            async move {
                if needs {
                    backend.fetch_for_youtube(move |more| drop(tell.unbounded_send(more))).await?;
                }
                backend.look_at_link(text).await
            }
        });
        self.looking = Some(cx.spawn(async move |room, cx| {
            let (mut got, mut shown) = (0, None);
            while let Some(more) = heard.next().await {
                got += more;
                let part = (got / (size * 10_000)).min(99);
                if shown.replace(part) != Some(part) {
                    let words = say!("Downloading {}", Percent(part as f64));
                    let told = room.update(cx, |room, cx| {
                        room.told = Some(words.into());
                        cx.notify();
                    });
                    if told.is_err() {
                        return;
                    }
                }
            }
            let Ok(found) = asking.await else { return };
            room.update(cx, |room, cx| {
                room.looking = None;
                match found {
                    Ok(media) => {
                        room.told = None;
                        room.give(&media, at.into(), cx)
                    }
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
        self.together.update(cx, |together, _| together.lead_to(media.video.clone(), Some(at)));
        cx.emit(Leave::Close);
        self.store.update(cx, |_, cx| cx.emit(Go::Watch(Rc::new(watch))));
    }

    fn begin(&mut self, cx: &mut Context<Self>) {
        if let Some(Shown { media, position, is_paused }) = self.shown(cx) {
            self.together.update(cx, |together, cx| together.begin(&media, position, is_paused, cx));
        }
    }

    fn copy(&mut self, cx: &mut Context<Self>) {
        let Some(code) = self.together.read(cx).party.as_ref().map(|party| party.code.clone()) else { return };
        cx.write_to_clipboard(ClipboardItem::new_string(code));
        self.copy.update(cx, |copy, cx| copy.tell(t("Copied"), cx));
    }

    fn is_there(&self, party: &Party, cx: &App) -> bool {
        self.shown(cx).zip(party.media.as_ref()).is_some_and(|(shown, media)| shown.media.video == media.video)
    }

    /// To what the others watch, or to where they are in it.
    fn go(&mut self, cx: &mut Context<Self>) {
        let Some(party) = self.together.read(cx).party.clone() else { return };
        if let Some(shown) =
            self.shown(cx).filter(|shown| party.media.as_ref().is_some_and(|media| shown.media.video == media.video))
        {
            self.store.read(cx).backend.come_together(Some(shown.position));
        } else if let Some(media) = party.media {
            self.together.update(cx, |together, _| together.is_apart = false);
            cx.emit(Leave::Close);
            self.store.update(cx, |_, cx| cx.emit(Go::Together(media)));
        }
    }

    /// What is wanted less often.
    fn menu(&self, cx: &App) -> Menu {
        let Some(party) = self.together.read(cx).party.as_ref() else { return Menu::new() };
        let rules = Rule::ALL.map(|rule| {
            MenuItem::new(format!("rule {rule:?}"), rule.name()).checked(party.rules.contains(&rule)).keeps_open()
        });
        let link = (party.is_host || !party.rules.contains(&Rule::HostOnly))
            .then(|| MenuItem::new("party link", t("Watch a Link…")).symbol(symbols::LINK));
        let rules = party.is_host.then(|| {
            MenuItem::new("party rules", t("Rules")).symbol(symbols::LOCK).submenu(Menu::new().section(rules))
        });
        let end = (party.is_host && party.guests.len() > 1)
            .then(|| MenuItem::new("party end", t("End for Everyone")).destructive());
        let shifts = SHIFTS.map(|by| MenuItem::new(format!("line up {by}"), shift(by)).keeps_open());
        let reset = MenuItem::new("line up", t("Reset")).keeps_open();
        let lines_up = self.is_there(party, cx).then(|| {
            let menu =
                Menu::new().section(shifts).section([if party.offset == 0.0 { reset.disabled() } else { reset }]);
            let item = MenuItem::new("lines up", t("Line Up My Version")).symbol(symbols::SPEED);
            if party.offset == 0.0 { item } else { item.subtitle(shift(party.offset)) }.submenu(menu)
        });
        let first: Vec<_> = link.into_iter().chain(rules).chain(lines_up).collect();
        let last = std::iter::once(MenuItem::new("party leave", t("Leave"))).chain(end);
        let menu = Menu::new();
        if first.is_empty() { menu } else { menu.section(first) }.section(last)
    }

    fn act(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let backend = self.store.read(cx).backend.clone();
        if let Some(rule) = Rule::ALL.into_iter().find(|rule| id == format!("rule {rule:?}")) {
            let is_on = self.together.read(cx).party.as_ref().is_some_and(|party| party.rules.contains(&rule));
            backend.set_rule(rule, !is_on);
            let party = backend.party();
            self.together.update(cx, |together, cx| together.hear(party, None, cx));
            let menu = self.menu(cx);
            self.host.update(cx, |host, cx| host.update_menu(menu, cx));
        } else if let Some(by) = id.strip_prefix("line up") {
            let Some(shown) = self.shown(cx) else { return };
            backend.line_up(&shown.media.video, by.trim().parse().ok());
            let party = backend.party();
            self.together.update(cx, |together, cx| together.hear(party, None, cx));
            let menu = self.menu(cx);
            self.host.update(cx, |host, cx| host.update_menu(menu, cx));
        } else if let Some(guest) = id.strip_prefix("host is ") {
            backend.make_host(guest);
        } else if let Some(guest) = id.strip_prefix("put out ") {
            backend.put_out(guest);
        } else {
            match id {
                "party link" => self.go_to(Some(Step::Link), window, cx),
                "party leave" => self.leave(false, cx),
                "party end" => self.leave(true, cx),
                _ => {}
            }
        }
    }

    /// Somebody, or the way to ask somebody, as a face with a name.
    fn person(
        id: SharedString,
        face: impl IntoElement,
        name: SharedString,
        about: Option<SharedString>,
        is_pressed: bool,
        window: &mut Window,
        cx: &mut App,
    ) -> Stateful<Div> {
        let [secondary, hover] =
            [DynamicColor::SECONDARY_LABEL, DynamicColor::QUATERNARY_SYSTEM_FILL].map(|ink| color(ink, window, cx));
        let ring = crate::design::focus(window, cx);
        let control = is_pressed.then(|| spot(&id, window, cx));
        let view = div()
            .id(id)
            .relative()
            .flex_none()
            .w(px(PERSON[0]))
            .h(px(PERSON[1]))
            .pt(px(6.0))
            .rounded(px(16.0))
            .flex()
            .flex_col()
            .items_center()
            .child(face)
            .child(
                div()
                    .mt(px(6.0))
                    .max_w_full()
                    .px(px(4.0))
                    .truncate()
                    .text_size(px(13.0))
                    .line_height(px(17.0))
                    .font_weight(FontWeight::MEDIUM)
                    .child(name.clone()),
            )
            .children(about.map(|about| {
                div()
                    .max_w_full()
                    .px(px(4.0))
                    .truncate()
                    .text_size(px(12.0))
                    .line_height(px(15.0))
                    .text_color(secondary)
                    .child(about)
            }));
        let Some((focus, place)) = control else { return view };
        view.role(Role::Button)
            .aria_label(name)
            .track_focus(&focus)
            .hover(move |style| style.bg(hover))
            .focus_visible(move |style| style.border_2().border_color(ring))
            .child(place)
    }

    fn guest(&self, guest: &Guest, party: &Party, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let about = guest.does.clone().or_else(|| guest.is_host.then(|| t("Host").into()));
        // The host can do more about somebody.
        let is_pressed = party.is_host && !guest.is_me;
        let view = Self::person(
            format!("guest {}", guest.id).into(),
            avatar(&guest.avatar, FACE),
            guest.name.clone().into(),
            about.map(Into::into),
            is_pressed,
            window,
            cx,
        );
        if !is_pressed {
            return view.into_any_element();
        }
        let own = guest.id.clone();
        view.on_click(cx.listener(move |room, event: &ClickEvent, window, cx| {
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
            .gap(px(8.0))
            .py(px(6.0))
            .child(avatar(&guest.avatar, 36.0))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .pl(px(4.0))
                    .truncate()
                    .text_size(px(15.0))
                    .font_weight(FontWeight::MEDIUM)
                    .child(guest.name.clone()),
            )
            .child(
                chip(format!("refuse {}", guest.id), t("Not Now"), None, false, window, cx).rounded_full().on_click(no),
            )
            .child(
                chip(format!("welcome {}", guest.id), t("Let In"), None, true, window, cx).rounded_full().on_click(yes),
            )
    }

    /// The picture of what is watched, or a mark in its place.
    fn picture(&self, media: &Media, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let extent = size(PICTURE[0].into(), PICTURE[1].into());
        let title = self.player.as_ref().and_then(WeakEntity::upgrade).map(|player| player.read(cx).title().clone());
        let picture = title.filter(|title| title.id == media.id).and_then(|title| {
            let fit = card::pixels(extent, window.scale_factor());
            self.store.update(cx, |store, cx| store.first_picture(&title.wide, fit, cx)).data().cloned()
        });
        let view = div().relative().flex_none().w(px(PICTURE[0])).h(px(PICTURE[1]));
        let Some(data) = picture else {
            let mark = if media.url.is_some() { symbols::LINK } else { symbols::FILM };
            return view
                .flex()
                .items_center()
                .justify_center()
                .child(plate(DynamicColor::QUATERNARY_SYSTEM_FILL, 10.0))
                .child(mark.icon(18.0, DynamicColor::SECONDARY_LABEL));
        };
        let paint = move |bounds: gpui::Bounds<gpui::Pixels>, (), window: &mut Window, _: &mut App| {
            let whole = rect(0.0, 0.0, extent.width, extent.height);
            let [clip, inside]: [Layer; 2] = rounded(whole, 10.0);
            inside.add_sublayer(&card::image(&data, whole, 1.0));
            uiui::paint(&clip, bounds.origin, window.content_mask().bounds, window);
        };
        view.child(canvas(|_, _, _| {}, paint).size_full())
    }

    /// What is watched, and what brings everybody to the same moment if they are not there.
    fn now(&self, party: &Party, window: &mut Window, cx: &mut Context<Self>) -> Option<Div> {
        let media = party.media.as_ref()?;
        let label = media.label.clone().unwrap_or_else(|| t("Something").into());
        let (part, name) = match label.split_once(" · ") {
            Some((part, name)) => (Some(part.to_owned()), name.to_owned()),
            None => (None, label),
        };
        let is_there = self.is_there(party, cx);
        let last = party.guests.iter().filter(|guest| !guest.is_me && guest.behind.is_some());
        let last = last.max_by_key(|guest| guest.behind).filter(|_| party.is_host);
        let (state, press) = match &party.stands {
            Stands::Lost(Some(words)) => (words.clone(), None),
            Stands::Lost(None) => (t("Connecting again…").into(), None),
            _ if !is_there => (if party.is_paused { t("Paused") } else { t("Playing") }.into(), Some(t("Watch"))),
            _ => match (last, self.behind.filter(|_| !party.is_host)) {
                (Some(guest), _) => {
                    (format!("{} · {}", guest.name, guest.does.clone().unwrap_or_default()), Some(t("Sync")))
                }
                (_, Some(behind)) => (say!("{} s behind", behind), Some(t("Catch Up"))),
                _ => (if party.is_paused { t("Paused") } else { t("Playing") }.into(), None),
            },
        };
        let state = part.map_or_else(|| state.clone(), |part| format!("{part} · {state}"));
        let press = press.map(|words| {
            let view = chip(words, words, None, !is_there, window, cx).rounded_full();
            (words, view.on_click(cx.listener(|room, _, _, cx| room.go(cx))))
        });
        let secondary = color(DynamicColor::SECONDARY_LABEL, window, cx);
        // What is on one line keeps the letters that stay the same.
        let state = if state.chars().count() <= SHORT {
            ("short", div().child(morph("state", state)))
        } else {
            ("long", div().line_clamp(2).child(state))
        };
        let state = flow("stands").w_full().item(state.0, state.1.w_full());
        let words = div()
            .flex_1()
            .min_w_0()
            .child(
                div().truncate().text_size(px(15.0)).line_height(px(19.0)).font_weight(FontWeight::MEDIUM).child(name),
            )
            .child(div().text_size(px(13.0)).line_height(px(17.0)).text_color(secondary).child(state));
        let row = div().w_full().flex().items_center().gap(px(12.0));
        Some(
            row.child(self.picture(media, window, cx))
                .child(words)
                .child(flow("go").flex_none().hugs(1.0).items(press)),
        )
    }

    /// How somebody else gets in: the code, and the friends who are here.
    fn invite(&self, party: &Party, window: &mut Window, cx: &mut Context<Self>) -> Flow {
        let secondary = color(DynamicColor::SECONDARY_LABEL, window, cx);
        let code = div()
            .relative()
            .w_full()
            .px(px(16.0))
            .py(px(12.0))
            .flex()
            .items_center()
            .justify_between()
            .child(plate(DynamicColor::QUATERNARY_SYSTEM_FILL, 16.0))
            .child(div().relative().child(small(t("Code for the others"), window, cx)).child(
                div().text_size(px(24.0)).line_height(px(30.0)).font_weight(FontWeight::BOLD).child(party.code.clone()),
            ))
            .child(reach(&self.copy, window, cx));
        let friends = self.circle.iter().filter(|circle| circle.is_on == Some(true)).flat_map(|circle| &circle.friends);
        let friends = friends.filter(|friend| {
            let there = friend.there.as_ref();
            friend.bond == Bond::Friend && there.is_some_and(|there| there.party.as_ref() != Some(&party.code))
        });
        let rows: Vec<_> = friends
            .map(|friend| {
                let id = friend.id.clone();
                let is_asked = self.invited.contains(&id);
                let words = if is_asked { t("Invited") } else { t("Invite") };
                let ask = plain_chip(format!("invite {id}"), words, false, window, cx).rounded_full();
                let ask = ask.child(morph("words", words)).when(is_asked, |ask| ask.opacity(0.55));
                let row = div()
                    .w_full()
                    .py(px(7.0))
                    .flex()
                    .items_center()
                    .gap(px(12.0))
                    .child(avatar(friend.avatar, 36.0))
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
                                    .child(friend.name.clone()),
                            )
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(13.0))
                                    .line_height(px(17.0))
                                    .text_color(secondary)
                                    .child(friends::does(friend)),
                            ),
                    )
                    .child(ask.on_click(cx.listener(move |room, _, _, cx| room.ask(id.clone(), cx))));
                (SharedString::from(friend.id.clone()), row)
            })
            .collect();
        let list = div()
            .id("friends")
            .w_full()
            .pt(px(10.0))
            .max_h(px(CHAT[1]))
            .overflow_y_scroll()
            .track_scroll(&self.guests)
            .child(flow("rows").w_full().items(rows));
        flow("invite")
            .keeps_size()
            .w_full()
            .item("code", code)
            .item("friends", list)
            .item("told", telling("told", self.told.clone(), 8.0, window, cx))
    }

    fn ask(&mut self, friend: String, cx: &mut Context<Self>) {
        if !self.invited.insert(friend.clone()) {
            return;
        }
        let backend = self.store.read(cx).backend.clone();
        let asking = backend.spawn(backend.clone().invite_friend(friend.clone()));
        cx.spawn(async move |room, cx| {
            if let Ok(Err(words)) = asking.await {
                room.update(cx, |room, cx| {
                    room.invited.remove(&friend);
                    room.told = Some(words.into());
                    cx.notify();
                })
                .ok();
            }
        })
        .detach();
        cx.notify();
    }

    fn give_link(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let (is_busy, has_text) = (self.looking.is_some(), !self.link.read(cx).text().trim().is_empty());
        self.watch.update(cx, |watch, cx| {
            watch.set_busy(is_busy, cx);
            watch.set_enabled(has_text && !is_busy, cx);
            watch.set_title(if self.offers { t("Download") } else { t("Watch") }, cx);
        });
        div()
            .w_full()
            .child(reach(&self.link, window, cx))
            .child(telling("told", self.told.clone(), 8.0, window, cx))
            .child(glass(&self.watch, window, cx).w_full().mt(px(16.0)))
    }

    /// Who is there, and what they say. Whoever is alone sees how others get in instead.
    fn room(&mut self, party: &Party, window: &mut Window, cx: &mut Context<Self>) -> Flow {
        let now = self.now(party, window, cx);
        let mut all = flow("room").keeps_size().w_full().items(now.map(|now| ("now", now)));
        if !party.knockers.is_empty() {
            let knockers: Vec<_> = party
                .knockers
                .iter()
                .map(|guest| (SharedString::from(guest.id.clone()), self.knocker(guest, window, cx)))
                .collect();
            let wanting = div().w_full().pt(px(18.0)).child(small(t("Want to join"), window, cx));
            all = all.item("knockers", wanting.child(flow("at the door").w_full().items(knockers)));
        }
        if party.guests.len() < 2 {
            return all.item("invite", div().w_full().pt(px(20.0)).child(self.invite(party, window, cx)));
        }
        let mut people: Vec<_> = party
            .guests
            .iter()
            .map(|guest| (SharedString::from(guest.id.clone()), self.guest(guest, party, window, cx)))
            .collect();
        let plus = div()
            .relative()
            .size(px(FACE))
            .flex()
            .items_center()
            .justify_center()
            .child(plate(DynamicColor::TERTIARY_SYSTEM_FILL, f64::from(FACE) / 2.0))
            .child(Symbol::PLUS.icon(18.0, DynamicColor::LABEL));
        let plus = Self::person("ask somebody".into(), plus, t("Invite").into(), None, true, window, cx);
        let plus = plus.on_click(cx.listener(|room, _, window, cx| room.go_to(Some(Step::Invite), window, cx)));
        people.push(("ask somebody".into(), plus.into_any_element()));
        // More than ten are scrolled.
        let lines = people.len().div_ceil(5).min(2) as f32;
        let people = div()
            .id("people")
            .mx(px(PEOPLE_EDGE))
            .mt(px(16.0))
            .h(px(lines * PERSON[1]))
            .overflow_y_scroll()
            .track_scroll(&self.guests)
            .child(flow("who").w_full().flex_row().flex_wrap().items(people));
        let taken = REST + lines * PERSON[1] + if party.knockers.is_empty() { 0.0 } else { 84.0 };
        let free = f32::from(window.viewport_size().height) - taken;
        let chat =
            (!party.chat.is_empty()).then(|| ("chat", self.chat(party, free.clamp(CHAT[0], CHAT[1]), window, cx)));
        all.item("people", people).items(chat).item("say", self.say(window, cx))
    }

    fn chat(
        &mut self,
        party: &Party,
        height: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let (now, last) = (cx.background_executor().now(), party.chat.last().map(|said| &said.id));
        if self.heard.as_ref().map(|(heard, _)| heard) != last {
            // Whoever reads further up stays there, unless they say something.
            let left = self.list.max_offset().y + self.list.offset().y;
            let is_own = party.chat.last().is_some_and(|said| said.is_me);
            self.follows = self.heard.is_none() || is_own || left < px(40.0);
            self.heard = last.map(|last| (last.clone(), now));
        }
        let is_new = self.heard.as_ref().is_some_and(|(_, since)| now.saturating_duration_since(*since) < GROWS);
        if self.follows && is_new {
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
        div()
            .id("chat")
            .w_full()
            .mt(px(8.0))
            .max_h(px(height))
            .overflow_y_scroll()
            .track_scroll(&self.list)
            .on_scroll(cx.listener(|room, _, _, _| room.follows = false))
            .child(flow("lines").w_full().items(lines))
    }

    /// Where somebody says something, in words or with a face.
    fn say(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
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
                    .size(px(32.0))
                    .rounded_full()
                    .border_2()
                    .focus_visible(move |style| style.border_color(ring))
                    .hover(move |style| style.bg(hover))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(18.0))
                    .font_family(EMOJI)
                    .child(place)
                    .child(*face)
                    .on_click(cx.listener(move |room, _, _, cx| {
                        room.store.read(cx).backend.show_face(face);
                    }))
            })
            .collect();
        // Whoever writes needs the room for that.
        let faces = self.words.read(cx).text().is_empty().then(|| ("faces", div().flex().children(faces)));
        div()
            .relative()
            .w_full()
            .h(px(44.0))
            .mt(px(16.0))
            .pr(px(6.0))
            .flex()
            .items_center()
            .child(plate(DynamicColor::TERTIARY_SYSTEM_FILL, 22.0))
            .child(reach(&self.words, window, cx).flex_1().min_w_0().h_full())
            .child(flow("faces").flex_none().hugs(1.0).keeps_size().items(faces))
    }

    /// What somebody sees who is in no party.
    fn door(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let store = self.store.read(cx);
        let is_in = store.viewer().is_some();
        let has_film = self.shown(cx).is_some();
        let party = self.party.clone();
        let is_waiting = party.is_some();
        let over = self.together.read(cx).over.clone();
        let letters = self.code.read(cx).text().chars().filter(char::is_ascii_alphanumeric).count();
        let is_link = is_link(self.code.read(cx).text());
        let is_busy = self.looking.is_some();
        let is_ready = !is_busy && (is_link || letters == LETTERS);
        let join_title = match (is_link, self.offers) {
            (true, true) => t("Download"),
            (true, false) => t("Watch"),
            (false, _) => t("Join"),
        };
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
        let about = door_message(is_in, party.as_deref(), self.told.as_ref(), over.as_ref(), has_film);
        let last = match (is_in, is_waiting) {
            (false, _) => Some(("sign in", &self.sign_in)),
            (true, true) => Some(("leave", &self.leave)),
            _ => has_film.then_some(("begin", &self.begin)),
        };
        let last = last.map(|(key, one)| (key, div().w_full().pt(px(16.0)).child(reach(one, window, cx).w_full())));
        let code = (is_in && !is_waiting).then(|| {
            let code = div().w_full().pt(px(12.0)).flex().items_center().gap(px(8.0));
            ("code", code.child(reach(&self.code, window, cx).flex_1()).child(glass(&self.join, window, cx)))
        });
        div()
            .w_full()
            .child(telling("about", Some(about), 0.0, window, cx))
            .child(flow("code").keeps_size().w_full().items(code))
            .child(flow("last").keeps_size().w_full().items(last))
    }

    fn head(&self, title: &'static str, has_more: bool, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let back = self.step.map(|_| ("back", div().pr(px(10.0)).child(reach(&self.back, window, cx))));
        let more = has_more.then(|| ("more", reach(&self.more, window, cx)));
        div()
            .w_full()
            .h(px(34.0))
            .mb(px(18.0))
            .flex()
            .items_center()
            .justify_between()
            .child(
                flow("lead")
                    .hugs(0.0)
                    .flex_row()
                    .items_center()
                    .items(back)
                    .item("title", div().child(morph("title", title).style(HEADLINE))),
            )
            .child(
                flow("ends")
                    .hugs(1.0)
                    .flex_row()
                    .items_center()
                    .gap(px(8.0))
                    .items(more)
                    .item("close", reach(&self.close, window, cx)),
            )
    }
}

impl Render for Room {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let is_in = |party: &Rc<Party>| party.stands != Stands::Knocking && party.media.is_some();
        let party = self.party.clone().filter(is_in);
        if self.was_open != party.is_some() {
            (self.was_open, self.step, self.way) = (party.is_some(), None, 0.0);
            let field = if self.was_open { &self.words } else { &self.code };
            window.focus(&field.focus_handle(cx), cx);
        }
        let (key, title, content) = match (&party, self.step) {
            (None, _) => ("door", t("Watch Party"), self.door(window, cx).into_any_element()),
            (Some(party), None) => ("room", t("Watch Party"), self.room(party, window, cx).into_any_element()),
            (Some(party), Some(Step::Invite)) => {
                ("invite", t("Invite"), self.invite(party, window, cx).into_any_element())
            }
            (Some(_), Some(Step::Link)) => {
                ("link", t("Link to a video"), self.give_link(window, cx).into_any_element())
            }
        };
        div()
            .id("party")
            .track_focus(&self.focus)
            .w_full()
            .p(px(INSET))
            .on_key_down(walk(&self.focus, [&self.guests, &self.list]))
            .on_key_down(cx.listener(|room, event: &gpui::KeyDownEvent, window, cx| {
                if event.keystroke.key == "escape" && room.step.is_some() {
                    room.go_to(None, window, cx);
                    cx.stop_propagation();
                }
            }))
            .child(self.head(title, key == "room", window, cx))
            .child(flow("steps").keeps_size().w_full().way(self.way, 0.0).item(key, content))
    }
}

/// How far a version is moved, in words.
fn shift(by: f64) -> String {
    let much = by.abs().round() as u32;
    if by < 0.0 { say!("{} s earlier", much) } else { say!("{} s later", much) }
}

/// In the menu of who watches, and in that of a film.
pub fn item() -> MenuItem {
    MenuItem::new("party", t("Watch Party…")).symbol(symbols::PEOPLE)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(id: &str, words: &str, is_me: bool) -> Said {
        Said { id: id.into(), name: "Peer".into(), avatar: "amber".into(), words: words.into(), is_me }
    }

    fn party_with(stands: Stands, media: Option<Media>) -> Party {
        Party {
            code: "ABC234".into(),
            stands,
            is_host: false,
            guests: Vec::new(),
            knockers: Vec::new(),
            media,
            giver: None,
            is_paused: true,
            waits_for: Vec::new(),
            offset: 0.0,
            rules: Vec::new(),
            chat: Vec::new(),
            notes: Vec::new(),
        }
    }

    #[test]
    fn party_chat_multi_message_delivery_does_not_drop_bursts() {
        // Joining a room with pre-existing history records the tail id without replaying old toasts.
        let initial = vec![said("m1", "old 1", false), said("m2", "old 2", false)];
        let (incoming, heard) = new_chat_messages(&initial, None, true);
        assert!(incoming.is_empty());
        assert_eq!(heard.as_deref(), Some("m2"));

        // Three messages arrive between wakeups (including one of our own): all other peers' messages delivered in order.
        let burst = vec![
            said("m1", "old 1", false),
            said("m2", "old 2", false),
            said("m3", "hi", false),
            said("m4", "mine", true),
            said("m5", "burst", false),
        ];
        let (incoming, heard) = new_chat_messages(&burst, heard.as_deref(), false);
        let ids: Vec<&str> = incoming.iter().map(|msg| msg.id.as_str()).collect();
        assert_eq!(ids, vec!["m3", "m5"]);
        assert_eq!(heard.as_deref(), Some("m5"));

        // No new messages -> empty.
        let (incoming, heard) = new_chat_messages(&burst, heard.as_deref(), false);
        assert!(incoming.is_empty());
        assert_eq!(heard.as_deref(), Some("m5"));

        // First burst into a previously empty chat delivers all messages.
        let first_burst = vec![said("a1", "first", false), said("a2", "second", false)];
        let (incoming, heard) = new_chat_messages(&first_burst, None, false);
        let ids: Vec<&str> = incoming.iter().map(|msg| msg.id.as_str()).collect();
        assert_eq!(ids, vec!["a1", "a2"]);
        assert_eq!(heard.as_deref(), Some("a2"));

        // If chat history wraps past `CHAT_MAX` and evicts `last_heard`, recent messages still surface (capped to MOST).
        let wrapped: Vec<Said> = (1..=8).map(|i| said(&format!("w{i}"), "hi", false)).collect();
        let (incoming, heard) = new_chat_messages(&wrapped, Some("evicted"), false);
        let ids: Vec<&str> = incoming.iter().map(|msg| msg.id.as_str()).collect();
        assert_eq!(ids, vec!["w4", "w5", "w6", "w7", "w8"]);
        assert_eq!(heard.as_deref(), Some("w8"));
    }

    #[test]
    fn party_door_displays_lost_error_even_without_media() {
        let lost_err = party_with(Stands::Lost(Some("Your sign-in expired. Sign in again.".into())), None);
        assert_eq!(
            door_message(true, Some(&lost_err), None, None, false),
            SharedString::from("Your sign-in expired. Sign in again.")
        );

        let reconnecting = party_with(Stands::Lost(None), None);
        assert_eq!(
            door_message(true, Some(&reconnecting), None, None, false),
            SharedString::from(t("Connecting again…"))
        );

        let knocking = party_with(Stands::Knocking, None);
        assert_eq!(
            door_message(true, Some(&knocking), None, None, false),
            SharedString::from(t("The host has to let you in."))
        );

        let connecting = party_with(Stands::Connecting, None);
        assert_eq!(
            door_message(true, Some(&connecting), None, None, false),
            SharedString::from(t("Looking for the party…"))
        );
    }
}
