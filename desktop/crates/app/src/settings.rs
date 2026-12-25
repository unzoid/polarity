//! What the user can change, on a page of its own: the parts on the left, and what is in one of them on the right.

use crate::about::{self, About};
use crate::accounts::{self, Account};
use crate::addons::{self, Addons};
use crate::bring::{self, Bring};
use crate::card::{arrived, pixels};
use crate::design::{self, BAR, SLIDE, TITLE, button, color, glass, heading, plate_at};
use crate::dev_database::{self, Database};
use crate::downloads;
use crate::empty::{self, Empty};
use crate::form::{Note, Piece, row, section, switch};
use crate::found;
use crate::guard;
use crate::home::{self, Home};
use crate::keyed::{self, Keys};
use crate::keys::Act;
use crate::scroll::{Scroll, Scrolls, measure, scroll_bar, ways};
use crate::shortcuts;
use crate::steer::{reach, steer};
use crate::store::{Shown, Store, plain_words};
use crate::{symbols, title_bar};
use gpui::{
    AnyElement, App, Context, Div, Entity, EventEmitter, FocusHandle, Focusable, FontWeight, KeyDownEvent,
    PathPromptOptions, SharedString, Task, Window, canvas, div, prelude::*, px, rgb,
};
use polarity_backend::ages::{Limit, STEPS};
use polarity_backend::backend::Settings as Values;
use polarity_backend::languages::LANGUAGES;
use polarity_backend::many;
use polarity_backend::memory::Memory;
use polarity_backend::pictures::CLOUDS;
use polarity_backend::player::{DYSLEXIC, FONT};
use polarity_backend::presence::Presence;
use polarity_backend::say;
use polarity_backend::words::LANGUAGES as LANGUAGES_OF_APP;
use polarity_backend::words::{self, t};
use std::cell::Cell;
use std::collections::BTreeSet;
use std::rc::Rc;
use std::time::Duration;
use uiui::color::Color;
use uiui::colors::DynamicColor;
use uiui::flow::flow;
use uiui::geometry::{rect, size};
use uiui::layer::{Contents, CornerCurve, Layer};
use uiui::letters::morph;
use uiui::mark::Mark;
use uiui::{
    Dialog, DialogAction, GlassButton, GlassButtonSize, PresentationHost, PresentationResult, Select, SelectOption,
    Slider, Symbol, TextField, TextFieldEvent, ValueChanged,
};

const SECTION_GAP: f32 = 32.0;
const SIDEBAR: f32 = 248.0;
/// For subtitles, of those that come with the system and the one that comes with this app.
const FONTS: &[&str] = if cfg!(windows) {
    &[FONT, "Arial", "Calibri", "Verdana", "Trebuchet MS", "Bahnschrift", "Georgia", "Consolas", DYSLEXIC]
} else if cfg!(target_os = "macos") {
    &[FONT, "Arial", "Avenir Next", "Verdana", "Trebuchet MS", "Futura", "Georgia", "Menlo", DYSLEXIC]
} else {
    &[
        "Noto Sans",
        "DejaVu Sans",
        "Liberation Sans",
        "Ubuntu",
        "Cantarell",
        "DejaVu Serif",
        "DejaVu Sans Mono",
        DYSLEXIC,
    ]
};
/// From the edge of the window to the panel, and from that of the sidebar to what is in it.
const EDGE: f32 = 10.0;
const PANEL_RADIUS: f64 = 20.0;
/// How wide rows get at most.
const COLUMN: f32 = 680.0;
/// How high a part is in the sidebar, how far apart they are and their groups, and how far below the field they begin.
const ITEMS: [f32; 4] = [34.0, 2.0, 18.0, 20.0];
/// The same in a window that is too low for that.
const LOW_ITEMS: [f32; 4] = [28.0, 1.0, 8.0, 10.0];
const LOW: f32 = 740.0;
/// How far a part comes when another one was there.
/// How high the search field is.
const FIELD: f32 = 36.0;
/// How long a change waits for the next one before both are written down.
const WRITING: Duration = Duration::from_millis(250);

/// The ground the sidebar lies on, and the panel above it.
const GROUND: DynamicColor = DynamicColor::SYSTEM_GROUPED_BACKGROUND;
pub const PANEL: DynamicColor = DynamicColor { light: Color::hex(0xffffff), dark: Color::hex(0x131315) };

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Part {
    Account,
    #[default]
    Appearance,
    Catalog,
    Notifications,
    Shortcuts,
    Playback,
    Sources,
    Subtitles,
    Addons,
    Services,
    Import,
    Storage,
    About,
}

/// The choice to do as the rest of the computer.
fn as_system() -> &'static str {
    if cfg!(windows) { t("Match Windows") } else { t("Match System") }
}

impl Part {
    /// As the sidebar has them, those that belong together below one heading.
    // In every language.
    const GROUPS: [(&'static str, &'static [Self]); 4] = [
        ("General", &[Self::Account, Self::Appearance, Self::Catalog, Self::Notifications, Self::Shortcuts]),
        ("Watching|settings", &[Self::Playback, Self::Sources, Self::Subtitles]),
        ("Connections", &[Self::Addons, Self::Services, Self::Import]),
        ("Polarity", &[Self::Storage, Self::About]),
    ];

    const COUNT: usize = Self::About as usize + 1;

    fn title(self) -> &'static str {
        match self {
            Self::Account => t("Account"),
            Self::Appearance => t("Appearance"),
            Self::Catalog => t("Catalog"),
            Self::Notifications => t("Notifications"),
            Self::Shortcuts => t("Shortcuts"),
            Self::Playback => t("Playback"),
            Self::Sources => t("Sources"),
            Self::Subtitles => t("Subtitles"),
            Self::Addons => t("Add-ons"),
            Self::Services => t("Services"),
            Self::Import => t("Import"),
            Self::Storage => t("Storage"),
            Self::About => t("About"),
        }
    }

    fn symbol(self) -> Symbol {
        match self {
            Self::Account => Symbol::PERSON_CIRCLE,
            Self::Appearance => symbols::CONTRAST,
            Self::Catalog => symbols::GRID,
            Self::Notifications => symbols::BELL,
            Self::Shortcuts => symbols::KEYBOARD,
            Self::Playback => symbols::PLAY_CIRCLE,
            Self::Sources => symbols::STACK,
            Self::Subtitles => symbols::CAPTIONS,
            Self::Addons => symbols::PUZZLE,
            Self::Services => symbols::LINK,
            Self::Import => symbols::TRAY,
            Self::Storage => symbols::DISK,
            Self::About => symbols::INFO,
        }
    }
}

struct Line {
    label: &'static str,
    about: Option<&'static str>,
    control: Control,
}

/// Something at the end of a row that the arrow keys can go to.
type Control = Box<dyn Fn(&mut Window, &mut App) -> Div>;

fn control<V: Focusable + Render>(view: Entity<V>) -> Control {
    Box::new(move |window, cx| reach(&view, window, cx))
}

struct Group {
    part: Part,
    heading: &'static str,
    lines: Vec<Line>,
    /// Whether it has any use as the settings are.
    counts: fn(&Values) -> bool,
}

fn always(_: &Values) -> bool {
    true
}

/// Whether there is a key for TMDB, and whether it is used.
fn has_key(values: &Values) -> bool {
    values.tmdb_key.as_deref().is_some_and(|key| !key.trim().is_empty())
}

fn uses_tmdb(values: &Values) -> bool {
    values.tmdb_enabled && has_key(values)
}

/// Something a search can lead to, by what is written before it.
struct Named {
    label: SharedString,
    /// What else is written there.
    about: SharedString,
}

/// One line below the search field: a part, or a setting that is in it.
#[derive(Clone)]
struct Hit {
    part: Part,
    label: Option<SharedString>,
}

/// How a field with a button beside it is doing.
#[derive(Default)]
enum Asked {
    #[default]
    Nothing,
    Waiting(#[expect(dead_code, reason = "dropping it gives the request up")] Task<()>),
    Done(SharedString),
    Failed(SharedString),
}

pub struct Close;
// In every language.
const SCALES: &[(bool, &str)] = &[(false, "Stars"), (true, "Numbers from 0.0 to 10.0")];

/// A newer version is to be put in place.
pub struct Restart;
/// The newer version is to be asked for.
pub struct Newer;
/// What is new is to be told again.
pub struct News;

/// Somebody else watches now, and has other settings.
pub struct Turned(pub Part);

type Change = Box<dyn Fn(&mut Values)>;

pub struct Settings {
    pub store: Entity<Store>,
    /// As they are once every change is written down.
    values: Values,
    changes: Vec<Change>,
    writing: Option<Task<()>>,
    part: Part,
    /// The part that was drawn last.
    was: Part,
    /// What lies below the part that is seen, and below a result.
    chosen: Mark,
    pointed: Mark,
    find: Entity<TextField>,
    /// All that is nothing but rows.
    groups: Vec<Group>,
    key: Entity<TextField>,
    save_key: Entity<GlassButton>,
    save_key_enabled: bool,
    remove_key: Entity<GlassButton>,
    key_asked: Asked,
    pub addons: Addons,
    link: Entity<TextField>,
    add: Entity<GlassButton>,
    add_enabled: bool,
    link_asked: Asked,
    pub accounts: Vec<Account>,
    pub keys: Keys,
    pub home: Home,
    pub about: About,
    pub shortcuts: shortcuts::Asked,
    /// Who these settings are of.
    who: Option<String>,
    /// Last snapshots observed for parts that display live `Store` data.
    last_household: Option<polarity_backend::household::Household>,
    last_downloads: Vec<DownloadSig>,
    /// Gives all shortcuts their first keys again.
    again: Entity<GlassButton>,
    pub host: Entity<PresentationHost>,
    /// What somebody was asked about a list.
    pub question: Option<accounts::Question>,
    /// What the buttons of a controller do, on pages and then in films.
    pub buttons: [Vec<Entity<Select>>; 2],
    clear: Entity<GlassButton>,
    /// Changes the folder for downloads.
    folder: Entity<GlassButton>,
    /// How much the cache holds, once it was counted.
    held: Option<u64>,
    /// This copy of the app knows where accounts are.
    has_household: bool,
    pub bring: Bring,
    pub database: Option<Database>,
    scroll: Scroll,
    /// The results, and the one the arrow keys are at.
    list: Scroll,
    at: Option<usize>,
    /// In how many frames what was found is gone to.
    seeks: u8,
    /// The parts in the sidebar, and all that is beside it.
    places: [FocusHandle; Part::COUNT],
    panel: FocusHandle,
    /// How high everything is that scrolls.
    height: Rc<Cell<f32>>,
}

impl EventEmitter<Close> for Settings {}
impl EventEmitter<Restart> for Settings {}
impl EventEmitter<Newer> for Settings {}
impl EventEmitter<News> for Settings {}
impl EventEmitter<Turned> for Settings {}

/// In which TMDB writes about titles.
// In every language.
const CATALOG_LANGUAGES: &[(&str, &str)] = &[
    ("en-US", "English"),
    ("ar-SA", "Arabic"),
    ("zh-CN", "Chinese (Simplified)"),
    ("zh-TW", "Chinese (Traditional)"),
    ("cs-CZ", "Czech"),
    ("da-DK", "Danish"),
    ("nl-NL", "Dutch"),
    ("fi-FI", "Finnish"),
    ("fr-FR", "French"),
    ("de-DE", "German"),
    ("hi-IN", "Hindi"),
    ("id-ID", "Indonesian"),
    ("it-IT", "Italian"),
    ("ja-JP", "Japanese"),
    ("ko-KR", "Korean"),
    ("no-NO", "Norwegian"),
    ("pl-PL", "Polish"),
    ("pt-BR", "Portuguese"),
    ("ru-RU", "Russian"),
    ("es-ES", "Spanish"),
    ("sv-SE", "Swedish"),
    ("th-TH", "Thai"),
    ("tr-TR", "Turkish"),
    ("uk-UA", "Ukrainian"),
    ("vi-VN", "Vietnamese"),
];

/// The numbers in their order, with one more if it isn't among them.
fn with(numbers: &[f64], now: f64) -> Vec<f64> {
    let mut all = numbers.to_vec();
    if !all.contains(&now) {
        // None at all, or as large as one likes, comes before all others.
        let from = usize::from(all.first() == Some(&0.0));
        let at = all[from..].iter().position(|number| *number > now).map_or(all.len(), |at| at + from);
        all.insert(at, now);
    }
    all
}

fn seconds(number: f64) -> String {
    if number == 0.0 { t("Off").to_owned() } else { many!(number as u32; "1 second", "{} seconds") }
}

fn gigabytes(number: f64) -> String {
    if number == 0.0 { t("Any").to_owned() } else { format!("{number} GB") }
}

type Read<T> = fn(&Values) -> T;

/// Makes the rows of the parts, each bound to its setting.
struct Maker<'a, 'b> {
    host: Entity<PresentationHost>,
    values: Values,
    memory: Memory,
    window: &'a mut Window,
    cx: &'a mut Context<'b, Settings>,
}

impl Maker<'_, '_> {
    fn switch(
        &mut self,
        label: &'static str,
        about: Option<&'static str>,
        read: Read<bool>,
        write: fn(&mut Values, bool),
    ) -> Line {
        let on = read(&self.values);
        let switch = switch(on, label, self.cx);
        self.cx
            .subscribe(&switch, move |settings, _, ValueChanged(on): &ValueChanged<bool>, cx| {
                let on = *on;
                settings.change(move |values| write(values, on), cx);
            })
            .detach();
        Line { label, about, control: control(switch) }
    }

    /// The same for what only this app knows.
    fn own_switch(
        &mut self,
        label: &'static str,
        about: Option<&'static str>,
        read: fn(&Memory) -> bool,
        write: fn(&mut Memory, bool),
    ) -> Line {
        let on = read(&self.memory);
        let switch = switch(on, label, self.cx);
        self.cx
            .subscribe(&switch, move |settings, _, ValueChanged(on): &ValueChanged<bool>, cx| {
                settings.store.update(cx, |store, cx| {
                    let told = store.backend.memory().tells_episodes;
                    store.backend.remember(|memory| write(memory, *on));
                    if store.backend.memory().tells_episodes != told {
                        store.refresh_calendar(cx);
                    }
                });
            })
            .detach();
        Line { label, about, control: control(switch) }
    }

    fn choice(
        &mut self,
        label: &'static str,
        about: Option<&'static str>,
        options: impl IntoIterator<Item = (&'static str, &'static str)>,
        read: Read<String>,
        write: fn(&mut Values, &str),
    ) -> Line {
        let options: Vec<_> = options.into_iter().map(|(id, title)| SelectOption::new(id, t(title))).collect();
        let (host, now) = (self.host.clone(), read(&self.values));
        let window = &mut *self.window;
        let select = self
            .cx
            .new(|cx| Select::new(host, label, options, window, cx).size(GlassButtonSize::Small, cx).select(now, cx));
        self.cx
            .subscribe(&select, move |settings, _, ValueChanged(id): &ValueChanged<SharedString>, cx| {
                let id = id.clone();
                settings.change(move |values| write(values, &id), cx);
            })
            .detach();
        Line { label, about, control: control(select) }
    }

    /// The same for what only this app knows.
    fn own_choice<T: Copy + PartialEq + 'static>(
        &mut self,
        label: &'static str,
        about: Option<&'static str>,
        options: &'static [(T, &'static str)],
        read: fn(&Memory) -> T,
        write: fn(&mut Memory, T),
    ) -> Line {
        let titles: Vec<_> = options.iter().map(|(_, title)| SelectOption::new(*title, t(title))).collect();
        let now = options.iter().find(|(value, _)| *value == read(&self.memory)).map_or("", |(_, title)| title);
        let (host, window) = (self.host.clone(), &mut *self.window);
        let select = self
            .cx
            .new(|cx| Select::new(host, label, titles, window, cx).size(GlassButtonSize::Small, cx).select(now, cx));
        self.cx
            .subscribe(&select, move |settings, _, ValueChanged(id): &ValueChanged<SharedString>, cx| {
                if let Some((value, _)) = options.iter().find(|(_, title)| *title == id.as_ref()) {
                    settings.store.update(cx, |store, cx| {
                        store.backend.remember(|memory| write(memory, *value));
                        // Scores are written on many cards.
                        store.refresh_own(cx);
                    });
                }
            })
            .detach();
        Line { label, about, control: control(select) }
    }

    /// Some numbers to choose from. One that another app has set is among them.
    fn numbers(
        &mut self,
        label: &'static str,
        about: Option<&'static str>,
        numbers: &[f64],
        name: fn(f64) -> String,
        read: Read<f64>,
        write: fn(&mut Values, f64),
    ) -> Line {
        let now = read(&self.values);
        let numbers = with(numbers, now);
        let options: Vec<_> =
            numbers.iter().map(|number| SelectOption::new(number.to_string(), name(*number))).collect();
        let (host, window) = (self.host.clone(), &mut *self.window);
        let select = self.cx.new(|cx| {
            Select::new(host, label, options, window, cx).size(GlassButtonSize::Small, cx).select(now.to_string(), cx)
        });
        self.cx
            .subscribe(&select, move |settings, _, ValueChanged(id): &ValueChanged<SharedString>, cx| {
                if let Ok(number) = id.parse::<f64>() {
                    settings.change(move |values| write(values, number), cx);
                }
            })
            .detach();
        Line { label, about, control: control(select) }
    }

    fn text(
        &mut self,
        label: &'static str,
        about: Option<&'static str>,
        example: &'static str,
        read: Read<String>,
        write: fn(&mut Values, &str),
    ) -> Line {
        let now = read(&self.values);
        let field = self.cx.new(|cx| TextField::new(example, cx));
        field.update(self.cx, |field, cx| field.set_text(&now, cx));
        self.cx
            .subscribe(&field, move |settings, field, event: &TextFieldEvent, cx| match event {
                TextFieldEvent::Changed => {
                    let text = field.read(cx).text().trim().to_owned();
                    if text != read(&settings.values) {
                        settings.change(move |values| write(values, &text), cx);
                    }
                }
                TextFieldEvent::Cancelled => cx.emit(Close),
                TextFieldEvent::Submitted => {}
            })
            .detach();
        let wide = self.cx.new(|_| Wide(field));
        Line { label, about, control: control(wide) }
    }

    fn discord(&mut self) -> Group {
        // In every language.
        const SEEN: &[(Presence, &str)] =
            &[(Presence::Off, "Off"), (Presence::App, "Watching on Polarity"), (Presence::Title, "Title and episode")];
        let line = self.own_choice(
            t("Discord status"),
            Some(t("While something plays and Discord is open on this computer")),
            SEEN,
            |memory| memory.presence,
            |memory, presence| memory.presence = presence,
        );
        Group { part: Part::Services, heading: "", lines: vec![line], counts: always }
    }

    fn slider(&mut self, label: &'static str, range: [f64; 2], read: Read<f64>, write: fn(&mut Values, f64)) -> Line {
        let now = read(&self.values);
        let slider = self.cx.new(|cx| Slider::new(0.0, cx).only_sideways());
        slider.update(self.cx, |slider, cx| {
            slider.set_minimum_value(range[0], cx);
            slider.set_maximum_value(range[1], cx);
            slider.set_value(now, false, cx);
            slider.set_accessibility_label(label, cx);
        });
        self.cx
            .subscribe(&slider, move |settings, _, ValueChanged(value): &ValueChanged<f64>, cx| {
                let value = *value;
                settings.change(move |values| write(values, value), cx);
            })
            .detach();
        let wide = self.cx.new(|_| Wide(slider));
        Line { label, about: None, control: control(wide) }
    }

    /// Much is written down as the window opens, so another language needs a new start.
    fn language(&mut self) -> Line {
        let (host, window) = (self.host.clone(), &mut *self.window);
        let label = t("Language");
        let languages = LANGUAGES_OF_APP.iter().map(|(tag, own)| SelectOption::new(*tag, *own));
        let options: Vec<_> = std::iter::once(SelectOption::new("", as_system())).chain(languages).collect();
        let now = self.memory.language.clone();
        let select = self
            .cx
            .new(|cx| Select::new(host, label, options, window, cx).size(GlassButtonSize::Small, cx).select(now, cx));
        self.cx
            .subscribe_in(&select, window, |settings, _, ValueChanged(tag): &ValueChanged<SharedString>, window, cx| {
                settings.store.read(cx).backend.remember(|memory| memory.language = tag.to_string());
                if words::tag_of(tag) == words::spoken() {
                    return;
                }
                settings.ask_restart(t("The other language is there after a restart."), window, cx);
            })
            .detach();
        Line { label, about: None, control: control(select) }
    }

    /// What may be seen here, for whoever has no limit in their profile.
    fn ages(&mut self, space: String) -> Group {
        let label = t("Age limit");
        let now = self.memory.limits.get(&space).map(|limit| limit.age);
        // The older app had other steps.
        let ages: BTreeSet<_> = STEPS.into_iter().chain(now).collect();
        let ages = ages.into_iter().map(|age| SelectOption::new(age.to_string(), age.to_string()));
        let options: Vec<_> = std::iter::once(SelectOption::new("", t("None"))).chain(ages).collect();
        let now = now.map_or_else(String::new, |age| age.to_string());
        let (host, window) = (self.host.clone(), &mut *self.window);
        let select = self
            .cx
            .new(|cx| Select::new(host, label, options, window, cx).size(GlassButtonSize::Small, cx).select(now, cx));
        self.cx
            .subscribe(&select, move |settings, _, ValueChanged(age): &ValueChanged<SharedString>, cx| {
                settings.store.update(cx, |store, cx| {
                    store.backend.remember(|memory| {
                        let before = memory.limits.remove(&space);
                        let hides_unrated = before.is_none_or(|before| before.hides_unrated);
                        let limit = age.parse().ok().map(|age| Limit { age, hides_unrated });
                        memory.limits.extend(limit.map(|limit| (space.clone(), limit)));
                    });
                    store.forget(|_| true, cx);
                });
            })
            .detach();
        let about = Some(t("Titles without an age are hidden too"));
        let line = Line { label, about, control: control(select) };
        Group { part: Part::Catalog, heading: "", lines: vec![line], counts: uses_tmdb }
    }

    fn stremio(&mut self) -> Line {
        let label = t("Open Stremio links in Polarity");
        let switch = switch(self.memory.takes_links, label, self.cx);
        self.cx
            .subscribe(&switch, |settings, _, ValueChanged(on): &ValueChanged<bool>, cx| {
                let backend = &settings.store.read(cx).backend;
                backend.remember(|memory| memory.takes_links = *on);
                backend.claim_links();
            })
            .detach();
        let about = Some(t("Websites use them to add an add-on or to show a title"));
        Line { label, about, control: control(switch) }
    }

    fn own_mpv(&mut self) -> Line {
        let label = t("Use my own mpv settings");
        let switch = switch(self.memory.has_own_mpv, label, self.cx);
        self.cx
            .subscribe(&switch, |settings, _, ValueChanged(on): &ValueChanged<bool>, cx| {
                let backend = settings.store.read(cx).backend.clone();
                backend.remember(|memory| memory.has_own_mpv = *on);
                if !on {
                    return;
                }
                match backend.own_mpv() {
                    Ok(folder) => cx.reveal_path(&folder.join("mpv.conf")),
                    Err(error) => tracing::error!("there is no folder for mpv: {error}"),
                }
            })
            .detach();
        let about = Some(t("From a folder that opens when you turn this on. They count from the next film"));
        Line { label, about, control: control(switch) }
    }

    fn general(&mut self) -> [Group; 7] {
        let look = Group {
            counts: always,
            part: Part::Appearance,
            heading: "",
            lines: vec![
                self.language(),
                self.choice(
                    t("Theme"),
                    None,
                    [("dark", t("Dark")), ("light", t("Light")), ("system", as_system())],
                    |values| values.color_scheme.clone(),
                    |values, id| values.color_scheme = id.to_owned(),
                ),
                self.choice(
                    t("Font"),
                    None,
                    [("polarity", "Polarity Sans"), (design::INTER, "Inter")],
                    // Other apps have more of them.
                    |values| if values.ui_font == design::INTER { design::INTER } else { "polarity" }.to_owned(),
                    |values, id| values.ui_font = id.to_owned(),
                ),
                self.choice(
                    t("Reduce motion"),
                    None,
                    [("system", as_system()), ("on", t("On")), ("off", t("Off"))],
                    |values| values.reduce_motion.clone(),
                    |values, id| values.reduce_motion = id.to_owned(),
                ),
                self.choice(
                    t("Size of cards"),
                    None,
                    [("small", t("Small")), ("medium", t("Medium")), ("large", t("Large"))],
                    |values| values.card_size.clone(),
                    |values, id| values.card_size = id.to_owned(),
                ),
            ],
        };
        let home = Group {
            counts: always,
            part: Part::Appearance,
            heading: t("Home"),
            lines: vec![
                self.choice(
                    t("Start on"),
                    None,
                    [
                        ("home", t("Home")),
                        ("movies", t("Movies")),
                        ("shows", t("Shows")),
                        ("anime", t("Anime")),
                        ("library", t("Library")),
                    ],
                    |values| values.start_page.clone(),
                    |values, id| values.start_page = id.to_owned(),
                ),
                self.switch(
                    t("Show Continue Watching"),
                    Some(t("It is always in the library")),
                    |values| values.show_continue_watching,
                    |values, on| values.show_continue_watching = on,
                ),
                self.switch(
                    t("Rotate featured titles"),
                    None,
                    |values| values.hero_autoplay,
                    |values, on| values.hero_autoplay = on,
                ),
                self.own_switch(
                    t("Badges on titles"),
                    Some(t("New seasons, the ten most popular and great awards")),
                    |memory| memory.shows_badges,
                    |memory, on| memory.shows_badges = on,
                ),
            ],
        };
        let spoilers = Group {
            counts: always,
            part: Part::Appearance,
            heading: t("Spoilers"),
            lines: vec![
                self.switch(
                    t("Hide pictures of episodes"),
                    Some(t("Until you have watched them")),
                    |values| values.hide_episode_thumbs,
                    |values, on| values.hide_episode_thumbs = on,
                ),
                self.switch(
                    t("Hide descriptions of episodes"),
                    Some(t("Until you have watched them")),
                    |values| values.hide_episode_descriptions,
                    |values, on| values.hide_episode_descriptions = on,
                ),
            ],
        };
        let search = Group {
            counts: always,
            part: Part::Catalog,
            heading: t("Search"),
            lines: vec![self.own_switch(
                t("Remember searches"),
                Some(t("On this computer only. Turning it off forgets them")),
                |memory| memory.keeps_searches,
                |memory, on| {
                    memory.keeps_searches = on;
                    if !on {
                        memory.searches.clear();
                    }
                },
            )],
        };
        let catalog = Group {
            counts: has_key,
            part: Part::Catalog,
            heading: "",
            lines: vec![
                self.switch(
                    t("Use TMDB"),
                    Some(t("Without it the catalog comes from Cinemeta. Your key stays saved")),
                    |values| values.tmdb_enabled,
                    |values, on| values.tmdb_enabled = on,
                ),
                self.choice(
                    t("Language"),
                    Some(t("Titles and descriptions")),
                    CATALOG_LANGUAGES.iter().copied(),
                    |values| values.language.clone(),
                    |values, id| values.language = id.to_owned(),
                ),
            ],
        };
        let parts = Group {
            counts: uses_tmdb,
            part: Part::Catalog,
            heading: t("What TMDB is used for"),
            lines: vec![
                self.switch(
                    t("Artwork"),
                    Some(t("Pictures and logos of a title you open")),
                    |values| values.tmdb_modules.artwork,
                    |values, on| values.tmdb_modules.artwork = on,
                ),
                self.switch(
                    t("Descriptions and genres"),
                    None,
                    |values| values.tmdb_modules.basic_info,
                    |values, on| values.tmdb_modules.basic_info = on,
                ),
                self.switch(
                    t("Cast and crew"),
                    None,
                    |values| values.tmdb_modules.credits,
                    |values, on| values.tmdb_modules.credits = on,
                ),
                self.switch(
                    t("Episodes"),
                    Some(t("Their names, pictures and descriptions")),
                    |values| values.tmdb_modules.episodes,
                    |values, on| values.tmdb_modules.episodes = on,
                ),
                self.switch(
                    t("More Like This"),
                    None,
                    |values| values.tmdb_modules.more_like_this,
                    |values, on| values.tmdb_modules.more_like_this = on,
                ),
            ],
        };
        let notices = Group {
            counts: always,
            part: Part::Notifications,
            heading: "",
            lines: vec![
                self.own_switch(
                    t("New episodes"),
                    Some(t("Of the shows in your calendar, also while Polarity is closed")),
                    |memory| memory.tells_episodes,
                    |memory, on| memory.tells_episodes = on,
                ),
                self.own_switch(
                    t("Finished downloads"),
                    Some(t("While you use another window")),
                    |memory| memory.tells_downloads,
                    |memory, on| memory.tells_downloads = on,
                ),
            ],
        };
        [look, home, spoilers, catalog, parts, search, notices]
    }

    fn playback(&mut self) -> [Group; 5] {
        let languages = || std::iter::once(("", t("Original"))).chain(LANGUAGES.iter().copied());
        let player = Group {
            counts: always,
            part: Part::Playback,
            heading: t("Player"),
            lines: vec![
                self.choice(
                    t("Skip back and forward"),
                    None,
                    [("5", t("5 seconds")), ("10", t("10 seconds")), ("15", t("15 seconds")), ("30", t("30 seconds"))],
                    |values| values.seek_step.to_string(),
                    |values, id| values.seek_step = id.parse().unwrap_or(10),
                ),
                self.choice(
                    t("Mouse wheel"),
                    Some(t("Over the film")),
                    [("volume", t("Volume")), ("seek", t("Skip back and forward")), ("none", t("Nothing"))],
                    |values| values.wheel_action.clone(),
                    |values, id| values.wheel_action = id.to_owned(),
                ),
                self.switch(
                    t("Resume where I left off"),
                    None,
                    |values| values.resume_playback,
                    |values, on| values.resume_playback = on,
                ),
                self.numbers(
                    t("Go back a little when resuming"),
                    None,
                    &[0.0, 5.0, 10.0, 30.0],
                    seconds,
                    |values| values.resume_rewind.into(),
                    |values, number| values.resume_rewind = number as u32,
                ),
                self.choice(
                    t("Beside the timeline"),
                    None,
                    [("remaining", t("Time left")), ("elapsed", t("Length")), ("endsAt", t("When it ends"))],
                    |values| values.time_display.clone(),
                    |values, id| values.time_display = id.to_owned(),
                ),
                self.numbers(
                    t("Hide controls after"),
                    None,
                    &[2.0, 3.0, 5.0, 10.0],
                    seconds,
                    |values| values.controls_hide_secs.into(),
                    |values, number| values.controls_hide_secs = number as u32,
                ),
                self.switch(
                    t("Remember the speed"),
                    Some(t("The next film plays as fast as the last one")),
                    |values| values.remember_speed,
                    |values, on| values.remember_speed = on,
                ),
                self.switch(
                    t("Start in full screen"),
                    None,
                    |values| values.start_fullscreen,
                    |values, on| values.start_fullscreen = on,
                ),
                self.own_switch(
                    t("Pause when minimized"),
                    None,
                    |memory| memory.pauses_hidden,
                    |memory, on| memory.pauses_hidden = on,
                ),
            ],
        };
        let picture = Group {
            counts: always,
            part: Part::Playback,
            heading: t("Picture and Sound"),
            lines: vec![
                self.choice(
                    t("Audio language"),
                    None,
                    languages(),
                    |values| values.audio_language.clone(),
                    |values, id| values.audio_language = id.to_owned(),
                ),
                #[cfg(windows)]
                self.own_switch(
                    t("Match the screen to the film"),
                    Some(t("In full screen, if the screen has a rate that goes well with it")),
                    |memory| memory.fits_screen,
                    |memory, on| memory.fits_screen = on,
                ),
                self.own_switch(
                    t("Leave decoding to my receiver"),
                    Some(t("Dolby and DTS go out as they are. Volume and Dialogue Boost do nothing then")),
                    |memory| memory.passes_sound,
                    |memory, on| memory.passes_sound = on,
                ),
                #[cfg(windows)]
                self.own_switch(
                    t("Show HDR as SDR"),
                    Some(t("If HDR films look pale or too dark on your screen")),
                    |memory| memory.flattens_hdr,
                    |memory, on| memory.flattens_hdr = on,
                ),
                self.own_switch(
                    t("Decode without the graphics card"),
                    Some(t("Needs much more power. Only if films show blocks or wrong colours")),
                    |memory| memory.spares_graphics,
                    |memory, on| memory.spares_graphics = on,
                ),
                self.own_mpv(),
            ],
        };
        let episodes = Group {
            counts: always,
            part: Part::Playback,
            heading: t("Episodes"),
            lines: vec![
                self.switch(
                    t("Autoplay the next episode"),
                    None,
                    |values| values.autoplay_next,
                    |values, on| values.autoplay_next = on,
                ),
                self.numbers(
                    t("Ask if I am still watching"),
                    Some(t("When episodes went on by themselves")),
                    &[0.0, 2.0, 3.0, 5.0, 8.0],
                    |count| {
                        if count == 0.0 {
                            t("Never").to_owned()
                        } else {
                            many!(count as u32; "After 1 episode", "After {} episodes")
                        }
                    },
                    |values| values.still_watching_after.into(),
                    |values, number| values.still_watching_after = number as u32,
                ),
                self.switch(
                    t("Skip intros automatically"),
                    Some(t("When an episode has them marked")),
                    |values| values.auto_skip,
                    |values, on| values.auto_skip = on,
                ),
                self.switch(
                    t("Skip recaps automatically"),
                    None,
                    |values| values.auto_skip_recaps.unwrap_or(values.auto_skip),
                    |values, on| values.auto_skip_recaps = Some(on),
                ),
                self.own_switch(
                    t("Ask for a rating"),
                    Some(t("After the end of a film or a season, unless you rated it before")),
                    |memory| memory.asks_rating,
                    |memory, on| memory.asks_rating = on,
                ),
                self.own_choice(
                    t("Rate titles in"),
                    None,
                    SCALES,
                    |memory| memory.rates_in_numbers,
                    |memory, in_numbers| memory.rates_in_numbers = in_numbers,
                ),
                self.numbers(
                    t("Count as watched after"),
                    None,
                    &[80.0, 85.0, 90.0, 92.0, 95.0],
                    |percent| format!("{percent} %"),
                    |values| values.watched_threshold.into(),
                    |values, number| values.watched_threshold = number as u32,
                ),
            ],
        };
        let same = ("same", t("Same as others"));
        let others = |first: &'static str| LANGUAGES.iter().copied().filter(move |(code, _)| *code != first);
        let anime = Group {
            counts: always,
            part: Part::Playback,
            heading: t("Anime"),
            lines: vec![
                self.choice(
                    t("Anime audio"),
                    None,
                    [same, ("ja", "Japanese")].into_iter().chain(others("ja")),
                    |values| {
                        if values.anime_audio_language == "original" {
                            "ja".into()
                        } else {
                            values.anime_audio_language.clone()
                        }
                    },
                    |values, id| values.anime_audio_language = id.to_owned(),
                ),
                self.choice(
                    t("Anime subtitles"),
                    None,
                    [same, ("", t("Off"))].into_iter().chain(others("")),
                    |values| values.anime_subtitle_language.clone(),
                    |values, id| values.anime_subtitle_language = id.to_owned(),
                ),
                self.own_switch(
                    t("Skip filler episodes"),
                    Some(t("And those that only tell an anime again")),
                    |memory| memory.skips_extras,
                    |memory, on| memory.skips_extras = on,
                ),
            ],
        };
        let sources = Group {
            counts: always,
            part: Part::Sources,
            heading: "",
            lines: vec![
                self.switch(
                    t("Pick the best source for me"),
                    Some(t("Starts right away instead of showing the list")),
                    |values| values.auto_pick_source,
                    |values, on| values.auto_pick_source = on,
                ),
                self.switch(
                    t("Prefer my screen's resolution"),
                    None,
                    |values| values.prefer_screen_resolution,
                    |values, on| values.prefer_screen_resolution = on,
                ),
                self.choice(
                    t("Maximum resolution"),
                    None,
                    [("0", t("Any")), ("2160", "4K"), ("1080", "1080p"), ("720", "720p")],
                    |values| values.max_resolution.to_string(),
                    |values, id| values.max_resolution = id.parse().unwrap_or(0),
                ),
                self.switch(
                    t("Hide cinema recordings"),
                    None,
                    |values| values.hide_cam,
                    |values, on| values.hide_cam = on,
                ),
                self.choice(
                    t("Sort by"),
                    None,
                    [
                        ("best", t("Best match")),
                        ("quality", t("Highest quality")),
                        ("sizeDesc", t("Largest file")),
                        ("sizeAsc", t("Smallest file")),
                    ],
                    |values| values.source_sort.clone(),
                    |values, id| values.source_sort = id.to_owned(),
                ),
                self.numbers(
                    t("Largest film"),
                    Some(t("Larger files are left out, for slow connections")),
                    &[0.0, 5.0, 10.0, 20.0, 40.0, 80.0],
                    gigabytes,
                    |values| values.max_movie_size_gb.into(),
                    |values, number| values.max_movie_size_gb = number as f32,
                ),
                self.numbers(
                    t("Largest episode"),
                    None,
                    &[0.0, 1.0, 2.0, 4.0, 8.0, 15.0],
                    gigabytes,
                    |values| values.max_episode_size_gb.into(),
                    |values, number| values.max_episode_size_gb = number as f32,
                ),
                self.text(
                    t("Leave out files with"),
                    Some(t("Words in their names, with commas between them")),
                    "3D, HC",
                    |values| values.exclude_keywords.clone(),
                    |values, words| values.exclude_keywords = words.to_owned(),
                ),
            ],
        };
        [player, picture, episodes, anime, sources]
    }

    fn subtitles(&mut self) -> [Group; 2] {
        let languages = || std::iter::once(("", t("Off"))).chain(LANGUAGES.iter().copied());
        let which = Group {
            counts: always,
            part: Part::Subtitles,
            heading: "",
            lines: vec![
                self.choice(
                    t("Language"),
                    None,
                    languages(),
                    |values| values.subtitle_language.clone(),
                    |values, id| values.subtitle_language = id.to_owned(),
                ),
                self.choice(
                    t("Show subtitles"),
                    None,
                    [("always", t("Always")), ("foreign", t("Only for foreign audio"))],
                    |values| values.subtitle_mode.clone(),
                    |values, id| values.subtitle_mode = id.to_owned(),
                ),
            ],
        };
        const FROM_FILE: &str = "from-subtitles";
        let look = Group {
            counts: always,
            part: Part::Subtitles,
            heading: t("Style"),
            lines: vec![
                self.choice(
                    t("Font"),
                    None,
                    std::iter::once((FROM_FILE, t("From the subtitles")))
                        .chain(FONTS.iter().map(|font| (*font, *font))),
                    |values| {
                        let style = &values.subtitle_style;
                        if style.font_from_subtitles.unwrap_or(true) { FROM_FILE.into() } else { style.font.clone() }
                    },
                    |values, id| {
                        let own = id != FROM_FILE;
                        values.subtitle_style.font_from_subtitles = Some(!own);
                        values.subtitle_style.font = if own { id.to_owned() } else { FONT.into() };
                    },
                ),
                self.slider(
                    t("Size"),
                    [60.0, 180.0],
                    |values| values.subtitle_style.size.into(),
                    |values, value| values.subtitle_style.size = value.round() as u32,
                ),
                self.slider(
                    t("Position"),
                    [0.0, 40.0],
                    |values| values.subtitle_style.raise.into(),
                    |values, value| values.subtitle_style.raise = value.round() as u32,
                ),
                self.choice(
                    t("Colour"),
                    None,
                    [
                        ("#FFFFFF", t("White")),
                        ("#FFE45C", t("Yellow")),
                        ("#6BE3FF", t("Cyan")),
                        ("#7CF29A", t("Green")),
                    ],
                    |values| values.subtitle_style.color.to_uppercase(),
                    |values, id| values.subtitle_style.color = id.to_owned(),
                ),
                self.choice(
                    t("Outline"),
                    None,
                    [("none", t("None")), ("thin", t("Thin")), ("medium", t("Medium")), ("thick", t("Thick"))],
                    |values| values.subtitle_style.outline.clone(),
                    |values, id| values.subtitle_style.outline = id.to_owned(),
                ),
                self.choice(
                    t("Background"),
                    None,
                    [("0", t("None")), ("40", t("Light|ground")), ("75", t("Dark|ground"))],
                    |values| values.subtitle_style.background.to_string(),
                    |values, id| values.subtitle_style.background = id.parse().unwrap_or(0),
                ),
            ],
        };
        [which, look]
    }
}

/// Gives a slider or a field a width.
struct Wide<V>(Entity<V>);

impl<V: Focusable> Focusable for Wide<V> {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.0.focus_handle(cx)
    }
}

impl<V: Render> Render for Wide<V> {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().w(px(220.0)).child(self.0.clone())
    }
}

impl Settings {
    pub fn new(
        part: Part,
        store: Entity<Store>,
        host: Entity<PresentationHost>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let find = cx.new(|cx| TextField::new(t("Search"), cx).symbol(Symbol::MAGNIFYING_GLASS));
        cx.subscribe(&find, |settings, find, event: &TextFieldEvent, cx| match event {
            TextFieldEvent::Changed => {
                (settings.at, settings.list) = (None, Scroll::default());
                cx.notify();
            }
            TextFieldEvent::Cancelled if !find.read(cx).text().is_empty() => {
                find.update(cx, |find, cx| find.set_text("", cx));
                cx.notify();
            }
            TextFieldEvent::Cancelled => cx.emit(Close),
            TextFieldEvent::Submitted => {
                let hits = settings.hits(cx);
                // Others are only about it.
                let words = settings.words(cx);
                let called =
                    || hits.iter().position(|hit| hit.label.as_ref().is_some_and(|label| finds(label, &words)));
                if let Some(hit) = hits.get(settings.at.or_else(called).unwrap_or(0)) {
                    settings.open(hit.clone(), cx);
                }
            }
        })
        .detach();
        let backend = store.read(cx).backend.clone();
        let values = backend.core.settings();
        let has_key = has_key(&values);
        let buttons_host = host.clone();
        let mut maker =
            Maker { host, values: values.clone(), memory: backend.memory(), window: &mut *window, cx: &mut *cx };
        let mut groups = Vec::from(maker.general());
        groups.extend(backend.unlimited_space().map(|space| maker.ages(space)));
        groups.extend(maker.playback());
        groups.extend(maker.subtitles());
        groups.push(Group { counts: always, part: Part::Addons, heading: "", lines: vec![maker.stremio()] });
        groups.push(maker.discord());

        let key = cx.new(|cx| TextField::new(if has_key { t("A key is saved") } else { t("Your key") }, cx).secret());
        let save_key = button(
            |cx| GlassButton::title(t("Save"), cx).size(GlassButtonSize::Small),
            window,
            cx,
            |settings: &mut Self, _, cx| settings.save_key(cx),
        );
        save_key.update(cx, |save, cx| save.set_enabled(false, cx));
        let remove_key = button(
            |cx| GlassButton::title(t("Remove Key"), cx).size(GlassButtonSize::Small),
            window,
            cx,
            |settings: &mut Self, _, cx| settings.save_key(cx),
        );
        cx.subscribe(&key, |settings, key, event: &TextFieldEvent, cx| match event {
            TextFieldEvent::Submitted if settings.save_key_enabled => settings.save_key(cx),
            TextFieldEvent::Submitted => {}
            TextFieldEvent::Cancelled => cx.emit(Close),
            TextFieldEvent::Changed => {
                let has_key = !key.read(cx).text().trim().is_empty();
                if settings.save_key_enabled != has_key {
                    settings.save_key_enabled = has_key;
                    settings.save_key.update(cx, |save, cx| save.set_enabled(has_key, cx));
                }
                cx.notify();
            }
        })
        .detach();
        let link = cx.new(|cx| TextField::new("https://…/manifest.json", cx));
        let add = button(
            |cx| GlassButton::title(t("Add"), cx).size(GlassButtonSize::Small),
            window,
            cx,
            |settings: &mut Self, window, cx| settings.add(window, cx),
        );
        add.update(cx, |add, cx| add.set_enabled(false, cx));
        cx.subscribe_in(&link, window, |settings, link, event: &TextFieldEvent, window, cx| match event {
            TextFieldEvent::Submitted => settings.add(window, cx),
            TextFieldEvent::Cancelled => cx.emit(Close),
            TextFieldEvent::Changed => {
                let has_link = !link.read(cx).text().trim().is_empty();
                if settings.add_enabled != has_link {
                    settings.add_enabled = has_link;
                    settings.add.update(cx, |add, cx| add.set_enabled(has_link, cx));
                }
                cx.notify();
            }
        })
        .detach();
        let clear = button(
            |cx| GlassButton::title(t("Clear"), cx).size(GlassButtonSize::Small),
            window,
            cx,
            |settings: &mut Self, _, cx| {
                let backend = settings.store.read(cx).backend.clone();
                settings.store.update(cx, |store, cx| store.forget(|_| true, cx));
                settings.held = Some(0);
                settings.clear.update(cx, |clear, cx| clear.tell(t("Cleared"), cx));
                backend.spawn({
                    let backend = backend.clone();
                    async move { backend.core.clear_cache() }
                });
                cx.notify();
            },
        );
        let folder = button(
            |cx| GlassButton::title(t("Change"), cx).size(GlassButtonSize::Small),
            window,
            cx,
            |settings: &mut Self, _, cx| settings.choose_folder(cx),
        );
        let counting = backend.spawn({
            let backend = backend.clone();
            async move { backend.core.cache_size_bytes() }
        });
        cx.spawn(async move |settings, cx| {
            let held = counting.await.ok();
            settings
                .update(cx, |settings, cx| {
                    settings.held = settings.held.or(held);
                    cx.notify();
                })
                .ok();
        })
        .detach();
        cx.on_release(|settings, cx| settings.write(cx)).detach();
        let accounts = accounts::list(&store, window, cx);
        let keys = keyed::list(&store, window, cx);
        let way = bring::list(&store, window, cx);
        let database = dev_database::list(window, cx);
        let home = Home::new(window, cx);
        let about = about::list(&store, window, cx);
        // Whoever signs in brings settings of their own.
        cx.observe(&store, |settings, store, cx| {
            let (who_changed, part_changed) = {
                let store = store.read(cx);
                let who_now = store.household.as_ref().and_then(|household| household.now.as_deref());
                let who_changed = who_now != settings.who.as_deref();
                if who_changed {
                    settings.who = who_now.map(str::to_owned);
                }
                let part_changed = match settings.part {
                    Part::Account => {
                        let changed = store.household != settings.last_household;
                        if changed {
                            settings.last_household = store.household.clone();
                        }
                        changed
                    }
                    Part::Storage => {
                        let now = store.downloads();
                        let same = downloads_same(&settings.last_downloads, now);
                        if !same {
                            store_downloads_sig(&mut settings.last_downloads, now);
                        }
                        !same
                    }
                    Part::About => settings.about.turns(store),
                    _ => false,
                };
                (who_changed, part_changed)
            };
            if who_changed {
                cx.emit(Turned(Part::Account));
            }
            if who_changed || part_changed {
                cx.notify();
            }
        })
        .detach();
        let (who, last_household, last_downloads) = {
            let store = store.read(cx);
            let mut downloads = Vec::new();
            if part == Part::Storage {
                store_downloads_sig(&mut downloads, store.downloads());
            }
            (
                store.household.as_ref().and_then(|household| household.now.clone()),
                (part == Part::Account).then(|| store.household.clone()).flatten(),
                downloads,
            )
        };
        let again = button(
            |cx| GlassButton::title(t("Reset"), cx).size(GlassButtonSize::Small),
            window,
            cx,
            |settings: &mut Self, _, cx| shortcuts::reset(settings, cx),
        );
        let has_household = store.read(cx).household.is_some();
        let buttons = shortcuts::buttons(&store, &buttons_host, window, cx);
        let mut settings = Self {
            store,
            accounts,
            keys,
            home,
            about,
            who,
            last_household,
            last_downloads,
            shortcuts: shortcuts::Asked::default(),
            again,
            host: buttons_host.clone(),
            question: None,
            buttons,
            values,
            changes: Vec::new(),
            writing: None,
            part,
            was: part,
            chosen: Mark::default(),
            pointed: Mark::default(),
            find,
            groups,
            key,
            save_key,
            save_key_enabled: false,
            remove_key,
            key_asked: Asked::Nothing,
            addons: Addons::default(),
            link,
            add,
            add_enabled: false,
            link_asked: Asked::Nothing,
            clear,
            folder,
            held: None,
            has_household,
            bring: way,
            database,
            scroll: Scroll::default(),
            list: Scroll::default(),
            at: None,
            seeks: 0,
            places: std::array::from_fn(|_| cx.focus_handle().tab_stop(true)),
            panel: cx.focus_handle(),
            height: Rc::default(),
        };
        cx.subscribe(&buttons_host, |settings, _, result: &PresentationResult, cx| match result {
            PresentationResult::Action(id) if id == guard::DROP => guard::drop_passkey(settings, cx),
            PresentationResult::Action(id) if id == home::LEAVE => home::leave(settings, cx),
            PresentationResult::Action(id) if id == home::DELETE => home::delete(settings, cx),
            PresentationResult::Action(id) if about::write(id, cx) => {}
            PresentationResult::Cancelled => guard::closed(settings, cx),
            _ => accounts::answered(settings, result, cx),
        })
        .detach();
        addons::list(&mut settings, window, cx);
        home::prepare(&mut settings, window, cx);
        settings
    }

    pub fn ask(&self, dialog: Dialog, window: &mut Window, cx: &mut Context<Self>) {
        self.host.update(cx, |host, cx| host.present_dialog(dialog, window, cx));
    }

    pub fn ask_restart(&mut self, why: &'static str, window: &mut Window, cx: &mut Context<Self>) {
        self.question = Some(accounts::Question::Restart);
        let dialog = Dialog {
            title: t("Restart Polarity?").into(),
            message: why.into(),
            actions: vec![
                DialogAction::new("not now", t("Not Now")).cancels(),
                DialogAction::new(accounts::RESTART, t("Restart")).preferred(),
            ],
            ..Dialog::default()
        };
        self.ask(dialog, window, cx);
    }

    pub fn ask_reset(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.question = Some(accounts::Question::Reset);
        let dialog = Dialog {
            title: t("Reset all settings?").into(),
            message: t("Your list, progress, shortcuts, add-ons and accounts stay.").into(),
            actions: vec![
                DialogAction::new("not now", t("Cancel")).cancels(),
                DialogAction::new(accounts::RESET, t("Reset")).destructive(),
            ],
            ..Dialog::default()
        };
        self.ask(dialog, window, cx);
    }

    /// Everything here is made anew after that.
    pub fn reset(&mut self, cx: &mut Context<Self>) {
        // What still waits to be written would come back.
        (self.changes, self.writing) = (Vec::new(), None);
        let backend = self.store.read(cx).backend.clone();
        if let Err(error) = backend.reset_settings() {
            tracing::error!("the settings were not reset: {error:#}");
        }
        design::dress(&backend.core.settings(), None, cx);
        cx.emit(Turned(Part::About));
    }

    /// Goes to a part, from its beginning.
    pub fn is_at_account(&self) -> bool {
        self.part == Part::Account
    }

    fn show(&mut self, part: Part, cx: &mut Context<Self>) {
        self.part = part;
        self.scroll = Scroll::default();
        found::forget(cx);
        self.shortcuts = shortcuts::Asked::default();
        let store = self.store.read(cx);
        match part {
            Part::Account => self.last_household = store.household.clone(),
            Part::Storage => store_downloads_sig(&mut self.last_downloads, store.downloads()),
            Part::About => drop(self.about.turns(store)),
            _ => {}
        }
        cx.notify();
    }

    /// Puts the cursor into the search field.
    pub fn find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.find.update(cx, |find, cx| find.select_all(cx));
        let focus = self.find.focus_handle(cx);
        window.focus(&focus, cx);
    }

    fn change(&mut self, change: impl Fn(&mut Values) + 'static, cx: &mut Context<Self>) {
        change(&mut self.values);
        design::dress(&self.values, None, cx);
        self.changes.push(Box::new(change));
        self.writing = Some(cx.spawn(async move |settings, cx| {
            cx.background_executor().timer(WRITING).await;
            settings.update(cx, |settings, cx| settings.write(cx)).ok();
        }));
        cx.notify();
    }

    fn write(&mut self, cx: &mut App) {
        let changes = std::mem::take(&mut self.changes);
        if changes.is_empty() {
            return;
        }
        let backend = self.store.read(cx).backend.clone();
        let before = backend.core.settings();
        if let Err(error) = backend.change_settings(|values| changes.iter().for_each(|change| change(values))) {
            tracing::error!("the settings were not saved: {error:#}");
        }
        let from = |values: &Values| (values.language.clone(), values.tmdb_enabled, values.tmdb_modules.clone());
        if from(&self.values) != from(&before) {
            self.store.update(cx, |store, cx| store.forget(|_| true, cx));
        }
    }

    /// Asks where films go that are downloaded from now on.
    fn choose_folder(&mut self, cx: &mut Context<Self>) {
        let chosen =
            cx.prompt_for_paths(PathPromptOptions { files: false, directories: true, multiple: false, prompt: None });
        cx.spawn(async move |settings, cx| {
            let Ok(Ok(Some(folders))) = chosen.await else { return };
            settings
                .update(cx, |settings, cx| {
                    let core = &settings.store.read(cx).backend.core;
                    if let Err(error) = core.downloads.set_folder(folders.into_iter().next()) {
                        tracing::error!("the folder was not changed: {error}");
                    }
                    cx.notify();
                })
                .ok();
        })
        .detach();
    }

    fn save_key(&mut self, cx: &mut Context<Self>) {
        let key = self.key.read(cx).text().trim().to_owned();
        let backend = self.store.read(cx).backend.clone();
        let new = Some(key.clone()).filter(|key| !key.is_empty());
        let keep = |values: &mut Values| {
            values.tmdb_enabled |= new.is_some();
            values.tmdb_key = new.clone();
        };
        keep(&mut self.values);
        if let Err(error) = backend.change_settings(keep) {
            tracing::error!("the key was not saved: {error:#}");
        }
        self.key.update(cx, |field, cx| {
            field.set_text("", cx);
            field.set_placeholder(if key.is_empty() { t("Your key") } else { t("A key is saved") }, cx);
        });
        self.save_key_enabled = false;
        self.store.update(cx, |store, cx| store.forget(|_| true, cx));
        if key.is_empty() {
            self.key_asked = Asked::Done(t("The catalog now comes from Cinemeta.").into());
            self.save_key.update(cx, |save, cx| save.set_enabled(false, cx));
            return cx.notify();
        }
        self.save_key.update(cx, |save, cx| save.set_busy(true, cx));
        let work = backend.spawn({
            let backend = backend.clone();
            async move { backend.catalog.try_key().await }
        });
        self.key_asked = Asked::Waiting(cx.spawn(async move |settings, cx| {
            let answer = work.await;
            settings
                .update(cx, |settings, cx| {
                    settings.save_key.update(cx, |save, cx| {
                        save.set_busy(false, cx);
                        if matches!(answer, Ok(Ok(()))) {
                            save.tell(t("Saved"), cx);
                        }
                    });
                    settings.key_asked = match answer {
                        Ok(Ok(())) => Asked::Done(t("The key works. The catalog now comes from TMDB.").into()),
                        Ok(Err(error)) => Asked::Failed(plain_words(&error)),
                        Err(_) => Asked::Nothing,
                    };
                    cx.notify();
                })
                .ok();
        }));
        cx.notify();
    }

    /// Adds the add-on of a link that somebody opened elsewhere.
    pub fn add_from(&mut self, link: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.link.update(cx, |field, cx| field.set_text(link, cx));
        self.add(window, cx);
        self.open(Hit { part: Part::Addons, label: Some(t("Add an add-on").into()) }, cx);
    }

    /// Shows whose code came with a link, to let them in or not.
    pub fn look_at_device(&mut self, code: &str, cx: &mut Context<Self>) {
        home::look_at(self, code, cx);
        self.open(Hit { part: Part::Account, label: Some(t("Another device").into()) }, cx);
    }

    fn add(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let link = self.link.read(cx).text().trim().to_owned();
        if link.is_empty() || matches!(self.link_asked, Asked::Waiting(_)) {
            return;
        }
        self.add.update(cx, |add, cx| add.set_busy(true, cx));
        let backend = self.store.read(cx).backend.clone();
        let work = backend.spawn({
            let backend = backend.clone();
            async move { backend.core.addon_install(&link).await }
        });
        self.link_asked = Asked::Waiting(cx.spawn_in(window, async move |settings, cx| {
            let answer = work.await;
            settings
                .update_in(cx, |settings, window, cx| {
                    settings.add.update(cx, |add, cx| add.set_busy(false, cx));
                    settings.link_asked = match answer {
                        Ok(Ok(addon)) => {
                            settings.link.update(cx, |link, cx| link.set_text("", cx));
                            if settings.add_enabled {
                                settings.add_enabled = false;
                                settings.add.update(cx, |add, cx| add.set_enabled(false, cx));
                            }
                            addons::list(settings, window, cx);
                            settings.add.update(cx, |add, cx| add.tell(t("Added"), cx));
                            Asked::Done(say!("{} was added.", addon.manifest.name).into())
                        }
                        Ok(Err(error)) => {
                            tracing::info!("the add-on was not added: {error}");
                            Asked::Failed(t("No add-on answered at this link.").into())
                        }
                        Err(_) => Asked::Nothing,
                    };
                    cx.notify();
                })
                .ok();
        }));
        cx.notify();
    }

    /// What came of the last try. While one goes on, the button says so.
    fn answer(&self, asked: &Asked, otherwise: &'static str) -> Note {
        match asked {
            Asked::Nothing | Asked::Waiting(_) => otherwise.into(),
            Asked::Done(words) => words.clone().into(),
            Asked::Failed(words) => Note::problem(words.clone()),
        }
    }

    /// The rows of a part.
    fn rows(&self, part: Part, window: &mut Window, cx: &mut Context<Self>) -> Vec<Piece> {
        if part == Part::Shortcuts {
            return shortcuts::view(self, &self.again, window, cx);
        }
        let groups = self.groups.iter().filter(|group| group.part == part && (group.counts)(&self.values));
        let cards = groups.map(|Group { heading, lines, .. }| {
            let lines: Vec<_> = lines
                .iter()
                .map(|Line { label, about, control }| {
                    row(*label, about.map(Into::into), Some(control(window, cx).into_any_element()), window, cx)
                })
                .collect();
            section(*heading, lines, None, window, cx)
        });
        cards.collect()
    }

    /// All that can be found in a part.
    fn named(&self, part: Part) -> Vec<Named> {
        let named = |label: &str, about: &str| Named { label: label.to_owned().into(), about: about.to_owned().into() };
        let groups = self.groups.iter().filter(|group| group.part == part && (group.counts)(&self.values));
        let lines = groups.flat_map(|group| &group.lines);
        let mut all: Vec<_> = lines.map(|line| named(line.label, line.about.unwrap_or_default())).collect();
        match part {
            Part::Account => all.extend(home::NAMED.map(|(label, about)| named(t(label), about))),
            Part::Shortcuts => {
                all.extend(Act::ALL.iter().map(|act| named(act.label(), "keys keyboard")));
                all.extend(
                    shortcuts::CONTROLLER.map(|name| named(t(name), "gamepad buttons tv xbox playstation nintendo")),
                );
            }
            Part::Catalog => all.push(named(t("TMDB key"), "artwork language cinemeta catalog")),
            Part::Addons => {
                all.extend(
                    self.addons.all.iter().map(|addon| named(&addon.name, addon.about.as_deref().unwrap_or_default())),
                );
                all.push(named(t("Add an add-on"), "manifest link"));
            }
            Part::Services => {
                all.extend(
                    self.accounts
                        .iter()
                        .map(|account| named(account.name(), "sign in import sync anime list watched history")),
                );
                all.extend(keyed::names().map(|(label, about)| named(&label, about)));
            }
            Part::Import => all.extend(bring::names().map(|(label, about)| named(&label, about))),
            Part::Storage => all.extend([
                named(t("Folder"), "downloads"),
                named(t("On the disk"), "downloads"),
                named(t("Artwork and lists"), "cache clear"),
            ]),
            Part::About => all.extend(about::names().map(|(label, about)| named(label, about))),
            _ => {}
        }
        all
    }

    /// What the words in the field are found in, each part with its settings below it.
    fn hits(&self, cx: &App) -> Vec<Hit> {
        let words = self.words(cx);
        let mut hits = Vec::new();
        if words.is_empty() {
            return hits;
        }
        for part in Part::GROUPS.iter().flat_map(|(_, parts)| *parts).copied().filter(|part| self.has(*part)) {
            let own =
                self.named(part).into_iter().filter(|named| finds(&named.label, &words) || finds(&named.about, &words));
            let own: Vec<_> = own.map(|named| Hit { part, label: Some(named.label) }).collect();
            if !own.is_empty() || finds(part.title(), &words) {
                hits.push(Hit { part, label: None });
                hits.extend(own);
            }
        }
        hits
    }

    /// Opens the part of what was found, and shows where it is there.
    fn open(&mut self, hit: Hit, cx: &mut Context<Self>) {
        if self.part != hit.part {
            self.show(hit.part, cx);
        }
        found::forget(cx);
        self.seeks = 0;
        match hit.label {
            Some(label) => {
                found::look_for(label, cx);
                self.seeks = 3;
            }
            None => self.scroll.go(0.0, cx.background_executor().now()),
        }
        cx.notify();
    }

    /// Goes to what was found, once it was drawn and everything knows how high it is.
    fn seek(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.seeks == 0 {
            return;
        }
        window.request_animation_frame();
        self.seeks -= 1;
        if self.seeks == 0
            && let Some(place) = found::place(cx)
        {
            let middle = (BAR + f32::from(window.viewport_size().height)) / 2.0;
            let way = f32::from(place.center().y) - middle;
            self.scroll.go(f64::from(self.scroll.offset(1.0) + way), cx.background_executor().now());
        }
    }

    /// What a part has besides rows with a control.
    fn blocks(&self, part: Part, window: &mut Window, cx: &mut Context<Self>) -> Vec<Piece> {
        match part {
            Part::Catalog => {
                let note = self.answer(&self.key_asked, t("Your own key brings more artwork, in your language."));
                // With one that is saved and nothing written, there is only that one to take away.
                let is_kept =
                    has_key(&self.values) && !self.save_key_enabled && !matches!(self.key_asked, Asked::Waiting(_));
                let field = Piece::new(
                    "key",
                    field(&self.key, if is_kept { &self.remove_key } else { &self.save_key }, window, cx),
                );
                vec![section(t("TMDB key"), [field], Some(note), window, cx)]
            }
            Part::Addons => {
                let note = self.answer(&self.link_asked, t("The link to its manifest."));
                let field = Piece::new("link", field(&self.link, &self.add, window, cx));
                let add = section(t("Add an add-on"), [field], Some(note), window, cx);
                addons::view(self, window, cx).into_iter().chain([add]).collect()
            }
            Part::Account => home::view(&self.home, &self.store, window, cx),
            Part::Services => {
                let accounts = (!self.accounts.is_empty()).then(|| accounts::view(&self.accounts, window, cx));
                accounts.into_iter().chain(keyed::view(self, window, cx)).collect()
            }
            Part::Import => bring::view(self, window, cx),
            Part::Storage => {
                let held = self.held.map_or(t("Calculating…").to_owned(), |bytes| match bytes as f64 / 1e6 {
                    megabytes if megabytes >= 1000.0 => format!("{:.1} GB", megabytes / 1000.0),
                    megabytes => format!("{megabytes:.0} MB"),
                });
                let clear = Some(reach(&self.clear, window, cx).into_any_element());
                let rows = [row(t("Artwork and lists"), Some(held.into()), clear, window, cx)];
                let note = t("Your list and progress stay.").into();
                let store = self.store.read(cx);
                let (count, bytes) = store
                    .downloads()
                    .iter()
                    .filter_map(|entry| entry.download.as_deref())
                    .fold((0usize, 0u64), |(count, bytes), download| (count + 1, bytes + download.received));
                let about = match count {
                    0 => t("Nothing yet").to_owned(),
                    count => format!("{}, {}", many!(count; "1 file", "{} files"), downloads::size(bytes)),
                };
                let path = store.backend.core.downloads.dir().display().to_string();
                let change = Some(reach(&self.folder, window, cx).into_any_element());
                let secondary = color(DynamicColor::SECONDARY_LABEL, window, cx);
                let about = Some(div().text_color(secondary).child(morph("kept", about).ends()).into_any_element());
                let films = [
                    row(t("Folder"), Some(path.into()), change, window, cx),
                    row(t("On the disk"), None, about, window, cx),
                ];
                let moved = t("What is there already stays where it is when you choose another folder.").into();
                vec![
                    section(t("Downloads"), films, Some(moved), window, cx),
                    section(t("Cache"), rows, Some(note), window, cx),
                ]
            }
            Part::About => about::view(self, window, cx),
            _ => Vec::new(),
        }
    }

    /// Everything on the panel below its title.
    fn content(&self, window: &mut Window, cx: &mut Context<Self>) -> Vec<Piece> {
        let mut all: Vec<_> =
            (self.part == Part::Subtitles).then(|| Piece::new("sample", self.sample(window, cx))).into_iter().collect();
        let (rows, blocks) = (self.rows(self.part, window, cx), self.blocks(self.part, window, cx));
        // What one has there comes before what is said about it.
        let [first, last] = if matches!(self.part, Part::Services | Part::Catalog | Part::Addons) {
            [blocks, rows]
        } else {
            [rows, blocks]
        };
        all.extend(first.into_iter().chain(last));
        all
    }

    fn has(&self, part: Part) -> bool {
        match part {
            Part::Account => self.has_household,
            _ => true,
        }
    }

    /// Up and down go through the parts, or through what is in one. Left and right change between the two.
    pub fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let key = event.keystroke.key.as_str();
        if addons::key(self, key, cx) {
            return true;
        }
        if matches!(key, "up" | "down") && self.find.focus_handle(cx).is_focused(window) && !self.words(cx).is_empty() {
            self.step(key == "down", window, cx);
            return true;
        }
        let parts: Vec<Part> =
            Part::GROUPS.iter().flat_map(|(_, parts)| *parts).copied().filter(|part| self.has(*part)).collect();
        let done = match (parts.iter().position(|part| self.places[*part as usize].is_focused(window)), key) {
            (Some(at), "up" | "down") => {
                let next = parts[if key == "up" { at.saturating_sub(1) } else { (at + 1).min(parts.len() - 1) }];
                window.focus(&self.places[next as usize], cx);
                self.show(next, cx);
                true
            }
            (Some(_), "right") => steer(&mut self.scroll, "down", &self.panel, window, cx),
            (Some(_), "enter" | "space" | "left") => false,
            _ if steer(&mut self.scroll, key, &self.panel, window, cx) => true,
            (None, "left") => {
                window.focus(&self.places[self.part as usize], cx);
                true
            }
            _ => false,
        };
        if done {
            cx.notify();
        }
        done
    }

    /// Goes to the next result, and keeps it in sight.
    fn step(&mut self, down: bool, window: &Window, cx: &mut Context<Self>) {
        let hits = self.hits(cx);
        let last = hits.len().saturating_sub(1);
        self.at = match self.at {
            _ if hits.is_empty() => None,
            None if !down => None,
            None => Some(0),
            Some(at) if down => Some((at + 1).min(last)),
            Some(at) => at.checked_sub(1),
        };
        let [height, ..] = items(window);
        let top = tops(&hits, window).get(self.at.unwrap_or(0)).copied().unwrap_or(0.0);
        let (room, now) = (self.list_room(window), self.list.target() as f32);
        let to = now.clamp((top + height - room + 12.0).max(0.0), top.max(0.0).max(top + height - room + 12.0));
        self.list.go(to.into(), cx.background_executor().now());
        cx.notify();
    }

    fn list_room(&self, window: &Window) -> f32 {
        let [.., below] = items(window);
        f32::from(window.viewport_size().height) - BAR - FIELD - below
    }

    /// What was found, in the place of the parts.
    fn results(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let hits = self.hits(cx);
        if hits.is_empty() {
            let nothing = Empty::new(&empty::SEARCH, t("No matches")).line(t("No setting is called that."));
            return nothing.small().view(window, cx).pt(px(48.0)).into_any_element();
        }
        let ([height, ..], room) = (items(window), self.list_room(window));
        let tops = tops(&hits, window);
        self.list.set_limit((tops.last().copied().unwrap_or(0.0) + height + 12.0 - room).max(0.0).into());
        if self.list.advance(cx.background_executor().now()) {
            window.request_animation_frame();
        }
        let offset = self.list.offset(window.scale_factor());
        let hover = color(DynamicColor::QUATERNARY_SYSTEM_FILL, window, cx);
        let mark = self.pointed.view(plate_at(DynamicColor::TERTIARY_SYSTEM_FILL, 10.0));
        let rows = hits.into_iter().zip(tops).enumerate().map(|(index, (hit, top))| {
            let ink = DynamicColor::LABEL.with_alpha(0.72);
            let name = hit.label.clone().unwrap_or_else(|| hit.part.title().into());
            let is_part = hit.label.is_none();
            div()
                .id(("result", index))
                .role(gpui::Role::Button)
                .aria_label(name.clone())
                .absolute()
                .top(px(top - offset))
                .left_0()
                .right_0()
                .h(px(height))
                .px(px(10.0))
                .rounded(px(10.0))
                .flex()
                .items_center()
                .gap(px(10.0))
                .text_size(px(14.0))
                .line_height(px(18.0))
                .text_color(color(ink, window, cx))
                .map(|view| {
                    if self.at == Some(index) {
                        view.child(self.pointed.place())
                    } else {
                        view.hover(move |style| style.bg(hover))
                    }
                })
                .map(|view| match is_part {
                    true => view.font_weight(FontWeight::MEDIUM).child(hit.part.symbol().icon(13.0, ink)),
                    false => view.pl(px(10.0 + 13.0 * 24.0 / 17.0 + 10.0)),
                })
                .child(div().min_w_0().truncate().child(name))
                .on_click(cx.listener(move |settings, _, _, cx| {
                    settings.at = Some(index);
                    settings.open(hit.clone(), cx);
                }))
        });
        let rows: Vec<_> = rows.collect();
        div()
            .id("results")
            .relative()
            .h(px(room))
            .overflow_hidden()
            .on_scroll(cx.listener(|settings, event: &gpui::ScrollEvent, _, cx| {
                let ([_, down], exact) = ways(&event.delta);
                if settings.list.wheel(down, exact, cx.background_executor().now()) {
                    cx.notify();
                }
            }))
            .child(mark)
            .children(rows)
            .into_any_element()
    }

    fn words(&self, cx: &App) -> String {
        self.find.read(cx).text().trim().to_lowercase()
    }

    fn item(&self, part: Part, chosen: bool, window: &Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let hover = color(DynamicColor::QUATERNARY_SYSTEM_FILL, window, cx);
        let ink = if chosen { DynamicColor::LABEL } else { DynamicColor::LABEL.with_alpha(0.72) };
        let focus_ring = crate::design::focus(window, cx);
        div()
            .id(part.title())
            .role(gpui::Role::Tab)
            .aria_label(part.title())
            .track_focus(&self.places[part as usize])
            .focus_visible(move |style| style.border_2().px(px(8.0)).border_color(focus_ring))
            .relative()
            .h(px(items(window)[0]))
            .px(px(10.0))
            .rounded(px(10.0))
            .flex()
            .items_center()
            .gap(px(10.0))
            .text_size(px(14.0))
            .line_height(px(18.0))
            .font_weight(FontWeight::MEDIUM)
            .text_color(color(ink, window, cx))
            .map(|view| if chosen { view.child(self.chosen.place()) } else { view.hover(move |style| style.bg(hover)) })
            .child(div().relative().child(part.symbol().icon(13.0, ink)))
            .child(div().relative().child(part.title()))
            .on_click(cx.listener(move |settings, _, _, cx| {
                settings.find.update(cx, |find, cx| find.set_text("", cx));
                settings.show(part, cx);
            }))
    }

    fn sidebar(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let secondary = color(DynamicColor::SECONDARY_LABEL, window, cx);
        let label = color(DynamicColor::LABEL, window, cx);
        let searches = !self.find.read(cx).text().trim().is_empty();
        let [_, between, apart, below] = items(window);
        let back = div()
            .id("back")
            .role(gpui::Role::Button)
            .aria_label(t("Back to Polarity"))
            .occlude()
            .h(px(30.0))
            .pr(px(10.0))
            .flex()
            .items_center()
            .gap(px(4.0))
            .text_size(px(14.0))
            .line_height(px(18.0))
            .font_weight(FontWeight::MEDIUM)
            .text_color(secondary)
            .hover(move |style| style.text_color(label))
            .child(symbols::BACK.icon(11.0, DynamicColor::SECONDARY_LABEL))
            .child(t("Back to app"))
            .on_click(cx.listener(|_, _, _, cx| cx.emit(Close)));
        let groups = Part::GROUPS.iter().map(|(name, parts)| {
            let parts = parts.iter().filter(|part| self.has(**part));
            let items: Vec<_> =
                parts.map(|part| self.item(*part, *part == self.part, window, cx).into_any_element()).collect();
            div()
                .flex()
                .flex_col()
                .gap(px(between))
                .child(
                    div()
                        .pl(px(10.0))
                        .pb(px(2.0 * between))
                        .text_size(px(12.0))
                        .line_height(px(16.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(secondary)
                        .child(t(name)),
                )
                .children(items)
        });
        let below_field = div().flex_none().pt(px(below));
        let list = if searches {
            below_field.child(self.results(window, cx)).into_any_element()
        } else {
            let groups: Vec<_> = groups.collect();
            let mark = self.chosen.view(plate_at(DynamicColor::TERTIARY_SYSTEM_FILL, 10.0));
            let groups = groups.into_iter().map(|group| group.relative());
            below_field
                .child(div().relative().flex().flex_col().gap(px(apart)).child(mark).children(groups))
                .into_any_element()
        };
        div()
            .absolute()
            .top_0()
            .left_0()
            .bottom_0()
            .w(px(SIDEBAR))
            .px(px(EDGE))
            .flex()
            .flex_col()
            .child(
                div()
                    .flex_none()
                    .h(px(BAR))
                    .pl(px(title_bar::before().max(6.0 + EDGE) - EDGE))
                    .flex()
                    .items_center()
                    .child(back),
            )
            .child(div().flex_none().child(self.find.clone()))
            .child(list)
    }

    /// Clouds in the evening, as something for words to stand on.
    fn sky(&self, height: f32, window: &mut Window, cx: &mut App) -> impl IntoElement + use<> {
        let fit = pixels(size(COLUMN.into(), height.into()), window.scale_factor());
        let shown = self.store.update(cx, |store, cx| store.picture(CLOUDS, fit, cx));
        canvas(
            |_, _, _| {},
            move |bounds, (), window, cx| {
                let [width, height] = [bounds.size.width, bounds.size.height].map(|side| f64::from(f32::from(side)));
                let whole = Layer::new();
                whole.set_frame(rect(0.0, 0.0, width, height));
                whole.set_corner_radius(22.0);
                whole.set_corner_curve(CornerCurve::Continuous);
                whole.set_masks_to_bounds(true);
                whole.set_background(Color::hex(0x51_4a55));
                if let Shown::Ready { data, since } = shown {
                    let come = arrived(since, cx.background_executor().now());
                    // All of it is seen in a window of the usual size. In a small one its sides are cut off.
                    let wide = f64::from(COLUMN).max(width);
                    let picture = Layer::new();
                    picture.set_frame(rect((width - wide) / 2.0, 0.0, wide, height));
                    picture.set_contents(Contents::Image { data, tint: None });
                    picture.set_opacity(come);
                    whole.add_sublayer(&picture);
                    if come < 1.0 {
                        window.request_animation_frame();
                    }
                }
                uiui::paint(&whole, bounds.origin, window.content_mask().bounds, window);
            },
        )
        .absolute()
        .inset_0()
    }

    /// How subtitles look, on something like a film.
    fn sample(&self, window: &mut Window, cx: &mut App) -> Div {
        const HEIGHT: f32 = 230.0;
        let style = &self.values.subtitle_style;
        let parse = |text: &str| u32::from_str_radix(text.trim_start_matches('#'), 16).unwrap_or(0xff_ffff);
        let edge = match style.outline.as_str() {
            "none" => 0.0,
            "medium" => 1.6,
            "thick" => 2.4,
            _ => 1.0,
        };
        let size = 21.0 * style.size as f32 / 100.0;
        // DirectWrite knows this one as a weight of its family.
        let (family, weight) = match style.font.strip_suffix(" Semibold") {
            Some(family) => (family, FontWeight::SEMIBOLD),
            None => (style.font.as_str(), FontWeight::NORMAL),
        };
        let family = SharedString::from(family.to_owned());
        let line = |ink: gpui::Hsla, x: f32, y: f32| {
            div()
                .absolute()
                .left(px(x))
                .top(px(y))
                .w_full()
                .text_center()
                .font_family(family.clone())
                .font_weight(weight)
                .text_size(px(size))
                .line_height(px(size * 1.3))
                .text_color(ink)
                .child(t("This is how subtitles will look."))
        };
        let around =
            [(-1.0, -1.0), (0.0, -1.0), (1.0, -1.0), (-1.0, 0.0), (1.0, 0.0), (-1.0, 1.0), (0.0, 1.0), (1.0, 1.0)];
        let outline = rgb(parse(&style.outline_color)).into();
        let raise = 14.0 + HEIGHT * style.raise as f32 / 100.0;
        div().h(px(HEIGHT)).w_full().relative().child(self.sky(HEIGHT, window, cx)).child(
            div()
                .absolute()
                .left_0()
                .right_0()
                .bottom(px(raise))
                .h(px(size * 1.3))
                .flex()
                .justify_center()
                .when(style.background > 0, |view| {
                    view.child(
                        div()
                            .w(px(size * 13.0))
                            .h_full()
                            .rounded(px(4.0))
                            .bg(gpui::black().opacity(style.background as f32 / 100.0)),
                    )
                })
                .when(edge > 0.0, |view| view.children(around.map(|(x, y)| line(outline, x * edge, y * edge))))
                .child(line(rgb(parse(&style.color)).into(), 0.0, 0.0)),
        )
    }
}

/// A field with a button at its end, as wide as a card.
pub fn field(field: &Entity<TextField>, button: &Entity<GlassButton>, window: &mut Window, cx: &mut App) -> Div {
    div()
        .px(px(8.0))
        .h(px(56.0))
        .flex()
        .items_center()
        .gap(px(8.0))
        .child(reach(field, window, cx).flex_1().min_w_0())
        .child(glass(button, window, cx).mr(px(4.0)))
}

fn items(window: &Window) -> [f32; 4] {
    if f32::from(window.viewport_size().height) < LOW { LOW_ITEMS } else { ITEMS }
}

/// Where each result begins. There is room above every part.
fn tops(hits: &[Hit], window: &Window) -> Vec<f32> {
    let [height, between, apart, _] = items(window);
    let mut end = 0.0;
    let top = |(index, hit): (usize, &Hit)| {
        let top = end + if index > 0 && hit.label.is_none() { apart - between } else { 0.0 };
        end = top + height + between;
        top
    };
    hits.iter().enumerate().map(top).collect()
}

type DownloadSig = (String, u64, Option<u64>, polarity_backend::downloads::State);

fn downloads_same(prev: &[DownloadSig], entries: &[crate::shelf::Entry]) -> bool {
    prev.len() == entries.len()
        && prev.iter().zip(entries).all(|((id, received, total, state), entry)| match entry.download.as_deref() {
            Some(download) => {
                download.id == *id
                    && download.received == *received
                    && download.total == *total
                    && download.state == *state
            }
            None => false,
        })
}

fn store_downloads_sig(out: &mut Vec<DownloadSig>, entries: &[crate::shelf::Entry]) {
    out.clear();
    out.extend(entries.iter().filter_map(|entry| {
        let download = entry.download.as_deref()?;
        Some((download.id.clone(), download.received, download.total, download.state))
    }));
}

/// Whether all of `words`, which are in small letters, are in a text.
fn finds(text: &str, words: &str) -> bool {
    if text.is_ascii() && words.is_ascii() {
        words
            .split_ascii_whitespace()
            .all(|word| text.as_bytes().windows(word.len()).any(|window| window.eq_ignore_ascii_case(word.as_bytes())))
    } else {
        let text = text.to_lowercase();
        words.split_whitespace().all(|word| text.contains(word))
    }
}

impl Scrolls for Settings {
    fn scroll(&mut self) -> &mut Scroll {
        &mut self.scroll
    }
}

impl Render for Settings {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let visible = f32::from(window.viewport_size().height) - BAR - EDGE;
        self.scroll.set_limit(f64::from(self.height.get() - visible).max(0.0));
        if self.scroll.advance(cx.background_executor().now()) {
            window.request_animation_frame();
        }
        let offset = self.scroll.offset(window.scale_factor());
        let title = self.part.title();
        if self.part == Part::Account {
            home::prepare(self, window, cx);
        }
        self.seek(window, cx);
        // The parts lie below each other, and one comes from where it is.
        let was = std::mem::replace(&mut self.was, self.part);
        let way = (self.part as i32 - was as i32).signum() as f64 * SLIDE;
        let part = self.part;
        let pieces = self
            .content(window, cx)
            .into_iter()
            .map(|Piece { key, view }| ((gpui::ElementId::from(key), part.title()), view));
        let title = heading(title, TITLE, DynamicColor::LABEL, window);
        let content =
            flow("part").keeps_size().way(0.0, way).gap(px(SECTION_GAP)).item(self.part.title(), title).items(pieces);
        let room = f32::from(window.viewport_size().width) - SIDEBAR - EDGE;
        let column = COLUMN.min(room - 64.0).floor();
        div()
            .size_full()
            .relative()
            .bg(color(GROUND, window, cx))
            .child(title_bar::drags("drag").absolute().top_0().left_0().w_full().h(px(BAR)))
            .child(self.sidebar(window, cx))
            .child(
                div()
                    .id("panel")
                    .track_focus(&self.panel)
                    .absolute()
                    .top(px(BAR))
                    .left(px(SIDEBAR))
                    .right(px(EDGE))
                    .bottom(px(EDGE))
                    .child(panel())
                    .on_scroll(cx.listener(|settings, event: &gpui::ScrollEvent, _, cx| {
                        let ([_, down], exact) = ways(&event.delta);
                        if settings.scroll.wheel(down, exact, cx.background_executor().now()) {
                            cx.notify();
                        }
                    }))
                    .child(
                        div()
                            .id("content")
                            .absolute()
                            .inset_0()
                            .rounded(px(PANEL_RADIUS as f32))
                            .overflow_hidden()
                            .child(
                                div()
                                    .absolute()
                                    .top(px(-offset))
                                    .left(px(((room - column) / 2.0).floor()))
                                    .w(px(column))
                                    .pt(px(44.0))
                                    .pb(px(56.0))
                                    .child(measure(&self.height, cx))
                                    .child(content),
                            ),
                    )
                    .child(scroll_bar(&mut self.scroll, [PANEL_RADIUS as f32; 2], window, cx)),
            )
    }
}

/// The sheet of paper the rows lie on. A thin line sets it off, because it is hardly lighter than what is around.
fn panel() -> impl IntoElement {
    canvas(
        |_, _, _| {},
        |bounds, (), window, cx| {
            let appearance = design::appearance(window, cx);
            let side = |side: gpui::Pixels| f64::from(f32::from(side));
            let line = 1.0 / f64::from(window.scale_factor());
            let whole = rect(0.0, 0.0, side(bounds.size.width), side(bounds.size.height));
            let edge = Layer::new();
            for (layer, frame, radius, color) in [
                (&edge, whole, PANEL_RADIUS, DynamicColor::OPAQUE_SEPARATOR),
                (
                    &Layer::new(),
                    rect(line, line, whole.size.width - 2.0 * line, whole.size.height - 2.0 * line),
                    PANEL_RADIUS - line,
                    PANEL,
                ),
            ] {
                layer.set_frame(frame);
                layer.set_corner_radius(radius);
                layer.set_corner_curve(CornerCurve::Continuous);
                layer.set_background(color.resolve(appearance));
                uiui::paint(layer, bounds.origin, window.content_mask().bounds, window);
            }
        },
    )
    .absolute()
    .inset_0()
}
