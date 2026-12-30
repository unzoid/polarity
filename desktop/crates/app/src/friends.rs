//! The friends of whoever watches: a sheet with who is there, and the words of one who asks into a watch party.

use crate::avatar::avatar;
use crate::design::{TITLE, button, color, glass, glide_with, heading};
use crate::empty::{self, Empty};
use crate::form::{answers, small, telling};
use crate::go::Go;
use crate::party::quiet;
use crate::spinner::SMALL;
use crate::steer::{reach, spot, walk};
use crate::store::Store;
use crate::symbols;
use gpui::{
    AnyElement, App, ClipboardItem, Context, Div, Entity, EventEmitter, FocusHandle, Focusable, FontWeight, Role,
    ScrollHandle, SharedString, Stateful, Task, Window, div, prelude::*, px,
};
use polarity_backend::friends::{Bond, Circle, Friend, Invite, LETTERS, Sees, There, Watching, code_of};
use polarity_backend::many;
use polarity_backend::say;
use polarity_backend::words::t;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::time::Duration;
use uiui::animation::Spring;
use uiui::colors::DynamicColor;
use uiui::flow::flow;
use uiui::letters::morph;
use uiui::{
    GlassButton, GlassButtonEvent, GlassButtonSize, Menu, MenuItem, PresentationHost, PresentationResult, Sheet,
    Symbol, TextField, TextFieldEvent,
};

const CLOSED: [f32; 2] = [420.0, 236.0];
const OPEN: [f32; 2] = [480.0, 580.0];
const FACE: f32 = 38.0;
const DOT: f32 = 11.0;
/// How long somebody's words are over the page. In the sheet they stay for as long as they count.
const STAY: Duration = Duration::from_secs(20);

/// What this window knows about the friends.
pub struct People {
    store: Entity<Store>,
    pub circle: Option<Circle>,
    /// Who asked just now.
    fresh: Option<Invite>,
    known: Vec<Invite>,
    fading: Option<Task<()>>,
    _hearing: Task<()>,
}

/// The user wants to go to a party somebody asked them into.
pub struct Joins(pub String);

impl EventEmitter<Joins> for People {}

impl People {
    pub fn new(store: Entity<Store>, cx: &mut Context<Self>) -> Self {
        let backend = store.read(cx).backend.clone();
        backend.keep_friends();
        let hearing = cx.spawn(async move |own, cx| {
            loop {
                backend.friends_changed().await;
                let circle = backend.friends();
                if own.update(cx, |own: &mut Self, cx| own.hear(circle, cx)).is_err() {
                    return;
                }
            }
        });
        Self { store, circle: None, fresh: None, known: Vec::new(), fading: None, _hearing: hearing }
    }

    fn hear(&mut self, circle: Option<Circle>, cx: &mut Context<Self>) {
        if self.circle == circle {
            return;
        }
        self.circle = circle;
        let invites = self.circle.as_ref().map(|circle| circle.invites.as_slice()).unwrap_or_default();
        if let Some(new) = invites.iter().rfind(|invite| !self.known.contains(invite)) {
            self.fresh = Some(new.clone());
            self.fading = Some(cx.spawn(async move |own, cx| {
                cx.background_executor().timer(STAY).await;
                own.update(cx, |own, cx| {
                    own.fresh = None;
                    cx.notify();
                })
                .ok();
            }));
        }
        self.fresh = self.fresh.take().filter(|fresh| invites.contains(fresh));
        if self.known != invites {
            self.known.clear();
            self.known.extend_from_slice(invites);
        }
        cx.notify();
    }

    /// How many people want to be friends.
    pub fn askers(&self) -> usize {
        self.circle
            .as_ref()
            .map_or(0, |circle| circle.friends.iter().filter(|friend| friend.bond == Bond::Asks).count())
    }

    pub fn is_asked(&self) -> bool {
        self.fresh.is_some()
    }

    /// Who asks into a party, over the page or a film. The sheet has the same.
    pub fn invite(people: &Entity<Self>, is_seen: bool, window: &mut Window, cx: &mut App) -> AnyElement {
        let fresh = people.read(cx).fresh.clone();
        let invite = fresh
            .filter(|_| is_seen)
            .map(|invite| (SharedString::from(invite.party.clone()), Self::question(people, invite, window, cx)));
        // It comes down from the bar.
        flow("invite")
            .absolute()
            .top(px(crate::design::BAR + 12.0))
            .left_0()
            .w_full()
            .items_center()
            .comes_from(0.0, -28.0)
            .items(invite)
            .into_any_element()
    }

    fn question(people: &Entity<Self>, invite: Invite, window: &mut Window, cx: &mut App) -> Div {
        let (party, own) = (invite.party.clone(), people.clone());
        let no = answer("not to the party".into(), t("Not Now"), gpui::white().opacity(0.7), window, cx).on_click(
            move |_, _, cx| {
                own.update(cx, |own, cx| own.store.read(cx).backend.drop_invite(&party));
            },
        );
        let (party, own) = (invite.party.clone(), people.clone());
        let yes = answer("to the party".into(), t("Join"), gpui::white(), window, cx).on_click(move |_, _, cx| {
            own.update(cx, |_, cx| cx.emit(Joins(party.clone())));
        });
        asked(Some(invite.avatar), say!("{name} asks you into a watch party"; name = invite.name), [no, yes])
    }
}

/// Words over a film that answer a question.
pub fn answer(
    id: SharedString,
    words: &'static str,
    ink: gpui::Hsla,
    window: &mut Window,
    cx: &mut App,
) -> Stateful<Div> {
    let (focus, place) = spot(&id, window, cx);
    div()
        .id(id)
        .role(Role::Button)
        .aria_label(words)
        .track_focus(&focus)
        .relative()
        .flex_none()
        .px(px(9.0))
        .py(px(4.0))
        .rounded_full()
        .border_2()
        .focus_visible(|style| style.border_color(gpui::white()))
        .hover(|style| style.bg(gpui::white().opacity(0.14)))
        .text_color(ink)
        .font_weight(FontWeight::MEDIUM)
        .child(place)
        .child(words)
}

/// A question over a film, with who it is about.
pub fn asked(face: Option<&str>, words: String, answers: impl IntoIterator<Item = Stateful<Div>>) -> Div {
    div()
        .occlude()
        .max_w(px(460.0))
        .py(px(7.0))
        .pl(px(9.0))
        .pr(px(7.0))
        .rounded(px(24.0))
        .bg(gpui::black().opacity(0.8))
        .flex()
        .items_center()
        .gap(px(4.0))
        .text_color(gpui::white())
        .text_size(px(14.0))
        .line_height(px(19.0))
        .children(face.map(|face| avatar(face, 28.0)))
        .child(div().min_w_0().px(px(8.0)).line_clamp(2).child(words))
        .children(answers)
}

/// The sheet is done.
pub enum Leave {
    Close,
    /// It needs another size.
    Turn,
    Join(String),
}

pub struct Friends {
    store: Entity<Store>,
    people: Entity<People>,
    circle: Option<Rc<Circle>>,
    own_party: Option<String>,
    host: Entity<PresentationHost>,
    focus: FocusHandle,
    list: ScrollHandle,
    code: Entity<TextField>,
    told: Option<SharedString>,
    /// Who was asked into the party from here.
    invited: HashSet<String>,
    is_on: bool,
    is_done: bool,
    /// What the account is asked for.
    work: Option<Task<()>>,
    /// The words in a row that were pressed for it.
    pressed: Option<SharedString>,
    /// The button that was pressed for it.
    by: Option<Entity<GlassButton>>,
    add: Entity<GlassButton>,
    add_enabled: bool,
    copy: Entity<GlassButton>,
    options: Entity<GlassButton>,
    /// By the friend it is about.
    more: HashMap<String, Entity<GlassButton>>,
    turn_on: Entity<GlassButton>,
    turn_on_enabled: bool,
    close: Entity<GlassButton>,
}

impl EventEmitter<Leave> for Friends {}

impl Focusable for Friends {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

/// What a friend does, in a few words.
pub fn does(friend: &Friend) -> String {
    let on = |watching: &Watching| match &watching.label {
        Some(label) => format!("{} · {label}", watching.title),
        None => watching.title.clone(),
    };
    match (friend.bond, &friend.there) {
        (Bond::Asks, _) => t("Wants to be friends").into(),
        (Bond::Asked, _) => t("Did not answer yet").into(),
        (Bond::Blocked, _) => t("Blocked").into(),
        (Bond::Friend, None) => t("Not here").into(),
        (Bond::Friend, Some(There { party: Some(_), watching: Some(watching) })) => {
            say!("In a watch party · {}", on(watching))
        }
        (Bond::Friend, Some(There { party: Some(_), .. })) => t("In a watch party").into(),
        (Bond::Friend, Some(There { watching: Some(watching), .. })) => say!("Watches {}", on(watching)),
        (Bond::Friend, Some(_)) => t("Here").into(),
    }
}

impl Friends {
    pub fn new(
        people: Entity<People>,
        store: Entity<Store>,
        host: Entity<PresentationHost>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let is_on = |circle: Option<&Circle>| circle.is_some_and(|circle| circle.is_on == Some(true));
        let circle = people.read(cx).circle.as_ref().cloned().map(Rc::new);
        let own_party = store
            .read(cx)
            .backend
            .party()
            .filter(|party| party.stands == polarity_backend::party::Stands::Live)
            .map(|party| party.code);
        cx.observe(&people, move |friends, people, cx| {
            let circle = people.read(cx).circle.as_ref().cloned().map(Rc::new);
            let now_on = is_on(circle.as_deref());
            friends.circle = circle;
            let party = friends
                .store
                .read(cx)
                .backend
                .party()
                .filter(|party| party.stands == polarity_backend::party::Stands::Live)
                .map(|party| party.code);
            if party != friends.own_party {
                // Nobody was asked into this one yet.
                friends.invited.clear();
                friends.own_party = party;
            }
            if now_on != friends.is_on && !std::mem::replace(&mut friends.is_done, true) {
                cx.emit(Leave::Turn);
            }
            cx.notify();
        })
        .detach();
        let code = cx.new(|cx| TextField::new(t("Code of a friend"), cx));
        cx.subscribe(&code, |friends, _, event: &TextFieldEvent, cx| match event {
            TextFieldEvent::Submitted => friends.add(cx),
            TextFieldEvent::Cancelled => cx.emit(Leave::Close),
            TextFieldEvent::Changed => {
                friends.told = None;
                cx.notify();
            }
        })
        .detach();
        let options = cx.new(|cx| GlassButton::title(t("Options"), cx).size(GlassButtonSize::Small).opens_menu());
        cx.subscribe_in(&options, window, |friends, button, event: &GlassButtonEvent, window, cx| {
            if *event == GlassButtonEvent::MenuWanted {
                let (menu, button) = (friends.options_menu(cx), button.clone());
                friends.host.update(cx, |host, cx| host.present_menu(menu, button, window, cx));
            }
        })
        .detach();
        cx.subscribe(&host, |friends, _, result: &PresentationResult, cx| {
            if let PresentationResult::Action(id) = result {
                friends.act(id, cx);
            }
        })
        .detach();
        Self {
            is_on: is_on(circle.as_deref()),
            circle,
            own_party,
            focus: cx.focus_handle(),
            list: ScrollHandle::new(),
            code,
            told: None,
            invited: HashSet::new(),
            is_done: false,
            work: None,
            pressed: None,
            more: HashMap::new(),
            by: None,
            add: button(
                |cx| GlassButton::title(t("Add"), cx).size(GlassButtonSize::Small),
                window,
                cx,
                |friends: &mut Self, _, cx| friends.add(cx),
            ),
            add_enabled: true,
            copy: button(
                |cx| GlassButton::title(t("Copy"), cx).size(GlassButtonSize::Small),
                window,
                cx,
                |friends: &mut Self, _, cx| {
                    let Some(circle) = &friends.circle else { return };
                    cx.write_to_clipboard(ClipboardItem::new_string(circle.code.clone()));
                    friends.copy.update(cx, |copy, cx| copy.tell(t("Copied"), cx));
                },
            ),
            turn_on: button(
                |cx| GlassButton::title(t("Turn On"), cx).prominent(),
                window,
                cx,
                |friends: &mut Self, _, cx| friends.turn(true, cx),
            ),
            turn_on_enabled: true,
            close: button(
                |cx| GlassButton::title(t("Close"), cx),
                window,
                cx,
                |_: &mut Self, _, cx| cx.emit(Leave::Close),
            ),
            options,
            people,
            store,
            host,
        }
    }

    pub fn sheet(view: Entity<Self>, cx: &App) -> Sheet {
        let friends = view.read(cx);
        let (focus, [width, height]) = if friends.is_on {
            (friends.code.focus_handle(cx), OPEN)
        } else {
            (friends.turn_on.focus_handle(cx), CLOSED)
        };
        Sheet::new(view, t("Friends")).size(gpui::size(px(width), px(height))).focus(focus)
    }

    /// Asks the account for something, and says what it did not do.
    fn ask(
        &mut self,
        work: impl Future<Output = Result<Option<&'static str>, String>> + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        let work = self.store.read(cx).backend.spawn(work);
        self.told = None;
        self.work = Some(cx.spawn(async move |friends, cx| {
            let answer = work.await;
            friends
                .update(cx, |friends, cx| {
                    (friends.work, friends.pressed) = (None, None);
                    friends.wait(None, cx);
                    match answer {
                        Ok(Ok(words)) => friends.told = words.map(Into::into),
                        Ok(Err(words)) => friends.told = Some(words.into()),
                        Err(_) => {}
                    }
                    cx.notify();
                })
                .ok();
        }));
        cx.notify();
    }

    /// Shows on a button that it is what takes a while, and on no other.
    fn wait(&mut self, by: Option<&Entity<GlassButton>>, cx: &mut Context<Self>) {
        for (is_busy, button) in [(false, self.by.take()), (true, by.cloned())] {
            if let Some(button) = &button {
                button.update(cx, |button, cx| button.set_busy(is_busy, cx));
            }
        }
        self.by = by.cloned();
    }

    fn turn(&mut self, is_on: bool, cx: &mut Context<Self>) {
        let backend = self.store.read(cx).backend.clone();
        if is_on {
            self.wait(Some(&self.turn_on.clone()), cx);
        }
        self.ask(async move { backend.turn_friends(is_on).await.map(|()| None) }, cx);
    }

    fn add(&mut self, cx: &mut Context<Self>) {
        let (backend, text) = (self.store.read(cx).backend.clone(), self.code.read(cx).text().to_owned());
        if self.work.is_some() || text.trim().is_empty() {
            return;
        }
        if code_of(&text).len() == LETTERS {
            self.code.update(cx, |code, cx| code.set_text("", cx));
        }
        self.wait(Some(&self.add.clone()), cx);
        self.ask(async move { backend.ask_friend(text).await.map(Some) }, cx);
    }

    fn options_menu(&self, cx: &App) -> Menu {
        let sees = self.people.read(cx).circle.as_ref().map(|circle| circle.sees.clone()).unwrap_or_default();
        // Who is not seen shows nothing else either.
        let shown = Sees::ALL.into_iter().filter(|one| *one == Sees::Online || sees.contains(&Sees::Online));
        let items: Vec<_> = shown
            .map(|one| {
                MenuItem::new(format!("friends see {one:?}"), one.name()).checked(sees.contains(&one)).keeps_open()
            })
            .collect();
        Menu::new().section(items).section([
            MenuItem::new("another friend code", t("Get Another Code")),
            MenuItem::new("friends off", t("Turn Friends Off")).destructive(),
        ])
    }

    /// The buttons of the rows that have a menu.
    fn make_more(&mut self, circle: &Circle, window: &mut Window, cx: &mut Context<Self>) {
        let with_menu = || circle.friends.iter().filter(|friend| matches!(friend.bond, Bond::Friend | Bond::Asks));
        self.more.retain(|id, _| with_menu().any(|friend| friend.id == *id));
        for friend in with_menu() {
            if self.more.contains_key(&friend.id) {
                continue;
            }
            let (id, name) = (friend.id.clone(), say!("More about {}", friend.name));
            let more = cx.new(|cx| {
                GlassButton::symbol(Symbol::ELLIPSIS, name, cx).size(GlassButtonSize::Small).bare().opens_menu()
            });
            cx.subscribe_in(&more, window, move |friends, button, event: &GlassButtonEvent, window, cx| {
                if *event == GlassButtonEvent::MenuWanted
                    && let Some(menu) = friends.menu_about(&id)
                {
                    let button = button.clone();
                    friends.host.update(cx, |host, cx| host.present_menu(menu, button, window, cx));
                }
            })
            .detach();
            self.more.insert(friend.id.clone(), more);
        }
    }

    fn menu_about(&self, id: &str) -> Option<Menu> {
        let friend = self.circle.as_ref()?.friends.iter().find(|friend| friend.id == id)?;
        let watching = friend.there.as_ref().and_then(|there| there.watching.as_ref());
        let look = watching.map(|watching| {
            MenuItem::new(format!("look with {}", friend.id), say!("Open {}", watching.title)).symbol(symbols::INFO)
        });
        let mut last = vec![MenuItem::new(format!("block friend {}", friend.id), t("Block")).destructive()];
        if friend.bond == Bond::Friend {
            last.insert(0, MenuItem::new(format!("drop friend {}", friend.id), t("Remove Friend")).destructive());
        }
        Some(match look {
            Some(look) => Menu::new().section([look]).section(last),
            None => Menu::new().section(last),
        })
    }

    fn act(&mut self, id: &str, cx: &mut Context<Self>) {
        let backend = self.store.read(cx).backend.clone();
        if let Some(sees) = Sees::ALL.into_iter().find(|one| id == format!("friends see {one:?}")) {
            let is_on = self.people.read(cx).circle.as_ref().is_some_and(|circle| circle.sees.contains(&sees));
            let work = backend.clone().let_friends_see(sees, !is_on);
            self.ask(async move { work.await.map(|()| None) }, cx);
            // The account may take a moment, and the mark has to follow the hand.
            let view = cx.weak_entity();
            cx.spawn(async move |_, cx| {
                cx.background_executor().timer(Duration::from_millis(30)).await;
                view.update(cx, |friends, cx| {
                    let circle = friends.store.read(cx).backend.friends();
                    friends.people.update(cx, |people, cx| people.hear(circle, cx));
                    let menu = friends.options_menu(cx);
                    friends.host.update(cx, |host, cx| host.update_menu(menu, cx));
                })
                .ok();
            })
            .detach();
        } else if id == "another friend code" {
            self.ask(async move { backend.renew_friend_code().await.map(|()| None) }, cx);
        } else if id == "friends off" {
            self.turn(false, cx);
        } else if let Some(friend) = id.strip_prefix("look with ") {
            let friends = self.people.read(cx).circle.iter().flat_map(|circle| &circle.friends);
            let watching =
                friends.filter(|known| known.id == friend).find_map(|known| known.there.as_ref()?.watching.clone());
            let Some(watching) = watching else { return };
            let work = backend.spawn({
                let backend = backend.clone();
                async move { backend.catalog.title_of(watching.kind, &watching.id).await }
            });
            let store = self.store.clone();
            cx.emit(Leave::Close);
            cx.spawn(async move |_, cx| {
                if let Ok(Ok(title)) = work.await {
                    store.update(cx, |_, cx| cx.emit(Go::Title(Rc::new(title), uiui::Zoom::in_place())));
                }
            })
            .detach();
        } else if let Some(friend) = id.strip_prefix("drop friend ").map(str::to_owned) {
            self.ask(async move { backend.drop_friend(friend).await.map(|()| None) }, cx);
        } else if let Some(friend) = id.strip_prefix("block friend ").map(str::to_owned) {
            self.ask(async move { backend.block_friend(friend, true).await.map(|()| None) }, cx);
        }
    }

    /// Asks somebody into the party. The words go back when that did not work, so that one can try again.
    fn invite(&mut self, friend: String, cx: &mut Context<Self>) {
        if !self.invited.insert(friend.clone()) {
            return;
        }
        self.told = None;
        let backend = self.store.read(cx).backend.clone();
        let asking = backend.spawn(backend.clone().invite_friend(friend.clone()));
        cx.spawn(async move |friends, cx| {
            if let Ok(Err(words)) = asking.await {
                friends
                    .update(cx, |friends, cx| {
                        friends.invited.remove(&friend);
                        friends.told = Some(words.into());
                        cx.notify();
                    })
                    .ok();
            }
        })
        .detach();
        cx.notify();
    }

    fn join(&mut self, party: &str, cx: &mut Context<Self>) {
        self.is_done = true;
        cx.emit(Leave::Join(party.to_owned()));
    }

    fn row(&self, friend: &Friend, own_party: Option<&str>, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let secondary = color(DynamicColor::SECONDARY_LABEL, window, cx);
        let [tint, grey] = [cx.global::<uiui::Theme>().tint, DynamicColor::SECONDARY_LABEL];
        let id = friend.id.clone();
        let act = |name: &str,
                   words: &'static str,
                   ink: DynamicColor,
                   window: &mut Window,
                   cx: &mut Context<Self>,
                   act: fn(&mut Self, String, &mut Context<Self>)| {
            let id = id.clone();
            let own = SharedString::from(format!("{name} {id}"));
            // A spinner takes the place of the words when the answer is slow.
            let is_busy = f64::from(u8::from(self.pressed.as_ref() == Some(&own)));
            let busy = glide_with(
                SharedString::from(format!("busy {own}")),
                is_busy,
                Spring::from_response(0.4, 1.0),
                window,
                cx,
            );
            let light = (1.0 - 2.0 * busy).clamp(0.0, 1.0) as f32;
            let spinner = (busy > 0.5).then(|| {
                let own = div().absolute().inset_0().flex().items_center().justify_center();
                own.opacity((2.0 * busy - 1.0) as f32).child(SMALL.sized(13.0, color(ink, window, cx)))
            });
            let faded = ink.map(|ink, _| ink.with_alpha(ink.alpha * light));
            quiet(own.clone(), words, faded, window, cx).children(spinner).on_click(cx.listener(
                move |friends, _, _, cx| {
                    act(friends, id.clone(), cx);
                    friends.pressed = friends.work.is_some().then(|| own.clone());
                },
            ))
        };
        let answer = |is_welcome: bool| {
            if is_welcome {
                |friends: &mut Self, id: String, cx: &mut Context<Self>| {
                    let backend = friends.store.read(cx).backend.clone();
                    friends.ask(async move { backend.answer_friend(id, true).await.map(|()| None) }, cx);
                }
            } else {
                |friends: &mut Self, id: String, cx: &mut Context<Self>| {
                    let backend = friends.store.read(cx).backend.clone();
                    friends.ask(async move { backend.answer_friend(id, false).await.map(|()| None) }, cx);
                }
            }
        };
        let theirs = friend.there.as_ref().and_then(|there| there.party.clone());
        let mut buttons = Vec::new();
        match friend.bond {
            Bond::Asks => {
                buttons.push(("refuse", act("refuse friend", t("Decline"), grey, window, cx, answer(false))));
                buttons.push(("accept", act("accept friend", t("Accept"), tint, window, cx, answer(true))));
            }
            Bond::Asked => buttons.push((
                "withdraw",
                act("withdraw friend", t("Withdraw"), grey, window, cx, |friends, id, cx| {
                    let backend = friends.store.read(cx).backend.clone();
                    friends.ask(async move { backend.drop_friend(id).await.map(|()| None) }, cx);
                }),
            )),
            Bond::Blocked => buttons.push((
                "unblock",
                act("unblock friend", t("Unblock"), grey, window, cx, |friends, id, cx| {
                    let backend = friends.store.read(cx).backend.clone();
                    friends.ask(async move { backend.block_friend(id, false).await.map(|()| None) }, cx);
                }),
            )),
            Bond::Friend => {
                if own_party.is_some() && friend.there.is_some() && theirs.as_deref() != own_party {
                    let words = if self.invited.contains(&friend.id) { t("Invited") } else { t("Invite") };
                    buttons.push(("invite", act("invite friend", words, tint, window, cx, Self::invite)));
                } else if let Some(party) = theirs.filter(|party| Some(&**party) != own_party) {
                    let join = quiet(format!("join {}", friend.id).into(), t("Join"), tint, window, cx);
                    buttons
                        .push(("join", join.on_click(cx.listener(move |friends, _, _, cx| friends.join(&party, cx)))));
                }
            }
        }
        let more = self.more.get(&friend.id).map(|more| reach(more, window, cx));
        let [ground, sheet] = [DynamicColor::SYSTEM_BACKGROUND, DynamicColor::ELEVATED_SYSTEM_BACKGROUND]
            .map(|ink| color(ink, window, cx));
        let tint = color(cx.global::<uiui::Theme>().tint, window, cx);
        let dot = friend
            .there
            .is_some()
            .then(|| ("here", div().size(px(DOT)).rounded_full().bg(tint).border_2().border_color(ground)));
        let dot =
            div().absolute().right(px(-1.0)).bottom(px(-1.0)).size(px(DOT)).child(flow("dot").keeps_size().items(dot));
        let is_near = friend.bond == Bond::Friend && friend.there.is_some() || friend.bond == Bond::Asks;
        let face =
            div().id("face").fades().when(!is_near, |view| view.opacity(0.55)).child(avatar(friend.avatar, FACE));
        div()
            .w_full()
            .flex()
            .items_center()
            .gap(px(4.0))
            .py(px(7.0))
            // One that goes to another place in the list goes over the others, which are not to be read through it.
            .bg(sheet)
            .child(div().relative().flex_none().child(face).child(dot))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .pl(px(9.0))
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
                            .child(morph("does", does(friend))),
                    ),
            )
            .child(flow("ways").flex_none().hugs(1.0).flex_row().gap(px(4.0)).items(buttons))
            .children(more)
            .into_any_element()
    }

    fn invited(&self, invite: &Invite, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let tint = cx.global::<uiui::Theme>().tint;
        let (yes, no) = (invite.party.clone(), invite.party.clone());
        div()
            .w_full()
            .flex()
            .items_center()
            .gap(px(4.0))
            .py(px(7.0))
            .child(avatar(invite.avatar, FACE))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .pl(px(9.0))
                    .line_clamp(2)
                    .text_size(px(15.0))
                    .line_height(px(19.0))
                    .child(say!("{name} asks you into a watch party"; name = invite.name)),
            )
            .child(
                quiet(format!("not to {no}").into(), t("Not Now"), DynamicColor::SECONDARY_LABEL, window, cx).on_click(
                    cx.listener(move |friends, _, _, cx| {
                        friends.store.read(cx).backend.drop_invite(&no);
                    }),
                ),
            )
            .child(
                quiet(format!("to {yes}").into(), t("Join"), tint, window, cx)
                    .on_click(cx.listener(move |friends, _, _, cx| friends.join(&yes, cx))),
            )
    }

    /// Who is there, and how somebody else can be.
    fn circle(&mut self, circle: &Circle, window: &mut Window, cx: &mut Context<Self>) -> Div {
        self.make_more(circle, window, cx);
        let own_party = self.own_party.as_deref();
        let is_ready = self.work.is_none() && !self.code.read(cx).text().trim().is_empty();
        if self.add_enabled != is_ready {
            self.add_enabled = is_ready;
            self.add.update(cx, |add, cx| add.set_enabled(is_ready, cx));
        }
        let mut rows: Vec<_> = circle
            .invites
            .iter()
            .map(|invite| {
                (
                    SharedString::from(format!("into {}", invite.party)),
                    self.invited(invite, window, cx).into_any_element(),
                )
            })
            .collect();
        rows.extend(
            circle
                .friends
                .iter()
                .map(|friend| (SharedString::from(friend.id.clone()), self.row(friend, own_party, window, cx))),
        );
        let nobody = rows.is_empty().then(|| {
            let words = t("Give somebody your code, or type theirs above.");
            (
                SharedString::from("nobody"),
                div()
                    .w_full()
                    .pt(px(72.0))
                    .child(Empty::new(&empty::FRIENDS, t("No friends yet")).line(words).view(window, cx))
                    .into_any_element(),
            )
        });
        let told = self.told.clone().or_else(|| circle.problem.clone().map(Into::into));
        let own = div()
            .flex()
            .items_center()
            .gap(px(12.0))
            .child(
                div().child(small(t("Your code"), window, cx)).child(
                    div()
                        .text_size(px(20.0))
                        .line_height(px(26.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(morph("code", circle.code.clone())),
                ),
            )
            .child(div().flex_1())
            .child(reach(&self.copy, window, cx))
            .child(reach(&self.options, window, cx));
        div()
            .size_full()
            .p(px(24.0))
            .flex()
            .flex_col()
            .gap(px(14.0))
            .child(heading(t("Friends"), TITLE, DynamicColor::LABEL, window))
            .child(
                div()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(reach(&self.code, window, cx).flex_1())
                            .child(glass(&self.add, window, cx)),
                    )
                    .child(telling("told", told, 12.0, window, cx)),
            )
            .child(
                div()
                    .id("friends")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.list)
                    .child(flow("rows").w_full().items(nobody).items(rows)),
            )
            .child(own)
    }

    /// What it is, before somebody wants it.
    fn door(&mut self, is_known: bool, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let is_free = self.work.is_none() && is_known;
        let is_asked = !is_known && self.told.is_none() || self.by.is_some();
        let enabled_changed = self.turn_on_enabled != is_free;
        if enabled_changed {
            self.turn_on_enabled = is_free;
        }
        self.turn_on.update(cx, |turn_on, cx| {
            if enabled_changed {
                turn_on.set_enabled(is_free, cx);
            }
            turn_on.set_busy(is_asked, cx);
        });
        let problem = self.circle.as_ref().and_then(|circle| circle.problem.clone());
        let about = t(
            "See who is there and ask each other into a watch party. Friends see when you are here. What you watch they only see if you want that.",
        );
        let about = self.told.clone().or(problem.map(Into::into)).unwrap_or_else(|| about.into());
        let buttons = [
            ("close", reach(&self.close, window, cx).into_any_element()),
            ("turn on", glass(&self.turn_on, window, cx).into_any_element()),
        ];
        div()
            .size_full()
            .p(px(24.0))
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(heading(t("Friends"), TITLE, DynamicColor::LABEL, window))
            .child(telling("about", Some(about), 0.0, window, cx))
            .child(div().flex_1())
            .child(answers(buttons))
    }
}

impl Render for Friends {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let circle = self.circle.clone();
        let content = match circle.as_deref().filter(|_| self.is_on) {
            Some(circle) => self.circle(circle, window, cx),
            None => self.door(circle.is_some_and(|circle| circle.is_on.is_some()), window, cx),
        };
        div().size_full().track_focus(&self.focus).on_key_down(walk(&self.focus, Some(&self.list))).child(content)
    }
}

/// In the menu of who watches.
pub fn item(askers: usize) -> MenuItem {
    let item = MenuItem::new("friends", t("Friends…")).symbol(symbols::FRIEND);
    if askers > 0 { item.subtitle(many!(askers; "1 request", "{} requests")) } else { item }
}
