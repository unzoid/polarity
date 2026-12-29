//! Says again what somebody missed. The film goes back to where the line began at normal speed, with louder voices and
//! with the words below it. Asking for the same line once more slows it down. After that all is as it was before, and
//! the film goes on without a break.
//!
//! This only decides. What is to be done for it comes back as a list, and the player does it in that order.

use polarity_backend::cues::{Cue, plan};
use polarity_backend::languages::is_same;
use polarity_backend::player::{Track, TrackKind};
use std::time::Duration;

/// Normal speed on the first press, so a quick rewind stays natural (faster playback drops down to 1.0×).
const PACE: f64 = 1.0;
/// Slower when you ask for the same line once more.
const SLOWER: f64 = 0.76;
/// `[` and `]` go through these.
const PACES: [f64; 5] = [0.52, 0.64, SLOWER, 0.88, PACE];
/// mpv answers in a few thousandths of a second. If it does not, nobody waits for it.
const PATIENCE: Duration = Duration::from_millis(250);
/// Lines of subtitles that were just turned on are there after about this long.
const COMES: Duration = Duration::from_millis(40);
const TRIES: u8 = 4;
/// Going back again and again ends here.
const FARTHEST: f64 = 30.0;
/// The film tells where it is four times in a second. Closer than this, a clock is more exact.
const NEAR: f64 = 0.35;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Way {
    Once,
    /// Until somebody has had enough of it.
    Over,
}

/// What is so in the film when something happens.
#[derive(Clone, Copy, Debug)]
pub struct Scene {
    /// Where the film is, or where it is going.
    pub at: f64,
    /// 0 if nobody knows.
    pub length: f64,
    /// It never goes back before this.
    pub floor: f64,
    /// How late subtitles are shown.
    pub delay: f64,
    /// How fast the film goes else.
    pub rate: f64,
    /// The sound goes to a receiver as it is, and can't be slower.
    pub is_passed: bool,
    pub is_paused: bool,
    /// Subtitles to turn on for it, and those that are on until then. Nothing if words can be read already.
    pub lends: Option<(i64, Option<i64>)>,
}

/// What the player has to do.
#[derive(Clone, Debug, PartialEq)]
pub enum Deed {
    /// Asks mpv for the lines. They come with [`Again::lines`].
    Ask,
    /// Calls [`Again::waited`] after this time. There is only one such clock, and the last one counts.
    Wait(Duration),
    Lend(i64),
    /// Subtitles are as they were, with those that were on.
    TakeBack(Option<i64>),
    /// Nothing is as fast as the user wants it else.
    Speed(Option<f64>),
    /// Voices are louder now, or no longer.
    Sound,
    /// Repeats what is between these times, or nothing.
    Repeat(Option<(f64, f64)>),
    Go(f64),
    Play,
    /// Tells it at the top until `Hush`.
    Tell(Way, Option<f64>),
    Hush,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Stage {
    #[default]
    No,
    /// It waits for the lines.
    Asks {
        at: f64,
        tries: u8,
        is_answered: bool,
    },
    Says {
        from: f64,
        ends: f64,
    },
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Lent {
    id: i64,
    before: Option<i64>,
    /// mpv has said that it is on.
    is_on: bool,
}

#[derive(Debug, Default)]
pub struct Again {
    stage: Stage,
    is_over: bool,
    /// Speed and voices are changed. They stay so while it asks for the lines once more.
    is_changed: bool,
    /// The first press decides until when.
    until: Option<f64>,
    pace: Option<f64>,
    lent: Option<Lent>,
    /// Where the last one began. The same line once more is slower.
    last: Option<f64>,
}

impl Again {
    pub fn is_on(&self) -> bool {
        self.stage != Stage::No
    }

    pub fn is_over(&self) -> bool {
        self.is_on() && self.is_over
    }

    pub fn lifts(&self) -> bool {
        self.is_changed
    }

    pub fn lends(&self) -> bool {
        self.lent.is_some()
    }

    fn way(&self) -> Way {
        if self.is_over { Way::Over } else { Way::Once }
    }

    pub fn tell(&self) -> Option<Deed> {
        self.is_on().then(|| Deed::Tell(self.way(), self.pace))
    }

    pub fn press(&mut self, way: Way, scene: &Scene) -> Vec<Deed> {
        match (self.stage, way) {
            (Stage::Asks { .. }, way) => {
                self.is_over = way == Way::Over;
                self.tell().into_iter().collect()
            }
            // The line is said to its end, and then the film goes on.
            (Stage::Says { ends, .. }, _) if self.is_over => {
                self.is_over = false;
                self.until = Some(self.until.unwrap_or(ends).max(ends));
                [Some(Deed::Repeat(None)), self.tell()].into_iter().flatten().collect()
            }
            (Stage::Says { from, ends }, Way::Over) => {
                self.is_over = true;
                let mut deeds = vec![Deed::Repeat(Some((from, ends))), Deed::Go(from)];
                deeds.extend(scene.is_paused.then_some(Deed::Play));
                deeds.extend(self.tell());
                deeds
            }
            (Stage::No | Stage::Says { .. }, way) => {
                self.is_over = way == Way::Over;
                self.pace = self.pace.or(slower(PACE, scene));
                self.stage = Stage::Asks { at: scene.at, tries: TRIES, is_answered: false };
                let mut deeds: Vec<_> = self.tell().into_iter().collect();
                if self.lent.is_none()
                    && let Some((id, before)) = scene.lends
                {
                    self.lent = Some(Lent { id, before, is_on: false });
                    deeds.push(Deed::Lend(id));
                }
                deeds.extend([Deed::Ask, Deed::Wait(PATIENCE)]);
                deeds
            }
        }
    }

    pub fn lines(&mut self, cues: &[Cue], scene: &Scene) -> Vec<Deed> {
        let Stage::Asks { at, tries, .. } = self.stage else { return Vec::new() };
        if cues.is_empty() && tries > 0 && self.lent.is_some() {
            self.stage = Stage::Asks { at, tries: tries - 1, is_answered: true };
            return vec![Deed::Wait(COMES)];
        }
        self.go(at, cues, scene)
    }

    /// The time of [`Deed::Wait`] is over.
    pub fn waited(&mut self, scene: &Scene) -> Vec<Deed> {
        match &mut self.stage {
            Stage::No => Vec::new(),
            Stage::Asks { is_answered: is_answered @ true, .. } => {
                *is_answered = false;
                vec![Deed::Ask, Deed::Wait(PATIENCE)]
            }
            Stage::Asks { at, .. } => {
                let at = *at;
                self.go(at, &[], scene)
            }
            Stage::Says { .. } => self.moved(scene),
        }
    }

    fn go(&mut self, at: f64, cues: &[Cue], scene: &Scene) -> Vec<Deed> {
        let floor = self.until.map_or(scene.floor, |until| scene.floor.max(until - FARTHEST));
        let plan = plan(cues, scene.delay, at, floor);
        let end = if scene.length > 0.0 { (scene.length - 0.5).max(plan.from) } else { f64::INFINITY };
        let is_same = self.last.is_some_and(|last| (last - plan.from).abs() < 0.05);
        self.pace = slower(if is_same { SLOWER } else { PACE }, scene);
        self.until = Some(self.until.map_or(plan.until, |until| until.max(plan.until)).min(end));
        self.last = Some(plan.from);
        let ends = plan.ends.max(plan.from + 1.0).min(end);
        (self.stage, self.is_changed) = (Stage::Says { from: plan.from, ends }, true);
        let mut deeds = vec![Deed::Speed(self.pace), Deed::Sound];
        deeds.extend(self.is_over.then_some(Deed::Repeat(Some((plan.from, ends)))));
        deeds.push(Deed::Go(plan.from));
        deeds.extend(scene.is_paused.then_some(Deed::Play));
        deeds.extend(self.tell());
        deeds
    }

    /// The film is at `scene.at`, and not on its way elsewhere.
    pub fn moved(&mut self, scene: &Scene) -> Vec<Deed> {
        let (Stage::Says { .. }, false, Some(until)) = (self.stage, self.is_over, self.until) else {
            return Vec::new();
        };
        let left = until - scene.at;
        if left <= 0.02 {
            let last = self.last;
            let deeds = self.end();
            self.last = last;
            return deeds;
        }
        if left > NEAR || scene.is_paused {
            return Vec::new();
        }
        vec![Deed::Wait(Duration::from_secs_f64(left / self.pace.unwrap_or(scene.rate)))]
    }

    /// Changes how fast it is said. Returns nothing if it is not said again now.
    pub fn turn(&mut self, is_faster: bool, scene: &Scene) -> Option<Vec<Deed>> {
        let Stage::Says { .. } = self.stage else { return None };
        if scene.is_passed {
            return Some(Vec::new());
        }
        let now = self.pace.unwrap_or(scene.rate);
        let next = match is_faster {
            true => PACES.into_iter().find(|pace| *pace > now + 0.001),
            false => PACES.into_iter().rev().find(|pace| *pace < now - 0.001),
        };
        self.pace = slower(next.unwrap_or(now), scene);
        Some([Some(Deed::Speed(self.pace)), self.tell()].into_iter().flatten().collect())
    }

    /// Those subtitles are on now.
    pub fn tracks(&mut self, on: Option<i64>) {
        match &mut self.lent {
            Some(lent) if on == Some(lent.id) => lent.is_on = true,
            // Somebody has chosen others since then, and they stay.
            Some(lent) if lent.is_on => self.lent = None,
            _ => {}
        }
    }

    /// All is as it was before. It never moves the film.
    pub fn end(&mut self) -> Vec<Deed> {
        let before = std::mem::take(self);
        let mut deeds = Vec::new();
        if before.is_over {
            deeds.push(Deed::Repeat(None));
        }
        if before.is_changed {
            deeds.extend([Deed::Speed(None), Deed::Sound]);
        }
        deeds.extend(before.lent.map(|lent| Deed::TakeBack(lent.before)));
        deeds.extend(before.is_on().then_some(Deed::Hush));
        deeds
    }
}

/// Nothing if the film goes that slowly by itself, or can't.
fn slower(pace: f64, scene: &Scene) -> Option<f64> {
    (!scene.is_passed && pace < scene.rate - 0.001).then_some(pace)
}

/// The subtitles that say what is spoken, and those that are on until then. Nothing if words can be read already, or if
/// there are none in a language that is `spoken` or `wanted`.
pub fn lend(tracks: &[Track], wanted: &[&str], hides_sounds: bool) -> Option<(i64, Option<i64>)> {
    let written = || tracks.iter().filter(|track| track.kind == TrackKind::Subtitles);
    let on = written().find(|track| track.is_on);
    if on.is_some_and(|track| !track.is_forced) || written().any(|track| track.is_second) {
        return None;
    }
    let spoken = tracks.iter().find(|track| track.kind == TrackKind::Sound && track.is_on);
    let spoken = spoken.and_then(|track| track.language.as_deref());
    let best = spoken.iter().chain(wanted).filter(|code| !code.is_empty()).find_map(|code| {
        written()
            .filter(|track| !track.is_forced && !track.is_aside)
            .filter(|track| track.language.as_deref().is_some_and(|own| is_same(own, code)))
            .min_by_key(|track| (is_picture(track), hides_sounds && track.tells_sounds, !track.is_default))
    });
    Some((best?.id, on.map(|track| track.id)))
}

/// Pictures of words say nothing about when a line begins.
pub fn is_picture(track: &Track) -> bool {
    matches!(track.codec.as_deref(), Some("hdmv_pgs_subtitle" | "dvd_subtitle" | "dvb_subtitle" | "xsub"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track(id: i64, kind: TrackKind, language: &str) -> Track {
        Track {
            id,
            kind,
            language: Some(language.into()),
            name: String::new(),
            about: None,
            is_on: false,
            is_second: false,
            channels: None,
            is_added: false,
            is_forced: false,
            tells_sounds: false,
            number: None,
            codec: Some("subrip".into()),
            is_default: false,
            is_aside: false,
        }
    }

    #[test]
    fn the_words_are_those_that_are_spoken() {
        use TrackKind::{Sound, Subtitles};
        let written = |id, language| track(id, Subtitles, language);
        let spoken = Track { is_on: true, ..track(1, Sound, "en") };
        let picture = Track { codec: Some("hdmv_pgs_subtitle".into()), ..written(1, "en") };
        let sounds = Track { tells_sounds: true, ..written(2, "en") };
        let forced = Track { is_forced: true, is_on: true, ..written(3, "en") };
        let mut all = vec![spoken, picture, sounds, forced, written(4, "nl"), written(5, "en")];
        assert_eq!(lend(&all, &["nl"], true), Some((5, Some(3))), "those of signs come back after that");
        all.pop();
        assert_eq!(lend(&all, &["nl"], true), Some((2, Some(3))), "words before pictures of them");
        all.retain(|track| track.kind == Sound || track.id == 4);
        assert_eq!(lend(&all, &["", "nl"], true), Some((4, None)), "what somebody reads else");
        assert_eq!(lend(&all, &["", ""], true), None, "nobody asked for that language");
        all[1].is_on = true;
        assert_eq!(lend(&all, &["nl"], true), None, "they are read already");
    }

    fn cue(from: f64, to: f64, text: &str) -> Cue {
        Cue { from, to, text: text.into() }
    }

    fn film() -> Vec<Cue> {
        vec![cue(10.0, 12.0, "Where were you?"), cue(14.0, 16.0, "At the harbour."), cue(18.0, 20.0, "It never came.")]
    }

    fn at(at: f64) -> Scene {
        Scene { at, length: 100.0, floor: 0.0, delay: 0.0, rate: 1.0, is_passed: false, is_paused: false, lends: None }
    }

    /// What the player and mpv would hold after these.
    #[derive(Clone, Debug, PartialEq)]
    struct World {
        speed: Option<f64>,
        sid: Option<i64>,
        repeats: Option<(f64, f64)>,
        lifts: bool,
        tells: bool,
        seeks: Vec<f64>,
    }

    impl World {
        fn new(sid: Option<i64>) -> Self {
            Self { speed: None, sid, repeats: None, lifts: false, tells: false, seeks: Vec::new() }
        }

        fn does(&mut self, again: &Again, deeds: Vec<Deed>) {
            for deed in deeds {
                match deed {
                    Deed::Lend(id) => self.sid = Some(id),
                    Deed::TakeBack(before) => self.sid = before,
                    Deed::Speed(rate) => self.speed = rate,
                    Deed::Sound => self.lifts = again.lifts(),
                    Deed::Repeat(part) => self.repeats = part,
                    Deed::Go(to) => self.seeks.push(to),
                    Deed::Tell(..) => self.tells = true,
                    Deed::Hush => self.tells = false,
                    Deed::Ask | Deed::Wait(_) | Deed::Play => {}
                }
            }
        }
    }

    #[test]
    fn a_line_is_said_again_and_nothing_stays_of_it() {
        let (mut again, mut world) = (Again::default(), World::new(None));
        let scene = Scene { lends: Some((3, None)), ..at(16.5) };
        let deeds = again.press(Way::Once, &scene);
        assert_eq!(deeds[0], Deed::Tell(Way::Once, None), "it is told before anything else");
        world.does(&again, deeds);
        assert_eq!((world.sid, world.speed), (Some(3), None), "normal speed stays untouched");
        let deeds = again.lines(&[], &scene);
        assert_eq!(deeds, [Deed::Wait(COMES)]);
        let deeds = again.waited(&scene);
        assert_eq!(deeds, [Deed::Ask, Deed::Wait(PATIENCE)]);
        let deeds = again.lines(&film(), &scene);
        world.does(&again, deeds);
        assert_eq!((world.seeks.as_slice(), world.speed, world.lifts), (&[13.7][..], None, true));
        assert_eq!(again.moved(&at(14.0)), []);
        assert!(matches!(again.moved(&at(16.6))[..], [Deed::Wait(_)]));
        let deeds = again.moved(&at(16.75));
        world.does(&again, deeds);
        assert_eq!(world, World { seeks: vec![13.7], ..World::new(None) }, "all is as before, and it went nowhere");
    }

    #[test]
    fn every_way_out_gives_all_back() {
        // All that can happen, in every order, and it breaks off after each.
        const LONG: u32 = 6;
        for before in [None, Some(7)] {
            for order in 0..6_u32.pow(LONG) {
                let (mut again, mut world) = (Again::default(), World::new(before));
                let mut on = before;
                for step in 0..LONG {
                    let lends = again.lent.is_none().then_some((3, before));
                    let scene = Scene { lends, ..at(16.5) };
                    let deeds = match order / 6_u32.pow(step) % 6 {
                        0 => again.press(Way::Once, &scene),
                        1 => again.press(Way::Over, &scene),
                        2 => again.lines(&film(), &scene),
                        3 => again.lines(&[], &scene),
                        4 => again.waited(&scene),
                        _ => again.moved(&at(17.0)),
                    };
                    world.does(&again, deeds);
                    if on != world.sid {
                        on = world.sid;
                        again.tracks(on);
                    }
                    if !again.is_on() {
                        let seeks = world.seeks.clone();
                        assert_eq!(world, World { seeks, ..World::new(before) }, "{order} at {step}");
                    }
                }
                let seeks = world.seeks.clone();
                let deeds = again.end();
                world.does(&again, deeds);
                assert_eq!(world, World { seeks, ..World::new(before) }, "{order}");
                assert_eq!(again.end(), [], "there is nothing to give back twice");
            }
        }
    }

    #[test]
    fn the_same_line_is_slower_and_the_one_before_is_not() {
        let mut again = Again::default();
        again.press(Way::Once, &at(16.5));
        assert!(again.lines(&film(), &at(16.5)).contains(&Deed::Speed(None)));
        again.press(Way::Once, &at(15.5));
        assert!(again.lines(&film(), &at(15.5)).contains(&Deed::Speed(Some(SLOWER))));
        again.press(Way::Once, &at(14.2));
        let deeds = again.lines(&film(), &at(14.2));
        assert!(deeds.contains(&Deed::Go(9.7)) && deeds.contains(&Deed::Speed(None)), "{deeds:?}");
        assert_eq!(again.moved(&at(16.0)), [], "it is still said again until where the first press was");
        again.moved(&at(16.75));
        assert!(!again.is_on());
        again.press(Way::Once, &at(17.0));
        assert!(again.lines(&film(), &at(17.0)).contains(&Deed::Go(13.7)));
    }

    #[test]
    fn a_line_that_was_just_said_again_is_slower_the_next_time() {
        let mut again = Again::default();
        again.press(Way::Once, &at(16.5));
        again.lines(&film(), &at(16.5));
        again.moved(&at(16.8));
        again.press(Way::Once, &at(17.0));
        assert!(again.lines(&film(), &at(17.0)).contains(&Deed::Speed(Some(SLOWER))));
        again.end();
        again.press(Way::Once, &at(17.0));
        assert!(again.lines(&film(), &at(17.0)).contains(&Deed::Speed(None)), "they went elsewhere in between");
    }

    #[test]
    fn a_line_is_repeated_until_somebody_has_had_enough() {
        let mut again = Again::default();
        again.press(Way::Over, &at(16.5));
        assert!(again.lines(&film(), &at(16.5)).contains(&Deed::Repeat(Some((13.7, 16.25)))));
        assert_eq!(again.moved(&at(30.0)), []);
        assert_eq!(again.press(Way::Over, &at(15.0))[0], Deed::Repeat(None));
        assert!(again.is_on(), "the line is said to its end");
        assert!(again.moved(&at(16.8)).contains(&Deed::Speed(None)));
    }

    #[test]
    fn it_goes_on_without_lines_and_without_an_answer() {
        let mut again = Again::default();
        again.press(Way::Once, &at(50.0));
        assert!(again.waited(&at(50.2)).contains(&Deed::Go(44.0)), "from where the key was pressed");
        assert_eq!(again.lines(&film(), &at(45.0)), [], "that is too late");
        // A film that can't go back is where it was, so this ends at once.
        assert!(again.moved(&at(50.3)).contains(&Deed::Speed(None)));
    }

    #[test]
    fn a_receiver_and_a_slow_film_keep_their_speed() {
        for scene in [Scene { is_passed: true, ..at(16.5) }, Scene { rate: 0.75, ..at(16.5) }] {
            let mut again = Again::default();
            assert_eq!(again.press(Way::Once, &scene)[0], Deed::Tell(Way::Once, None));
            assert!(again.lines(&film(), &scene).contains(&Deed::Speed(None)));
        }
        let mut again = Again::default();
        again.press(Way::Once, &Scene { rate: 1.5, ..at(16.5) });
        assert!(again.lines(&film(), &Scene { rate: 1.5, ..at(16.5) }).contains(&Deed::Speed(Some(PACE))));
    }

    #[test]
    fn keys_for_speed_change_only_this() {
        let mut again = Again::default();
        assert_eq!(again.turn(true, &at(1.0)), None);
        again.press(Way::Once, &at(16.5));
        again.lines(&film(), &at(16.5));
        assert_eq!(again.turn(false, &at(14.0)).unwrap()[0], Deed::Speed(Some(0.88)));
        assert_eq!(again.turn(false, &at(14.0)).unwrap()[0], Deed::Speed(Some(SLOWER)));
        assert_eq!(again.turn(true, &at(14.0)).unwrap()[0], Deed::Speed(Some(0.88)));
        assert_eq!(again.turn(true, &at(14.0)).unwrap()[0], Deed::Speed(None), "as fast as the film");
    }

    #[test]
    fn subtitles_somebody_chose_stay() {
        let mut again = Again::default();
        let scene = Scene { lends: Some((3, None)), ..at(16.5) };
        again.press(Way::Once, &scene);
        again.tracks(None);
        assert!(again.lends(), "mpv has not yet turned them on");
        again.tracks(Some(3));
        again.tracks(Some(9));
        assert!(!again.end().iter().any(|deed| matches!(deed, Deed::TakeBack(_))));
    }

    #[test]
    fn a_paused_film_plays_after_it_went_back() {
        let mut again = Again::default();
        let scene = Scene { is_paused: true, ..at(16.5) };
        again.press(Way::Once, &scene);
        let deeds = again.lines(&film(), &scene);
        let place = |wanted: &Deed| deeds.iter().position(|deed| deed == wanted).unwrap();
        assert!(place(&Deed::Go(13.7)) < place(&Deed::Play));
        assert_eq!(again.moved(&Scene { is_paused: true, ..at(16.6) }), [], "no clock runs in a pause");
    }

    #[test]
    fn a_second_language_is_left_alone() {
        use TrackKind::{Sound, Subtitles};
        let spoken = Track { is_on: true, ..track(1, Sound, "en") };
        let forced = Track { is_forced: true, is_on: true, ..track(2, Subtitles, "en") };
        let second = Track { is_second: true, ..track(3, Subtitles, "nl") };
        let english = track(4, Subtitles, "en");
        let all = vec![spoken, forced, second, english];
        assert_eq!(lend(&all, &["nl"], true), None, "words in a second language are on already");

        let mut again = Again::default();
        assert!(!again.lends());
        let scene = Scene { lends: Some((4, None)), ..at(16.5) };
        again.press(Way::Once, &scene);
        assert!(again.lends(), "a second language is not chosen while one is lent");
        again.lines(&film(), &scene);
        assert!(again.lends());
        again.end();
        assert!(!again.lends());
    }

    #[test]
    fn in_the_last_seconds_it_ends_before_the_film_does() {
        let cues = vec![cue(97.0, 99.9, "Almost over.")];
        let mut again = Again::default();
        let scene = at(99.6);
        again.press(Way::Once, &scene);
        let deeds = again.lines(&cues, &scene);
        assert!(deeds.contains(&Deed::Go(96.7)), "{deeds:?}");
        assert!(matches!(again.moved(&at(99.4))[..], [Deed::Wait(_)]));
        assert!(again.moved(&at(99.5)).contains(&Deed::Speed(None)), "until is at most length - 0.5");
        assert!(!again.is_on());

        let mut again = Again::default();
        again.press(Way::Over, &scene);
        let deeds = again.lines(&cues, &scene);
        assert!(deeds.contains(&Deed::Repeat(Some((96.7, 99.5)))), "{deeds:?}");
    }

    #[test]
    fn unknown_length_sets_no_upper_limit() {
        let mut again = Again::default();
        let scene = Scene { length: 0.0, ..at(16.5) };
        again.press(Way::Once, &scene);
        let deeds = again.lines(&film(), &scene);
        assert!(deeds.contains(&Deed::Go(13.7)) && deeds.contains(&Deed::Speed(None)), "{deeds:?}");
        assert_eq!(again.moved(&Scene { length: 0.0, ..at(16.0) }), []);
        assert!(again.moved(&Scene { length: 0.0, ..at(16.75) }).contains(&Deed::Speed(None)));
        assert!(!again.is_on());

        let mut again = Again::default();
        again.press(Way::Over, &scene);
        let deeds = again.lines(&film(), &scene);
        assert!(deeds.contains(&Deed::Repeat(Some((13.7, 16.25)))), "{deeds:?}");
    }
}
