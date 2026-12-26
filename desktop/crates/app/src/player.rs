//! A film, and what steers it on top of the picture.

mod ahead;
mod cast;
mod crown;
mod deck;
mod hint;
mod next;
mod place;
mod small;
mod stills;
mod told;
mod tracks;

use crate::bar::Bar;
use crate::card::{Origin, logo_pixels};
use crate::costs;
use crate::curtain::{self, Curtain, Light, Near, Scene};
use crate::design::{BAR, SHEET_EDGE, button, sheet};
use crate::downloads;
use crate::episodes::{Episodes, EpisodesEvent};
use crate::go::{Go, Watch};
use crate::keys::{self, Act, Group};
use crate::pad::{Does, Place};
use crate::party::Together;
use crate::screen::Screen;
use crate::sources::{Sources, SourcesEvent, Wanted, screen};
use crate::spinner::LARGE;
use crate::store::{Shown, Store};
use crate::video::{self, Sight, Video};
use crate::{symbols, title_bar, tv};
use ahead::{Ahead, Coming};
use cast::{Cast, Televisions};
use crown::Crown;
use deck::{DIGITS, Deck, Glass, Look, Part};
use futures::StreamExt as _;
use futures::channel::mpsc::unbounded;
use gpui::{
    App, ClickEvent, Context, Entity, EventEmitter, FocusHandle, Focusable as _, KeyDownEvent, MouseButton,
    MouseDownEvent, MouseExitEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point, Role, ScrollDelta, ScrollEvent,
    SharedString, Task, WeakEntity, Window, WindowBackgroundAppearance, canvas, div, prelude::*, px,
};
use hint::{Hint, Says, Still};
use next::Next;
use place::Placement;
use polarity_backend::backend::Settings;
use polarity_backend::cast::{Command, Device};
use polarity_backend::files;
use polarity_backend::fillers::{Extras, next_of_story};
use polarity_backend::languages;
use polarity_backend::library::{self, Progress};
use polarity_backend::memory::Memory;
use polarity_backend::party::{Do, Media, Moment, PACE as FOLLOWING, Seat};
use polarity_backend::pictures::Fit;
use polarity_backend::player::{Chapter, News, Player as Mpv, Ready, Segments, Track, TrackKind, missing};
use polarity_backend::presence::Playing;
use polarity_backend::say;
use polarity_backend::scores::Previews;
use polarity_backend::sources::{Following, Found, Source, first_following, instead};
use polarity_backend::spots::{HIGH, Room};
use polarity_backend::title::{self, Kind, Meta, Title};
use polarity_backend::torrents::{EpisodeHint, Step};
use polarity_backend::words::t;
use polarity_backend::written::{Choice, Wishes, choose};
use small::{Small, Then};
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};
use stills::Own;
use told::{Told, What};
use tracks::Tracks;
use uiui::animation::{Animated, Spring};
use uiui::color::Color;
use uiui::colors::DynamicColor;
use uiui::flow::travels;
use uiui::geometry::Rect;
use uiui::glass::Appearance;
use uiui::layer::ImageData;
use uiui::letters::morph;
use uiui::text::{Paragraph, TextStyle};
use uiui::{
    Dialog, DialogAction, GlassButton, GlassButtonEvent, GlassButtonSize, GlassPanel, Menu, MenuItem, PresentationHost,
    PresentationResult, Symbol, Theme, Zoom,
};

/// What is answered when the player asks whether somebody is there.
const THERE: &str = "there";
const AWAY: &str = "away";
/// From the edges of the window, as on the pages.
const MARGIN: f32 = 40.0;
/// Of the button back, and how large it is.
const EDGE: f32 = 24.0;
const BACK: f32 = 36.0;
/// Above the bar and a line of words on it, from the lower edge.
const ABOVE: f32 = (deck::EDGE + deck::HIGH + 2.0 * hint::GAP + hint::LINE) as f32;
/// The same as `MARGIN` in a small window.
const INSET: f32 = deck::NARROW as f32;
/// As wide as a button to skip gets.
const SKIP_WIDE: f64 = 180.0;
/// The same as `ABOVE`, where nothing has a hint.
const ABOVE_SMALL: f32 = (deck::NARROW + deck::HIGH + hint::GAP) as f32;
/// How far the mouse goes with a button down before a small window goes along.
const DRAGS: f32 = 3.0;
/// How high a small window has to be for a question.
const ASKS: f32 = 256.0;
/// Between two jumps while the timeline is dragged.
const PACE: Duration = Duration::from_millis(140);
const SAVED_EVERY: f64 = 10.0;
/// How often a connection that broke is taken up again before the user has to know.
const RETRIES: u32 = 3;
/// The film may stand still for this long before it says so.
const STALL: Duration = Duration::from_millis(250);
/// The picture is over the film by then (`veil`).
const COVERS: Duration = Duration::from_millis(200);
/// Nothing is said about an episode that begins sooner than this.
const QUIET: Duration = Duration::from_millis(700);
/// How fast a film can go.
const RATES: [f64; 7] = [0.5, 0.75, 1.0, 1.25, 1.5, 1.75, 2.0];
/// Where the credits probably are, from the end, and what is too short to have any. In seconds.
const LAST: f64 = 30.0;
const SHORT: f64 = 300.0;
/// An offer goes after so many seconds of the film, unless somebody moves the mouse, and one to go on comes back
/// before the end.
const OFFERED: f64 = 8.0;
const AGAIN: f64 = 15.0;
/// More than so many seconds after the credits are a scene of their own.
const AFTER: f64 = 15.0;
/// How many other sources are tried by themselves.
const OTHERS: usize = 3;
/// A source that plays for so long is one that works.
const PROVES: Duration = Duration::from_secs(8);
/// How long the mouse is held down on the film until it goes faster.
const HOLDS: Duration = Duration::from_millis(400);
/// Whoever goes further than this at once may want to come back, and can for a moment.
const FAR: f64 = 60.0;
const RETURNS: Duration = Duration::from_secs(30);
/// Pictures for the timeline are made here only if so many seconds of the film are there already.
const AHEAD: f64 = 20.0;
/// How long something that was changed is told.
const TOLD: Duration = Duration::from_millis(1100);
/// How dark the film is here while it is on a TV, if there is no picture to cover it with.
const SHADE: f32 = 0.55;
/// How long all of it stays when the film goes on, or the mouse leaves the window.
const LEAVES: Duration = Duration::from_millis(600);
const POINTED: Duration = Duration::from_secs(8);
/// While the film stands still somebody may look for something, but also at the picture.
const PAUSED: Duration = Duration::from_secs(4);

/// It fills the window now, so nothing below it has to be drawn.
pub struct Arrived;

/// Nothing of it is seen any more.
pub struct Gone;

/// How it stands to the page it came from.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Stand {
    /// Its picture grows out of a card.
    Comes,
    /// It is all that is seen.
    Fills,
    /// The film goes below its picture again.
    Ends,
    /// The picture goes back to the page.
    Goes,
}

/// The player is done.
pub struct Closed {
    /// It did not play, so the user may want another source.
    pub failed: bool,
    /// Whether the list of sources is to come next.
    pub wants_others: bool,
}

/// To what comes before or after what is played.
#[derive(Clone, Copy, PartialEq)]
enum Way {
    Back,
    Next,
}

enum Beside {
    Episode(title::Video),
    File(PathBuf),
}

#[derive(Clone, Debug, PartialEq)]
enum Stage {
    /// The film is not there yet. What goes on, in a few words.
    Opening(SharedString),
    /// The user is told about torrents, and may want another source.
    Asking,
    Playing,
    Failed(SharedString),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Held {
    Time,
    Volume,
}

/// How far a bar is filled. After a jump it goes there, and else it is where it belongs.
#[derive(Default)]
struct Fill {
    at: f64,
    /// From there to where it is seen.
    gap: Animated,
}

impl Fill {
    fn go(&mut self, to: f64, jumps: bool) {
        if jumps {
            self.gap.value += self.at - to;
        }
        self.at = to;
    }

    fn advance(&mut self, time: f64, is_still: bool) -> bool {
        if is_still {
            self.gap = Animated::default();
        }
        self.gap.advance(travels(), time);
        self.gap.settle(0.0002, 0.002)
    }

    fn seen(&self) -> f64 {
        (self.at + self.gap.value).clamp(0.0, 1.0)
    }
}

/// What comes and goes over the film, each from 0 to 1.
#[derive(Default)]
struct Notes {
    busy: Animated,
    said: Animated,
    failed: Animated,
    skips: Animated,
    goes_on: Animated,
    returns: Animated,
    /// The film is on a TV.
    away: Animated,
    /// Where an offer is: 0 at the end of the bar, 1 at the side of the window while there is no bar.
    aside: Animated,
    /// What was said last.
    words: SharedString,
}

/// The light below the button that is pointed at. At the next one it is there at once.
#[derive(Default)]
struct Plate {
    under: Option<Part>,
    seen: Animated,
}

pub struct Player {
    store: Entity<Store>,
    pub host: Entity<PresentationHost>,
    focus: FocusHandle,
    watch: Rc<Watch>,
    /// The files before and after this one in its folder.
    beside: [Option<PathBuf>; 2],
    stage: Stage,
    video: Option<Video>,
    sight: Option<Sight>,
    mpv: Option<Mpv>,
    ready: Option<Ready>,
    settings: Settings,
    skips_extras: bool,
    /// What this app remembers beside the settings, as it was when the film was opened.
    memory: Memory,
    lifts_voices: bool,
    evens_sound: bool,
    /// So many channels have a filter for voices now, and whether all of it is made as loud.
    shaped: (Option<i64>, bool),
    passes_sound: bool,
    cuts_bars: bool,
    fits_screen: bool,
    screen_for: Option<Screen>,
    /// Keeps the computer and its screen on.
    keeps_on: Option<Task<anyhow::Result<gpui::ActivityGuard>>>,
    /// How many pictures the film has in a second, and what the screen was changed for.
    pace: Option<f64>,
    fitted: Option<f64>,
    pacing: Option<Task<()>>,
    /// The episode the accounts elsewhere heard of last.
    told: Option<String>,
    before: Option<Theme>,
    was_windowed: bool,

    position: f64,
    length: f64,
    loaded: f64,
    loaded_shown: f64,
    paused: bool,
    waiting: bool,
    stalling: Option<Task<()>>,
    ended: bool,
    /// The user goes to the other sources from here.
    wants_others: bool,
    /// Where a jump goes to that is not done yet.
    going: Option<f64>,
    tracks: Vec<Track>,
    chapters: Vec<Chapter>,
    chapter_marks: Rc<[f64]>,
    has_next: bool,
    goes_on: bool,
    segments: Segments,
    /// The same as others marked them, maybe in another cut.
    found_segments: Segments,
    extras: Extras,
    /// Subtitles add-ons have, by language and link.
    offered: Vec<(String, String)>,
    /// All add-ons have answered, or none is asked.
    knows_offered: bool,
    /// The subtitles the film begins with are on, or on their way.
    chose_subtitles: bool,
    /// What the user chose themselves, which is also right for the next episode: a track, or none.
    own_subtitles: Option<bool>,
    chose_second: bool,
    delay: f64,
    /// Where they are, as mpv counts it.
    subtitles_in: Option<Room>,
    volume: f64,
    is_muted: bool,
    rate: f64,
    /// The film stops when its window goes to the taskbar.
    pauses_hidden: bool,
    /// How many episodes began by themselves since somebody did something.
    unwatched: u32,
    /// How far the wheel was turned since the last whole step.
    turned: f64,
    /// The edges of the picture are cut so that it fills the window.
    fills: bool,
    /// Films are drawn with less care, because this computer could not keep up.
    hurries: bool,
    speed: Option<SharedString>,
    retries: u32,
    /// The sources that did not play what is watched now.
    failed: Vec<Source>,
    /// When the source was asked for, and when its film was seen, until it is known how it does.
    trial: Option<(Instant, Option<Instant>)>,
    saved_at: f64,
    /// When another episode was asked for that is not seen yet.
    asked_at: Option<Instant>,
    /// What the next episode will be played from, near the end of this one.
    ahead: Option<Ahead>,
    /// The source of the episode before, while one begins from a link that was checked ahead.
    trusts: Option<Source>,

    /// Where the mouse was last.
    pointer: Option<Point<Pixels>>,
    held: Option<Held>,
    /// Where the film was when the timeline was taken.
    held_from: f64,
    jumped: Option<Instant>,
    /// What the mouse is on, and where it is on the timeline, from 0 to 1.
    over: Option<Part>,
    over_time: Option<f64>,
    over_back: bool,
    moved: Instant,
    is_awake: bool,
    /// Only the bar came, for somebody who went on or back with a key.
    is_quiet: bool,
    seen: Animated,
    /// The same for what is at the top.
    top: Animated,
    /// How much of the picture that is shown before the film is left.
    veil: Animated,
    /// The film is to be hidden as soon as the picture is over it.
    hides_film: bool,
    curtain: Curtain,
    light: Light,
    stand: Stand,
    lift_time: Animated,
    lift_rest: Animated,
    notes: Notes,
    time: Fill,
    buffer: Fill,
    sound_level: Fill,
    glass: Glass,
    crown: Crown,
    /// Below the buttons of the window.
    window_glass: Glass,
    plate: Plate,
    hint: Hint,
    told_now: Told,
    /// When a key last went through the film, and how far it did since it began to.
    hopped: Option<(Instant, f64)>,
    telling: Option<Task<()>>,
    /// Where the film was before somebody went a long way.
    left: Option<f64>,
    leaving: Option<Task<()>>,
    /// How wide the times are, in a film of this length on a screen like this.
    digits: Option<(u64, u32, [f64; 2])>,
    /// What was held a frame before.
    was_held: Option<Held>,
    drawn: Option<Instant>,
    screen_is_full: bool,
    /// It is there while the film is in a small window.
    small: Option<Small>,
    /// How many times as wide as high the film is.
    shape: f64,
    /// Where a button of the mouse went down on the film in a small window.
    pressed: Option<Point<Pixels>>,
    rush: Rush,
    /// It is there while somebody moves the subtitles.
    placement: Option<Placement>,
    skip_title: &'static str,
    cached_times: Option<(u64, u64, u32, Rc<[Paragraph; 2]>)>,
    /// What was said about something, as it was asked for.
    cached_hint: Option<(Asked, Says)>,
    /// Pictures of the film for its timeline, and the last one that was seen there.
    /// The pictures others have, once that is known.
    previews: Option<Previews>,
    /// Those made here, and what takes them in. There are none for this film if making them failed.
    own_previews: Option<Result<(Own, Task<()>), ()>>,
    asking_previews: Option<Task<()>>,
    preview: Option<Still>,
    cached_names: Option<(SharedString, Option<SharedString>)>,

    back: Entity<GlassButton>,
    play: Entity<GlassButton>,
    rewind: Entity<GlassButton>,
    forward: Entity<GlassButton>,
    speaker: Entity<GlassButton>,
    tracks_button: Entity<GlassButton>,
    episodes: Entity<GlassButton>,
    more: Entity<GlassButton>,
    small_button: Entity<GlassButton>,
    screen: Entity<GlassButton>,
    /// The two of a small window: back to the whole one, and the end of the film.
    whole: Entity<GlassButton>,
    stop: Entity<GlassButton>,
    /// Skips an intro.
    skip: Entity<GlassButton>,
    /// Goes back to where the film was.
    returns: Entity<GlassButton>,
    returns_to: u64,
    next_glass: GlassPanel,
    next: Option<Next>,
    tracks_view: Option<WeakEntity<Tracks>>,
    folds: tracks::Folds,
    /// Which subtitles of the add-ons are on their way.
    fetching: Option<usize>,
    others: Entity<GlassButton>,
    again: Entity<GlassButton>,

    televisions: Option<Televisions>,
    cast: Option<Cast>,
    /// The TV that gets the next film too.
    casts_to: Option<Device>,
    /// The TV that may not know the sound of this film, while somebody is asked about it.
    silent: Option<Device>,

    together: Entity<Together>,
    /// Its place in the watch party.
    seat: Option<Seat>,
    /// How fast mpv goes, which is not always as fast as the user wants.
    paced: f64,
    sitting: Option<Task<()>>,

    opening: Option<Task<()>>,
    hearing: Option<Task<()>>,
    looking: Option<Task<()>>,
    hiding: Option<Task<()>>,
}

/// All that a hint depends on.
#[derive(Clone, Debug, PartialEq)]
struct Asked {
    of: Part,
    words: SharedString,
    still: Option<(*const ImageData, [u32; 4])>,
    has_keys: bool,
    scale: u32,
}

/// The film goes faster for as long as somebody holds a button of the mouse down on it.
#[derive(Default)]
enum Rush {
    #[default]
    No,
    /// The button went down there, and the film goes faster if it stays down.
    Soon(Point<Pixels>, #[allow(dead_code)] Task<()>),
    Now,
    /// It was let go. The click that comes of it does nothing.
    Over,
}

impl EventEmitter<Closed> for Player {}
impl EventEmitter<Arrived> for Player {}
impl EventEmitter<Gone> for Player {}

/// `4:07`, or `1:04:07`.
pub fn clock(seconds: f64) -> String {
    let all = seconds.max(0.0).floor() as u64;
    let (hours, minutes, seconds) = (all / 3600, all / 60 % 60, all % 60);
    if hours > 0 { format!("{hours}:{minutes:02}:{seconds:02}") } else { format!("{minutes}:{seconds:02}") }
}

fn rate_name(rate: f64) -> String {
    if rate == 1.0 { t("Normal").to_owned() } else { format!("{rate}×") }
}

/// How far keys went by now, after they were `before` there. One that goes `by` the other way begins anew.
fn hopped(before: Option<f64>, by: f64, went: f64) -> f64 {
    before.filter(|before| before * by >= 0.0).unwrap_or(0.0) + went
}

/// How far that is, as short as it can be.
fn distance(by: f64, far: f64) -> String {
    let (sign, seconds) = (if by < 0.0 { "−" } else { "+" }, far.abs().round());
    if seconds < 60.0 { format!("{sign}{seconds} s") } else { format!("{sign}{}", clock(seconds)) }
}

/// The next faster speed, or the next slower one.
fn next_rate(rate: f64, faster: bool) -> f64 {
    let next =
        if faster { RATES.into_iter().find(|next| *next > rate) } else { RATES.into_iter().rfind(|next| *next < rate) };
    next.unwrap_or(rate)
}

fn speed(bytes: u64) -> String {
    match bytes as f64 / 1e6 {
        megabytes if megabytes >= 1.0 => format!("{megabytes:.1} MB/s"),
        megabytes => format!("{:.0} kB/s", megabytes * 1e3),
    }
}

/// Told once, before the first torrent.
fn about_torrents(gives: bool) -> Dialog {
    Dialog {
        title: t("This source is a torrent").into(),
        message: if gives {
            let (seen, given) = (
                t("Others who share a file can see your IP address while it plays."),
                t("You chose to upload parts of it to them."),
            );
            format!("{seen} {given}").into()
        } else {
            t(
                "While it plays, Polarity downloads the file from other people who share it. They can see your IP address. \
                  Nothing is uploaded.",
            )
            .into()
        },
        actions: vec![
            DialogAction::new("others", t("Other Sources")).cancels(),
            DialogAction::new("torrent", t("Play")).preferred(),
        ],
        ..Dialog::default()
    }
}

impl Player {
    /// It grows out of `origin`. `is_there` if there is no page to come from.
    pub fn new(
        watch: Rc<Watch>,
        origin: Option<Origin>,
        is_there: bool,
        together: Entity<Together>,
        store: Entity<Store>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        // Where they are doesn't change how far they reach.
        let deck = Deck::new(uiui::geometry::size(1280.0, 720.0), &[], [60.0; 2]);
        let symbol = |part: Part, symbol: Symbol, name: &'static str, cx: &mut Context<GlassButton>| {
            GlassButton::symbol(symbol, name, cx).size(GlassButtonSize::Regular).bare().reaches(deck.reach(part))
        };
        let memory = store.read(cx).backend.memory();
        let skips_extras = memory.skips_extras;
        let settings = {
            let backend = &store.read(cx).backend;
            languages::suited(backend.core.settings(), backend.is_anime(&watch.title, &watch.id))
        };
        let step = f64::from(settings.seek_step);
        let [back_symbol, forward_symbol] = symbols::skip(settings.seek_step);
        let back = button(
            // It is there before the pages are gone, which may be light.
            |cx| GlassButton::symbol(symbols::BACK, t("Back"), cx).size(GlassButtonSize::Medium).over_film(),
            window,
            cx,
            |player: &mut Self, window, cx| player.close(window, cx),
        );
        let play = button(
            |cx| symbol(Part::Play, symbols::PAUSE, t("Pause"), cx),
            window,
            cx,
            |player: &mut Self, _, cx| player.toggle(cx),
        );
        let rewind = button(
            |cx| symbol(Part::Back, back_symbol, t("Skip back"), cx),
            window,
            cx,
            move |player: &mut Self, _, cx| {
                player.jump(-step, cx);
            },
        );
        let forward = button(
            |cx| symbol(Part::Forward, forward_symbol, t("Skip forward"), cx),
            window,
            cx,
            move |player: &mut Self, _, cx| {
                player.jump(step, cx);
            },
        );
        let speaker = button(
            |cx| symbol(Part::Volume, Symbol::SPEAKER, t("Mute"), cx),
            window,
            cx,
            |player: &mut Self, _, cx| {
                player.set_muted(!player.is_muted, cx);
            },
        );
        let screen = button(
            |cx| symbol(Part::Screen, symbols::FULLSCREEN, t("Full screen"), cx),
            window,
            cx,
            |player: &mut Self, window, cx| {
                player.toggle_fullscreen(window, cx);
            },
        );
        let small_button =
            button(|cx| symbol(Part::Small, symbols::SMALL, t("Picture in picture"), cx), window, cx, Self::turn_small);
        let over = |symbol: Symbol, name: &'static str, cx: &mut Context<GlassButton>| {
            GlassButton::symbol(symbol, name, cx).size(GlassButtonSize::Medium).over_film()
        };
        let whole = button(|cx| over(symbols::WHOLE, t("Back to the window"), cx), window, cx, Self::turn_small);
        let stop = button(|cx| over(Symbol::XMARK, t("Close"), cx), window, cx, Self::close);
        let tracks_button = button(
            |cx| symbol(Part::Tracks, symbols::CAPTIONS, t("Subtitles & Audio"), cx),
            window,
            cx,
            Self::show_tracks,
        );
        let episodes = button(
            |cx| symbol(Part::Episodes, symbols::EPISODES, t("Episodes"), cx),
            window,
            cx,
            |player: &mut Self, window, cx| {
                player.show_episodes(window, cx);
            },
        );
        let more = cx.new(|cx| symbol(Part::More, Symbol::ELLIPSIS, t("More"), cx).opens_menu());
        cx.subscribe_in(&more, window, |player, button, event: &GlassButtonEvent, window, cx| {
            if *event == GlassButtonEvent::MenuWanted {
                let (menu, button) = (player.more_menu(), button.clone());
                player.host.update(cx, |host, cx| host.present_menu(menu, button, window, cx));
            }
        })
        .detach();
        let skip = button(
            |cx| GlassButton::title(t("Skip Intro"), cx).with_symbol(symbols::SKIP).over_film(),
            window,
            cx,
            |player: &mut Self, window, cx| {
                player.skip(window, cx);
            },
        );
        let returns = button(
            |cx| GlassButton::title("", cx).with_symbol(symbols::RETURN).over_film(),
            window,
            cx,
            |player: &mut Self, _, cx| {
                if let Some(before) = player.left.take() {
                    player.seek(before, true, cx);
                }
            },
        );
        let others = button(
            |cx| GlassButton::title(t("Other Sources"), cx).prominent().appearance(Appearance::Dark),
            window,
            cx,
            Self::seek_others,
        );
        let again = button(
            |cx| GlassButton::title(t("Try Again"), cx).appearance(Appearance::Dark),
            window,
            cx,
            |player: &mut Self, window, cx| {
                player.retries = 0;
                player.open(window, cx);
            },
        );
        let host = cx.new(PresentationHost::new);
        cx.subscribe_in(&host, window, |player, _, result: &PresentationResult, window, cx| match result {
            PresentationResult::Action(id) if id == "torrent" => {
                player.store.read(cx).backend.remember(|memory| memory.knows_torrents = true);
                player.open(window, cx);
            }
            _ if player.stage == Stage::Asking => player.seek_others(window, cx),
            PresentationResult::Action(id) if id == THERE => {
                player.unwatched = 0;
                player.go(Way::Next, window, cx);
            }
            PresentationResult::Action(id) if id == AWAY => player.close(window, cx),
            PresentationResult::Action(id) if id == "sources" => player.show_sources(None, window, cx),
            PresentationResult::Action(id) if id == "cast" => player.show_televisions(window, cx),
            PresentationResult::Action(id) if id == "stop casting" => {
                // The keys are for the film again, and not for the button the menu came from.
                window.focus(&player.focus, cx);
                player.stop_casting(!player.paused, cx);
            }
            PresentationResult::Action(id) if id == cast::ANYWAY => player.cast_anyway(window, cx),
            PresentationResult::Action(id) if id == cast::ELSE => {
                let device = player.silent.take();
                player.show_sources(device, window, cx);
            }
            PresentationResult::Action(id) if id == cast::NO_CODE => player.give_up_code(window, cx),
            PresentationResult::Action(id) if id.starts_with("tv ") => player.choose_television(&id[3..], window, cx),
            PresentationResult::Action(id) if id == "party" => player.store.update(cx, |_, cx| cx.emit(Go::Party)),
            PresentationResult::Action(id) => player.chosen(id, cx),
            // Nobody is there any more.
            PresentationResult::Cancelled if player.ended => player.close(window, cx),
            PresentationResult::Cancelled => player.give_up_code(window, cx),
        })
        .detach();
        cx.observe_in(&host, window, |player, _, window, cx| {
            player.forget_televisions(cx);
            // What is open lies on what the mouse was on.
            player.point_at(window, cx);
            player.wake(cx);
        })
        .detach();
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let shown = Animated { value: 1.0, target: 1.0, ..Animated::default() };
        let mut player = Self {
            focus,
            host,
            stage: Stage::Opening(t("Opening").into()),
            video: None,
            sight: None,
            mpv: None,
            ready: None,
            before: None,
            was_windowed: false,
            position: watch
                .from
                .filter(|_| settings.resume_playback)
                .map_or(0.0, |from| (from - f64::from(settings.resume_rewind)).max(0.0)),
            length: 0.0,
            loaded: 0.0,
            loaded_shown: 0.0,
            paused: false,
            waiting: false,
            stalling: None,
            ended: false,
            wants_others: false,
            going: None,
            tracks: Vec::new(),
            chapters: Vec::new(),
            chapter_marks: Rc::from([]),
            has_next: false,
            goes_on: false,
            beside: [None, None],
            segments: Segments::default(),
            found_segments: Segments::default(),
            extras: Extras::new(),
            offered: Vec::new(),
            knows_offered: false,
            chose_subtitles: false,
            own_subtitles: None,
            chose_second: false,
            delay: 0.0,
            subtitles_in: None,
            volume: 1.0,
            is_muted: false,
            rate: 1.0,
            pauses_hidden: false,
            unwatched: 0,
            turned: 0.0,
            fills: false,
            hurries: false,
            lifts_voices: false,
            evens_sound: false,
            shaped: (None, false),
            passes_sound: false,
            cuts_bars: false,
            fits_screen: false,
            screen_for: None,
            keeps_on: None,
            pace: None,
            fitted: None,
            pacing: None,
            speed: None,
            retries: 0,
            failed: Vec::new(),
            trial: None,
            saved_at: 0.0,
            asked_at: None,
            ahead: None,
            trusts: None,
            pointer: None,
            held: None,
            held_from: 0.0,
            jumped: None,
            over: None,
            over_time: None,
            over_back: false,
            moved: cx.background_executor().now(),
            is_awake: false,
            is_quiet: false,
            seen: Animated::default(),
            top: Animated::default(),
            veil: shown,
            hides_film: false,
            curtain: Curtain::new(origin, is_there, cx),
            light: Light::default(),
            stand: Stand::Comes,
            lift_time: Animated::default(),
            lift_rest: Animated::default(),
            notes: Notes::default(),
            time: Fill::default(),
            buffer: Fill::default(),
            sound_level: Fill::default(),
            glass: Glass::default(),
            crown: Crown::default(),
            window_glass: Glass::default(),
            plate: Plate::default(),
            hint: Hint::default(),
            told_now: Told::default(),
            hopped: None,
            telling: None,
            left: None,
            leaving: None,
            digits: None,
            was_held: None,
            drawn: None,
            screen_is_full: false,
            small: None,
            shape: 16.0 / 9.0,
            pressed: None,
            rush: Rush::No,
            placement: None,
            skip_title: t("Skip Intro"),
            cached_times: None,
            cached_hint: None,
            previews: None,
            own_previews: None,
            asking_previews: None,
            preview: None,
            cached_names: None,
            back,
            play,
            rewind,
            forward,
            speaker,
            tracks_button,
            episodes,
            more,
            small_button,
            screen,
            whole,
            stop,
            skip,
            returns,
            returns_to: 0,
            next_glass: GlassPanel::rounded(next::RADIUS.into()).over_film(),
            next: None,
            tracks_view: None,
            folds: tracks::Folds::default(),
            fetching: None,
            others,
            again,
            televisions: None,
            cast: None,
            casts_to: None,
            silent: None,
            together,
            seat: None,
            paced: 1.0,
            sitting: None,
            opening: None,
            hearing: None,
            looking: None,
            hiding: None,
            settings,
            skips_extras,
            memory,
            told: None,
            watch,
            store,
        };
        player.refresh_next();
        player.start(window, cx);
        if !player.has_to_ask(cx) {
            player.open(window, cx);
        }
        cx.observe(&player.together, |player, _, cx| player.sit_down(cx)).detach();
        // The name on it is dimmed by a press as well.
        cx.observe(&player.back, |_, _, cx| cx.notify()).detach();
        player.sit_down(cx);
        player
    }

    /// Whether the page is still seen, or again.
    pub fn is_over_page(&self) -> bool {
        matches!(self.stand, Stand::Comes | Stand::Goes)
    }

    /// The picture fills the window. Only now things change that would be seen on the page.
    fn arrive(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.stand != Stand::Comes {
            return;
        }
        self.stand = Stand::Fills;
        self.curtain.way = Animated::at(1.0);
        // The film is dark around the edges whatever the pages are.
        let before = cx.try_global::<Theme>().copied();
        cx.set_global(Theme { appearance: Some(Appearance::Dark), ..before.unwrap_or_default() });
        self.before = before;
        cx.refresh_windows();
        self.was_windowed = !window.is_fullscreen();
        if self.settings.start_fullscreen && self.was_windowed {
            window.toggle_fullscreen();
        }
        cx.emit(Arrived);
        if self.has_to_ask(cx) {
            self.open(window, cx);
        }
        self.show_film(window);
        self.wake(cx);
    }

    /// Whether the user has to hear about torrents first.
    fn has_to_ask(&self, cx: &App) -> bool {
        self.watch.source.is_torrent() && !self.store.read(cx).backend.memory().knows_torrents
    }

    /// From here on the film is seen wherever nothing is drawn.
    fn show_film(&mut self, window: &mut Window) {
        if self.stand == Stand::Fills && self.stage == Stage::Playing && self.video.is_some() {
            window.set_background_appearance(WindowBackgroundAppearance::Transparent);
            self.hides_film = false;
        }
    }

    pub fn title(&self) -> &Rc<Title> {
        &self.watch.title
    }

    /// What the others would see too. Nobody hears of a file of the user.
    pub fn media(&self) -> Option<Media> {
        let watch = Some(&self.watch).filter(|watch| watch.has_sources() || watch.is_link)?;
        let name = &watch.title.name;
        let url = watch.source.stream.url.clone().filter(|_| watch.is_link);
        let label = watch
            .season
            .zip(watch.episode)
            .map_or_else(|| name.clone(), |(season, episode)| format!("S{season} E{episode} · {name}"));
        Some(Media {
            kind: watch.title.kind,
            id: watch.id.clone(),
            video: watch.video.clone(),
            label: Some(label),
            url,
        })
    }

    pub fn moment(&self) -> Moment {
        Moment {
            position: self.going.unwrap_or(self.position),
            length: self.length,
            is_paused: self.paused,
            is_over: self.ended,
            rate: self.paced,
            has_begun: self.stage == Stage::Playing,
            is_waiting: self.waiting || self.going.is_some(),
        }
    }

    /// Goes with the watch party for as long as there is one.
    fn sit_down(&mut self, cx: &mut Context<Self>) {
        if self.sitting.is_some() || self.together.read(cx).party.is_none() {
            return;
        }
        self.sitting = Some(cx.spawn(async move |player, cx| {
            while player.update(cx, |player, cx| player.sit(cx)).unwrap_or_default() {
                cx.background_executor().timer(FOLLOWING).await;
            }
        }));
    }

    /// Does what keeps it where the others are. Returns whether there is still a party.
    fn sit(&mut self, cx: &mut Context<Self>) -> bool {
        let backend = self.store.read(cx).backend.clone();
        if backend.party().is_none() {
            (self.seat, self.sitting) = (None, None);
            self.pace_by(self.rate);
            return false;
        }
        self.stop_casting(!self.paused, cx);
        let media = self.media();
        if let Some(before) = self.seat.take_if(|seat| media.as_ref().is_none_or(|media| media.video != seat.video())) {
            backend.leave_seat(before);
        }
        if self.seat.is_none() {
            self.seat = media.and_then(|media| backend.take_seat(media));
        }
        let now = self.moment();
        for one in self.seat.as_mut().and_then(|seat| backend.sit(seat, now)).unwrap_or_default() {
            match one {
                Do::Play | Do::Pause => {
                    if let Some(mpv) = &self.mpv {
                        mpv.set("pause", one == Do::Pause);
                    }
                }
                Do::Seek(to) => self.seek(to, true, cx),
                Do::Rate(rate) => {
                    self.rate = 1.0;
                    self.pace_by(rate);
                }
            }
        }
        true
    }

    fn pace_by(&mut self, rate: f64) {
        if std::mem::replace(&mut self.paced, rate) != rate
            && let Some(mpv) = &self.mpv
        {
            mpv.set("speed", rate);
        }
    }

    /// Goes to another episode of the same show because the others did. Returns whether it knows that one.
    pub fn follow(&mut self, media: &Media, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if media.video == self.watch.video {
            return true;
        }
        let meta = self.watch.meta.as_ref().filter(|_| media.id == self.watch.id);
        let Some(video) = meta.and_then(|meta| meta.videos.iter().find(|video| video.id == media.video).cloned())
        else {
            return false;
        };
        self.go_to(&video, window, cx);
        true
    }

    /// The film, where the app draws it itself.
    pub fn backdrop(&self) -> Option<impl IntoElement + use<>> {
        self.video.as_ref()?.backdrop()
    }

    /// Starts mpv, which waits for something to play.
    fn start(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.video = Video::new(window).inspect_err(|error| tracing::info!("no picture: {error:#}")).ok();
        if self.video.is_some() {
            self.sight = Sight::new(window, cx).inspect_err(|error| tracing::info!("dark glass: {error:#}")).ok();
        }
        let backend = self.store.read(cx).backend.clone();
        let is_anime = backend.is_anime(&self.watch.title, &self.watch.id);
        let plugin = self.sight.as_ref().and_then(Sight::plugin);
        match Mpv::start(&backend, self.video.as_ref().map(Video::id), plugin, is_anime) {
            Ok((mpv, mut news)) => {
                if let Some(video) = &self.video {
                    video.begin(&mpv, window, cx);
                }
                self.mpv = Some(mpv);
                let memory = backend.memory();
                self.set_volume(memory.volume, cx);
                self.set_muted(memory.is_muted, cx);
                (self.lifts_voices, self.passes_sound) = (memory.lifts_voices, memory.passes_sound);
                self.evens_sound = memory.evens_sound;
                (self.cuts_bars, self.fits_screen) = (memory.cuts_bars, memory.fits_screen);
                self.pauses_hidden = memory.pauses_hidden;
                if self.settings.remember_speed {
                    self.rate = f64::from(self.settings.playback_speed).clamp(RATES[0], RATES[RATES.len() - 1]);
                    self.pace_by(self.rate);
                }
                if let Some(mpv) = self.mpv.as_ref().filter(|_| self.cuts_bars) {
                    mpv.cut_bars(true);
                }
                self.hearing = Some(cx.spawn_in(window, async move |player, cx| {
                    while let Some(news) = news.next().await {
                        let hears = |player: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
                            if !player.is_about_here(&news) {
                                player.hear(news, window, cx);
                            }
                        };
                        if player.update_in(cx, hears).is_err() {
                            return;
                        }
                    }
                }));
            }
            Err(error) => {
                tracing::error!("no player: {error:#}");
                self.fail(missing(), cx);
            }
        }
    }

    /// Opens the source of what is watched, from where it was left.
    fn open(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.mpv.is_none() {
            return;
        }
        let watch = self.watch.clone();
        let backend = self.store.read(cx).backend.clone();
        if self.has_to_ask(cx) {
            self.stage = Stage::Asking;
            let gives = self.store.read(cx).backend.with_memory(|memory| memory.torrents.up.is_some());
            self.host.update(cx, |host, cx| host.present_dialog(about_torrents(gives), window, cx));
            return cx.notify();
        }
        self.trial = Some((Instant::now(), None));
        self.stage = Stage::Opening(t("Opening").into());
        self.keep_on(cx);
        self.light.go(Near::Found);
        self.speed = None;
        let (told, mut steps) = unbounded();
        let hint = watch.episode.map(|episode| EpisodeHint {
            season: watch.season,
            episode: Some(episode),
            ..EpisodeHint::default()
        });
        let preparing = backend.prepare(&watch.source, hint, move |step| {
            told.unbounded_send(step).ok();
        });
        self.opening = Some(cx.spawn_in(window, async move |player, cx| {
            let (own, mut context) = (player.clone(), cx.clone());
            let telling = async {
                while let Some(step) = steps.next().await {
                    if player.update(cx, |player, cx| player.tell(step, cx)).is_err() {
                        return;
                    }
                }
            };
            let opening = async move {
                let ready = preparing.await;
                own.update_in(&mut context, |player, window, cx| match ready {
                    Ok(Ok(ready)) => player.begin(ready, cx),
                    Ok(Err(error)) => player.give_up(error, window, cx),
                    Err(_) => {}
                })
                .ok();
            };
            // A torrent goes on telling while it plays.
            futures::future::join(telling, opening).await;
        }));
        cx.notify();
    }

    fn begin(&mut self, ready: Ready, cx: &mut Context<Self>) {
        // The others are somewhere already.
        let together = self.store.read(cx).backend.party_is_at(&self.watch.video);
        self.position = together.unwrap_or(self.position);
        let from = (self.position > 1.0).then_some(self.position);
        if let Some(mpv) = &self.mpv {
            mpv.play(&ready, from);
        }
        self.ready = Some(ready);
        self.light.go(Near::Starting);
        if !self.watch.source.is_torrent() && !self.is_quick() {
            self.stage = Stage::Opening(t("Starting").into());
        }
        self.look_around(cx);
        cx.notify();
    }

    /// Finds out about intros and subtitles, which nobody has to wait for.
    fn look_around(&mut self, cx: &mut Context<Self>) {
        if self.watch.is_fleeting {
            self.knows_offered = true;
            return;
        }
        // Nobody else hears which files the user has.
        if let Some(file) = self.watch.source.file.clone().filter(|_| self.watch.title.is_file()) {
            self.knows_offered = true;
            let backend = self.store.read(cx).backend.clone();
            let beside = backend.spawn(async move { tokio::task::spawn_blocking(move || files::beside(&file)).await });
            self.looking = Some(cx.spawn(async move |player, cx| {
                if let Ok(Ok(beside)) = beside.await {
                    player
                        .update(cx, |player, cx| {
                            player.beside = beside;
                            player.refresh_next();
                            cx.notify();
                        })
                        .ok();
                }
            }));
            return;
        }
        let backend = self.store.read(cx).backend.clone();
        let (kind, video) = (self.watch.title.kind, self.watch.video.clone());
        let segments = backend.spawn({
            let (core, video) = (backend.core.clone(), video.clone());
            async move { core.skip_segments(&video).await.unwrap_or_default() }
        });
        let subtitles = backend.spawn({
            let core = backend.core.clone();
            async move { core.subtitles(kind.name(), &video).await }
        });
        // The episodes after this one, for those that were not opened from the page of their show.
        let show = (kind == Kind::Series && self.watch.meta.is_none()).then(|| {
            let (catalog, id) = (backend.catalog.clone(), self.watch.id.clone());
            backend.spawn(async move { catalog.title(kind, &id).await })
        });
        // None of the three waits for another.
        let segments = cx.spawn(async move |player, cx| {
            let Ok(segments) = segments.await else { return };
            player
                .update(cx, |player, cx| {
                    player.found_segments = segments.into();
                    player.refresh_chapters();
                    cx.notify()
                })
                .ok();
        });
        let subtitles = cx.spawn(async move |player, cx| {
            let options = subtitles.await.unwrap_or_default();
            player
                .update(cx, |player, cx| {
                    player.knows_offered = true;
                    player.offered = options.into_iter().map(|option| (option.lang, option.url)).collect();
                    player.choose_subtitles(cx);
                })
                .ok();
        });
        self.looking = Some(cx.spawn(async move |player, cx| {
            if let Some(show) = show
                && let Ok(Ok(meta)) = show.await
            {
                player
                    .update(cx, |player, cx| {
                        Rc::make_mut(&mut player.watch).meta = Some(Rc::new(meta));
                        player.refresh_next();
                        cx.notify();
                    })
                    .ok();
            }
            let show = player.update(cx, |player, _| {
                let Watch { id, meta, .. } = &*player.watch;
                meta.as_ref().filter(|_| kind == Kind::Series).map(|meta| (id.clone(), Meta::clone(meta)))
            });
            if let Ok(Some((id, meta))) = show
                && let Ok(extras) = backend.spawn(backend.clone().extras(id, meta)).await
            {
                player
                    .update(cx, |player, cx| {
                        player.extras = extras;
                        player.refresh_next();
                        cx.notify();
                    })
                    .ok();
            }
            segments.await;
            subtitles.await;
        }));
    }

    fn tell(&mut self, step: Step, cx: &mut Context<Self>) {
        let words = match step {
            Step::Searching { .. } => t("Connecting").into(),
            Step::Metadata { .. } => t("Connected").into(),
            Step::Peers { down_bps, .. } => speed(down_bps).into(),
        };
        self.speed = Some(words);
        if self.ready.is_none() && !matches!(step, Step::Searching { .. }) {
            self.light.go(Near::Coming);
        }
        if self.stage != Stage::Playing || self.waiting {
            cx.notify();
        }
    }

    fn fail(&mut self, words: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.light.go(Near::Lost);
        self.asked_at = None;
        self.take_television_along(cx);
        self.casts_to = None;
        self.stage = Stage::Failed(words.into());
        self.keep_on(cx);
        self.hides_film = true;
        if self.stand == Stand::Fills {
            self.wake(cx);
        }
        cx.notify();
    }

    /// Plays the same from another source, or says why nothing plays.
    fn give_up(&mut self, words: impl Into<SharedString>, window: &mut Window, cx: &mut Context<Self>) {
        let words = words.into();
        let is_replaceable = self.watch.has_sources() && self.watch.source.file.is_none();
        self.failed.push(self.watch.source.clone());
        if !self.memory.tries_others || !is_replaceable || self.mpv.is_none() || self.failed.len() > OTHERS {
            return self.fail(words, cx);
        }
        tracing::info!("another source is tried: {words}");
        self.save(cx);
        let at = self.position;
        self.leave(cx);
        self.position = at;
        self.refresh_next();
        (self.retries, self.stage) = (0, Stage::Opening(t("Trying another source").into()));
        let screen = screen(window, cx);
        let (kind, video) = (self.watch.title.kind, self.watch.video.clone());
        let mut answers = self.store.read(cx).backend.find_sources(kind, &video, None, screen);
        self.opening = Some(cx.spawn_in(window, async move |player, cx| {
            let mut all = Vec::new();
            while let Some(Found { sources, is_done, .. }) = answers.next().await {
                all = sources;
                if is_done {
                    break;
                }
            }
            player
                .update_in(cx, |player, window, cx| {
                    match instead(&player.watch.source, &player.failed, &all).cloned() {
                        Some(source) => {
                            Rc::make_mut(&mut player.watch).source = source;
                            player.refresh_next();
                            player.open(window, cx);
                        }
                        None => player.fail(words, cx),
                    }
                })
                .ok();
        }));
        cx.notify();
    }

    fn hear(&mut self, news: News, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(self.stand, Stand::Ends | Stand::Goes) {
            return;
        }
        match news {
            News::Shown => {
                self.going = None;
                (self.waiting, self.stalling) = (false, None);
                if self.stage != Stage::Playing {
                    self.stage = Stage::Playing;
                    self.keep_on(cx);
                    (self.retries, self.trusts) = (0, None);
                    if let Some((_, seen @ None)) = &mut self.trial {
                        *seen = Some(Instant::now());
                    }
                    if let Some(asked) = self.asked_at.take() {
                        tracing::info!("the next episode is seen after {} ms", asked.elapsed().as_millis());
                    }
                    self.light.go(Near::Here);
                    self.show_film(window);
                    if self.stand == Stand::Fills {
                        self.wake(cx);
                    }
                    if let Some(device) = self.casts_to.take() {
                        self.cast_to(device, window, cx);
                    }
                }
                self.show_elsewhere(self.paused, cx);
            }
            News::Position(at) => {
                let before = self.position;
                // Until a jump is done, mpv still tells where the film was.
                if self.going.is_none() {
                    self.position = at;
                }
                self.ended = false;
                if (self.position - self.saved_at).abs() > SAVED_EVERY {
                    self.save(cx);
                    self.retries = 0;
                    self.learn(cx);
                }
                if self.stage == Stage::Playing {
                    self.look_ahead(window, cx);
                }
                if self.pass(before, window, cx) {
                    return;
                }
                if self.pauses_hidden && !self.paused && self.cast.is_none() && video::is_minimized(window) {
                    self.toggle(cx);
                }
                // Nobody sees more of it than that.
                if self.is_seen() && before.floor() == self.position.floor() {
                    return;
                }
                if !self.is_seen() && self.shown_offer(before) == self.shown_offer(self.position) {
                    return;
                }
            }
            News::Length(length) => {
                if self.length == length {
                    return;
                }
                self.length = length;
                self.refresh_chapters();
                self.ask_for_previews(cx);
            }
            News::Loaded(until) => {
                self.loaded = until;
                if !self.is_seen() {
                    return;
                }
                let length = self.length;
                let moved = (until == 0.0 && self.loaded_shown != 0.0)
                    || (length > 0.0 && until >= length && self.loaded_shown < length)
                    || (length > 0.0 && ((until - self.loaded_shown) / length).abs() >= 0.001);
                if !moved {
                    return;
                }
                self.loaded_shown = until;
            }
            News::Paused(paused) => self.turn(paused, cx),
            News::Waiting(true) => return self.stall(cx),
            // A jump goes on until there is a picture.
            News::Waiting(false) if self.going.is_none() => (self.waiting, self.stalling) = (false, None),
            News::Waiting(false) => return,
            News::Tracks(tracks) => {
                self.tracks = tracks;
                self.chose_second &= !self.tracks.is_empty();
                self.fetching = None;
                self.choose_subtitles(cx);
                self.choose_second(cx);
                self.shape_sound();
                self.fit_tracks(window, cx);
                let symbol = if self.shows_subtitles() { symbols::CAPTIONS_ON } else { symbols::CAPTIONS };
                self.tracks_button.update(cx, |button, cx| button.set_symbol(Some(symbol), cx));
            }
            News::Chapters(chapters) => {
                if self.chapters == chapters {
                    return;
                }
                self.chapters = chapters;
                self.refresh_chapters();
            }
            News::Rate(pace) => self.pace = Some(pace),
            News::Shape(shape) => self.reshape(shape, window, cx),
            News::Ended => {
                self.finish(cx);
                if self.settings.autoplay_next && self.goes_on {
                    return self.go_on(window, cx);
                }
                return self.close(window, cx);
            }
            News::Dropped | News::Failed(_) if self.retries < RETRIES && self.stage == Stage::Playing => {
                tracing::info!("once more: {news:?}");
                self.retries += 1;
                self.waiting = true;
                if let (Some(mpv), Some(ready)) = (&self.mpv, &self.ready) {
                    mpv.play(ready, Some(self.position));
                }
            }
            // A link may have ended since it was checked. It is no fault of its source.
            News::Dropped | News::Failed(_) if self.trusts.is_some() => {
                tracing::info!("what was lined up does not play: {news:?}");
                let (last, at) = (self.trusts.take(), self.position);
                self.leave(cx);
                self.position = at;
                self.refresh_next();
                if let Some(last) = last {
                    self.look_for(last, None, window, cx);
                }
                return;
            }
            News::Dropped => return self.give_up(t("The connection to this source was lost."), window, cx),
            News::Failed(error) => {
                tracing::info!("mpv: {error}");
                let words = if error.contains("format") || error.contains("no audio or video") {
                    t("This file is damaged, or not a film.")
                } else {
                    t("This source did not open.")
                };
                return self.give_up(words, window, cx);
            }
            // Windows doesn't show much of what is not in front.
            News::Behind if self.hurries || !window.is_window_active() => return,
            News::Behind if self.cuts_bars => {
                tracing::info!("the film falls behind, so its bars stay");
                self.cuts_bars = false;
                if let Some(mpv) = &self.mpv {
                    mpv.cut_bars(false);
                }
                return;
            }
            News::Behind => {
                tracing::info!("the film falls behind, so it is drawn with less care");
                self.hurries = true;
                if let Some(mpv) = &self.mpv {
                    mpv.hurry();
                }
                return;
            }
            News::Gone => {
                self.mpv = None;
                return self.fail(t("The player stopped."), cx);
            }
        }
        cx.notify();
    }

    /// The film stands still. Shows that, unless it goes on in a moment.
    fn stall(&mut self, cx: &mut Context<Self>) {
        if self.stalling.is_some() {
            return;
        }
        self.stalling = Some(cx.spawn(async move |player, cx| {
            cx.background_executor().timer(STALL).await;
            player
                .update(cx, |player, cx| {
                    player.waiting = true;
                    cx.notify();
                })
                .ok();
        }));
    }

    /// Keeps how it went with the source once it played for a while, and with those that were tried before it.
    fn learn(&mut self, cx: &mut Context<Self>) {
        let Some((asked, Some(seen))) = self.trial.filter(|(_, seen)| seen.is_some_and(|at| at.elapsed() > PROVES))
        else {
            return;
        };
        self.trial = None;
        let failed = std::mem::take(&mut self.failed);
        if self.watch.is_fleeting {
            return;
        }
        let (source, has_chapters) = (self.watch.source.clone(), self.chapters.len() > 1);
        // A TV fetches and decodes what it shows by itself.
        let numbers = self.mpv.as_ref().filter(|_| self.cast.is_none()).map(Mpv::numbers).unwrap_or_default();
        let is_spared = self.memory.spares_graphics;
        let backend = self.store.read(cx).backend.clone();
        backend.clone().spawn(async move {
            failed.iter().for_each(|failed| backend.trials.failed(failed));
            backend.trials.started(&source, (seen - asked).as_millis() as u64, has_chapters);
            if let (Some(format), Some(size), false) = (&numbers.format, numbers.size, is_spared) {
                backend.trials.decoded(format, size, numbers.decoder.is_some());
            }
            // A torrent is as fast as those who share it.
            if let Some(mbps) = numbers.mbps().filter(|_| !source.is_torrent() && source.file.is_none()) {
                backend.trials.measured(mbps);
            }
        });
    }

    /// All of it was seen.
    fn finish(&mut self, cx: &mut Context<Self>) {
        self.ended = true;
        self.position = self.length;
        self.save(cx);
    }

    /// To what comes next, by itself.
    fn go_on(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let most = self.settings.still_watching_after;
        if most > 0 && self.unwatched + 1 >= most && self.seat.is_none() {
            return self.ask_if_there(window, cx);
        }
        self.unwatched += 1;
        self.go(Way::Next, window, cx);
    }

    /// Skips what the user never wants to see, as the film gets there by itself. Returns whether it is over with that.
    fn pass(&mut self, before: f64, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let skips_recaps = self.settings.auto_skip_recaps.unwrap_or(self.settings.auto_skip);
        if self.seat.is_some() || self.going.is_some() || self.position - before > 2.0 {
            return false;
        }
        let recap = self.segments.recap.filter(|_| skips_recaps);
        let intro = self.segments.intro.filter(|_| self.settings.auto_skip);
        if let Some(end) = past(recap, intro, before, self.position) {
            self.seek(end, true, cx);
        }
        let outro = self.segments.outro.filter(|_| self.memory.skips_credits);
        let Some((_, end)) = outro.filter(|(start, _)| before < *start && self.position >= *start) else {
            return false;
        };
        match after_credits(end, self.length) {
            Some(to) => self.seek(to, true, cx),
            None if self.settings.autoplay_next && self.goes_on => {
                if let Some(mpv) = &self.mpv {
                    mpv.set("pause", true);
                }
                self.finish(cx);
                self.go_on(window, cx);
                return true;
            }
            None => {}
        }
        false
    }

    /// What the button above the timeline would do at a time.
    fn offer(&self, at: f64) -> Option<Offer> {
        let timing = (self.settings.next_up_timing == "end").then_some(self.memory.offers_next.into());
        offer(&self.segments, self.length, self.goes_on, timing, at).filter(|_| self.stage == Stage::Playing)
    }

    /// Nobody moved the mouse through some episodes, so maybe nobody is there.
    fn ask_if_there(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let dialog = Dialog {
            title: t("Are you still watching?").into(),
            message: say!("The next episode of “{}” is ready.", self.watch.title.name).into(),
            actions: vec![
                DialogAction::new(AWAY, t("Stop")).cancels(),
                DialogAction::new(THERE, t("Keep Watching")).preferred(),
            ],
            ..Dialog::default()
        };
        if self.is_small() && f32::from(window.viewport_size().height) < ASKS {
            self.grow(Then::GoOn, window, cx);
        }
        self.host.update(cx, |host, cx| host.present_dialog(dialog, window, cx));
        cx.notify();
    }

    /// The same, as long as it is seen. It goes after a while, and is back with everything else.
    fn shown_offer(&self, at: f64) -> Option<Offer> {
        self.offer(at).filter(|offer| match *offer {
            Offer::Skip { from, .. } => self.is_awake || at - from < OFFERED,
            Offer::Next { from } => self.is_awake || at - from < OFFERED || self.length - at < AGAIN,
        })
    }

    fn refresh_next(&mut self) {
        let next = self.beside(Way::Next);
        self.has_next = next.is_some();
        self.goes_on = match (next, &self.watch.source.file) {
            (Some(Beside::File(next)), Some(own)) => files::is_series(own, &next),
            (next, _) => next.is_some(),
        };
    }

    fn refresh_chapters(&mut self) {
        self.segments = Segments::of_chapters(&self.chapters, self.length).or(self.found_segments);
        let length = self.length.max(1.0);
        self.chapter_marks =
            self.chapters.iter().map(|chapter| chapter.at / length).filter(|at| (0.004..0.996).contains(at)).collect();
    }

    fn skip(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.offer(self.position) {
            Some(Offer::Skip { to, .. }) => self.seek(to, true, cx),
            Some(Offer::Next { .. }) => self.go(Way::Next, window, cx),
            None => {}
        }
    }

    fn beside(&self, way: Way) -> Option<Beside> {
        if let Some(file) = &self.beside[way as usize] {
            return Some(Beside::File(file.clone()));
        }
        let (meta, now) = (self.watch.meta.as_deref()?, self.watch.video.as_str());
        let video = match way {
            Way::Next if self.skips_extras => next_of_story(meta, now, &self.extras),
            Way::Next => library::next_video(meta, now),
            Way::Back => library::previous_video(meta, now),
        };
        // What is not out yet cannot follow.
        let video = video.filter(|video| way == Way::Back || crate::episodes::until(video).is_none());
        video.cloned().map(Beside::Episode)
    }

    fn go(&mut self, way: Way, window: &mut Window, cx: &mut Context<Self>) {
        match self.beside(way) {
            Some(Beside::Episode(video)) => self.go_to(&video, window, cx),
            Some(Beside::File(file)) => {
                self.save(cx);
                self.leave(cx);
                let watch = Watch::file(&file);
                self.position = self.left_at(&watch.id, &watch.video, cx);
                self.watch = Rc::new(watch);
                self.cached_names = None;
                self.refresh_next();
                self.open(window, cx);
            }
            None => {}
        }
    }

    /// Plays another episode, from a source like this one if there is one.
    fn go_to(&mut self, video: &title::Video, window: &mut Window, cx: &mut Context<Self>) {
        self.save(cx);
        self.asked_at = Some(Instant::now());
        let last = self.watch.source.clone();
        let watch = Watch {
            video: video.id.clone(),
            season: Some(video.season),
            episode: Some(video.episode),
            episode_title: Some(video.title.clone()).filter(|title| !title.is_empty()),
            from: None,
            ..Watch::clone(&self.watch)
        };
        let coming = self.ahead.take().and_then(|ahead| ahead.about(&video.id));
        let found = match self.store.read(cx).backend.downloaded(&video.id) {
            Some(own) => Some(Some(own.into())),
            None => coming.as_ref().and_then(ahead::answer),
        };
        // The film goes on until its picture is over it. Behind that mpv goes on to the next one.
        let is_ready = matches!(&found, Some(Some(found)) if Following::film(found).is_some());
        if self.stage == Stage::Playing && is_ready {
            if let Some(mpv) = &self.mpv {
                mpv.hush();
            }
            self.let_go_of_film(cx);
        } else {
            self.leave(cx);
        }
        self.position = self.left_at(&self.watch.id, &video.id, cx);
        self.watch = Rc::new(watch);
        self.cached_names = None;
        self.refresh_next();
        self.failed.clear();
        match found {
            Some(Some(found)) => self.take(found, last, window, cx),
            // Nothing was found a while ago. By now there may be something.
            Some(None) => self.look_for(last, None, window, cx),
            None => self.look_for(last, coming, window, cx),
        }
    }

    /// Plays what was found ahead. If nobody has to wait for it, nothing is said about it.
    fn take(&mut self, found: Following, last: Source, window: &mut Window, cx: &mut Context<Self>) {
        let film = found.film().cloned();
        Rc::make_mut(&mut self.watch).source = found.source;
        self.refresh_next();
        let Some(film) = film.filter(|_| self.mpv.is_some()) else { return self.open(window, cx) };
        self.trusts = Some(last);
        self.trial = Some((Instant::now(), None));
        if self.stage == Stage::Playing {
            self.stage = Stage::Opening(SharedString::default());
        }
        self.keep_on(cx);
        let covers = if self.veil.value > 0.998 { Duration::ZERO } else { COVERS };
        self.opening = Some(cx.spawn(async move |player, cx| {
            cx.background_executor().timer(covers).await;
            if player.update(cx, |player, cx| player.begin(film.into(), cx)).is_err() {
                return;
            }
            cx.background_executor().timer(QUIET).await;
            player
                .update(cx, |player, cx| {
                    if player.is_quick() {
                        player.stage = Stage::Opening(t("Starting").into());
                        player.light.restart(Near::Starting);
                        cx.notify();
                    }
                })
                .ok();
        }));
        cx.notify();
    }

    /// Whether another episode begins that should be there in a moment.
    fn is_quick(&self) -> bool {
        matches!(&self.stage, Stage::Opening(words) if words.is_empty())
    }

    /// Looks for a source like `last` for what is watched now. Something may be `coming` already.
    fn look_for(&mut self, last: Source, coming: Option<Coming>, window: &mut Window, cx: &mut Context<Self>) {
        self.stage = Stage::Opening(t("Looking for the episode").into());
        self.light.restart(Near::Sought);
        let (kind, video) = (self.watch.title.kind, self.watch.video.clone());
        let (screen, keeps) = (screen(window, cx), self.memory.keeps_release);
        let backend = self.store.read(cx).backend.clone();
        self.opening = Some(cx.spawn_in(window, async move |player, cx| {
            if let Some(coming) = coming
                && let Ok(Some(found)) = coming.await
            {
                player.update_in(cx, |player, window, cx| player.take(found, last, window, cx)).ok();
                return;
            }
            let mut answers = backend.find_sources(kind, &video, None, screen);
            let chosen = first_following(&last, keeps, &mut answers).await;
            player
                .update_in(cx, |player, window, cx| match chosen {
                    Some((source, _)) => {
                        Rc::make_mut(&mut player.watch).source = source;
                        player.refresh_next();
                        player.open(window, cx);
                    }
                    None => player.fail(t("There is no source for this episode yet."), cx),
                })
                .ok();
        }));
        cx.notify();
    }

    /// Takes the file away that is played, so that another one can take its place.
    fn leave(&mut self, cx: &mut Context<Self>) {
        if let Some(mpv) = &self.mpv {
            mpv.stop();
        }
        self.let_go_of_film(cx);
        self.light.restart(Near::Found);
    }

    /// Forgets the film, and has its picture cover it.
    fn let_go_of_film(&mut self, cx: &mut Context<Self>) {
        self.take_television_along(cx);
        self.ready = None;
        self.reset(cx);
        self.hides_film = true;
    }

    /// Where somebody stopped in an episode, or its beginning.
    fn left_at(&self, id: &str, video: &str, cx: &App) -> f64 {
        let left = self.store.read(cx).backend.left_at(id, video);
        left.filter(|_| self.settings.resume_playback).unwrap_or(0.0)
    }

    fn show_episodes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(meta) = self.watch.meta.clone() else { return };
        let (store, host, watch) = (self.store.clone(), self.host.clone(), self.watch.clone());
        let extras = self.extras.clone();
        self.save(cx);
        let episodes = cx.new(|cx| {
            Episodes::new(watch.title.clone(), meta, &watch.id, extras, watch.video.clone(), store, host, window, cx)
        });
        cx.subscribe_in(&episodes, window, |player, _, event: &EpisodesEvent, window, cx| {
            player.host.update(cx, |host, cx| host.dismiss(cx));
            match event {
                EpisodesEvent::Chosen(video) if video.id != player.watch.video => player.go_to(video, window, cx),
                EpisodesEvent::Chosen(_) | EpisodesEvent::Close => {}
            }
        })
        .detach();
        let sheet = sheet(episodes.clone(), t("Episodes"), episodes.focus_handle(cx), Zoom::in_place(), window);
        self.host.update(cx, |host, cx| host.present_sheet(sheet, window, cx));
    }

    /// Shows where else this can be played from. The film goes on until something is chosen, which may go on a TV.
    fn show_sources(&mut self, on: Option<Device>, window: &mut Window, cx: &mut Context<Self>) {
        let (title, line) = self.names();
        let wanted = Wanted {
            kind: self.watch.title.kind,
            video: self.watch.video.clone(),
            name: line.unwrap_or(title),
            runtime: Some(self.length).filter(|length| *length > 0.0),
            picks: false,
            saves: false,
        };
        let (store, host) = (self.store.clone(), self.host.clone());
        let sources = cx.new(|cx| Sources::new(wanted, store, host, window, cx));
        cx.subscribe_in(&sources, window, move |player, _, event: &SourcesEvent, window, cx| {
            player.host.update(cx, |host, cx| host.dismiss(cx));
            if let SourcesEvent::Save(source) = event {
                let watch = Watch { source: source.clone(), ..Watch::clone(&player.watch) };
                downloads::start(&watch, &player.store, &player.host, window, cx);
            }
            if let SourcesEvent::Chosen(source) = event {
                let at = player.position;
                player.save(cx);
                player.leave(cx);
                player.casts_to = on.clone().or(player.casts_to.take());
                player.position = at;
                player.failed.clear();
                Rc::make_mut(&mut player.watch).source = source.clone();
                player.refresh_next();
                player.open(window, cx);
            }
        })
        .detach();
        let sheet = sheet(sources.clone(), t("Sources"), sources.focus_handle(cx), Zoom::in_place(), window);
        self.host.update(cx, |host, cx| host.present_sheet(sheet, window, cx));
    }

    fn set_rate(&mut self, rate: f64, cx: &mut Context<Self>) {
        self.rate = rate;
        self.pace_by(rate);
        // In a party it is the others who set it.
        if self.settings.remember_speed && self.seat.is_none() {
            let kept = self.store.read(cx).backend.change_settings(|settings| settings.playback_speed = rate as f32);
            if let Err(error) = kept {
                tracing::error!("the speed was not kept: {error:#}");
            }
        }
        cx.notify();
    }

    /// What is wanted less often than the buttons.
    fn more_menu(&self) -> Menu {
        let rates = RATES.map(|rate| MenuItem::new(format!("rate {rate}"), rate_name(rate)).checked(rate == self.rate));
        let speed = MenuItem::new("speed", t("Speed"))
            .symbol(symbols::SPEED)
            .subtitle(rate_name(self.rate))
            .submenu(Menu::new().section(rates));
        let fill = MenuItem::new("fill", t("Fill the Window")).symbol(symbols::FULLSCREEN).checked(self.fills);
        let bars = MenuItem::new("bars", t("Crop Black Bars")).symbol(symbols::CROP).checked(self.cuts_bars);
        let sources = MenuItem::new("sources", t("Change Source")).symbol(symbols::STACK);
        let parts = self.chapters.iter().enumerate().filter_map(|(index, chapter)| {
            let ends = self.chapters.get(index + 1).map_or(f64::INFINITY, |next| next.at);
            let name = chapter.name.clone()?;
            let is_now = (chapter.at..ends).contains(&self.position);
            Some(MenuItem::new(format!("chapter {index}"), name).subtitle(clock(chapter.at)).checked(is_now))
        });
        let parts: Vec<_> = parts.collect();
        let chapters = (parts.len() > 1).then(|| {
            MenuItem::new("chapters", t("Chapters")).symbol(symbols::LIST).submenu(Menu::new().section(parts))
        });
        // These are about the film here, which stands still while it is on a TV.
        let here = [speed, fill, bars].into_iter().filter(|_| self.cast.is_none());
        let menu = Menu::new().section(chapters.into_iter().chain(here));
        let cast = self.cast_item();
        match self.watch.is_link {
            true => menu.section([crate::party::item(), cast]),
            false if self.watch.has_sources() => menu.section([crate::party::item(), cast, sources]),
            false if self.watch.is_fleeting => menu,
            false => menu.section([cast]),
        }
    }

    /// Asks for pictures for the timeline once it is known how long the film is.
    fn ask_for_previews(&mut self, cx: &mut Context<Self>) {
        let video = self.watch.video.clone();
        if self.asking_previews.is_some() || self.length < 10.0 {
            return;
        }
        if !video.starts_with("tt") {
            self.previews = Some(Previews::default());
            return;
        }
        let backend = self.store.read(cx).backend.clone();
        let asking = backend.spawn(backend.clone().previews(video, self.length));
        self.asking_previews = Some(cx.spawn(async move |player, cx| {
            let previews = asking.await.unwrap_or_default();
            player
                .update(cx, |player, cx| {
                    player.previews = Some(previews);
                    cx.notify();
                })
                .ok();
        }));
    }

    /// The picture for a part of the film. While another sheet comes, it is the one that was there before.
    fn preview_at(&mut self, part: f64, cx: &mut Context<Self>) {
        let Some(previews) = &self.previews else { return };
        let Some(preview) = previews.at(part * self.length) else {
            self.own_preview_at(part * self.length, cx);
            return;
        };
        let shown = self.store.update(cx, |store, cx| store.picture(&preview.sheet, Fit::Whole, cx));
        if let Some(sheet) = shown.data() {
            self.preview = Some((sheet.clone(), preview.place));
        }
    }

    /// The same from the film itself. They never take from a film what it needs to play on.
    fn own_preview_at(&mut self, second: f64, cx: &mut Context<Self>) {
        if self.own_previews.is_none() {
            let Some(ready) = self.ready.as_ref().filter(|_| !self.watch.is_fleeting || self.watch.is_link) else {
                return;
            };
            let ahead = self.loaded - self.position;
            if !ready.is_file() && ahead < AHEAD.min(self.length - self.position - 1.0) {
                return;
            }
            let backend = self.store.read(cx).backend.clone();
            let own = backend.stills(ready).ok_or(()).map(|(asks, mut made)| {
                let taking = cx.spawn(async move |player, cx| {
                    while let Some(still) = made.next().await {
                        let taken = player.update(cx, |player, cx| {
                            if let Some(Ok((own, _))) = &mut player.own_previews {
                                own.take(still);
                                cx.notify();
                            }
                        });
                        if taken.is_err() {
                            return;
                        }
                    }
                    let ended = |player: &mut Self, cx: &mut Context<Self>| {
                        (player.own_previews, player.preview) = (Some(Err(())), None);
                        cx.notify();
                    };
                    player.update(cx, ended).ok();
                });
                (Own::new(asks, self.length), taking)
            });
            self.own_previews = Some(own);
        }
        if let Some(Ok((own, _))) = &mut self.own_previews
            && let Some(still) = own.at(second)
        {
            self.preview = Some(still);
        }
    }

    /// Forgets all that belongs to one file.
    fn reset(&mut self, cx: &mut Context<Self>) {
        if self.placement.take().is_some()
            && let Some(mpv) = &self.mpv
        {
            mpv.place(|placing| placing.hides = false);
        }
        (self.position, self.length, self.loaded, self.loaded_shown, self.saved_at, self.delay) =
            (0.0, 0.0, 0.0, 0.0, 0.0, 0.0);
        (self.waiting, self.stalling, self.ended, self.chose_subtitles, self.chose_second) =
            (false, None, false, false, false);
        (self.going, self.speed, self.knows_offered) = (None, None, false);
        self.slow_down(cx);
        self.tracks.clear();
        self.chapters.clear();
        self.chapter_marks = Rc::from([]);
        self.cached_times = None;
        self.cached_hint = None;
        (self.previews, self.asking_previews, self.own_previews, self.preview) = (None, None, None, None);
        (self.left, self.leaving, self.next, self.fetching) = (None, None, None, None);
        self.cached_names = None;
        self.offered.clear();
        (self.segments, self.found_segments) = Default::default();
        self.beside = [None, None];
        (self.ahead, self.trusts) = (None, None);
        self.has_next = false;
        self.goes_on = false;
    }

    /// Turns on the subtitles the user wants, from the film or from an add-on. Until the add-ons have answered, mpv
    /// shows what is nearest to that.
    fn choose_subtitles(&mut self, cx: &mut Context<Self>) {
        let first = self.settings.subtitle_language.as_str();
        if self.chose_subtitles || self.tracks.is_empty() || first.is_empty() {
            return;
        }
        let shows = self.tracks.iter().find(|track| track.kind == TrackKind::Subtitles && track.is_on);
        if self.own_subtitles.is_some_and(|wants| wants == shows.is_some()) {
            self.chose_subtitles = true;
            return;
        }
        let offered: Vec<_> = self.offered.iter().map(|(language, _)| language.as_str()).collect();
        let wishes = Wishes {
            languages: [first, &self.memory.fallback_subtitles],
            only_foreign: self.settings.subtitle_mode == "foreign",
            hides_sounds: self.memory.hides_sounds,
        };
        // If one from an add-on would be the best, it matters what they have.
        let waits = matches!(choose(&self.tracks, &[first], wishes), Some(Choice::Offered(_)));
        if waits && !self.knows_offered {
            return;
        }
        let choice = choose(&self.tracks, &offered, wishes);
        self.chose_subtitles = true;
        let shown = shows.map(|track| track.id);
        match (choice, &self.mpv) {
            (Some(Choice::Track(id)), Some(mpv)) if shown != Some(id) => mpv.choose(TrackKind::Subtitles, Some(id)),
            (Some(Choice::Nothing), Some(mpv)) if shown.is_some() => mpv.choose(TrackKind::Subtitles, None),
            (Some(Choice::Offered(index)), _) => {
                let (language, url) = &self.offered[index];
                self.fetch_subtitles(url, language, cx);
            }
            _ => {}
        }
    }

    /// Shows a second language above the picture, if the user wanted that with the film before.
    fn choose_second(&mut self, cx: &App) {
        // It is never there alone.
        if self.chose_second || !self.shows_subtitles() || self.tracks.iter().any(|track| track.is_second) {
            return;
        }
        let Some(wanted) = self.store.read(cx).backend.memory().second_subtitles else { return };
        let is_wanted = |track: &&Track| {
            let speaks = track.language.as_deref().is_some_and(|code| languages::is_same(code, &wanted));
            track.kind == TrackKind::Subtitles && !track.is_on && speaks
        };
        if let (Some(mpv), Some(track)) = (&self.mpv, self.tracks.iter().find(is_wanted)) {
            mpv.choose_second(Some(track.id));
            self.chose_second = true;
        }
    }

    /// Makes voices louder, and all of it about as loud, if the user wants that and as it suits the sound that is on.
    fn shape_sound(&mut self) {
        let sound = self.tracks.iter().find(|track| track.kind == TrackKind::Sound && track.is_on);
        let channels =
            sound.filter(|_| self.lifts_voices && !self.passes_sound).map(|sound| sound.channels.unwrap_or(2));
        let shaped = (channels, self.evens_sound && !self.passes_sound);
        if let Some(mpv) = self.mpv.as_ref().filter(|_| self.shaped != shaped) {
            mpv.shape_sound(shaped.0, shaped.1);
            self.shaped = shaped;
        }
    }

    /// Changes the screen for the film in full screen, and back again. Windows hear of it, so it happens elsewhere.
    fn fit_screen(&mut self, window: &Window, cx: &mut Context<Self>) {
        // Between two films it stays as it is.
        if self.stage != Stage::Playing && window.is_fullscreen() {
            return;
        }
        let wanted = self.pace.filter(|_| self.fits_screen && window.is_fullscreen());
        let Some(video) = self.video.as_ref().filter(|_| self.fitted != wanted) else { return };
        self.fitted = wanted;
        match wanted {
            Some(film) => {
                let answer = self.screen_for.get_or_insert_with(Screen::new).fit(video.id(), film);
                self.pacing = Some(cx.spawn(async move |player, cx| {
                    let fits = answer.await.unwrap_or(false);
                    player
                        .update(cx, |player, _| {
                            if let Some(mpv) = player.mpv.as_ref().filter(|_| !player.passes_sound) {
                                mpv.keep_pace(fits);
                            }
                        })
                        .ok();
                }));
            }
            None => {
                self.pacing = None;
                self.screen_for.iter().for_each(Screen::restore);
                self.mpv.iter().for_each(|mpv| mpv.keep_pace(false));
            }
        }
    }

    /// Shows subtitles from an add-on, in time with the film if that can be told.
    fn fetch_subtitles(&self, url: &str, language: &str, cx: &mut Context<Self>) {
        let Some(ready) = &self.ready else { return };
        let backend = self.store.read(cx).backend.clone();
        let coming = backend.spawn(backend.clone().subtitles(url.to_owned(), ready.film.clone()));
        let (language, video) = (language.to_owned(), self.watch.video.clone());
        cx.spawn(async move |player, cx| {
            let fetched = coming.await.ok().flatten();
            player
                .update(cx, |player, cx| match (&player.mpv, fetched) {
                    _ if player.watch.video != video => {}
                    (Some(mpv), Some(fetched)) => mpv.add_subtitles(&fetched, &language),
                    _ => {
                        player.fetching = None;
                        cx.notify();
                    }
                })
                .ok();
        })
        .detach();
    }

    /// Shows subtitles from this computer. Returns whether there are any among the files.
    pub fn add_subtitles(&mut self, paths: &[PathBuf]) -> bool {
        let mut own = paths.iter().filter(|path| files::is_subtitles(path)).peekable();
        let is_any = own.peek().is_some();
        if let Some(mpv) = &self.mpv {
            own.for_each(|path| mpv.add_subtitle_file(path));
        }
        self.chose_subtitles |= is_any;
        is_any
    }

    /// Keeps how loud it is, and how far the film is.
    pub fn save(&mut self, cx: &App) {
        self.refresh_next();
        // A TV is as loud as it is. That is not kept.
        let (volume, is_muted) = self.cast.as_ref().map_or((self.volume, self.is_muted), |cast| cast.sound);
        self.store.read(cx).backend.remember(|memory| (memory.volume, memory.is_muted) = (volume, is_muted));
        self.saved_at = self.position;
        if self.watch.is_fleeting || self.stage != Stage::Playing || self.length < 60.0 || self.position < 5.0 {
            return;
        }
        let Watch { title, id, video, season, episode, episode_title, source, .. } = &*self.watch;
        let progress = Progress {
            meta_id: id.clone(),
            video_id: video.clone(),
            ty: title.kind.name().to_owned(),
            name: title.name.clone(),
            background: title.wide.first().cloned(),
            poster: None,
            season: *season,
            episode: *episode,
            episode_title: episode_title.clone(),
            stream: Some(source.stream.clone()),
            position: self.position,
            duration: self.length,
            updated_at: 0,
        };
        let backend = &self.store.read(cx).backend;
        backend.keep_place(progress);
        let is_seen = self.position / self.length >= self.settings.watched_fraction();
        if is_seen && self.told.replace(video.clone()).as_ref() != Some(video) {
            backend.tell_seen(title, id, vec![video.clone()]);
            backend.trials.played_through(source);
        }
    }

    /// Shows elsewhere what plays.
    fn show_elsewhere(&self, is_paused: bool, cx: &App) {
        let Watch { title, id, video, season, episode, episode_title, is_fleeting, .. } = &*self.watch;
        // Of what was seen to its end they hear that instead.
        if *is_fleeting || is_paused && self.told.as_ref() == Some(video) {
            return;
        }
        self.store.read(cx).backend.show(Some(&Playing {
            title: title.name.clone(),
            id: id.clone(),
            episode: season.zip(*episode).map(|(season, episode)| [season, episode]),
            episode_title: episode_title.clone(),
            art: title.wide.first().cloned(),
            position: self.position,
            length: self.length,
            is_paused,
            is_file: title.is_file(),
        }));
    }

    pub fn is_link(&self) -> bool {
        self.watch.is_link
    }

    /// What was on: its title, what that is kept by, and the film or the episode.
    pub fn shown(&self) -> Option<(Rc<Title>, String, String)> {
        let watch = Some(&self.watch).filter(|watch| !watch.is_fleeting && !watch.title.is_file())?;
        Some((watch.title.clone(), watch.id.clone(), watch.video.clone()))
    }

    /// Goes to the list of sources, which is no place for a card to come back to.
    fn seek_others(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.wants_others = true;
        self.curtain.end(cx);
        self.close(window, cx);
    }

    /// What the film needs, once it plays.
    pub fn film_numbers(&self) -> Option<costs::Film> {
        let mpv = self.mpv.as_ref().filter(|_| self.stage == Stage::Playing)?;
        Some(costs::Film {
            numbers: mpv.numbers(),
            memory: mpv.memory(),
            rate: self.pace,
            ahead: (self.loaded - self.position).max(0.0),
        })
    }

    pub fn covers_corner(&self) -> f32 {
        self.curtain.covers_corner()
    }

    /// Goes back to where it came from. The film goes below its picture before that.
    pub fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_small() {
            return self.grow(Then::Close, window, cx);
        }
        match self.stand {
            Stand::Fills if self.stage == Stage::Playing && self.veil.value < 1.0 => {
                self.save(cx);
                if let Some(mpv) = &self.mpv {
                    mpv.set("pause", true);
                }
                self.is_awake = false;
                self.hiding = None;
                self.stand = Stand::Ends;
                self.hides_film = true;
                cx.notify();
            }
            Stand::Comes | Stand::Fills => self.end(window, cx),
            Stand::Ends | Stand::Goes => {}
        }
    }

    /// Lets go of the film and of all it changed. Its picture is still there, and goes back.
    pub fn end(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.stand == Stand::Goes {
            return;
        }
        self.grow(Then::Close, window, cx);
        self.stand = Stand::Goes;
        self.veil = Animated::at(1.0);
        self.is_awake = false;
        self.hiding = None;
        self.seen = Animated::default();
        self.curtain.leave();
        let failed = matches!(self.stage, Stage::Failed(_) | Stage::Asking);
        self.save(cx);
        if self.stage == Stage::Playing {
            self.show_elsewhere(true, cx);
        }
        (self.cast, self.casts_to, self.televisions) = (None, None, None);
        self.store.read(cx).backend.show(None);
        self.sitting = None;
        if let Some(seat) = self.seat.take() {
            self.store.read(cx).backend.leave_seat(seat);
        }
        window.set_background_appearance(WindowBackgroundAppearance::Opaque);
        if self.was_windowed && window.is_fullscreen() && !tv::is_on(cx) {
            window.toggle_fullscreen();
        }
        if let Some(before) = self.before.take() {
            cx.set_global(before);
            cx.refresh_windows();
        }
        let backend = self.store.read(cx).backend.clone();
        backend.torrents.cancel();
        // mpv goes before the window it draws into.
        (self.opening, self.hearing, self.looking) = (None, None, None);
        // The screen is as before once nobody holds it.
        (self.screen_for, self.pacing, self.keeps_on) = (None, None, None);
        (self.mpv, self.ahead) = (None, None);
        if let Some(sight) = self.sight.take() {
            sight.end(window);
        }
        self.video = None;
        self.ready = None;
        self.store.update(cx, |store, cx| {
            store.refresh_own(cx);
            store.schedule_heap_purge(cx);
        });
        cx.emit(Closed { failed, wants_others: self.wants_others });
    }

    /// The button turns at once, and not only when mpv says so.
    fn toggle(&mut self, cx: &mut Context<Self>) {
        self.wake(cx);
        if let Some(mpv) = self.mpv.as_ref().filter(|_| self.stage == Stage::Playing) {
            match &self.cast {
                Some(cast) => cast.tell(if self.paused { Command::Play } else { Command::Pause }),
                None => mpv.set("pause", !self.paused),
            }
            self.turn(!self.paused, cx);
        }
    }

    /// Nobody touches anything during a film, so the screen would go dark. Between two episodes as well.
    fn keep_on(&mut self, cx: &App) {
        let is_going = !self.paused && matches!(self.stage, Stage::Opening(_) | Stage::Playing);
        if !is_going {
            self.keeps_on = None;
        } else if self.keeps_on.is_none() {
            self.keeps_on = Some(cx.prevent_idle_sleep("A film is playing"));
        }
    }

    fn turn(&mut self, paused: bool, cx: &mut Context<Self>) {
        if self.paused == paused {
            return;
        }
        self.paused = paused;
        self.keep_on(cx);
        let now = self.moment();
        if let Some(seat) = &mut self.seat {
            self.store.read(cx).backend.turned(seat, now);
        }
        let (symbol, name) = if paused { (symbols::PLAY, t("Play")) } else { (symbols::PAUSE, t("Pause")) };
        self.play.update(cx, |play, cx| {
            play.set_symbol(Some(symbol), cx);
            play.set_accessibility_label(name, cx);
        });
        if self.stage == Stage::Playing {
            if paused {
                self.save(cx);
            }
            self.show_elsewhere(paused, cx);
        }
        self.wake(cx);
        if !paused && self.stage == Stage::Playing {
            self.hide_soon(cx);
        }
    }

    fn toggle_fullscreen(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_small() {
            return self.grow(Then::FillScreen, window, cx);
        }
        window.toggle_fullscreen();
        self.was_windowed = true;
        cx.notify();
    }

    fn seek(&mut self, to: f64, is_exact: bool, cx: &mut Context<Self>) {
        if self.move_to(to, is_exact, cx) {
            self.show(false, cx);
        }
    }

    /// Goes there without showing what steers the film. It is false if nothing plays.
    fn move_to(&mut self, to: f64, is_exact: bool, cx: &mut Context<Self>) -> bool {
        let Some(mpv) = self.mpv.as_ref().filter(|_| self.stage == Stage::Playing) else { return false };
        let to = to.clamp(0.0, (self.length - 1.0).max(0.0));
        match &mut self.cast {
            Some(cast) => cast.seek(to),
            None => mpv.seek(to, is_exact),
        }
        self.position = to;
        self.going = Some(to);
        let now = self.moment();
        if let Some(seat) = &mut self.seat {
            self.store.read(cx).backend.moved(seat, now);
        }
        self.jumped = Some(cx.background_executor().now());
        self.stall(cx);
        true
    }

    /// Goes so far that somebody may want to come back, and offers that for a moment.
    fn travel(&mut self, from: f64, to: f64, cx: &mut Context<Self>) {
        self.seek(to, true, cx);
        if (to - from).abs() < FAR || self.seat.is_some() {
            return;
        }
        // Of several ways in a row it is the beginning of the first.
        self.left.get_or_insert(from);
        self.leaving = Some(cx.spawn(async move |player, cx| {
            cx.background_executor().timer(RETURNS).await;
            player
                .update(cx, |player, cx| {
                    player.left = None;
                    cx.notify();
                })
                .ok();
        }));
    }

    fn jump(&mut self, by: f64, cx: &mut Context<Self>) {
        self.seek(self.going.unwrap_or(self.position) + by, true, cx);
    }

    /// The same with a key or the wheel, which only says at the top how far it went.
    fn hop(&mut self, by: f64, cx: &mut Context<Self>) {
        if self.is_small() {
            return self.jump(by, cx);
        }
        let from = self.going.unwrap_or(self.position);
        if !self.move_to(from + by, true, cx) {
            return;
        }
        let now = cx.background_executor().now();
        let before = self.hopped.filter(|(at, _)| now.saturating_duration_since(*at) < TOLD);
        let far = hopped(before.map(|(_, far)| far), by, self.position - from);
        self.hopped = Some((now, far));
        let symbol = if by < 0.0 { symbols::EARLIER } else { symbols::LATER };
        self.show_told(What::Words(symbol, distance(by, far).into()), cx);
        cx.notify();
    }

    /// Some TVs only change it with their own remote.
    fn is_loud_elsewhere(&mut self, cx: &mut Context<Self>) -> bool {
        let is_so = self.cast.as_ref().is_some_and(|cast| !cast.has_volume());
        if is_so {
            self.show_told(What::Words(Symbol::SPEAKER, t("Change the volume on the TV").into()), cx);
        }
        is_so
    }

    fn set_volume(&mut self, volume: f64, cx: &mut Context<Self>) {
        if self.is_loud_elsewhere(cx) {
            return;
        }
        self.volume = volume.clamp(0.0, 1.0);
        if let Some(cast) = &self.cast {
            cast.tell(Command::Volume(self.volume));
        } else if let Some(mpv) = &self.mpv {
            // mpv's volume is a cube already, as ears want it.
            mpv.set("volume", (self.volume * 100.0).round());
        }
        self.set_muted(false, cx);
    }

    fn set_muted(&mut self, muted: bool, cx: &mut Context<Self>) {
        if self.is_loud_elsewhere(cx) {
            return;
        }
        let was_muted = std::mem::replace(&mut self.is_muted, muted);
        if let Some(cast) = &self.cast {
            if was_muted != muted {
                cast.tell(Command::Mute(muted));
            }
        } else if let Some(mpv) = &self.mpv {
            mpv.set("mute", muted);
        }
        let (symbol, level) = self.turn_speaker(cx);
        if self.hint.of() != Some(Part::Volume) {
            self.show_told(What::Level(symbol, level), cx);
        }
        cx.notify();
    }

    /// Has its button show how loud it is.
    fn turn_speaker(&self, cx: &mut Context<Self>) -> (Symbol, f64) {
        let level = if self.is_muted { 0.0 } else { self.volume };
        let symbol = match level {
            0.0 => symbols::MUTED,
            ..0.4 => Symbol::SPEAKER_LOW,
            _ => Symbol::SPEAKER,
        };
        let name = if self.is_muted { t("Unmute") } else { t("Mute") };
        self.speaker.update(cx, |speaker, cx| {
            speaker.set_symbol(Some(symbol), cx);
            speaker.set_accessibility_label(name, cx);
        });
        (symbol, level)
    }

    /// Says at the top what a key just changed. Nothing else comes for that.
    fn show_told(&mut self, what: What, cx: &mut Context<Self>) {
        self.show_told_for(what, TOLD, cx);
    }

    fn show_told_for(&mut self, what: What, time: Duration, cx: &mut Context<Self>) {
        if self.stage != Stage::Playing || self.stand != Stand::Fills {
            return;
        }
        self.told_now.tell(what);
        self.telling = Some(cx.spawn(async move |player, cx| {
            cx.background_executor().timer(time).await;
            player
                .update(cx, |player, cx| {
                    player.told_now.leave();
                    cx.notify();
                })
                .ok();
        }));
        cx.notify();
    }

    fn chosen(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(mpv) = &self.mpv else { return };
        match id.split_once(' ').unwrap_or((id, "")) {
            ("sound", track) => mpv.choose(TrackKind::Sound, track.parse().ok()),
            ("subtitles", track) => {
                let track = track.parse().ok();
                (self.chose_subtitles, self.own_subtitles) = (true, Some(track.is_some()));
                mpv.choose(TrackKind::Subtitles, track);
                if track.is_none() {
                    mpv.choose_second(None);
                    self.chose_second = false;
                }
            }
            ("second", track) => {
                let track = self
                    .tracks
                    .iter()
                    .find(|known| known.kind == TrackKind::Subtitles && known.id.to_string() == track);
                mpv.choose_second(track.map(|track| track.id));
                self.chose_second = true;
                let language = track.and_then(|track| track.language.clone());
                self.store.read(cx).backend.remember(|memory| memory.second_subtitles = language);
            }
            ("voices", _) => {
                self.lifts_voices = !self.lifts_voices;
                self.store.read(cx).backend.remember(|memory| memory.lifts_voices = self.lifts_voices);
                self.shape_sound();
            }
            ("night", _) => {
                self.evens_sound = !self.evens_sound;
                self.store.read(cx).backend.remember(|memory| memory.evens_sound = self.evens_sound);
                self.shape_sound();
            }
            ("bars", _) => self.crop(cx),
            ("add", index) => {
                let index = index.parse::<usize>().ok();
                if let Some((language, url)) = index.and_then(|index| self.offered.get(index)) {
                    self.fetch_subtitles(url, language, cx);
                    self.chose_subtitles = true;
                    self.fetching = index;
                }
            }
            ("open", _) => {
                let chosen = cx.prompt_for_paths(crate::files_to_open());
                cx.spawn(async move |player, cx| {
                    let Ok(Ok(Some(paths))) = chosen.await else { return };
                    player.update(cx, |player, _| player.add_subtitles(&paths)).ok();
                })
                .detach();
            }
            ("rate", rate) => {
                if let Ok(rate) = rate.parse() {
                    self.set_rate(rate, cx);
                }
            }
            ("fill", _) => {
                self.fills = !self.fills;
                mpv.set("panscan", f64::from(self.fills));
            }
            ("earlier" | "later" | "in", _) => self.shift_subtitles(id),
            ("chapter", index) => {
                if let Some(at) = index.parse::<usize>().ok().and_then(|index| Some(self.chapters.get(index)?.at)) {
                    self.travel(self.position, at, cx);
                }
            }
            _ => {}
        }
        self.wake(cx);
    }

    fn crop(&mut self, cx: &App) {
        self.cuts_bars = !self.cuts_bars;
        if let Some(mpv) = &self.mpv {
            mpv.cut_bars(self.cuts_bars);
        }
        self.store.read(cx).backend.remember(|memory| memory.cuts_bars = self.cuts_bars);
    }

    /// Whether what steers the film is seen, or on its way.
    fn is_seen(&self) -> bool {
        self.is_awake || self.seen.value > 0.0
    }

    /// Whether what steers the film stays up without a hide countdown.
    fn should_stay_awake(&self, cx: &App) -> bool {
        let is_away = self.stage != Stage::Playing || self.cast.is_some();
        is_away || self.held.is_some() || self.host.read(cx).current().is_some()
    }

    fn hides_after(&self) -> Duration {
        let delay = Duration::from_secs(u64::from(self.settings.controls_hide_secs.clamp(1, 30)));
        match self.over {
            // Somebody may read what is there, or have put the mouse away in a corner.
            Some(_) => delay.max(POINTED),
            None if self.paused => delay.max(PAUSED),
            None => delay,
        }
    }

    /// Starts the hide countdown when controls are awake and free to hide.
    fn arm_hide(&mut self, cx: &mut Context<Self>) {
        if !self.is_awake || self.should_stay_awake(cx) {
            self.hiding = None;
            return;
        }
        if self.hiding.is_some() {
            return;
        }
        let rested = cx.background_executor().now().saturating_duration_since(self.moved);
        let mut left = self.hides_after().saturating_sub(rested);
        self.hiding = Some(cx.spawn(async move |player, cx| {
            loop {
                cx.background_executor().timer(left).await;
                let next = player.update(cx, |player, cx| {
                    if !player.is_awake || player.should_stay_awake(cx) {
                        player.hiding = None;
                        return None;
                    }
                    let still = cx.background_executor().now().saturating_duration_since(player.moved);
                    let delay = player.hides_after();
                    if still < delay {
                        return Some(delay - still);
                    }
                    player.is_awake = false;
                    player.hiding = None;
                    (player.over, player.over_time) = (None, None);
                    video::hide_pointer(cx);
                    cx.notify();
                    None
                });
                match next {
                    Ok(Some(next)) => left = next,
                    _ => return,
                }
            }
        }));
    }

    /// Nobody needs the controls any more, but they may still look at them.
    fn hide_soon(&mut self, cx: &mut Context<Self>) {
        let now = cx.background_executor().now();
        self.moved = now.checked_sub(self.hides_after().saturating_sub(LEAVES)).unwrap_or(now);
        self.hiding = None;
        self.arm_hide(cx);
    }

    /// Shows what steers the film, and hides it again once nothing happens any more.
    fn wake(&mut self, cx: &mut Context<Self>) {
        self.show(true, cx);
    }

    /// The same, but of what isn't there yet only the bar, unless it is `all`.
    fn show(&mut self, all: bool, cx: &mut Context<Self>) {
        if matches!(self.stand, Stand::Ends | Stand::Goes) || self.is_placing() {
            return;
        }
        self.is_quiet = !all && (self.is_quiet || !self.is_awake);
        self.moved = cx.background_executor().now();
        self.is_awake = true;
        self.loaded_shown = self.loaded;
        self.arm_hide(cx);
        cx.notify();
    }

    fn has_episodes(&self) -> bool {
        self.watch.meta.as_ref().is_some_and(|meta| meta.videos.len() > 1)
    }

    fn deck(&mut self, window: &Window, cx: &App) -> Deck {
        let (length, scale) = (self.length.max(0.0) as u64, crate::design::lettering(window));
        let digits = match self.digits {
            Some((known, at, digits)) if (known, at) == (length, scale) => digits,
            _ => deck::digits(self.length, window),
        };
        self.digits = Some((length, scale, digits));
        let extent = window.viewport_size().map(|side| f64::from(f32::from(side)));
        let extent = uiui::geometry::size(extent.width, extent.height);
        if self.is_small() {
            return Deck::small(extent);
        }
        let lacks = [
            (Part::Volume, self.cast.as_ref().is_none_or(|cast| cast.has_volume())),
            (Part::Episodes, self.has_episodes()),
            (Part::Small, Self::can_shrink(window, cx)),
        ];
        let lacks: Vec<_> = lacks.into_iter().filter(|(_, is_there)| !is_there).map(|(part, _)| part).collect();
        Deck::new(extent, &lacks, digits)
    }

    fn button(&self, part: Part) -> &Entity<GlassButton> {
        match part {
            Part::Play | Part::Time | Part::Rest => &self.play,
            Part::Back => &self.rewind,
            Part::Forward => &self.forward,
            Part::Volume => &self.speaker,
            Part::Tracks => &self.tracks_button,
            Part::Episodes => &self.episodes,
            Part::More => &self.more,
            Part::Small => &self.small_button,
            Part::Screen => &self.screen,
        }
    }

    /// The button somebody is at who uses keys.
    fn focused(&self, window: &Window, cx: &App) -> Option<Part> {
        let is_at = |part: &Part| self.button(*part).focus_handle(cx).is_focused(window);
        deck::BUTTONS.into_iter().filter(|_| window.is_focus_visible()).find(is_at)
    }

    /// Shows where the mouse or a key is: the light below a button, and the hint above it.
    fn point_out(&mut self, deck: &Deck, since: f64, is_still: bool, window: &Window, cx: &mut Context<Self>) -> bool {
        let is_free = self.stage == Stage::Playing && self.is_awake && self.host.read(cx).current().is_none();
        let focused = self.focused(window, cx).filter(|_| is_free);
        let of = self.over.filter(|_| is_free).or(focused);
        let under = self.over.filter(|part| is_free && deck::BUTTONS.contains(part));
        let plate = &mut self.plate;
        plate.seen.target = f64::from(under.is_some());
        plate.under = under.or(plate.under);
        if is_still {
            plate.seen.set(plate.seen.target);
        }
        plate.seen.advance(Spring::from_response(0.12, 1.0), since);
        let mut goes_on = plate.seen.settle(0.002, 0.02);
        // A small window has no room for words and pictures.
        let is_told = is_free && !self.is_small();
        if let Some(at) = self.over_time.filter(|_| is_told) {
            self.preview_at(at, cx);
        }
        let what = of.filter(|_| is_told).map(|of| {
            let x = match self.over_time {
                Some(at) if of == Part::Time => deck.x(at),
                _ => deck.cell(of).center().x,
            };
            (of, x, self.says(of, window, cx))
        });
        let at_once = matches!(of, Some(Part::Time | Part::Volume)) || self.over.is_none();
        goes_on |= self.hint.show(what, at_once, since);
        goes_on | self.hint.advance(since, is_still)
    }

    /// What there is to say about something on the bar.
    fn says(&mut self, of: Part, window: &Window, cx: &App) -> Says {
        let act = |act: Act| Some(act);
        let (words, act): (SharedString, Option<Act>) = match of {
            Part::Volume => return Says::Level(self.sound_level.seen()),
            Part::Time => (clock(self.over_time.unwrap_or_default() * self.length).into(), None),
            Part::Rest => match RightEnd::of(&self.settings.time_display) {
                RightEnd::Left => (t("Time left").into(), None),
                RightEnd::Length => (t("Length").into(), None),
                RightEnd::End => (t("When it ends").into(), None),
            },
            Part::Play => (if self.paused { t("Play") } else { t("Pause") }.into(), act(Act::Play)),
            Part::Back => (t("Skip back").into(), act(Act::Back)),
            Part::Forward => (t("Skip forward").into(), act(Act::Forward)),
            Part::Tracks => (t("Subtitles & Audio").into(), act(Act::Subtitles)),
            Part::Episodes => (t("Episodes").into(), act(Act::Episodes)),
            Part::More => (t("More").into(), None),
            Part::Small => (t("Picture in picture").into(), act(Act::Small)),
            Part::Screen if self.screen_is_full => (t("Leave full screen").into(), act(Act::FullScreen)),
            Part::Screen => (t("Full screen").into(), act(Act::FullScreen)),
        };
        let still = self.preview.clone().filter(|_| of == Part::Time);
        let asked = Asked {
            of,
            words,
            still: still.as_ref().map(|(sheet, place)| (Rc::as_ptr(sheet), *place)),
            has_keys: !tv::is_on(cx),
            scale: crate::design::lettering(window),
        };
        if let Some((known, says)) = &self.cached_hint
            && *known == asked
        {
            return says.clone();
        }
        let says = if of == Part::Time {
            let at = self.over_time.unwrap_or_default() * self.length + 0.05;
            let chapter = self.chapters.iter().rfind(|chapter| chapter.at <= at);
            let chapter = chapter.and_then(|chapter| chapter.name.clone()).map(SharedString::from);
            Says::time(&asked.words, chapter.as_ref(), still, window)
        } else {
            let key = act.filter(|_| asked.has_keys).and_then(|act| {
                let keys = keys::of(act, &self.store.read(cx).backend.memory().keys);
                keys.first().map(|key| SharedString::from(keys::name(key)))
            });
            Says::words(&asked.words, key.as_ref(), window)
        };
        self.cached_hint = Some((asked, says.clone()));
        says
    }

    /// Where the way back begins, which is beside the buttons of the window if they are there.
    fn left(window: &Window) -> f64 {
        MARGIN.max(if window.is_fullscreen() { 0.0 } else { title_bar::before() }).into()
    }

    /// Finds out what the mouse is on.
    fn point_at(&mut self, window: &Window, cx: &App) {
        let deck = self.deck(window, cx);
        let back = self.crown.frame(Self::left(window));
        self.over_back = self.is_seen()
            && !self.is_small()
            && self.host.read(cx).current().is_none()
            && self.pointer.is_some_and(|at| back.contains(to_point(at)));
        let is_free = self.stage == Stage::Playing && self.is_seen() && self.host.read(cx).current().is_none();
        let at = self.pointer.filter(|_| is_free).map(to_point);
        self.over = match self.held {
            Some(Held::Time) => Some(Part::Time),
            Some(Held::Volume) => Some(Part::Volume),
            // The way from the speaker up to its line belongs to it.
            None => at.and_then(|at| match self.level_area(&deck) {
                Some(area) if area.contains(at) => Some(Part::Volume),
                _ => deck.at(at),
            }),
        };
        self.over_time = at.filter(|_| self.over == Some(Part::Time)).map(|at| deck.part(at.x, &self.chapter_marks));
    }

    /// Where a press changes how loud it is.
    fn level_area(&self, deck: &Deck) -> Option<Rect> {
        let level = self.hint.level(deck)?.outset(18.0);
        Some(Rect::from_edges(level.min_x(), level.min_y(), level.max_x(), deck.bar.min_y()))
    }

    fn mouse_moved(&mut self, to: Point<Pixels>, window: &Window, cx: &mut Context<Self>) {
        // Windows also tells of a mouse that rests.
        if self.pointer.replace(to) == Some(to) {
            return;
        }
        self.unwatched = 0;
        let away = |from: Point<Pixels>| (to - from).magnitude() > f64::from(DRAGS);
        if self.pressed.take_if(|from| away(*from)).is_some() {
            return window.start_window_move();
        }
        if matches!(&self.rush, Rush::Soon(from, _) if away(*from)) {
            self.rush = Rush::No;
        }
        self.point_at(window, cx);
        if self.held.is_some() {
            self.drag(to, false, window, cx);
        }
        self.wake(cx);
    }

    /// Makes the film faster soon, unless the button is let go before that.
    fn hold_film(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
        self.rush = Rush::No;
        let speed = f64::from(self.memory.hold_speed) / 10.0;
        let is_alone = self.seat.is_none() && self.cast.is_none();
        let is_free = self.stage == Stage::Playing && !self.paused && is_alone && !self.is_placing();
        if speed <= self.rate || !is_free || self.is_small() {
            return;
        }
        let soon = cx.spawn(async move |player, cx| {
            cx.background_executor().timer(HOLDS).await;
            player
                .update(cx, |player, cx| {
                    if player.paused || player.stage != Stage::Playing {
                        player.rush = Rush::No;
                        return;
                    }
                    player.rush = Rush::Now;
                    player.pace_by(speed);
                    player.show_told(What::Words(symbols::SPEED, rate_name(speed).into()), cx);
                    // It is told until the button is let go.
                    player.telling = None;
                })
                .ok();
        });
        self.rush = Rush::Soon(at, soon);
    }

    /// The film goes as fast as before.
    fn slow_down(&mut self, cx: &mut Context<Self>) {
        self.rush = match self.rush {
            Rush::Now => {
                self.pace_by(self.rate);
                self.told_now.leave();
                cx.notify();
                Rush::Over
            }
            Rush::Over => Rush::Over,
            Rush::No | Rush::Soon(..) => Rush::No,
        };
    }

    /// Whoever goes from button to button with keys left the mouse somewhere. It counts again once it moves.
    fn forget_mouse(&mut self) {
        (self.over, self.over_time, self.over_back) = (None, None, false);
    }

    fn mouse_left(&mut self, cx: &mut Context<Self>) {
        if self.held.is_some() {
            return;
        }
        self.pointer = None;
        self.forget_mouse();
        if self.is_awake {
            self.hide_soon(cx);
        }
        cx.notify();
    }

    fn let_go(&mut self, at: Point<Pixels>, window: &Window, cx: &mut Context<Self>) {
        self.pressed = None;
        self.slow_down(cx);
        if self.held.is_some() {
            self.drag(at, true, window, cx);
            self.held = None;
            self.point_at(window, cx);
            self.arm_hide(cx);
            cx.notify();
        }
    }

    fn hold(&mut self, held: Held, at: Point<Pixels>, window: &Window, cx: &mut Context<Self>) {
        self.held = Some(held);
        self.held_from = self.going.unwrap_or(self.position);
        self.drag(at, false, window, cx);
    }

    fn wheel(&mut self, delta: &ScrollDelta, cx: &mut Context<Self>) {
        if self.host.read(cx).current().is_some() || self.stage != Stage::Playing {
            return;
        }
        let notches = match delta {
            ScrollDelta::Lines(lines) => lines.y / 3.0,
            ScrollDelta::Pixels(pixels) => f32::from(pixels.y) / 120.0,
        };
        match self.settings.wheel_action.as_str() {
            "none" => {}
            "seek" => {
                // A touchpad tells of many small parts of one step.
                self.turned += f64::from(notches);
                let steps = self.turned.trunc();
                if steps != 0.0 {
                    self.turned -= steps;
                    self.hop(steps * f64::from(self.settings.seek_step), cx);
                }
            }
            _ => self.set_volume(self.volume + f64::from(notches) * 0.05, cx),
        }
    }

    /// Keeps subtitles above what steers the film.
    /// Subtitles make room for what steers the film.
    fn place_subtitles(&mut self, height: f64) {
        let unit = HIGH / height;
        let is_awake = self.is_awake && !self.is_placing();
        let top = if is_awake && !self.is_quiet { (deck::EDGE + f64::from(BACK) + 12.0) * unit } else { 0.0 };
        let bottom = if is_awake { HIGH - (deck::EDGE + deck::HIGH + 18.0) * unit } else { HIGH };
        let room = Room { top: top.round(), bottom: bottom.round() };
        if let Some(mpv) = self.mpv.as_ref().filter(|_| self.stage == Stage::Playing)
            && self.subtitles_in.replace(room) != Some(room)
        {
            mpv.place(|placing| placing.room = room);
        }
    }

    fn drag(&mut self, at: Point<Pixels>, is_last: bool, window: &Window, cx: &mut Context<Self>) {
        let (deck, at) = (self.deck(window, cx), to_point(at));
        match self.held {
            Some(Held::Time) => {
                let part = deck.part(at.x, &self.chapter_marks);
                self.over_time = Some(part);
                let (now, to) = (cx.background_executor().now(), part * self.length);
                let rested = self.jumped.is_none_or(|last| now.saturating_duration_since(last) > PACE);
                if is_last {
                    self.travel(self.held_from, to, cx);
                } else if rested {
                    self.seek(to, false, cx);
                } else {
                    self.position = to;
                    self.going = Some(self.position);
                }
            }
            Some(Held::Volume) => {
                if let Some(level) = self.hint.level(&deck) {
                    self.set_volume((level.max_y() - at.y) / level.size.height, cx);
                }
            }
            None => {}
        }
        cx.notify();
    }

    /// The time at the right end tells the next of three things.
    fn turn_rest(&mut self, cx: &mut Context<Self>) {
        let next = match RightEnd::of(&self.settings.time_display) {
            RightEnd::Left => "elapsed",
            RightEnd::Length => "endsAt",
            RightEnd::End => "remaining",
        };
        self.settings.time_display = next.to_owned();
        let kept = self.store.read(cx).backend.change_settings(|settings| settings.time_display = next.to_owned());
        if let Err(error) = kept {
            tracing::error!("what the time tells was not kept: {error:#}");
        }
        cx.notify();
    }

    pub fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        // Whatever is open has the keys.
        if self.host.read(cx).current().is_some() {
            return;
        }
        self.unwatched = 0;
        if self.is_placing() {
            self.place_with_key(event, cx);
            return cx.stop_propagation();
        }
        let stroke = keys::stroke(&event.keystroke);
        let changed = self.store.read(cx).backend.memory().keys;
        let act = keys::act(&stroke, Group::Player, &changed);
        let of_app = || keys::act(&stroke, Group::App, &changed);
        match stroke.as_str() {
            "escape" if self.is_small() => self.turn_small(window, cx),
            "escape" if window.is_fullscreen() && !tv::is_on(cx) => self.toggle_fullscreen(window, cx),
            "escape" | "backspace" => return self.close(window, cx),
            "f11" => self.toggle_fullscreen(window, cx),
            "tab" | "shift-tab" => {
                self.forget_mouse();
                if event.keystroke.modifiers.shift {
                    window.focus_prev(cx)
                } else {
                    window.focus_next(cx)
                }
                self.wake(cx);
            }
            _ => match act.or_else(|| of_app().filter(|act| *act == Act::Tv)) {
                Some(act) => self.act(act, window, cx),
                None => return,
            },
        }
        cx.stop_propagation();
    }

    fn act(&mut self, act: Act, window: &mut Window, cx: &mut Context<Self>) {
        let step = f64::from(self.settings.seek_step);
        match act {
            // There is no room for them.
            Act::Episodes | Act::Sources | Act::Subtitles | Act::Audio | Act::Tv if self.is_small() => {}
            Act::Small => self.turn_small(window, cx),
            Act::Play => self.toggle(cx),
            Act::Back => self.hop(-step, cx),
            Act::Forward => self.hop(step, cx),
            Act::Start => self.travel(self.position, 0.0, cx),
            Act::Louder => self.set_volume(self.volume + 0.05, cx),
            Act::Quieter => self.set_volume(self.volume - 0.05, cx),
            Act::Mute => self.set_muted(!self.is_muted, cx),
            Act::FullScreen => self.toggle_fullscreen(window, cx),
            Act::Skip => self.skip(window, cx),
            Act::Next => self.go(Way::Next, window, cx),
            Act::Previous => self.go(Way::Back, window, cx),
            Act::Episodes => self.show_episodes(window, cx),
            Act::Sources if self.watch.has_sources() => self.show_sources(None, window, cx),
            Act::Subtitles | Act::Audio => self.show_tracks(window, cx),
            Act::Slower | Act::Faster => {
                self.set_rate(next_rate(self.rate, act == Act::Faster), cx);
                self.show_told(What::Words(symbols::SPEED, rate_name(self.rate).into()), cx);
            }
            Act::Crop => {
                self.crop(cx);
                let now = if self.cuts_bars { t("On") } else { t("Off") };
                self.show_told(What::Words(symbols::CROP, format!("{} · {now}", t("Crop Black Bars")).into()), cx);
            }
            Act::Tv => tv::set(!tv::is_on(cx), window, cx),
            _ => {}
        }
    }

    pub fn focus(&self) -> FocusHandle {
        self.focus.clone()
    }

    /// Where a controller is.
    pub fn pad_place(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Place {
        if self.host.read(cx).current().is_some() {
            return Place::Over;
        }
        if self.stage != Stage::Playing {
            return Place::Stopped;
        }
        if !self.is_awake {
            // Nobody presses what can't be seen.
            window.focus(&self.focus, cx);
        }
        if self.focus.is_focused(window) { Place::Film { is_tv: tv::is_on(cx) } } else { Place::Controls }
    }

    pub fn pad(&mut self, does: Does, window: &mut Window, cx: &mut Context<Self>) {
        self.unwatched = 0;
        self.forget_mouse();
        if self.is_placing() {
            return self.end_placing(true, cx);
        }
        match does {
            Does::Act(act) => self.act(act, window, cx),
            Does::SkipOrNext if self.offer(self.position).is_none() => self.go(Way::Next, window, cx),
            Does::SkipOrNext => self.skip(window, cx),
            Does::Controls { on } => {
                let focus = if on { self.play.focus_handle(cx) } else { self.focus.clone() };
                window.focus(&focus, cx);
                self.wake(cx);
            }
            Does::Leave => self.close(window, cx),
            _ => {}
        }
    }

    /// The words at the top: what it is, and which part of it.
    fn names(&self) -> (SharedString, Option<SharedString>) {
        let Watch { title, season, episode, episode_title, .. } = &*self.watch;
        let line = season.zip(*episode).map(|(season, episode)| match episode_title {
            Some(name) => format!("S{season} E{episode}  ·  {name}").into(),
            None => format!("S{season} E{episode}").into(),
        });
        (
            title.name.clone().into(),
            line.or((self.watch.is_fleeting && !self.watch.is_link).then(|| t("Trailer").into())),
        )
    }
}

/// What a button offers at one moment of an episode.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Offer {
    /// Goes on after an intro or a recap that began there.
    Skip { words: &'static str, from: f64, to: f64 },
    /// The next episode. The credits began there.
    Next { from: f64 },
}

/// Where something comes after the credits, if it does. A few seconds are only their end.
fn after_credits(end: f64, length: f64) -> Option<f64> {
    (length - end > AFTER).then_some(end)
}

/// Where the film goes on if it came from `before` into a part nobody wants to see. An opening right behind a recap
/// is left out with it, as the film would never be seen to come into it.
fn past(recap: Option<(f64, f64)>, intro: Option<(f64, f64)>, before: f64, at: f64) -> Option<f64> {
    const BESIDE: f64 = 2.0;
    let is_entered = |(start, end): &(f64, f64)| before < start.max(0.1) && at >= *start && at < *end;
    let end = recap.into_iter().chain(intro).find(is_entered)?.1;
    let opening = intro.filter(|(start, own)| *start <= end + BESIDE && end < *own);
    Some(opening.map_or(end, |(_, own)| own))
}

/// `timing` is how long before the end the next episode is offered, or nothing for as the credits begin.
fn offer(segments: &Segments, length: f64, has_next: bool, timing: Option<f64>, at: f64) -> Option<Offer> {
    let within = |part: Option<(f64, f64)>| part.filter(|(start, end)| (*start..*end - 1.0).contains(&at));
    if let Some((from, to)) = within(segments.intro) {
        return Some(Offer::Skip { words: t("Skip Intro"), from, to });
    }
    if let Some((from, to)) = within(segments.recap) {
        return Some(Offer::Skip { words: t("Skip Recap"), from, to });
    }
    // Marks made for a longer cut say nothing about this one.
    let credits = segments.outro.map(|(start, _)| start).filter(|start| *start < length);
    let from = timing.map(|timing| length - timing).or(credits).unwrap_or(length - LAST);
    (has_next && length > SHORT && at >= from).then_some(Offer::Next { from })
}

fn to_point(at: Point<Pixels>) -> uiui::geometry::Point {
    uiui::geometry::point(f32::from(at.x).into(), f32::from(at.y).into())
}

/// A place so far above the lower edge, where something comes from below.
fn rises(bottom: f32, seen: f64) -> gpui::Div {
    div().absolute().bottom(px(bottom - 10.0 * (1.0 - seen as f32)))
}

/// What is said at the right end of the timeline.
#[derive(Clone, Copy, PartialEq)]
enum RightEnd {
    Left,
    Length,
    End,
}

impl RightEnd {
    fn of(name: &str) -> Self {
        match name {
            "elapsed" => Self::Length,
            "endsAt" => Self::End,
            _ => Self::Left,
        }
    }
}

/// The minute of the day in which a film ends that goes on for so many seconds.
fn ends_at(seconds: f64) -> u64 {
    use chrono::Timelike as _;
    let end = chrono::Local::now() + chrono::Duration::seconds(seconds as i64);
    u64::from(end.hour() * 60 + end.minute())
}

/// Hears of the mouse wherever it is. Buttons on the film would keep it from the view below them.
fn listen(player: &WeakEntity<Player>, window: &mut Window) {
    let own = player.clone();
    window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
        if phase.capture() {
            let move_to = |player: &mut Player, cx: &mut Context<Player>| {
                // Nobody told of a button that was let go outside.
                if event.pressed_button.is_none() {
                    player.slow_down(cx);
                }
                player.mouse_moved(event.position, window, cx);
            };
            own.update(cx, move_to).ok();
        }
    });
    let own = player.clone();
    window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
        if phase.capture() && event.button == MouseButton::Left {
            own.update(cx, |player, cx| player.let_go(event.position, window, cx)).ok();
        }
    });
    let own = player.clone();
    window.on_mouse_event(move |_: &MouseExitEvent, phase, _, cx| {
        if phase.capture() {
            own.update(cx, |player, cx| player.mouse_left(cx)).ok();
        }
    });
    let own = player.clone();
    window.on_mouse_event(move |event: &ScrollEvent, phase, _, cx| {
        if phase.capture() {
            own.update(cx, |player, cx| player.wheel(&event.delta, cx)).ok();
        }
    });
}

impl Render for Player {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Time goes to the right in every language.
        gpui::left_to_right(self.view(window, cx))
    }
}

impl Player {
    fn view(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        if let Some(video) = &self.video {
            video.fill(window);
        }
        if self.stand == Stand::Fills {
            self.fit_screen(window, cx);
        }
        let now = cx.background_executor().now();
        let since = self.drawn.map_or(0.0, |last| now.saturating_duration_since(last).as_secs_f64().min(0.05));
        self.seen.target = f64::from(self.is_awake);
        self.top.target = f64::from(self.is_awake && !self.is_quiet);
        self.lift_time.target = f64::from(self.over_time.is_some() || self.held == Some(Held::Time));
        self.lift_rest.target = f64::from(self.over == Some(Part::Rest));
        let still = cx.reduce_motion();
        let is_playing = self.stage == Stage::Playing;
        // Words come once the picture is nearly there, and are gone before it goes.
        let is_here = self.stand == Stand::Fills || self.stand == Stand::Comes && self.curtain.way.value > 0.7;
        let is_busy = is_here && is_playing && self.waiting;
        let is_failed = is_here && matches!(self.stage, Stage::Failed(_));
        let offer = self.shown_offer(self.position);
        let said = match &self.stage {
            _ if !is_here => None,
            Stage::Opening(_) if self.is_quick() => None,
            Stage::Opening(opening) => Some(self.speed.clone().unwrap_or(opening.clone())),
            Stage::Playing if self.cast.is_some() => self.cast.as_ref().map(Cast::words),
            Stage::Playing if self.waiting => self.speed.clone(),
            Stage::Failed(failed) => Some(failed.clone()),
            Stage::Asking | Stage::Playing => None,
        };
        // The card for the next episode is too large for a small window, which has a button for it.
        let is_small = self.is_small();
        let goes_on = matches!(offer, Some(Offer::Next { .. })) && !is_small;
        let skips = offer.is_some() && !goes_on;
        // Side by side they are wider than it can be.
        let returns = self.left.is_some() && self.is_awake && !(is_small && skips);
        let deck = self.deck(window, cx);
        // One that goes with the bar goes where it is. At the side it waits for a mouse that is already beyond the bar.
        if skips || goes_on {
            let is_beyond = self.pointer.is_some_and(|at| f64::from(f32::from(at.x)) > deck.bar.max_x());
            let waits = self.notes.aside.target > 0.5 && is_beyond;
            let aside = f64::from(!self.is_awake || waits);
            if self.notes.skips.value + self.notes.goes_on.value < 0.01 {
                self.notes.aside.set(aside);
            }
            self.notes.aside.target = aside;
        }
        let shown = [is_busy, said.is_some(), is_failed, skips, goes_on, returns].map(|is| f64::from(u8::from(is)));
        let notes = &mut self.notes;
        [
            notes.busy.target,
            notes.said.target,
            notes.failed.target,
            notes.skips.target,
            notes.goes_on.target,
            notes.returns.target,
        ] = shown;
        notes.away.target = f64::from(u8::from(is_here && self.cast.is_some()));
        notes.words = said.unwrap_or(std::mem::take(&mut notes.words));
        let length = self.length;
        let part = |at: f64| if length > 0.0 { (at / length).clamp(0.0, 1.0) } else { 0.0 };
        let (time, buffer, level) =
            (part(self.position), part(self.loaded), if self.is_muted { 0.0 } else { self.volume });
        // Whoever drags a bar has it below the mouse, except for the way there.
        let drags = |held: Held| self.held == Some(held) && self.was_held == Some(held);
        let (drags_time, drags_sound) = (drags(Held::Time), drags(Held::Volume));
        self.time.go(time, !drags_time && (time - self.time.at).abs() > 0.002);
        self.buffer.go(buffer, (buffer - self.buffer.at).abs() > 0.02);
        self.sound_level.go(level, !drags_sound);
        self.was_held = self.held;
        let mut moves = false;
        for fill in [&mut self.time, &mut self.buffer, &mut self.sound_level] {
            moves |= fill.advance(since, still);
        }
        // The film is seen when its picture has all of its light, and the picture is over it before it goes.
        // A picture for a test has no window mpv could draw into.
        let has_video = self.video.is_some() || cfg!(feature = "picture");
        let is_film = is_playing && !self.hides_film && self.stand == Stand::Fills && has_video;
        self.veil.target = if is_film && self.light.is_whole() { 0.0 } else { 1.0 };
        if self.stand != Stand::Goes {
            moves |= self.light.advance(since, still);
        }
        // Menus end where the bar does.
        let side = px(deck.bar.min_x() as f32);
        let safe = gpui::Edges {
            // All sheets reckon with this much.
            top: px(if self.is_small() { INSET } else { SHEET_EDGE }),
            bottom: px(12.0),
            left: side,
            right: side,
        };
        self.host.update(cx, |host, cx| host.set_safe_area(safe, cx));
        moves |= self.point_out(&deck, since, still, window, cx);
        moves |= self.told_now.advance(since, still, window);
        moves |= self.move_placement(since, still, cx);
        moves |= self.crown.advance(self.over_back, since, still);
        let notes = &mut self.notes;
        for (value, time) in [
            (&mut self.seen, 0.2),
            // The page below it has a bar of its own.
            (&mut self.top, if self.stand == Stand::Goes { 0.08 } else { 0.2 }),
            (&mut self.veil, if is_film { 0.4 } else { 0.15 }),
            (&mut self.lift_time, 0.15),
            (&mut self.lift_rest, 0.15),
            (&mut notes.busy, 0.2),
            (&mut notes.said, 0.2),
            (&mut notes.failed, 0.2),
            (&mut notes.skips, 0.24),
            (&mut notes.goes_on, 0.24),
            (&mut notes.returns, 0.2),
            (&mut notes.away, 0.2),
            (&mut notes.aside, 0.32),
        ] {
            if still {
                value.set(value.target);
            } else {
                value.advance(Spring::from_response(time, 1.0), since);
            }
            moves |= value.settle(0.002, 0.02);
        }
        match self.stand {
            Stand::Comes | Stand::Goes => {
                let goes_on = self.curtain.advance(since, still, window, cx);
                moves |= goes_on;
                if self.stand == Stand::Comes && self.curtain.way.value > 0.998 {
                    cx.defer_in(window, |player, window, cx| player.arrive(window, cx));
                } else if self.stand == Stand::Goes && !goes_on {
                    cx.defer_in(window, |player, _, cx| {
                        player.curtain.end(cx);
                        cx.emit(Gone);
                    });
                }
            }
            Stand::Fills | Stand::Ends if self.hides_film && self.veil.value > 0.998 => {
                self.hides_film = false;
                cx.defer_in(window, |player, window, cx| match player.stand {
                    Stand::Ends => player.end(window, cx),
                    _ if player.stage != Stage::Playing && !player.is_quick() => {
                        window.set_background_appearance(WindowBackgroundAppearance::Opaque)
                    }
                    _ => {}
                });
            }
            Stand::Fills | Stand::Ends => {}
        }
        self.drawn = moves.then_some(now);
        if moves {
            window.request_animation_frame();
        }
        let extent = window.viewport_size().map(|side| f64::from(f32::from(side)));
        self.place_subtitles(extent.height);
        let own = cx.entity().downgrade();
        let scale = f64::from(window.scale_factor());
        let seen = self.seen.value.clamp(0.0, 1.0);
        let veil = self.veil.value.clamp(0.0, 1.0);
        let whole = uiui::geometry::size(extent.width, extent.height);
        let scene = (veil > 0.0).then(|| {
            let title = self.watch.title.clone();
            let logo_fit = logo_pixels(curtain::room(whole), scale as f32);
            let (blurred, logo) = self.store.update(cx, |store, cx| {
                let logo = title.logo.as_ref().map_or(Shown::Missing, |logo| store.picture(logo, logo_fit, cx));
                (store.first_picture(&title.wide, Fit::Blurred, cx).data().cloned(), logo)
            });
            Scene {
                blurred,
                name: matches!(logo, Shown::Missing).then(|| title.name.clone().into()),
                logo: logo.data().cloned(),
                light: self.light.seen(),
                seen: veil,
            }
        });
        // While something plays its words are below the turning wheel.
        let below = if is_playing {
            extent.height as f32 / 2.0 + 52.0
        } else if let Some(scene) = &scene {
            curtain::middle(whole, scene.logo.as_deref(), scene.name.as_ref(), window).max_y() as f32 + 26.0
        } else {
            extent.height as f32 / 2.0 + 52.0
        };
        // What steers the film comes with it.
        let (steered, topped) = (seen * (1.0 - veil), self.top.value.clamp(0.0, 1.0) * (1.0 - veil));
        let aside = self.notes.aside.value.clamp(0.0, 1.0);
        let notes = &self.notes;
        let notes = [&notes.busy, &notes.said, &notes.failed, &notes.skips, &notes.goes_on, &notes.returns];
        let [busy, said, failed, skips, goes_on, returns] = notes.map(|value| value.value.clamp(0.0, 1.0));
        let away = self.notes.away.value.clamp(0.0, 1.0);
        let elsewhere = (away > 0.0).then(|| {
            let wide = self.watch.title.wide.clone();
            self.store.update(cx, |store, cx| store.first_picture(&wide, Fit::Blurred, cx).data().cloned())
        });
        let elsewhere = elsewhere.flatten();
        // What stands above the bar makes room for a hint that is as high.
        let above = |wide: f64, high: f64, is_left: bool| {
            let x = if is_left { deck.bar.min_x() } else { deck.bar.max_x() - wide };
            let frame = uiui::geometry::rect(x, extent.height - f64::from(ABOVE) - high, wide, high);
            1.0 - deck::covers(&self.hint, &deck, frame) * if is_left { 1.0 } else { 1.0 - aside }
        };
        // Nothing else is on the film while somebody moves the subtitles.
        let [skips, goes_on, returns] =
            [skips, goes_on, returns].map(|seen| if self.is_placing() { 0.0 } else { seen });
        let skips = skips * (1.0 - veil) * above(SKIP_WIDE, 44.0, false);
        let goes_on = goes_on * (1.0 - veil) * above(next::WIDE.into(), next::HIGH.into(), false);
        let returns = returns * steered * above(200.0, 44.0, true);
        let told_now = self.told_now.drawn(window);
        let names = self.cached_names.take().unwrap_or_else(|| self.names());
        let left = Self::left(window);
        // What is told in the middle needs its place.
        let room = extent.width / 2.0 - 140.0 - left;
        self.crown.show((is_playing && !is_small).then_some(&names), room, window);
        let line = names.1.clone();
        self.cached_names = Some(names);
        let scale_bits = crate::design::lettering(window);
        let has_time = is_playing && self.length > 0.0;
        let times = (steered > 0.0 && has_time && !is_small).then(|| {
            let pos_sec = self.position.max(0.0).floor() as u64;
            let left = (self.length - self.position).max(0.0);
            let beside = RightEnd::of(&self.settings.time_display);
            let rem_sec = match beside {
                RightEnd::Left => left.floor() as u64,
                RightEnd::Length => self.length.floor() as u64,
                RightEnd::End => ends_at(left / self.rate.max(0.1)),
            };
            if let Some((cp, cr, cs, ref pair)) = self.cached_times
                && (cp, cr, cs) == (pos_sec, rem_sec, scale_bits)
            {
                return Rc::clone(pair);
            }
            let rest = match beside {
                RightEnd::Left => format!("−{}", clock(rem_sec as f64)),
                RightEnd::Length => clock(rem_sec as f64),
                RightEnd::End => format!("{:02}:{:02}", rem_sec / 60, rem_sec % 60),
            };
            let words = |text: String| crate::design::paragraph(&text.into(), DIGITS, 1e4, 1, window);
            let pair = Rc::new([clock(pos_sec as f64), rest].map(words));
            self.cached_times = Some((pos_sec, rem_sec, scale_bits, Rc::clone(&pair)));
            pair
        });
        let look = (steered > 0.0 && is_playing).then(|| {
            self.glass.with_drop(deck.bar, self.hint.glass(&deck), hint::GAP, steered, window);
            let plate = self.plate.under.map(|part| (deck.cell(part), self.plate.seen.value.clamp(0.0, 1.0)));
            Look {
                glass: self.glass.layer(),
                seen: steered,
                times,
                lit_rest: self.lift_rest.value,
                has_line: has_time,
                time: Bar {
                    x: deck.line.min_x(),
                    y: deck.line.min_y(),
                    width: deck.line.size.width,
                    part: self.time.seen(),
                    loaded: self.buffer.seen(),
                    pointed: self.over_time.map(|at| (at, self.lift_time.value)),
                    lifted: self.lift_time.value,
                },
                chapters: Rc::clone(&self.chapter_marks),
                before: self.left.map(|left| (part(left), returns)),
                plate,
                hint: self.hint.drawn(&deck),
                deck: deck.clone(),
            }
        });
        let buttons = [
            &self.play,
            &self.rewind,
            &self.forward,
            &self.speaker,
            &self.tracks_button,
            &self.episodes,
            &self.more,
            &self.small_button,
            &self.screen,
        ];
        for button in buttons {
            button.update(cx, |button, cx| button.set_opacity(steered, cx));
        }
        let back = self.top.value.clamp(0.0, 1.0);
        for button in [&self.back, &self.whole, &self.stop] {
            button.update(cx, |button, cx| button.set_opacity(back, cx));
        }
        let is_full = window.is_fullscreen();
        if self.screen_is_full != is_full {
            self.screen_is_full = is_full;
            let (symbol, name) = match is_full {
                true => (symbols::WINDOWED, t("Leave full screen")),
                false => (symbols::FULLSCREEN, t("Full screen")),
            };
            self.screen.update(cx, |screen, cx| {
                screen.set_symbol(Some(symbol), cx);
                screen.set_accessibility_label(name, cx);
            });
        }
        let skip_title = match offer {
            Some(Offer::Skip { words, .. }) => Some(words),
            Some(Offer::Next { .. }) => is_small.then(|| t("Next Episode")),
            None => None,
        };
        if let Some(words) = skip_title
            && self.skip_title != words
        {
            self.skip_title = words;
            self.skip.update(cx, |skip, cx| skip.set_title(words, cx));
        }
        if let Some(left) = self.left.map(|left| left as u64).filter(|left| self.returns_to != *left) {
            self.returns_to = left;
            let words = say!("Back to {}", clock(left as f64));
            self.returns.update(cx, |button, cx| button.set_title(words, cx));
        }
        if matches!(offer, Some(Offer::Next { .. })) && !is_small {
            self.next = self.next.take().or_else(|| Next::of(self));
        }
        let credits = match self.offer(self.position) {
            Some(Offer::Next { from }) => (self.position - from) / (self.length - from).max(1.0),
            _ => 0.0,
        };
        let card = self.next.clone().filter(|_| goes_on > 0.0);
        let begins = self.settings.autoplay_next;
        let card = card.map(|next| self.next_card(&next, credits, begins, goes_on, window, cx));
        self.skip.update(cx, |skip, cx| skip.set_opacity(skips, cx));
        self.returns.update(cx, |button, cx| button.set_opacity(returns, cx));
        for button in [&self.others, &self.again] {
            button.update(cx, |button, cx| button.set_opacity(failed, cx));
        }
        let is_front = self.stand != Stand::Goes;
        // The buttons of the window are there until the film is.
        let framed = if is_front { back.max(veil) } else { 0.0 };
        let is_windowed = !window.is_fullscreen() && !is_small;
        // They go along to where everything else is over the film, on glass of their own.
        let own_place = [MARGIN - title_bar::INSET, EDGE + BACK / 2.0 - BAR / 2.0];
        let moved = own_place.map(|way| way * uiui::animation::ease(1.0 - veil) as f32);
        let window_glass = (is_windowed && topped > 0.0 && title_bar::GLASS[0] > 0.0).then(|| {
            let [wide, high] = title_bar::GLASS.map(f64::from);
            let [x, y] = [MARGIN - own_place[0] + moved[0], EDGE - own_place[1] + moved[1]].map(f64::from);
            let frame = uiui::geometry::rect(extent.width - x - wide, y, wide, high);
            self.window_glass.round(frame, topped, window);
            self.window_glass.layer()
        });
        let is_lit = crate::quiet::is_lit(&self.back.focus_handle(cx), window, cx);
        let (spread, light) = (px(self.crown.frame(left).size.width as f32 - BACK), self.crown.light());
        let face = self.back.update(cx, |back, cx| {
            back.set_spread(spread, cx);
            back.set_light(light, cx);
            back.face_opacity()
        });
        let named = self.crown.words(left, topped * face, if is_lit { Color::BLACK } else { Color::WHITE });
        let level = self.level_area(&deck).filter(|_| steered > 0.0 && is_playing);
        let area = |frame: Rect| {
            let [x, y] = [frame.min_x(), frame.min_y()].map(|side| px(side as f32));
            div().absolute().left(x).top(y).w(px(frame.size.width as f32)).h(px(frame.size.height as f32)).occlude()
        };
        // A small window has nothing else to be moved by.
        let press = cx.listener(|player, event: &MouseDownEvent, _, cx| {
            player.pressed = player.is_small().then_some(event.position);
            player.hold_film(event.position, cx);
        });
        let corners = |button: &Entity<GlassButton>| div().absolute().top(px(INSET)).occlude().child(button.clone());
        // Windows are closed at the left on a Mac.
        let [first, last] =
            if cfg!(target_os = "macos") { [&self.stop, &self.whole] } else { [&self.whole, &self.stop] };
        let corners = [corners(first).left(px(INSET)), corners(last).right(px(INSET))];
        let above = if is_small { ABOVE_SMALL } else { ABOVE };
        // Without the bar its end is in the middle of nowhere. The height stays, so that nobody has to aim anew.
        let end = {
            let (from, to) = ((extent.width - deck.bar.max_x()) as f32, if is_small { INSET } else { MARGIN });
            px(from + (to - from) * aside as f32)
        };
        div()
            .id("player")
            .size_full()
            .relative()
            .when(is_front, |view| view.occlude().track_focus(&self.focus).on_key_down(cx.listener(Self::key)))
            .child(
                canvas(
                    |_, _, _| {},
                    move |bounds, (), window, cx| {
                        // Where the card is now is only known after the page is painted.
                        if let (Some(player), Some(scene)) = (own.upgrade(), &scene) {
                            player.read(cx).curtain.paint(scene, bounds, window, cx);
                        }
                        #[cfg(feature = "picture")]
                        crate::picture::paint_film(bounds, 1.0 - veil, window);
                        match &elsewhere {
                            Some(blurred) => curtain::paint_backdrop(blurred, away, bounds, window),
                            None if away > 0.0 => {
                                let shade = gpui::black().opacity(SHADE * away as f32);
                                window.paint_quad(gpui::fill(bounds, shade));
                            }
                            None => {}
                        }
                        if let Some(layer) = &window_glass {
                            uiui::paint(layer, bounds.origin, window.content_mask().bounds, window);
                        }
                        if let Some(look) = &look {
                            look.paint(bounds.origin, window);
                        }
                        if let Some(told) = &told_now {
                            told.paint(bounds.origin, window);
                        }
                        if is_front {
                            listen(&own, window);
                        }
                    },
                )
                .absolute()
                .inset_0(),
            )
            // The film itself: one press stops it, two fill the screen with it.
            .when(is_front, |view| {
                view.child(div().id("film").absolute().inset_0().on_mouse_down(MouseButton::Left, press).on_click(
                    cx.listener(|player, event: &ClickEvent, window, cx| {
                        if matches!(std::mem::take(&mut player.rush), Rush::Over) {
                            return;
                        }
                        player.toggle(cx);
                        match event.click_count() {
                            2 if player.is_small() => player.turn_small(window, cx),
                            2 => player.toggle_fullscreen(window, cx),
                            _ => {}
                        }
                    }),
                ))
            })
            .when(said > 0.0, |view| {
                view.child(
                    div()
                        .absolute()
                        .left(px(MARGIN))
                        .right(px(MARGIN))
                        .top(px(below))
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap(px(4.0))
                        .opacity(said as f32)
                        .children(
                            line.filter(|_| !is_playing)
                                .map(|line| morph("which", line).style(TextStyle::SUBHEADLINE).color(Color::WHITE)),
                        )
                        .child(
                            morph("said", self.notes.words.clone())
                                .style(TextStyle::SUBHEADLINE)
                                .color(Color::WHITE.with_alpha(0.7)),
                        ),
                )
            })
            // The wheel turns in its place until the film is there.
            .when(away > 0.0, |view| {
                let seen = (away * (1.0 - busy)) as f32;
                view.child(
                    div()
                        .absolute()
                        .inset_0()
                        .opacity(seen)
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(symbols::CAST.icon(48.0, DynamicColor::LABEL)),
                )
            })
            .when(busy > 0.0, |view| {
                view.child(
                    div().absolute().inset_0().opacity(busy as f32).flex().items_center().justify_center().child(
                        // Dark enough for a snowy field.
                        div()
                            .size(px(84.0))
                            .rounded_full()
                            .bg(gpui::black().opacity(0.5))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(LARGE.element(gpui::white())),
                    ),
                )
            })
            .when(failed > 0.0, |view| {
                view.child(
                    div()
                        .absolute()
                        .left_0()
                        .w_full()
                        .map(|view| if is_small { view.bottom(px(INSET)) } else { view.top(px(below + 70.0)) })
                        .flex()
                        .justify_center()
                        .gap(px(12.0))
                        .children(self.watch.has_sources().then(|| self.others.clone()))
                        .children(self.mpv.is_some().then(|| self.again.clone())),
                )
            })
            .when(is_windowed && self.stand != Stand::Comes && framed > 0.0, |view| {
                view.child(title_bar::drags("drag").absolute().top_0().left_0().w_full().h(px(BAR))).child(
                    gpui::as_windows_are(
                        div().opacity(framed as f32).child(title_bar::buttons(1.0, moved, window, cx)),
                    ),
                )
            })
            .when(back > 0.0 && is_small, |view| view.children(corners))
            .when(back > 0.0 && !is_small, |view| {
                // It is where the back of every page is.
                view.child(gpui::as_windows_are(
                    div().absolute().top(px(EDGE)).left(px(left as f32)).occlude().child(self.back.clone()),
                ))
            })
            // It takes no press from the button below it.
            .children(named.filter(|_| !is_small))
            .when(steered > 0.0 && is_playing, |view| {
                let line = Rect::from_edges(
                    deck.line.min_x() - deck::REACH,
                    deck.bar.min_y(),
                    deck.line.max_x() + deck::REACH,
                    extent.height,
                );
                view.child(area(deck.bar).id("bar"))
                    .when(has_time, |view| {
                        view.child(area(line).id("time").role(Role::Slider).aria_label(t("Time")).on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|player, event: &MouseDownEvent, window, cx| {
                                player.hold(Held::Time, event.position, window, cx);
                            }),
                        ))
                        .child(
                            area(deck.times[1])
                                .id("rest")
                                .role(Role::Button)
                                .aria_label(t("Time left"))
                                .on_click(cx.listener(|player, _, _, cx| player.turn_rest(cx))),
                        )
                    })
                    .children(
                        deck.parts()
                            .map(|part| (deck.cell(part), self.button(part).clone()))
                            .map(|(cell, button)| area(cell).child(button)),
                    )
                    .children(level.map(|level| {
                        area(level).id("volume").role(Role::Slider).aria_label(t("Volume")).on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|player, event: &MouseDownEvent, window, cx| {
                                player.hold(Held::Volume, event.position, window, cx);
                            }),
                        )
                    }))
            })
            .when(skips > 0.0, |view| view.child(rises(above, skips).right(end).occlude().child(self.skip.clone())))
            .when(returns > 0.0, |view| {
                view.child(
                    rises(above, returns).left(px(deck.bar.min_x() as f32)).occlude().child(self.returns.clone()),
                )
            })
            .children(card.map(|card| rises(above, goes_on).right(end).occlude().child(card)))
            .children(self.placement_view())
            .when(is_front, |view| view.child(self.host.clone()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_opening_behind_a_recap_is_left_out_as_well() {
        let (recap, intro) = (Some((0.0, 60.0)), Some((60.0, 150.0)));
        assert_eq!(past(recap, intro, 0.0, 0.2), Some(150.0));
        assert_eq!(past(recap, None, 0.0, 0.2), Some(60.0), "the user wants to see openings");
        assert_eq!(past(None, intro, 59.9, 60.1), Some(150.0));
        assert_eq!(past(recap, intro, 70.0, 70.3), None, "somebody went into it on purpose");
        assert_eq!(past(recap, Some((200.0, 290.0)), 0.0, 0.2), Some(60.0), "there is a scene between them");
        assert_eq!(past(Some((0.0, 86.0)), Some((73.0, 163.0)), 0.0, 0.2), Some(163.0), "one reaches into the other");
    }

    #[test]
    fn a_button_offers_what_makes_sense_at_a_time() {
        let segments = Segments {
            recap: Some((0.0, 40.0)),
            intro: Some((60.0, 150.0)),
            outro: Some((1300.0, 1380.0)),
            ..Segments::default()
        };
        let at = |time: f64| offer(&segments, 1400.0, true, None, time);
        assert_eq!(at(10.0), Some(Offer::Skip { words: "Skip Recap", from: 0.0, to: 40.0 }));
        assert_eq!(at(50.0), None);
        assert_eq!(at(60.0), Some(Offer::Skip { words: "Skip Intro", from: 60.0, to: 150.0 }));
        assert_eq!(at(149.5), None, "too late to be worth a click");
        assert_eq!(at(1310.0), Some(Offer::Next { from: 1300.0 }));
        assert_eq!(
            offer(&segments, 1200.0, true, None, 1175.0),
            Some(Offer::Next { from: 1170.0 }),
            "the marks are of a longer cut"
        );
        let plain = Segments::default();
        assert_eq!(offer(&plain, 1400.0, true, None, 1369.0), None);
        assert_eq!(offer(&plain, 1400.0, true, None, 1371.0), Some(Offer::Next { from: 1370.0 }));
        assert_eq!(offer(&plain, 1400.0, false, None, 1371.0), None, "nothing comes after a film");
        assert_eq!(offer(&segments, 1400.0, true, Some(60.0), 1330.0), None, "the user wants it later");
        assert_eq!(offer(&segments, 1400.0, true, Some(60.0), 1341.0), Some(Offer::Next { from: 1340.0 }));
        assert_eq!((after_credits(1380.0, 1400.0), after_credits(1390.0, 1400.0)), (Some(1380.0), None));
    }

    #[test]
    fn a_bar_goes_to_where_it_jumps_and_is_below_the_mouse_else() {
        let mut fill = Fill::default();
        fill.go(0.5, true);
        assert_eq!(fill.seen(), 0.0, "it begins where it was");
        fill.advance(0.1, false);
        let on_the_way = fill.seen();
        assert!((0.1..0.45).contains(&on_the_way));
        fill.go(0.6, false);
        assert!((fill.seen() - on_the_way - 0.1).abs() < 1e-9, "it goes with the mouse");
        while fill.advance(0.05, false) {}
        assert_eq!(fill.seen(), 0.6);
    }

    #[test]
    fn speeds_go_up_and_down_in_steps_and_stop_at_the_ends() {
        assert_eq!((next_rate(1.0, true), next_rate(1.0, false)), (1.25, 0.75));
        assert_eq!((next_rate(2.0, true), next_rate(0.5, false)), (2.0, 0.5));
        assert_eq!([0.5, 1.0, 1.25].map(rate_name), ["0.5×", "Normal", "1.25×"]);
    }

    #[test]
    fn keys_tell_how_far_they_went_in_one_direction() {
        let told = |ways: &[(f64, f64)]| {
            let far = ways.iter().fold(None, |before, (by, went)| Some(hopped(before, *by, *went)));
            distance(ways.last().unwrap().0, far.unwrap())
        };
        assert_eq!(told(&[(10.0, 10.0)]), "+10 s");
        assert_eq!(told(&[(10.0, 10.0); 3]), "+30 s");
        assert_eq!(told(&[(-30.0, -30.0), (-30.0, -30.0), (-30.0, -20.0)]), "−1:20");
        assert_eq!(told(&[(10.0, 10.0), (10.0, 10.0), (-10.0, -10.0)]), "−10 s", "it begins anew the other way");
        assert_eq!(told(&[(-10.0, -10.0), (-10.0, -4.2), (-10.0, 0.0)]), "−14 s", "nothing is before the beginning");
    }

    #[test]
    fn times_are_as_short_as_they_can_be() {
        assert_eq!([0.0, 67.9, 3600.0, 3847.0].map(clock), ["0:00", "1:07", "1:00:00", "1:04:07"]);
        assert_eq!((speed(640_000), speed(3_440_000)), ("640 kB/s".into(), "3.4 MB/s".into()));
    }
}
