//! The film on a TV. The one here stands still meanwhile, and the buttons steer the TV.

use super::*;
use crate::code::{Code, Typed};
use polarity_backend::cast::{Card, Casting, Command, Device, Event, PlayState, Sound, Status, Trouble};
use uiui::{Dialog, DialogAction, DialogContent, Menu, MenuItem};

/// What says that nobody wants to type the code of a TV.
pub(super) const NO_CODE: &str = "no code";
/// What to do with a film whose sound the TV may not know.
pub(super) const ANYWAY: &str = "cast anyway";
pub(super) const ELSE: &str = "cast another source";

/// A TV that is on has answered by then.
const LONG: Duration = Duration::from_secs(8);
/// How often the time goes on. The TV itself tells it far less often.
const TICK: Duration = Duration::from_millis(250);
/// How long bad news stays.
const NEWS: Duration = Duration::from_secs(4);
/// Until a jump is done, the TV may still tell where the film was, this many seconds away from there.
const ELSEWHERE: f64 = 5.0;
const JUMPS: Duration = Duration::from_secs(4);

/// The TVs there are, for as long as somebody chooses one.
pub(super) struct Televisions {
    found: Vec<Device>,
    /// It took so long that there may be none.
    is_long: bool,
    _looking: [Task<()>; 2],
}

/// The TV the film is on.
pub(super) struct Cast {
    device: Device,
    casting: Casting,
    /// It wants to know the code it shows.
    code: Option<Entity<Code>>,
    /// The film is seen there.
    is_on: bool,
    /// Where the film was there while it goes on, and when.
    at: Option<(f64, Instant)>,
    /// How loud it was here, and whether it was not to be heard.
    pub(super) sound: (f64, bool),
    /// The film went on here before.
    went_on: bool,
    /// The one here broke off meanwhile, as links do after a time.
    is_lost: bool,
    _hearing: [Task<()>; 2],
}

impl Cast {
    pub(super) fn tell(&self, command: Command) {
        self.casting.tell(command);
    }

    pub(super) fn seek(&mut self, to: f64) {
        self.at = None;
        self.tell(Command::Seek(to));
    }

    pub(super) fn has_volume(&self) -> bool {
        self.device.has_volume()
    }

    pub(super) fn words(&self) -> SharedString {
        let name = &self.device.name;
        if self.is_on { say!("Playing on {}", name) } else { say!("Connecting to {}…", name) }.into()
    }
}

impl Player {
    pub(super) fn cast_item(&self) -> MenuItem {
        let item = MenuItem::new("cast", t("Cast…")).symbol(symbols::CAST);
        match &self.cast {
            Some(cast) => item.subtitle(cast.device.name.clone()),
            // In a party everybody sees it where they are.
            None if self.stage != Stage::Playing || self.seat.is_some() => item.disabled(),
            None if !self.ready.as_ref().is_some_and(Ready::can_be_cast) => item.disabled(),
            None => item,
        }
    }

    /// Looks for TVs in place of the menu that was open.
    pub(super) fn show_televisions(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut found = self.store.read(cx).backend.televisions();
        let looking = cx.spawn(async move |player, cx| {
            while let Some(mut found) = found.next().await {
                // A Mac takes films as well, but not its own. Whoever takes pictures of the app only wants the
                // stand-ins there, and not to wake the TV in the living room.
                found.retain(|device| device.is_here() == cfg!(feature = "picture"));
                let taken = player.update(cx, |player, cx| {
                    if let Some(televisions) = &mut player.televisions {
                        televisions.found = found;
                    }
                    player.refresh_televisions(cx);
                });
                if taken.is_err() {
                    return;
                }
            }
        });
        let waiting = cx.spawn(async move |player, cx| {
            cx.background_executor().timer(LONG).await;
            player
                .update(cx, |player, cx| {
                    if let Some(televisions) = &mut player.televisions {
                        televisions.is_long = true;
                    }
                    player.refresh_televisions(cx);
                })
                .ok();
        });
        self.televisions = Some(Televisions { found: Vec::new(), is_long: false, _looking: [looking, waiting] });
        let (menu, more) = (self.televisions_menu(), self.more.clone());
        self.host.update(cx, |host, cx| host.present_menu(menu, more, window, cx));
    }

    fn refresh_televisions(&self, cx: &mut Context<Self>) {
        let menu = self.televisions_menu();
        self.host.update(cx, |host, cx| host.update_menu(menu, cx));
    }

    fn televisions_menu(&self) -> Menu {
        let on = self.cast.as_ref().map(|cast| &cast.device);
        let found = self.televisions.as_ref().map_or(&[][..], |televisions| &televisions.found);
        // The one it is on is there before it answers.
        let known = on.filter(|on| found.iter().all(|device| device.id != on.id));
        let mut rows: Vec<_> = known
            .into_iter()
            .chain(found)
            .map(|device| {
                let row = MenuItem::new(format!("tv {}", device.id), device.name.clone()).symbol(symbols::TV);
                let row = row.subtitle(device.way());
                row.checked(on.is_some_and(|on| on.id == device.id))
            })
            .collect();
        if rows.is_empty() {
            let is_long = self.televisions.as_ref().is_some_and(|televisions| televisions.is_long);
            rows.push(if is_long {
                MenuItem::new("none", t("No devices found")).subtitle(t("Are they on the same network?")).note()
            } else {
                MenuItem::new("looking", t("Looking for devices…")).note()
            });
        }
        let stop = on.map(|_| MenuItem::new("stop casting", t("Stop Casting")).symbol(Symbol::XMARK));
        Menu::new().title(t("Cast To")).section(rows).section(stop)
    }

    /// Whoever chose, or did not, needs no more of them.
    pub(super) fn forget_televisions(&mut self, cx: &App) {
        if self.televisions.is_some() && self.host.read(cx).current().is_none() {
            self.televisions = None;
        }
    }

    pub(super) fn choose_television(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let mut found = self.televisions.iter().flat_map(|televisions| &televisions.found);
        let device = found.find(|device| device.id == id).cloned();
        if let Some(device) = device
            && self.cast.as_ref().is_none_or(|cast| cast.device.id != id)
        {
            // The keys steer the TV now, and not the button the menu came from.
            window.focus(&self.focus, cx);
            self.cast_to(device, window, cx);
        }
    }

    pub(super) fn cast_to(&mut self, device: Device, window: &mut Window, cx: &mut Context<Self>) {
        match Sound::of(&self.tracks) {
            Ok(sound) => self.begin_casting(device, sound, window, cx),
            Err(kind) => self.ask_about_silence(device, &kind, window, cx),
        }
    }

    /// Nothing in the film has a sound the TV is sure to know.
    fn ask_about_silence(&mut self, device: Device, kind: &str, window: &mut Window, cx: &mut Context<Self>) {
        let anyway = DialogAction::new(ANYWAY, t("Cast Anyway"));
        let mut actions = vec![DialogAction::new("cancel", t("Cancel")).cancels()];
        if self.watch.has_sources() {
            actions.extend([anyway, DialogAction::new(ELSE, t("Other Sources")).preferred()]);
        } else {
            actions.push(anyway.preferred());
        }
        let dialog = Dialog {
            title: t("There may be no sound").into(),
            message: say!("This source has {kind} sound, which {name} may not play."; kind = kind, name = &device.name)
                .into(),
            actions,
            ..Dialog::default()
        };
        self.silent = Some(device);
        self.host.update(cx, |host, cx| host.present_dialog(dialog, window, cx));
    }

    pub(super) fn cast_anyway(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(device) = self.silent.take() {
            window.focus(&self.focus, cx);
            self.begin_casting(device, Sound::Any, window, cx);
        }
    }

    fn begin_casting(&mut self, device: Device, sound: Sound, window: &mut Window, cx: &mut Context<Self>) {
        if self.stage != Stage::Playing || self.seat.is_some() || self.ready.is_none() {
            return;
        }
        self.end_again(cx);
        let Some(ready) = &self.ready else { return };
        let (title, line) = self.names();
        let picture = self.watch.title.wide.iter().find(|url| url.starts_with("https://")).cloned();
        let card = Card { title: title.into(), line: line.unwrap_or_default().into(), picture };
        let at = self.going.unwrap_or(self.position);
        let backend = &self.store.read(cx).backend;
        let (casting, mut told) = backend.cast(device.clone(), ready, &self.watch.source.stream, card, sound, at);
        if let Some(mpv) = &self.mpv {
            mpv.set("pause", true);
        }
        let hearing = cx.spawn_in(window, async move |player, cx| {
            while let Some(event) = told.next().await {
                if player.update_in(cx, |player, window, cx| player.hear_television(event, window, cx)).is_err() {
                    return;
                }
            }
        });
        let ticking = cx.spawn_in(window, async move |player, cx| {
            loop {
                cx.background_executor().timer(TICK).await;
                let told = player.update_in(cx, |player, window, cx| {
                    let now = cx.background_executor().now();
                    if let Some((at, since)) = player.cast.as_ref().and_then(|cast| cast.at) {
                        let at = at + now.saturating_duration_since(since).as_secs_f64();
                        player.hear(News::Position(at.min(player.length)), window, cx);
                    }
                });
                if told.is_err() {
                    return;
                }
            }
        });
        let before = self.cast.take();
        let (sound, went_on, is_lost) = before.map_or(((self.volume, self.is_muted), !self.paused, false), |cast| {
            (cast.sound, cast.went_on, cast.is_lost)
        });
        let _hearing = [hearing, ticking];
        self.cast =
            Some(Cast { device, casting, code: None, is_on: false, at: None, sound, went_on, is_lost, _hearing });
        (self.position, self.going, self.stalling, self.waiting) = (at, None, None, true);
        self.turn(false, cx);
        self.wake(cx);
    }

    /// Whether something is only true of the film here, while it is seen on a TV.
    pub(super) fn is_about_here(&mut self, news: &News) -> bool {
        let Some(cast) = &mut self.cast else { return false };
        cast.is_lost |= matches!(news, News::Dropped | News::Failed(_));
        matches!(
            news,
            News::Shown
                | News::Position(_)
                | News::Paused(_)
                | News::Waiting(_)
                | News::Ended
                | News::Dropped
                | News::Failed(_)
                | News::Behind
        )
    }

    fn hear_television(&mut self, event: Event, window: &mut Window, cx: &mut Context<Self>) {
        let Some(cast) = &mut self.cast else { return };
        if let Event::Code { is_wrong } = event {
            return match &cast.code {
                Some(code) if is_wrong => code.update(cx, |code, cx| code.refuse(cx)),
                _ => self.ask_for_code(window, cx),
            };
        }
        // Whatever else it tells, it needs no code any more.
        if cast.code.take().is_some() {
            self.host.update(cx, |host, cx| host.dismiss(cx));
            window.focus(&self.focus, cx);
        }
        match event {
            Event::Code { .. } => {}
            Event::Status(status) => self.follow_television(&status, window, cx),
            Event::Ended { is_finished: true } => {
                cast.at = None;
                self.hear(News::Ended, window, cx);
            }
            // Somebody stopped it there. It does not begin to play here all of a sudden.
            Event::Ended { .. } => self.stop_casting(false, cx),
            Event::Failed(trouble) => {
                let name = &cast.device.name;
                let words = match trouble {
                    Trouble::Film => say!("{} can't play this source", name),
                    Trouble::Away if cast.is_on => say!("{} stopped answering", name),
                    Trouble::Away => say!("Couldn't connect to {}", name),
                };
                let goes_on = !cast.is_on && cast.went_on;
                self.stop_casting(goes_on, cx);
                self.show_told_for(What::Words(symbols::CAST, words.into()), NEWS, cx);
            }
        }
    }

    /// The TV shows a code the first time, so that nobody plays something there from the street.
    fn ask_for_code(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(cast) = &mut self.cast else { return };
        let code = cx.new(|cx| Code::new(t("Verification code"), cx).short());
        cx.subscribe_in(&code, window, |player, code, typed: &Typed, window, cx| match typed {
            Typed::Changed => {}
            Typed::Full(digits) => {
                code.update(cx, |code, cx| code.set_busy(true, cx));
                if let Some(cast) = &player.cast {
                    cast.casting.answer(digits.clone());
                }
            }
            Typed::Cancelled => {
                player.host.update(cx, |host, cx| host.dismiss(cx));
                player.give_up_code(window, cx);
            }
        })
        .detach();
        let dialog = Dialog {
            title: t("Verification code").into(),
            message: say!("Enter the code that {name} shows."; name = &cast.device.name).into(),
            actions: vec![DialogAction::new(NO_CODE, t("Cancel")).cancels()],
            content: Some(DialogContent::new(code.clone(), px(50.0)).focus(code.focus_handle(cx))),
            ..Dialog::default()
        };
        cast.code = Some(code);
        self.host.update(cx, |host, cx| host.present_dialog(dialog, window, cx));
    }

    /// The film goes on here instead.
    pub(super) fn give_up_code(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(cast) = self.cast.as_ref().filter(|cast| cast.code.is_some()) {
            let went_on = cast.went_on;
            window.focus(&self.focus, cx);
            self.stop_casting(went_on, cx);
        }
    }

    fn follow_television(&mut self, status: &Status, window: &mut Window, cx: &mut Context<Self>) {
        // Whoever drags it knows better.
        if self.held != Some(Held::Volume) {
            let sound = (status.volume.unwrap_or(self.volume), status.muted.unwrap_or(self.is_muted));
            if sound != (self.volume, self.is_muted) {
                (self.volume, self.is_muted) = sound;
                self.turn_speaker(cx);
                cx.notify();
            }
        }
        if matches!(status.state, PlayState::Loading | PlayState::Idle) {
            return;
        }
        let now = cx.background_executor().now();
        let has_jumped = self.jumped.is_some_and(|jumped| now.saturating_duration_since(jumped) < JUMPS);
        if has_jumped && self.going.is_some_and(|to| (status.position - to).abs() > ELSEWHERE) {
            return;
        }
        let goes_on = status.state == PlayState::Playing;
        if let Some(cast) = &mut self.cast {
            cast.is_on = true;
            cast.at = goes_on.then_some((status.position, now));
        }
        if status.state == PlayState::Buffering {
            return self.hear(News::Waiting(true), window, cx);
        }
        self.hear(News::Shown, window, cx);
        self.hear(News::Paused(!goes_on), window, cx);
        self.hear(News::Position(status.position), window, cx);
    }

    /// The film is seen here again, where it was on the TV.
    pub(super) fn stop_casting(&mut self, goes_on: bool, cx: &mut Context<Self>) {
        let at = self.going.unwrap_or(self.position);
        let Some(is_lost) = self.let_go_of_television(cx) else { return };
        (self.going, self.waiting, self.stalling) = (None, false, None);
        if is_lost {
            if let (Some(mpv), Some(ready)) = (&self.mpv, &self.ready) {
                mpv.play(ready, Some(at));
            }
            self.waiting = true;
        } else {
            self.seek(at, true, cx);
        }
        if let Some(mpv) = &self.mpv {
            mpv.set("pause", !goes_on);
        }
        self.turn(!goes_on, cx);
        self.wake(cx);
    }

    /// Before another film. That one goes on the TV as well once it is there.
    pub(super) fn take_television_along(&mut self, cx: &mut Context<Self>) {
        let device = self.cast.as_ref().map(|cast| cast.device.clone());
        if self.let_go_of_television(cx).is_some() {
            self.casts_to = device;
        }
    }

    /// Ends the film on the TV. Tells whether the one here broke off meanwhile.
    fn let_go_of_television(&mut self, cx: &mut Context<Self>) -> Option<bool> {
        let cast = self.cast.take()?;
        (self.volume, self.is_muted) = cast.sound;
        self.turn_speaker(cx);
        Some(cast.is_lost)
    }
}
