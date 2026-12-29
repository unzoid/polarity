//! Controllers. Their buttons do what keys do, so everything the keys can get to can be got to with them.

use crate::keys::Act;
use crate::shell::Shell;
use crate::{steer, tv};
use futures::StreamExt as _;
use futures::channel::mpsc::{UnboundedSender, unbounded};
use gilrs::{Axis, EventType, GilrsBuilder};
use gpui::{
    AnyWindowHandle, App, Global, InputEvent as _, KeyDownEvent, KeyUpEvent, Keystroke, MouseButton, MouseDownEvent,
    MouseUpEvent, WeakEntity, Window,
};
use polarity_backend::words::t;
use std::collections::BTreeMap;
use std::time::{Duration, Instant};
use uiui::TextField;

/// How far a stick has to go to count, and how far back it has to come to stop.
const FAR: f32 = 0.55;
const NEAR: f32 = 0.35;
/// How long a direction is held until it goes on by itself, and how long each step takes then.
const FIRST: Duration = Duration::from_millis(380);
const STEP: Duration = Duration::from_millis(130);
const QUICK: Duration = Duration::from_millis(70);
const QUICK_AFTER: Duration = Duration::from_millis(1200);

/// Who made the controller that was used last, which decides what its buttons are called.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Make {
    #[default]
    Xbox,
    PlayStation,
    Nintendo,
}

impl Global for Make {}

impl Make {
    /// From the number the maker has for USB.
    fn of(vendor: Option<u16>) -> Self {
        match vendor {
            Some(0x054c) => Self::PlayStation,
            Some(0x057e) => Self::Nintendo,
            _ => Self::Xbox,
        }
    }

    pub fn last(cx: &App) -> Self {
        cx.try_global().copied().unwrap_or_default()
    }
}

/// Named by what an Xbox controller has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    A,
    B,
    X,
    Y,
    Left,
    Right,
    Up,
    Down,
    Lb,
    Rb,
    View,
    Menu,
}

impl Button {
    fn of(button: gilrs::Button, make: Make) -> Option<Self> {
        use gilrs::Button::*;
        // Nintendo has the same letters in other places, and people press the letter.
        let is_mirrored = make == Make::Nintendo;
        Some(match button {
            South => {
                if is_mirrored {
                    Self::B
                } else {
                    Self::A
                }
            }
            East => {
                if is_mirrored {
                    Self::A
                } else {
                    Self::B
                }
            }
            West => {
                if is_mirrored {
                    Self::Y
                } else {
                    Self::X
                }
            }
            North => {
                if is_mirrored {
                    Self::X
                } else {
                    Self::Y
                }
            }
            DPadLeft => Self::Left,
            DPadRight => Self::Right,
            DPadUp => Self::Up,
            DPadDown => Self::Down,
            LeftTrigger => Self::Lb,
            RightTrigger => Self::Rb,
            Select => Self::View,
            Start => Self::Menu,
            _ => return None,
        })
    }

    /// What is written on it.
    pub fn name(self, make: Make) -> &'static str {
        let [xbox, play_station, nintendo] = match self {
            Self::A => ["A", t("Cross"), "A"],
            Self::B => ["B", t("Circle"), "B"],
            Self::X => ["X", t("Square"), "X"],
            Self::Y => ["Y", t("Triangle"), "Y"],
            Self::Lb => ["LB", "L1", "L"],
            Self::Rb => ["RB", "R1", "R"],
            Self::View => ["View", "Create", "−"],
            Self::Menu => ["Menu", "Options", "+"],
            Self::Left => [t("Left"); 3],
            Self::Right => [t("Right"); 3],
            Self::Up => [t("Up"); 3],
            Self::Down => [t("Down"); 3],
        };
        match make {
            Make::Xbox => xbox,
            Make::PlayStation => play_station,
            Make::Nintendo => nintendo,
        }
    }

    /// What it is called where it only has a sign that few know.
    pub fn word(self, make: Make) -> Option<&'static str> {
        (matches!(self, Self::View | Self::Menu) && make != Make::Nintendo).then(|| self.name(make))
    }

    /// The variant name used in persisted button remaps and UI option IDs.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::A => "A",
            Self::B => "B",
            Self::X => "X",
            Self::Y => "Y",
            Self::Left => "Left",
            Self::Right => "Right",
            Self::Up => "Up",
            Self::Down => "Down",
            Self::Lb => "Lb",
            Self::Rb => "Rb",
            Self::View => "View",
            Self::Menu => "Menu",
        }
    }

    fn slot_key(self, in_film: bool) -> &'static str {
        match (in_film, self) {
            (false, Self::A) => "page A",
            (false, Self::B) => "page B",
            (false, Self::X) => "page X",
            (false, Self::Y) => "page Y",
            (false, Self::Left) => "page Left",
            (false, Self::Right) => "page Right",
            (false, Self::Up) => "page Up",
            (false, Self::Down) => "page Down",
            (false, Self::Lb) => "page Lb",
            (false, Self::Rb) => "page Rb",
            (false, Self::View) => "page View",
            (false, Self::Menu) => "page Menu",
            (true, Self::A) => "film A",
            (true, Self::B) => "film B",
            (true, Self::X) => "film X",
            (true, Self::Y) => "film Y",
            (true, Self::Left) => "film Left",
            (true, Self::Right) => "film Right",
            (true, Self::Up) => "film Up",
            (true, Self::Down) => "film Down",
            (true, Self::Lb) => "film Lb",
            (true, Self::Rb) => "film Rb",
            (true, Self::View) => "film View",
            (true, Self::Menu) => "film Menu",
        }
    }

    /// The arrow key it is like.
    fn way(self) -> Option<&'static str> {
        match self {
            Self::Left => Some("left"),
            Self::Right => Some("right"),
            Self::Up => Some("up"),
            Self::Down => Some("down"),
            _ => None,
        }
    }
}

/// What a button does.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Does {
    Key(&'static str),
    Act(Act),
    /// Shows what else can be done with the card that has the focus.
    More,
    Tab {
        is_next: bool,
    },
    Search,
    /// Takes away the last letter, on a keyboard on the screen.
    Erase,
    Space,
    /// Ends the writing.
    Done,
    /// Skips what can be skipped, and goes to the next episode otherwise.
    SkipOrNext,
    /// Goes to what steers the film, and leaves it again.
    Controls {
        on: bool,
    },
    /// Ends the film.
    Leave,
    Tv,
    Profile,
}

/// The buttons whose work can be given to others, each with what it does on a page and in a film.
// In every language.
pub const WORK: [(Button, [&str; 2]); 8] = [
    (Button::A, ["Select", "Play or Pause"]),
    (Button::B, ["Back", "End the Film"]),
    (Button::X, ["More Options", "Subtitles"]),
    (Button::Y, ["Search", "Episodes"]),
    (Button::Lb, ["Previous Page", "Say Again"]),
    (Button::Rb, ["Next Page", "Skip or Next Episode"]),
    (Button::View, ["Settings", "Change Source"]),
    (Button::Menu, ["TV Mode or Profile", "TV Mode"]),
];

/// The buttons that do the work of other ones, by the name of [`slot`].
pub type Changed = BTreeMap<String, String>;

/// The button whose work this one does. All work is done by some button, always.
pub fn meant(button: Button, in_film: bool, changed: &Changed) -> Button {
    let Some(name) = changed.get(button.slot_key(in_film)) else { return button };
    WORK.iter().map(|(other, _)| *other).find(|other| other.as_str() == name.as_str()).unwrap_or(button)
}

/// Gives a button the work of another one. Whichever had it does what this one did.
pub fn give(button: Button, work: Button, in_film: bool, changed: &mut Changed) {
    let before = meant(button, in_film, changed);
    let had = WORK.iter().map(|(other, _)| *other).find(|other| meant(*other, in_film, changed) == work);
    for (button, work) in had.map(|had| (had, before)).into_iter().chain([(button, work)]) {
        let slot = button.slot_key(in_film);
        if button == work {
            changed.remove(slot);
        } else {
            changed.insert(slot.to_owned(), work.as_str().to_owned());
        }
    }
}

/// What the buttons are pressed in.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Place {
    Page {
        is_tv: bool,
    },
    /// The keyboard of the search.
    Board {
        is_tv: bool,
    },
    /// The keyboard for any other field.
    Pen,
    /// Something that lies over the page or the film.
    Over,
    Film {
        is_tv: bool,
    },
    /// What steers the film.
    Controls,
    /// A film that doesn't play, or not yet.
    Stopped,
}

impl Place {
    fn in_film(self) -> bool {
        matches!(self, Self::Film { .. } | Self::Controls | Self::Stopped)
    }
}

pub fn does(button: Button, place: Place) -> Option<Does> {
    use Button::*;
    let shown = |is_tv| if is_tv { Does::Profile } else { Does::Tv };
    Some(match (place, button) {
        (Place::Film { .. } | Place::Stopped, B) => Does::Leave,
        (Place::Stopped, A) => Does::Key("enter"),
        (Place::Stopped, Left | Up) => Does::Key("shift-tab"),
        (Place::Stopped, Right | Down) => Does::Key("tab"),
        (Place::Stopped, _) => return None,
        (Place::Film { .. }, A) => Does::Act(Act::Play),
        (Place::Film { .. }, Left) => Does::Act(Act::Back),
        (Place::Film { .. }, Right) => Does::Act(Act::Forward),
        (Place::Film { .. }, Up | Down) => Does::Controls { on: true },
        (Place::Film { is_tv: false }, Menu) => Does::Tv,
        (Place::Controls, Left) => Does::Key("shift-tab"),
        (Place::Controls, Right) => Does::Key("tab"),
        (Place::Controls, Up | Down | B) => Does::Controls { on: false },
        (Place::Film { .. } | Place::Controls, X) => Does::Act(Act::Subtitles),
        (Place::Film { .. } | Place::Controls, Y) => Does::Act(Act::Episodes),
        (Place::Film { .. } | Place::Controls, Lb) => Does::Act(Act::Again),
        (Place::Film { .. } | Place::Controls, Rb) => Does::SkipOrNext,
        (Place::Film { .. } | Place::Controls, View) => Does::Act(Act::Sources),
        (Place::Film { .. } | Place::Controls | Place::Over, Menu) => return None,
        (_, A) => Does::Key("enter"),
        (_, B) => Does::Key("escape"),
        (_, Left | Right | Up | Down) => Does::Key(button.way()?),
        (Place::Board { .. } | Place::Pen, X) => Does::Erase,
        (Place::Pen, Y) => Does::Space,
        (Place::Pen, Menu) => Does::Done,
        (Place::Pen, _) => return None,
        (_, X) => Does::More,
        (Place::Over, _) => return None,
        (_, Y) => Does::Search,
        (_, Lb) => Does::Tab { is_next: false },
        (_, Rb) => Does::Tab { is_next: true },
        (_, View) => Does::Act(Act::Settings),
        (Place::Page { is_tv } | Place::Board { is_tv }, Menu) => shown(is_tv),
    })
}

/// A direction that is held.
struct Held {
    way: Button,
    since: Instant,
    next: Instant,
}

/// What the hands do, from what the controllers say.
#[derive(Default)]
struct Hands {
    stick: [f32; 2],
    /// Where the stick is held.
    leans: Option<Button>,
    held: Option<Held>,
}

impl Hands {
    fn press(&mut self, button: Button, now: Instant) -> Button {
        if button.way().is_some() {
            self.held = Some(Held { way: button, since: now, next: now + FIRST });
        }
        button
    }

    fn release(&mut self, button: Button) {
        self.held.take_if(|held| held.way == button);
    }

    /// The stick has gone somewhere. Up is more than 0.
    fn lean(&mut self, axis: usize, to: f32, now: Instant) -> Option<Button> {
        self.stick[axis] = to;
        let [x, y] = self.stick;
        let (way, far) = match x.abs() > y.abs() {
            true => (if x < 0.0 { Button::Left } else { Button::Right }, x.abs()),
            false => (if y < 0.0 { Button::Down } else { Button::Up }, y.abs()),
        };
        // It stays where it is held until it comes back, or goes far another way.
        let leans = if far >= FAR || far > NEAR && self.leans == Some(way) { Some(way) } else { None };
        if leans == self.leans {
            return None;
        }
        if let Some(before) = std::mem::replace(&mut self.leans, leans) {
            self.release(before);
        }
        leans.map(|way| self.press(way, now))
    }

    /// The direction that is held goes on.
    fn go_on(&mut self, now: Instant) -> Option<Button> {
        let held = self.held.as_mut().filter(|held| now >= held.next)?;
        let step = if now - held.since >= QUICK_AFTER { QUICK } else { STEP };
        held.next = now + step;
        Some(held.way)
    }

    fn wait(&self, now: Instant) -> Option<Duration> {
        self.held.as_ref().map(|held| held.next.saturating_duration_since(now))
    }
}

/// A button that goes down, or A that comes up again.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Press {
    Down(Button),
    Up(Button),
}

#[cfg(windows)]
fn controller_count() -> windows::core::Result<u32> {
    windows::Gaming::Input::RawGameController::RawGameControllers()?.Size()
}

#[cfg(windows)]
struct PadWatch {
    added: i64,
    wake: std::sync::Arc<(std::sync::Mutex<bool>, std::sync::Condvar)>,
}

#[cfg(windows)]
impl PadWatch {
    fn open() -> windows::core::Result<Self> {
        use windows::Foundation::EventHandler;
        use windows::Gaming::Input::RawGameController;
        let wake = std::sync::Arc::new((std::sync::Mutex::new(false), std::sync::Condvar::new()));
        let on_add = {
            let wake = wake.clone();
            EventHandler::<RawGameController>::new(move |_, _| {
                if let Ok(mut pending) = wake.0.lock() {
                    *pending = true;
                    wake.1.notify_one();
                }
                Ok(())
            })
        };
        let added = RawGameController::RawGameControllerAdded(&on_add)?;
        Ok(Self { added, wake })
    }

    fn clear_pending(&self) {
        let mut pending = match self.wake.0.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        *pending = false;
    }

    fn wait_for_controller(&self, told: &UnboundedSender<(Press, Make)>) -> bool {
        let mut pending = match self.wake.0.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        loop {
            if told.is_closed() {
                return false;
            }
            if std::mem::take(&mut *pending) {
                return true;
            }
            drop(pending);
            if controller_count().map(|count| count > 0).unwrap_or(false) {
                return true;
            }
            pending = match self.wake.0.lock() {
                Ok(guard) => guard,
                Err(poisoned) => poisoned.into_inner(),
            };
            if *pending || told.is_closed() {
                continue;
            }
            // Blocks with zero periodic wakeups until WinRT signals RawGameControllerAdded.
            pending = match self.wake.1.wait(pending) {
                Ok(guard) => guard,
                Err(poisoned) => poisoned.into_inner(),
            };
        }
    }
}

#[cfg(windows)]
impl Drop for PadWatch {
    fn drop(&mut self) {
        let _ = windows::Gaming::Input::RawGameController::RemoveRawGameControllerAdded(self.added);
    }
}

/// Runs gilrs while controllers are connected. Returns `true` if it exited because none remain.
fn run_gilrs(told: &UnboundedSender<(Press, Make)>, stop_when_empty: bool) -> bool {
    let mut pads = match GilrsBuilder::new().with_force_feedback(false).build() {
        Ok(pads) => pads,
        Err(error) => {
            tracing::warn!("controllers do nothing: {error}");
            return false;
        }
    };
    let (mut hands, mut last) = (Hands::default(), Make::default());
    while !told.is_closed() {
        let event = pads.next_event_blocking(hands.wait(Instant::now()));
        let now = Instant::now();
        let make = event.as_ref().map(|event| Make::of(pads.gamepad(event.id).vendor_id()));
        last = make.unwrap_or(last);
        #[cfg(windows)]
        let mut disconnected = false;
        let press = match event.map(|event| event.event) {
            Some(EventType::ButtonPressed(button, _)) => {
                Button::of(button, last).map(|button| Press::Down(hands.press(button, now)))
            }
            Some(EventType::ButtonReleased(button, _)) => Button::of(button, last).map(|button| {
                hands.release(button);
                Press::Up(button)
            }),
            Some(EventType::AxisChanged(Axis::LeftStickX, to, _)) => hands.lean(0, to, now).map(Press::Down),
            Some(EventType::AxisChanged(Axis::LeftStickY, to, _)) => hands.lean(1, to, now).map(Press::Down),
            Some(EventType::Connected) => {
                tracing::info!("a controller is there");
                None
            }
            Some(EventType::Disconnected) => {
                hands = Hands::default();
                #[cfg(windows)]
                {
                    disconnected = true;
                }
                None
            }
            _ => None,
        };
        let again = hands.go_on(now).map(Press::Down);
        for press in press.into_iter().chain(again) {
            if told.unbounded_send((press, last)).is_err() {
                return false;
            }
        }
        #[cfg(windows)]
        if stop_when_empty && disconnected {
            let none_left = !pads.gamepads().any(|(_, pad)| pad.is_connected())
                && controller_count().map(|count| count == 0).unwrap_or(false);
            if none_left {
                return true;
            }
        }
    }
    let _ = stop_when_empty;
    false
}

/// Hears of all controllers, on a thread of its own until the app ends.
fn hear(told: &UnboundedSender<(Press, Make)>) {
    #[cfg(windows)]
    match PadWatch::open() {
        Ok(watch) => {
            while watch.wait_for_controller(told) {
                watch.clear_pending();
                if !run_gilrs(told, true) {
                    return;
                }
            }
            return;
        }
        Err(error) => tracing::warn!("controllers cannot wait for hot-plug: {error}"),
    }
    run_gilrs(told, false);
}

/// Lets controllers steer a window for as long as it is in front.
pub fn listen(shell: WeakEntity<Shell>, window: AnyWindowHandle, cx: &App) {
    let (told, mut presses) = unbounded();
    if let Err(error) = std::thread::Builder::new().name("controllers".into()).spawn(move || hear(&told)) {
        return tracing::warn!("controllers do nothing: {error}");
    }
    cx.spawn(async move |cx| {
        while let Some((press, make)) = presses.next().await {
            let pressed = window.update(cx, |_, window, cx| {
                if window.is_window_active() {
                    if Make::last(cx) != make {
                        cx.set_global(make);
                        window.refresh();
                    }
                    self::press(press, &shell, window, cx);
                }
            });
            if pressed.is_err() {
                return;
            }
        }
    })
    .detach();
}

/// Presses a button. Nothing may be drawn or changed at that moment, since it becomes what a keyboard says.
pub fn press(press: Press, shell: &WeakEntity<Shell>, window: &mut Window, cx: &mut App) {
    let Some(shell) = shell.upgrade() else { return };
    let place = shell.update(cx, |shell, cx| shell.pad_place(window, cx));
    let changed = shell.read(cx).buttons(cx);
    let button = match press {
        Press::Down(button) => meant(button, place.in_film(), &changed),
        // Buttons are pressed when Enter comes up.
        Press::Up(button) if meant(button, place.in_film(), &changed) == Button::A => {
            let keystroke = Keystroke { key: "enter".into(), ..Default::default() };
            window.dispatch_event(KeyUpEvent { keystroke }.to_platform_input(), cx);
            return;
        }
        Press::Up(_) => return,
    };
    cx.hide_cursor_until_mouse_moves();
    if button == Button::A
        && matches!(place, Place::Page { .. } | Place::Over)
        && let Some(field) = TextField::focused(window, cx)
    {
        shell.update(cx, |shell, cx| shell.write_in(field, window, cx));
        return;
    }
    let Some(does) = does(button, place) else { return };
    match does {
        Does::Key(name) => {
            let Ok(keystroke) = Keystroke::parse_with_os(name, cx.platform_info().os) else { return };
            window.dispatch_event(
                KeyDownEvent { keystroke, is_held: false, prefer_character_input: false }.to_platform_input(),
                cx,
            );
        }
        Does::More => {
            let Some(card) = steer::focused(window, cx) else { return };
            // The window takes places as the screen has them.
            let zoom = window.zoom();
            let (button, position) = (MouseButton::Right, card.center().map(|way| way * zoom));
            let down = MouseDownEvent { button, position, click_count: 1, ..Default::default() };
            window.dispatch_event(down.to_platform_input(), cx);
            window.dispatch_event(
                MouseUpEvent { button, position, click_count: 1, ..Default::default() }.to_platform_input(),
                cx,
            );
        }
        Does::Tv => tv::set(true, window, cx),
        does => shell.update(cx, |shell, cx| shell.pad(does, window, cx)),
    }
    // Also a click that opened a menu came from here.
    window.show_focus();
}

#[cfg(feature = "picture")]
impl std::str::FromStr for Button {
    type Err = anyhow::Error;

    fn from_str(name: &str) -> anyhow::Result<Self> {
        const ALL: [Button; 12] = {
            use Button::*;
            [A, B, X, Y, Left, Right, Up, Down, Lb, Rb, View, Menu]
        };
        let named = ALL.into_iter().find(|button| button.as_str().eq_ignore_ascii_case(name));
        named.ok_or_else(|| anyhow::anyhow!("no controller has {name}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "asks Windows for real controllers"]
    fn controllers_can_be_heard() {
        let (told, presses) = unbounded();
        let hearing = std::thread::spawn(move || hear(&told));
        std::thread::sleep(Duration::from_secs(4));
        assert!(!hearing.is_finished(), "Windows has no controllers for us");
        drop(presses);
    }

    #[test]
    fn a_held_direction_goes_on_and_gets_quicker() {
        let start = Instant::now();
        let at = |time| start + Duration::from_millis(time);
        let mut hands = Hands::default();
        assert_eq!(hands.wait(start), None, "nothing to wait for");
        assert_eq!(hands.press(Button::Right, start), Button::Right);
        assert_eq!((hands.wait(start), hands.go_on(at(379))), (Some(FIRST), None));
        assert_eq!(
            (hands.go_on(at(380)), hands.go_on(at(400)), hands.go_on(at(510))),
            (Some(Button::Right), None, Some(Button::Right))
        );
        assert_eq!((hands.go_on(at(1300)), hands.wait(at(1300))), (Some(Button::Right), Some(QUICK)));
        hands.release(Button::Left);
        assert!(hands.held.is_some(), "another one came up");
        hands.release(Button::Right);
        assert_eq!(hands.go_on(at(2000)), None);
        hands.press(Button::A, start);
        assert_eq!(hands.wait(start), None, "only directions go on");
    }

    #[test]
    fn a_stick_is_like_the_arrows() {
        let now = Instant::now();
        let mut hands = Hands::default();
        assert_eq!(hands.lean(0, 0.5, now), None, "not far enough");
        assert_eq!(hands.lean(0, 0.6, now), Some(Button::Right));
        assert_eq!((hands.lean(0, 0.9, now), hands.lean(0, 0.4, now)), (None, None), "it is still held");
        assert!(hands.held.is_some());
        assert_eq!(hands.lean(0, 0.3, now), None);
        assert!(hands.held.is_none());
        assert_eq!(hands.lean(1, 0.8, now), Some(Button::Up));
        assert_eq!(hands.lean(0, -1.0, now), Some(Button::Left), "from one way to another");
        assert_eq!(hands.held.as_ref().map(|held| held.way), Some(Button::Left));
    }

    #[test]
    fn work_changes_hands_and_none_is_lost() {
        let mut changed = Changed::new();
        give(Button::B, Button::A, false, &mut changed);
        assert_eq!([Button::A, Button::B].map(|button| meant(button, false, &changed)), [Button::B, Button::A]);
        assert_eq!(meant(Button::A, true, &changed), Button::A, "a film has buttons of its own");
        give(Button::Lb, Button::A, false, &mut changed);
        for (work, _) in WORK {
            assert_eq!(
                WORK.iter().filter(|(button, _)| meant(*button, false, &changed) == work).count(),
                1,
                "{work:?}"
            );
        }
        give(Button::Lb, Button::Lb, false, &mut changed);
        give(Button::A, Button::A, false, &mut changed);
        assert!(changed.is_empty(), "all is as it was: {changed:?}");
        changed.insert("page A".into(), "Turbo".into());
        assert_eq!(meant(Button::A, false, &changed), Button::A, "from a later version");
    }

    #[test]
    fn buttons_have_the_names_that_are_on_them() {
        let makes = [None, Some(0x054c), Some(0x057e)].map(Make::of);
        // The lowest one of the four.
        let lowest = makes.map(|make| Button::of(gilrs::Button::South, make).unwrap().name(make));
        assert_eq!(lowest, ["A", "Cross", "B"]);
        assert_eq!(makes.map(|make| Button::Lb.name(make)), ["LB", "L1", "L"]);
    }

    #[test]
    fn buttons_do_what_fits_the_place() {
        let film = Place::Film { is_tv: true };
        assert_eq!(does(Button::A, film), Some(Does::Act(Act::Play)));
        assert_eq!(does(Button::A, Place::Controls), Some(Does::Key("enter")));
        assert_eq!(
            (does(Button::Lb, film), does(Button::Lb, Place::Controls)),
            (Some(Does::Act(Act::Again)), Some(Does::Act(Act::Again)))
        );
        assert_eq!(
            (does(Button::B, film), does(Button::B, Place::Controls)),
            (Some(Does::Leave), Some(Does::Controls { on: false }))
        );
        assert_eq!(
            (does(Button::Lb, Place::Over), does(Button::Y, Place::Over)),
            (None, None),
            "the page below is covered"
        );
        assert_eq!(does(Button::X, Place::Board { is_tv: true }), Some(Does::Erase));
        assert_eq!(
            [Button::X, Button::Y, Button::Menu, Button::Rb].map(|button| does(button, Place::Pen)),
            [Some(Does::Erase), Some(Does::Space), Some(Does::Done), None]
        );
        assert_eq!(
            [false, true].map(|is_tv| does(Button::Menu, Place::Page { is_tv })),
            [Some(Does::Tv), Some(Does::Profile)]
        );
    }
}
