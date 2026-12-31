//! What the window knows of the world: lists, pictures and what is learned about titles on the way.
//!
//! Views ask while they draw and get what is there. What is not there is fetched, and they draw again.

use crate::covers::Covers;
use crate::design::Grid;
use crate::go::{Go, Watch};
use crate::shelf::Entry;
use futures::StreamExt as _;
use gpui::{Context, EventEmitter, SharedString, Task};
use polarity_backend::backend::Backend;
use polarity_backend::badges::Badge;
use polarity_backend::calendar::{Day, Due};
use polarity_backend::catalog::{List, Page};
use polarity_backend::choice::Choice;
use polarity_backend::downloads::{Download, Part, State};
use polarity_backend::household::{Household, Viewer};
use polarity_backend::library;
use polarity_backend::link::Link;
use polarity_backend::many;
use polarity_backend::marks::{Marked, Status};
use polarity_backend::pictures::{
    Fit, Opening, Picture, Prepared, SPECULATIVE_MAX_WIDTH, capped_fit, capped_size_url, sizes,
};
use polarity_backend::title::Title;
use polarity_backend::updates::{self, Fetched, Release, Update};
use polarity_backend::words::t;
use polarity_backend::year::Year;
use std::cell::OnceCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};
use uiui::layer::ImageData;

/// How many bytes of pictures that nobody looks at are kept.
/// On macOS unified memory, decoded images share system RAM with GPU textures so the budget is tighter.
const MOST_BYTES: usize = if cfg!(target_os = "macos") { 64 << 20 } else { 128 << 20 };
/// Cap backdrop fetch width on macOS so Retina 2x Hero requests use `w1280` instead of escalating to 4K `original`.
const MAX_BACKDROP_WIDTH: Option<u32> = if cfg!(target_os = "macos") { Some(1440) } else { None };

fn capped(width: u32) -> u32 {
    MAX_BACKDROP_WIDTH.map_or(width, |most| width.min(most))
}

/// Idle settle delay before asking macOS `mimalloc` to purge unused arenas back to the OS
/// (runs strictly after Tokio's 2s macOS `thread_keep_alive` retires idle blocking threads).
#[cfg(target_os = "macos")]
const HEAP_PURGE_DELAY: Duration = Duration::from_secs(10);
/// Cap on remembered failed picture keys so long sessions do not grow without bound.
const MOST_FAILED: usize = 512;
/// Cap on remembered art-lookup keys so long sessions do not grow without bound.
const MOST_LOOKING: usize = 2048;
/// The variants of recent artwork addresses. Their strings otherwise get rebuilt on every frame.
const MOST_ADDRESSES: usize = 512;
/// Cap on cached catalog/search lists kept in memory.
const MOST_LISTS: usize = 72;
/// How often background tidy sweeps cached pictures at most.
const TIDY_INTERVAL: Duration = Duration::from_millis(500);
/// Coalesce bursts of finished picture loads into a single store notification (~1 frame).
const PICTURE_COALESCE: Duration = Duration::from_millis(16);
/// While the window moves through intermediate sizes the GPU scales the pictures we already have.
const RESIZE_PAUSE: Duration = Duration::from_millis(90);
/// A download that nobody waits for any more is given up after this long.
const PATIENCE: Duration = Duration::from_millis(400);
/// The same for a download that was started ahead for a card.
const PREHEAT_STALE_PATIENCE: Duration = Duration::from_millis(2500);
/// Cap on speculative preheated BGRA pixels held in RAM (separate from `MOST_BYTES`).
const PREHEAT_MAX_BYTES: usize = if cfg!(target_os = "macos") { 12 << 20 } else { 24 << 20 };
/// Concurrency limits for speculative Preheat work so visible cards always win.
const PREHEAT_MAX_WARM: usize = 2;
const PREHEAT_MAX_META: usize = 1;
const PREHEAT_MAX_DECODE: usize = 1;
/// Pause speculative network/decode work when more than this many visible pictures are loading.
const PREHEAT_VISIBLE_PAUSE: usize = 2;
/// How often it is told how much of an update is here.
const PROGRESS_PACE: Duration = Duration::from_millis(60);
/// After this long there may be something else to tell about a title.
const BADGES_LAST: Duration = Duration::from_secs(3 * 60 * 60);
/// How often the numbers of a download change at most.
const DOWNLOAD_PACE: Duration = Duration::from_millis(500);
/// When a newer version is looked for, after the start and from then on.
const FIRST_LOOK: Duration = Duration::from_secs(15);
const NEXT_LOOK: Duration = Duration::from_secs(6 * 3600);
/// When the calendar is read for the notices of Windows, after the start.
const FIRST_CALENDAR: Duration = Duration::from_secs(20);
/// When the accounts of the user are asked for what is new there.
const FIRST_SYNC: Duration = Duration::from_secs(8);
const NEXT_SYNC: Duration = Duration::from_secs(30 * 60);
/// When the account and this device are made the same, and how long a change waits for the next one.
const FIRST_UPKEEP: Duration = Duration::from_millis(1500);
const LEAST_UPKEEP: Duration = Duration::from_secs(45);
const NEXT_UPKEEP: Duration = Duration::from_secs(3 * 60);
const SETTLING: Duration = Duration::from_secs(4);

#[derive(Clone, Debug, PartialEq)]
pub enum Progress {
    Loading,
    Ready,
    Failed(SharedString),
}

pub struct Listing {
    pub titles: Rc<Vec<Rc<Title>>>,
    pub progress: Progress,
    next: Option<u32>,
    /// Asks for the first page, or for one more.
    asking: Option<Task<()>>,
    used_seq: u64,
}

impl Listing {
    /// Whether there is nothing in it, and nothing on its way.
    pub fn has_nothing(&self) -> bool {
        self.titles.is_empty() && self.asking.is_none()
    }

    /// Whether more of it is on its way.
    pub fn is_asking(&self) -> bool {
        self.asking.is_some()
    }

    fn empty(used_seq: u64) -> Self {
        Self { titles: Rc::default(), progress: Progress::Loading, next: None, asking: None, used_seq }
    }

    pub fn has_more(&self) -> bool {
        self.next.is_some()
    }
}

/// A picture as somebody asks for it.
#[derive(Clone, Debug)]
pub enum Shown {
    Waiting,
    Missing,
    /// `since` is when it arrived, for it to fade in.
    Ready {
        data: Rc<ImageData>,
        since: Instant,
    },
}

impl Shown {
    pub fn data(&self) -> Option<&Rc<ImageData>> {
        match self {
            Self::Ready { data, .. } => Some(data),
            _ => None,
        }
    }
}

enum Slot {
    Loading { _task: Task<()>, visible: bool },
    Ready { data: Rc<ImageData>, since: Instant },
    Failed,
}

impl Slot {
    fn ready(picture: Picture, since: Instant) -> Self {
        let data = ImageData::new(picture.width, picture.height, picture.pixels);
        Self::Ready { data: Rc::new(data), since }
    }
}

/// Lifecycle state of a single Preheat target key, exposed for scheduler feedback and the overlay HUD.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PreheatSlotStatus {
    #[default]
    Idle,
    Fetching,
    Ready,
}

#[derive(Default)]
struct PreheatEntry {
    warm_tasks: HashMap<String, Task<()>>,
    lookup_task: Option<Task<()>>,
    meta_task: Option<(u8, Task<()>)>,
    decode_targets: Vec<(Rc<str>, Fit)>,
    completed_any: bool,
}

struct Held {
    slot: Slot,
    used: Instant,
    /// Since when another size is shown in place of this one. It takes over then, and does not fade in from nothing.
    stand_in: Option<Instant>,
    /// Active Preheat key keeping this loading slot from being reaped by `PATIENCE` while hot.
    preheat_key: Option<u64>,
    /// Counted against `preheat_bytes` until promoted to a real visible view via `show()`.
    speculative: bool,
}

impl Held {
    /// Returns `(shown, promoted_visible_loading, promoted_speculative_bytes)`.
    fn show(&mut self, now: Instant) -> (Shown, bool, usize) {
        self.used = now;
        self.preheat_key = None;
        let promoted_bytes = if self.speculative {
            self.speculative = false;
            match &self.slot {
                Slot::Ready { data, .. } => data.byte_len(),
                _ => 0,
            }
        } else {
            0
        };
        match &mut self.slot {
            Slot::Ready { data, since } => (Shown::Ready { data: data.clone(), since: *since }, false, promoted_bytes),
            Slot::Failed => (Shown::Missing, false, 0),
            Slot::Loading { visible, .. } => {
                let became_visible = !*visible;
                *visible = true;
                (Shown::Waiting, became_visible, 0)
            }
        }
    }
}

#[derive(Default)]
struct Addresses(HashMap<String, Rc<[(u32, String)]>>);

impl Addresses {
    fn variants(&mut self, url: &str) -> Rc<[(u32, String)]> {
        if let Some(known) = self.0.get(url) {
            return known.clone();
        }
        let variants: Rc<[_]> = sizes(url).into();
        // Don't keep oversized addresses (such as an embedded image) after the picture is evicted.
        if url.len() > 4096 {
            return variants;
        }
        if self.0.len() >= MOST_ADDRESSES {
            self.0.clear();
        }
        self.0.insert(url.to_owned(), variants.clone());
        variants
    }
}

/// How far a newer version is on its way.
#[derive(Clone, Debug, PartialEq)]
pub enum Arrival {
    /// Nobody wanted it yet.
    Offered,
    Coming(Fetched),
    /// It only has to be started.
    Here(Update),
    Failed,
}

/// A list the user made.
pub struct Playlist {
    pub id: String,
    pub name: SharedString,
    /// The last one that was added first.
    pub entries: Vec<Entry>,
}

pub struct Store {
    pub backend: Arc<Backend>,
    /// Where cards go in the window as it is now.
    pub grid: Option<Grid>,
    /// Whether the pages are what the user looks at, and nothing lies over them.
    pub is_watched: bool,
    going: Rc<Vec<Entry>>,
    /// The last one that the user took out of what is gone on with.
    dissolved: Option<SharedString>,
    mine: Rc<Vec<Entry>>,
    seen: OnceCell<Vec<Entry>>,
    /// The year of watching, once somebody looked at it.
    year: OnceCell<Rc<Year>>,
    playlists: Rc<Vec<Playlist>>,
    pub covers: Covers,
    stands: OnceCell<Vec<(Option<Status>, Entry)>>,
    /// By what the titles are kept by.
    marked: HashMap<String, Rc<Marked>>,
    downloads: Rc<Vec<Entry>>,
    paces: HashMap<String, Pace>,
    calendar: Rc<Vec<Due>>,
    /// Reads the calendar.
    dating: Option<Task<()>>,
    /// The window is the one the user works with.
    pub is_in_front: bool,
    lists: HashMap<List, Listing>,
    list_seq: u64,
    pictures: HashMap<Rc<str>, Vec<(Fit, Held)>>,
    addresses: Addresses,
    opening: Option<Opening>,
    cached_bytes: usize,
    preheat_bytes: usize,
    failed_count: usize,
    loading_count: usize,
    visible_loading_count: usize,
    preheat: HashMap<u64, PreheatEntry>,
    last_tidy: Option<Instant>,
    picture_notify_pending: bool,
    viewport: Option<(gpui::Size<gpui::Pixels>, f32)>,
    resizing: Option<Task<()>>,
    /// The newest size there is of each picture, to be shown until the right one arrives.
    latest: HashMap<Rc<str>, Fit>,
    looking: HashSet<String>,
    /// Which sources are wanted for each title, for as long as the app is open.
    choices: HashMap<String, Choice>,
    /// How often somebody else began to watch. What a page kept from before is not for them.
    pub turns: usize,
    /// The snapshots used by the library and personal shelves.
    pub own_version: u64,
    pub downloads_version: u64,
    /// Which state of the episodes to be fetched is shown.
    queue_version: u64,
    /// Bumped whenever the household account changes.
    pub household_version: u64,
    /// A newer version, and how far it is here.
    pub newer: Option<(Release, Arrival)>,
    /// What the pictures of titles tell, and when that was asked.
    badges: HashMap<String, (Option<Badge>, Instant)>,
    /// The news among them, which are looked for before anybody asks. None while that goes on.
    news: HashMap<String, (Option<Option<Badge>>, Instant)>,
    /// The Polarity account, if this copy of the app knows where accounts are.
    pub household: Option<Household>,
    keep_up_task: Option<Task<()>>,
    #[cfg(target_os = "macos")]
    heap_purge_task: Option<Task<()>>,
}

impl EventEmitter<Go> for Store {}

/// Ends the work on the other side when it is dropped.
struct Fetch<T>(tokio::task::JoinHandle<T>);

impl<T> Drop for Fetch<T> {
    fn drop(&mut self) {
        self.0.abort();
    }
}

impl Store {
    pub fn new(backend: Arc<Backend>, opening: Option<Opening>, cx: &mut Context<Self>) -> Self {
        let mut store = Self {
            backend,
            grid: None,
            is_watched: true,
            going: Rc::default(),
            dissolved: None,
            mine: Rc::default(),
            seen: OnceCell::new(),
            year: OnceCell::new(),
            playlists: Rc::default(),
            covers: Covers::default(),
            stands: OnceCell::new(),
            marked: HashMap::new(),
            downloads: Rc::default(),
            paces: HashMap::new(),
            calendar: Rc::default(),
            dating: None,
            is_in_front: true,
            lists: HashMap::new(),
            list_seq: 0,
            pictures: HashMap::new(),
            addresses: Addresses::default(),
            opening,
            cached_bytes: 0,
            preheat_bytes: 0,
            failed_count: 0,
            loading_count: 0,
            visible_loading_count: 0,
            preheat: HashMap::new(),
            last_tidy: None,
            picture_notify_pending: false,
            viewport: None,
            resizing: None,
            latest: HashMap::new(),
            looking: HashSet::new(),
            choices: HashMap::new(),
            turns: 0,
            own_version: 0,
            downloads_version: 0,
            queue_version: 0,
            household_version: 0,
            newer: None,
            badges: HashMap::new(),
            news: HashMap::new(),
            household: None,
            keep_up_task: None,
            #[cfg(target_os = "macos")]
            heap_purge_task: None,
        };
        if store.opening.is_some() {
            cx.spawn(async move |store, cx| {
                cx.background_executor().timer(Duration::from_millis(500)).await;
                store
                    .update(cx, |store, _| {
                        if let Some(opening) = store.opening.take() {
                            opening.finish(&store.backend);
                        }
                    })
                    .ok();
            })
            .detach();
        }
        store.backend.run_queue();
        store.household = store.backend.household();
        store.downloads = Rc::new(store.backend.downloads().into_iter().map(Entry::downloaded).collect());
        store.refresh_own(cx);
        store.hear_downloads(cx);
        store.watch_calendar(cx);
        store.hear_marks(cx);
        store.ask_accounts(cx);
        if store.is_signed_in() {
            store.keep_up_task = Some(store.spawn_keep_up(cx));
        }
        store.hear_household(cx);
        if updates::are_there() {
            store.keep_looking_for_updates(cx);
        }
        store.schedule_heap_purge(cx);
        store
    }

    fn is_signed_in(&self) -> bool {
        self.household.as_ref().is_some_and(|household| household.email.is_some())
    }

    fn hear_downloads(&self, cx: &mut Context<Self>) {
        let backend = self.backend.clone();
        cx.spawn(async move |store, cx| {
            loop {
                backend.downloads_changed().await;
                if store.update(cx, Self::refresh_downloads).is_err() {
                    return;
                }
                cx.background_executor().timer(DOWNLOAD_PACE).await;
            }
        })
        .detach();
    }

    fn hear_marks(&self, cx: &mut Context<Self>) {
        let backend = self.backend.clone();
        cx.spawn(async move |store, cx| {
            loop {
                backend.marks_changed().await;
                if store.update(cx, Self::refresh_own).is_err() {
                    return;
                }
                cx.background_executor().timer(DOWNLOAD_PACE).await;
            }
        })
        .detach();
    }

    /// Hears now and then what changed at the accounts of the user.
    fn ask_accounts(&self, cx: &mut Context<Self>) {
        let backend = self.backend.clone();
        cx.spawn(async move |store, cx| {
            let mut wait = FIRST_SYNC;
            while store.upgrade().is_some() {
                cx.background_executor().timer(wait).await;
                wait = NEXT_SYNC;
                let check = backend.clone();
                backend
                    .spawn(async move {
                        if check.accounts().iter().any(|account| account.user.is_some()) {
                            check.sync().await;
                        }
                    })
                    .await
                    .ok();
            }
        })
        .detach();
    }

    /// Who watches, if somebody said so.
    pub fn viewer(&self) -> Option<&Viewer> {
        self.household.as_ref()?.viewer()
    }

    fn hear_household(&self, cx: &mut Context<Self>) {
        let backend = self.backend.clone();
        cx.spawn(async move |store, cx| {
            loop {
                backend.household_changed().await;
                let household = backend.household();
                let told = store.update(cx, |store, cx| {
                    let now = |household: &Option<Household>| {
                        let household = household.as_ref()?;
                        Some((household.now.clone(), household.viewer().and_then(|viewer| viewer.limit)))
                    };
                    // Somebody else has other add-ons and another language. With another limit there are other titles.
                    let is_other = now(&household) != now(&store.household);
                    let was_signed_in = store.is_signed_in();
                    store.household = household;
                    store.household_version = store.household_version.wrapping_add(1);
                    let is_signed_in = store.is_signed_in();
                    if is_signed_in && !was_signed_in {
                        store.keep_up_task = Some(store.spawn_keep_up(cx));
                    } else if !is_signed_in {
                        store.keep_up_task = None;
                    }
                    if is_other {
                        store.choices.clear();
                        store.clear_preheat();
                        store.turns += 1;
                        store.forget(|_| true, cx);
                        store.refresh_own(cx);
                    }
                    cx.notify();
                });
                if told.is_err() {
                    return;
                }
            }
        })
        .detach();
    }

    /// Makes this device and the account the same: now and then, and a few seconds after every change. While a film
    /// plays there is one all the time, so there is also a least time between two. Only runs while signed in.
    fn spawn_keep_up(&self, cx: &mut Context<Self>) -> Task<()> {
        let backend = self.backend.clone();
        cx.spawn(async move |store, cx| {
            cx.background_executor().timer(FIRST_UPKEEP).await;
            backend.spawn(backend.clone().refresh_viewers()).await.ok();
            while store.upgrade().is_some() {
                let is_other = backend.spawn(backend.clone().sync_account()).await.unwrap_or_default();
                if is_other && store.update(cx, |store, cx| store.refresh_own(cx)).is_err() {
                    return;
                }
                cx.background_executor().timer(LEAST_UPKEEP).await;
                let changed = std::pin::pin!(backend.own_changed());
                futures::future::select(changed, cx.background_executor().timer(NEXT_UPKEEP - LEAST_UPKEEP)).await;
                cx.background_executor().timer(SETTLING).await;
            }
        })
    }

    pub fn refresh_downloads(&mut self, cx: &mut Context<Self>) {
        let downloads = self.backend.downloads();
        let queue = self.backend.queue_version();
        if downloads_same(&downloads, &self.downloads) {
            if std::mem::replace(&mut self.queue_version, queue) != queue {
                cx.notify();
            }
            return;
        }
        self.queue_version = queue;
        if !self.is_in_front && self.backend.with_memory(|memory| memory.tells_downloads) {
            for now in &downloads {
                let was_going = self.download(&now.id).is_some_and(|before| before.state == State::Downloading);
                let words = match now.state {
                    State::Done if was_going => t("Downloaded"),
                    State::Failed if was_going => t("The download stopped"),
                    _ => continue,
                };
                let title = Title::from_download(now);
                let link = Link::Title(title.kind, title.id);
                let (backend, name) = (self.backend.clone(), crate::downloads::name(now));
                self.backend.spawn(async move { backend.say(&name, words, &link) });
            }
        }
        let at = cx.background_executor().now();
        self.paces.retain(|id, _| downloads.iter().any(|now| now.id == *id && now.state == State::Downloading));
        for now in downloads.iter().filter(|now| now.state == State::Downloading) {
            match self.paces.get_mut(&now.id) {
                Some(pace) => pace.go_on(now.received, at),
                None => drop(self.paces.insert(now.id.clone(), Pace::new(now.received, at))),
            }
        }
        self.downloads = Rc::new(downloads.into_iter().map(Entry::downloaded).collect());
        self.downloads_version = self.downloads_version.wrapping_add(1);
        cx.notify();
    }

    /// Reads the calendar now and then, for as long as Windows is to say what comes out.
    fn watch_calendar(&self, cx: &mut Context<Self>) {
        cx.spawn(async move |store, cx| {
            let mut wait = FIRST_CALENDAR;
            loop {
                cx.background_executor().timer(wait).await;
                wait = NEXT_LOOK;
                let read = store.update(cx, |store, cx| {
                    if store.backend.memory().tells_episodes {
                        store.refresh_calendar(cx);
                    }
                });
                if read.is_err() {
                    return;
                }
            }
        })
        .detach();
    }

    /// Shows what was known of the calendar, asks for what is not known, and tells Windows.
    pub fn refresh_calendar(&mut self, cx: &mut Context<Self>) {
        let backend = self.backend.clone();
        self.dating = Some(self.fetch(backend.clone().calendar(false), cx, move |store, known, cx| {
            store.calendar = Rc::new(known);
            let all = async move {
                let all = backend.clone().calendar(true).await;
                backend.announce(&all);
                all
            };
            store.dating = Some(store.fetch(all, cx, |store, all, _| {
                (store.calendar, store.dating) = (Rc::new(all), None);
            }));
        }));
    }

    /// What comes out these days, and whether more may be known in a moment.
    pub fn calendar(&self) -> (&Rc<Vec<Due>>, bool) {
        (&self.calendar, self.dating.is_some())
    }

    /// All that is or was downloaded, the newest first.
    pub fn downloads(&self) -> &[Entry] {
        &self.downloads
    }

    /// How many bytes of a download come in a second, once that is known.
    pub fn speed(&self, video: &str) -> Option<f64> {
        self.paces.get(video)?.speed
    }

    /// The download of a film or an episode.
    pub fn download(&self, video: &str) -> Option<&Download> {
        self.downloads.iter().filter_map(|entry| entry.download.as_deref()).find(|download| download.id == video)
    }

    /// Fetches what `watch` would play to the disk. Tells why if that can't be done.
    pub fn save(&mut self, watch: &Watch, cx: &mut Context<Self>) -> Result<(), String> {
        let part = Part {
            title: &watch.title,
            id: &watch.id,
            video: &watch.video,
            season: watch.season,
            episode: watch.episode,
            episode_title: watch.episode_title.as_deref(),
            still: watch.still(),
        };
        self.backend.download(&part, &watch.source)?;
        self.refresh_downloads(cx);
        Ok(())
    }

    /// Asks for a newer version, and says whether there is one.
    pub fn look_for_update(&self, cx: &mut Context<Self>) -> Task<anyhow::Result<bool>> {
        let backend = self.backend.clone();
        let looking = self.backend.spawn(async move { backend.newer().await });
        cx.spawn(async move |store, cx| {
            let Some((release, update)) = looking.await?? else { return Ok(false) };
            store.update(cx, |store, cx| {
                let is_known = store.newer.as_ref().is_some_and(|(known, _)| *known == release);
                // What somebody wanted goes on.
                if !is_known || update.is_some() && !matches!(store.newer, Some((_, Arrival::Here(_)))) {
                    store.newer = Some((release, update.map_or(Arrival::Offered, Arrival::Here)));
                    cx.notify();
                }
            })?;
            Ok(true)
        })
    }

    fn keep_looking_for_updates(&self, cx: &mut Context<Self>) {
        cx.spawn(async move |store, cx| {
            let mut wait = FIRST_LOOK;
            loop {
                cx.background_executor().timer(wait).await;
                wait = NEXT_LOOK;
                let Ok(looking) = store.update(cx, |store, cx| store.look_for_update(cx)) else { return };
                if let Err(error) = looking.await {
                    tracing::warn!("no update: {error:#}");
                }
            }
        })
        .detach();
    }

    /// The newer version, once it only has to be started.
    pub fn update(&self) -> Option<&Update> {
        match &self.newer {
            Some((_, Arrival::Here(update))) => Some(update),
            _ => None,
        }
    }

    /// Fetches the newer version, unless that goes on already.
    pub fn fetch_update(&mut self, cx: &mut Context<Self>) {
        let Some((release, arrival @ (Arrival::Offered | Arrival::Failed))) = &mut self.newer else { return };
        *arrival = Arrival::Coming(Fetched::default());
        let (backend, release) = (self.backend.clone(), release.clone());
        let (tell, mut heard) = futures::channel::mpsc::unbounded();
        let work = backend.clone().spawn(async move {
            let tell = |fetched| drop(tell.unbounded_send(fetched));
            backend.fetch_update(&release, tell).await
        });
        cx.spawn(async move |store, cx| {
            while let Some(mut fetched) = heard.next().await {
                while let Ok(newer) = heard.try_recv() {
                    fetched = newer;
                }
                store.update(cx, |store, cx| store.arrive(Arrival::Coming(fetched), cx)).ok();
                cx.background_executor().timer(PROGRESS_PACE).await;
            }
            let arrival = match work.await {
                Ok(Ok(update)) => Arrival::Here(update),
                Ok(Err(error)) => {
                    tracing::warn!("the update did not come: {error:#}");
                    Arrival::Failed
                }
                Err(_) => Arrival::Failed,
            };
            store.update(cx, |store, cx| store.arrive(arrival, cx)).ok();
        })
        .detach();
        cx.notify();
    }

    fn arrive(&mut self, now: Arrival, cx: &mut Context<Self>) {
        if let Some((_, arrival)) = &mut self.newer
            && *arrival != now
        {
            *arrival = now;
            cx.notify();
        }
    }

    /// The few words the picture of a title has on it, if any. They are looked for the first time somebody asks.
    pub fn badge(&mut self, title: &Title, cx: &mut Context<Self>) -> Option<Badge> {
        if !self.backend.with_memory(|memory| memory.shows_badges) {
            return None;
        }
        let now = cx.background_executor().now();
        let known = self.badges.get(&title.id).copied();
        if known.is_none_or(|(_, asked)| now.saturating_duration_since(asked) > BADGES_LAST) {
            if self.badges.len() >= MOST_LOOKING {
                self.badges.clear();
            }
            let before = known.and_then(|(badge, _)| badge);
            self.badges.insert(title.id.clone(), (before, now));
            let (backend, id) = (self.backend.clone(), title.id.clone());
            self.fetch_if(backend.badge(title.clone()), cx, move |store, badge, _| {
                store.badges.insert(id, (badge, now)).is_none_or(|(before, _)| before != badge)
            })
            .detach();
        }
        known.and_then(|(badge, _)| badge)
    }

    /// What is new about a title, or None as long as nobody knows.
    pub fn news(&mut self, title: &Title, cx: &mut Context<Self>) -> Option<Option<Badge>> {
        if !self.backend.with_memory(|memory| memory.shows_badges) {
            return Some(None);
        }
        let now = cx.background_executor().now();
        let known = self.news.get(&title.id).copied();
        if known.is_none_or(|(_, asked)| now.saturating_duration_since(asked) > BADGES_LAST) {
            if self.news.len() >= MOST_LOOKING {
                self.news.clear();
            }
            self.news.insert(title.id.clone(), (known.and_then(|(news, _)| news), now));
            let (backend, id) = (self.backend.clone(), title.id.clone());
            self.fetch_if(backend.news(title.clone()), cx, move |store, news, _| {
                store.news.insert(id, (Some(news), now)).is_none_or(|(before, _)| before != Some(news))
            })
            .detach();
        }
        known.and_then(|(news, _)| news)
    }

    /// Reads again what the user keeps and what they began.
    pub fn refresh_own(&mut self, cx: &mut Context<Self>) {
        let core = &self.backend.core;
        self.going = Rc::new(core.continue_watching().into_iter().map(Entry::going).collect());
        self.dissolved.take_if(|key| self.going.iter().any(|entry| entry.key == *key));
        self.year.take();
        self.stands.take();
        self.seen.take();
        let in_numbers = self.backend.with_memory(|memory| memory.rates_in_numbers);
        let marked: HashMap<_, _> =
            self.backend.marked().into_iter().map(|(id, marked)| (id, Rc::new(marked))).collect();
        let of = |title: Title| {
            let marked = marked.get(&title.id).cloned();
            let anime = title.anime || marked.as_ref().is_some_and(|marked| marked.anime);
            Entry::of(Rc::new(Title { anime, ..title })).marked(marked, in_numbers)
        };
        self.mine = Rc::new(core.library().iter().map(|item| of(Title::from_library(item))).collect());
        let playlists = core.playlists().into_iter().map(|list| Playlist {
            id: list.id,
            name: list.name.into(),
            entries: list.items.iter().rev().map(|item| of(Title::from_playlist(item))).collect(),
        });
        self.playlists = Rc::new(playlists.collect());
        self.marked = marked;
        self.refresh_covers(cx);
        self.own_version = self.own_version.wrapping_add(1);
        cx.notify();
    }

    pub fn choice(&self, title: &str) -> Option<Choice> {
        self.choices.get(title).cloned()
    }

    pub fn set_choice(&mut self, title: String, choice: Choice) {
        self.choices.insert(title, choice);
    }

    pub fn going(&self) -> &[Entry] {
        &self.going
    }

    /// Takes a title out of what is gone on with, because the user said so.
    pub fn stop_going_on(&mut self, id: &str, cx: &mut Context<Self>) {
        let key = self.going.iter().find(|entry| entry.id() == id).map(|entry| entry.key.clone());
        self.backend.stop_going_on(id);
        self.refresh_own(cx);
        self.dissolved = key;
    }

    /// The card that turns to dust as it goes from there.
    pub fn dissolved(&self) -> Option<SharedString> {
        self.dissolved.clone()
    }

    /// All that was watched, the last one first.
    pub fn seen(&self) -> &[Entry] {
        self.seen.get_or_init(|| {
            let core = &self.backend.core;
            let watched = core.settings().watched_fraction();
            core.watch_history().into_iter().map(|progress| Entry::seen(progress, watched)).collect()
        })
    }

    pub fn year(&self) -> &Rc<Year> {
        self.year.get_or_init(|| Rc::new(self.backend.year()))
    }

    /// What was seen on one day.
    pub fn seen_on(&self, day: Day) -> Vec<Entry> {
        let watched = self.backend.core.settings().watched_fraction();
        let entry = |(progress, count): (library::Progress, usize)| {
            let entry = Entry::seen(progress, watched);
            if count > 1 && entry.going.is_none() {
                Entry { note: Some(many!(count; "1 episode", "{} episodes").into()), ..entry }
            } else {
                entry
            }
        };
        self.backend.seen_on(day).into_iter().map(entry).collect()
    }

    pub fn mine(&self) -> &[Entry] {
        &self.mine
    }

    /// The user's own stars for a title, in halves.
    pub fn halves(&self, id: &str) -> Option<u8> {
        self.marked.get(id).and_then(|marked| marked.halves())
    }

    /// How it stands with every title the user had to do with, the last one first.
    pub fn stands(&self) -> &[(Option<Status>, Entry)] {
        self.stands.get_or_init(|| {
            let core = &self.backend.core;
            let in_numbers = self.backend.with_memory(|memory| memory.rates_in_numbers);
            stands(&self.marked, &core.watch_history(), &self.mine, core.settings().watched_fraction(), in_numbers)
        })
    }

    /// The one that was changed last comes first.
    pub fn playlists(&self) -> &Rc<Vec<Playlist>> {
        &self.playlists
    }

    /// Runs `work` behind the window and gives what comes out of it to `then`. Dropping the task ends both.
    pub fn fetch<T: Send + 'static>(
        &self,
        work: impl Future<Output = T> + Send + 'static,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, T, &mut Context<Self>) + 'static,
    ) -> Task<()> {
        self.fetch_if(work, cx, move |store, result, cx| {
            then(store, result, cx);
            true
        })
    }

    /// Same as [`Self::fetch`], but notifies observers only when `then` returns `true`.
    fn fetch_if<T: Send + 'static>(
        &self,
        work: impl Future<Output = T> + Send + 'static,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, T, &mut Context<Self>) -> bool + 'static,
    ) -> Task<()> {
        let mut fetch = Fetch(self.backend.spawn(work));
        cx.spawn(async move |store, cx| {
            // It fails only when it was given up.
            let Ok(result) = (&mut fetch.0).await else { return };
            store
                .update(cx, |store, cx| {
                    if then(store, result, cx) {
                        cx.notify();
                    }
                })
                .ok();
        })
    }

    /// What is there of a list. Asked for the first time, it begins to load.
    pub fn list(&mut self, list: &List, cx: &mut Context<Self>) -> &Listing {
        self.list_seq = self.list_seq.wrapping_add(1);
        let seq = self.list_seq;
        if let Some(listing) = self.lists.get_mut(list) {
            listing.used_seq = seq;
            return &self.lists[list];
        }
        if self.lists.len() >= MOST_LISTS {
            self.evict_list();
        }
        let mut listing = Listing::empty(seq);
        let mut fresh = false;
        if let Some((page, is_fresh)) = self.backend.catalog.remembered(list) {
            listing.titles = Rc::new(page.titles.into_iter().map(Rc::new).collect());
            (listing.next, listing.progress) = (page.next, Progress::Ready);
            fresh = is_fresh;
        }
        if !fresh {
            listing.asking = Some(self.ask(list, None, cx));
        }
        self.lists.insert(list.clone(), listing);
        &self.lists[list]
    }

    fn evict_list(&mut self) {
        let victim = self
            .lists
            .iter()
            .filter(|(_, listing)| listing.asking.is_none())
            .min_by_key(|(list, listing)| (!list.is_search(), listing.used_seq))
            .map(|(list, _)| list.clone());
        if let Some(victim) = victim {
            self.lists.remove(&victim);
        }
    }

    fn ask(&self, list: &List, cursor: Option<u32>, cx: &mut Context<Self>) -> Task<()> {
        let (catalog, own) = (self.backend.catalog.clone(), list.clone());
        let list = list.clone();
        self.fetch_if(async move { catalog.fetch(&own, cursor).await }, cx, move |store, page, _| {
            store.receive(&list, cursor, page)
        })
    }

    fn receive(&mut self, list: &List, cursor: Option<u32>, page: anyhow::Result<Page>) -> bool {
        let Some(listing) = self.lists.get_mut(list) else { return false };
        listing.asking = None;
        match page {
            Ok(page) => {
                let arrived = page.titles.into_iter().map(Rc::new);
                if cursor.is_none() {
                    listing.titles = Rc::new(arrived.collect());
                } else {
                    let known: HashSet<_> = listing.titles.iter().map(|title| title.id.clone()).collect();
                    let titles = Rc::make_mut(&mut listing.titles);
                    titles.extend(arrived.filter(|title| !known.contains(&title.id)));
                }
                (listing.next, listing.progress) = (page.next, Progress::Ready);
                true
            }
            Err(error) => {
                // What somebody looks for is theirs.
                if list.is_search() {
                    tracing::warn!("a search: {error:#}");
                } else {
                    tracing::warn!("{list:?}: {error:#}");
                }
                if cursor.is_some() {
                    listing.next.take().is_some()
                } else if listing.titles.is_empty() {
                    let failed = Progress::Failed(plain_words(&error));
                    let changed = listing.progress != failed;
                    listing.progress = failed;
                    changed
                } else {
                    false
                }
            }
        }
    }

    /// Asks for one more page of a list that is shown to its end.
    pub fn more(&mut self, list: &List, cx: &mut Context<Self>) {
        let Some(listing) = self.lists.get(list) else { return };
        if listing.asking.is_none() && listing.next.is_some() {
            let asking = self.ask(list, listing.next, cx);
            self.lists.get_mut(list).expect("it was there").asking = Some(asking);
        }
    }

    /// Forgets lists, such as after another source for them was chosen.
    pub fn forget(&mut self, which: impl Fn(&List) -> bool, cx: &mut Context<Self>) {
        let before = self.lists.len();
        self.lists.retain(|list, _| !which(list));
        if self.lists.is_empty() || self.lists.len() != before {
            self.looking.clear();
        }
        cx.notify();
    }

    /// Learns what the list of a title left out, such as its logo. Asked for by whoever shows it.
    pub fn look_up(&mut self, title: &Rc<Title>, cx: &mut Context<Self>) -> bool {
        if !self.backend.catalog.is_worth_a_look(title) {
            return false;
        }
        let Some(key) = title.art_key() else { return false };
        if self.looking.contains(&key) {
            return true;
        }
        if self.looking.len() >= MOST_LOOKING {
            self.looking.clear();
        }
        self.looking.insert(key.clone());
        let (catalog, title) = (self.backend.catalog.clone(), Title::clone(title));
        self.fetch_if(async move { catalog.look_up(&title).await }, cx, move |store, art, _| {
            let Some(art) = art else { return false };
            let mut changed = false;
            for listing in store.lists.values_mut() {
                for at in 0..listing.titles.len() {
                    if listing.titles[at].art_key().as_deref() == Some(key.as_str()) {
                        Rc::make_mut(&mut Rc::make_mut(&mut listing.titles)[at]).learn(&art);
                        changed = true;
                    }
                }
            }
            changed
        })
        .detach();
        true
    }

    /// Whether somebody still finds out about the logo of a title.
    pub fn is_looking(&self, title: &Title) -> bool {
        title.art_key().is_some_and(|key| self.looking.contains(&key)) && self.backend.catalog.is_worth_a_look(title)
    }

    pub fn set_viewport(&mut self, size: gpui::Size<gpui::Pixels>, scale: f32, cx: &mut Context<Self>) {
        let viewport = (size, scale);
        if self.viewport.replace(viewport).is_some_and(|before| before != viewport) {
            // Replacing the task cancels the previous timer. A final draw asks for exact sizes,
            // even if the user stopped moving the window with no animations running.
            self.resizing = Some(cx.spawn(async move |store, cx| {
                cx.background_executor().timer(RESIZE_PAUSE).await;
                store
                    .update(cx, |store, cx| {
                        store.resizing = None;
                        cx.notify();
                    })
                    .ok();
            }));
        }
    }

    pub fn is_resizing(&self) -> bool {
        self.resizing.is_some()
    }

    fn schedule_picture_notify(&mut self, cx: &mut Context<Self>) {
        if self.picture_notify_pending {
            return;
        }
        self.picture_notify_pending = true;
        cx.spawn(async move |store, cx| {
            cx.background_executor().timer(PICTURE_COALESCE).await;
            store
                .update(cx, |store, cx| {
                    store.picture_notify_pending = false;
                    cx.notify();
                })
                .ok();
        })
        .detach();
    }

    /// Schedules a debounced macOS heap purge once transient startup/decode/playback bursts settle.
    pub fn schedule_heap_purge(&mut self, cx: &mut Context<Self>) {
        #[cfg(target_os = "macos")]
        {
            let backend = self.backend.clone();
            self.heap_purge_task = Some(cx.spawn(async move |store, cx| {
                cx.background_executor().timer(HEAP_PURGE_DELAY).await;
                // Purge abandoned/worker mimalloc arenas directly on an existing Tokio async worker
                // (avoiding spawning a fresh blocking thread), then flush the UI thread's own heap.
                let _ = backend
                    .spawn(async {
                        polarity_backend::release_unused_memory();
                    })
                    .await;
                store
                    .update(cx, |store, _| {
                        polarity_backend::release_unused_memory();
                        store.heap_purge_task = None;
                    })
                    .ok();
            }));
        }
        #[cfg(not(target_os = "macos"))]
        let _ = cx;
    }

    fn account_removed(&mut self, slot: &Slot, speculative: bool) {
        match slot {
            Slot::Ready { data, .. } => {
                let len = data.byte_len();
                self.cached_bytes = self.cached_bytes.saturating_sub(len);
                if speculative {
                    self.preheat_bytes = self.preheat_bytes.saturating_sub(len);
                }
            }
            Slot::Failed => self.failed_count = self.failed_count.saturating_sub(1),
            Slot::Loading { visible, .. } => {
                self.loading_count = self.loading_count.saturating_sub(1);
                if *visible {
                    self.visible_loading_count = self.visible_loading_count.saturating_sub(1);
                }
            }
        }
    }

    fn show_held(&mut self, url: &str, fit: Fit, now: Instant) -> Option<Shown> {
        let held = self.held(url, fit)?;
        let (shown, became_visible, promoted_bytes) = held.show(now);
        if became_visible {
            self.visible_loading_count = self.visible_loading_count.saturating_add(1);
        }
        if promoted_bytes > 0 {
            self.preheat_bytes = self.preheat_bytes.saturating_sub(promoted_bytes);
        }
        Some(shown)
    }

    /// Returns whether a visible picture was waiting for this result.
    fn store_picture_slot(
        &mut self,
        url: Rc<str>,
        fit: Fit,
        mut slot: Slot,
        now: Instant,
        preheat_key: Option<u64>,
        speculative: bool,
    ) -> bool {
        let entries = self.pictures.entry(url.clone()).or_default();
        if let Some((_, existing)) = entries.iter_mut().find(|(f, _)| *f == fit) {
            let was_speculative = existing.speculative;
            let keep_speculative = match &slot {
                Slot::Ready { .. } => {
                    speculative && was_speculative && !matches!(existing.slot, Slot::Loading { visible: true, .. })
                }
                Slot::Loading { visible: false, .. } => speculative,
                _ => false,
            };
            let keep_preheat = match &slot {
                Slot::Loading { visible: false, .. } => preheat_key.or(existing.preheat_key),
                _ => None,
            };
            match &slot {
                Slot::Ready { data, .. } => {
                    let len = data.byte_len();
                    self.cached_bytes = self.cached_bytes.saturating_add(len);
                    if keep_speculative {
                        self.preheat_bytes = self.preheat_bytes.saturating_add(len);
                    }
                    if !matches!(fit, Fit::Wash { .. } | Fit::Blurred) {
                        self.latest.insert(url, fit);
                    }
                }
                Slot::Failed => self.failed_count = self.failed_count.saturating_add(1),
                Slot::Loading { visible, .. } => {
                    self.loading_count = self.loading_count.saturating_add(1);
                    if *visible {
                        self.visible_loading_count = self.visible_loading_count.saturating_add(1);
                    }
                }
            }
            if let (Slot::Ready { since, .. }, Some(shown)) = (&mut slot, existing.stand_in.take()) {
                *since = shown;
            }
            let old = std::mem::replace(&mut existing.slot, slot);
            existing.used = now;
            existing.preheat_key = keep_preheat;
            existing.speculative = keep_speculative;
            self.account_removed(&old, was_speculative);
            matches!(old, Slot::Loading { visible: true, .. })
        } else {
            let is_speculative = speculative && !matches!(slot, Slot::Failed | Slot::Loading { visible: true, .. });
            match &slot {
                Slot::Ready { data, .. } => {
                    let len = data.byte_len();
                    self.cached_bytes = self.cached_bytes.saturating_add(len);
                    if is_speculative {
                        self.preheat_bytes = self.preheat_bytes.saturating_add(len);
                    }
                    if !matches!(fit, Fit::Wash { .. } | Fit::Blurred) {
                        self.latest.insert(url, fit);
                    }
                }
                Slot::Failed => self.failed_count = self.failed_count.saturating_add(1),
                Slot::Loading { visible, .. } => {
                    self.loading_count = self.loading_count.saturating_add(1);
                    if *visible {
                        self.visible_loading_count = self.visible_loading_count.saturating_add(1);
                    }
                }
            }
            let preheat_key = matches!(slot, Slot::Loading { visible: false, .. }).then_some(preheat_key).flatten();
            entries.push((fit, Held { slot, used: now, stand_in: None, preheat_key, speculative: is_speculative }));
            false
        }
    }

    fn start_picture(
        &mut self,
        url: &str,
        fit: Fit,
        visible: bool,
        preheat_key: Option<u64>,
        cx: &mut Context<Self>,
    ) -> Option<Shown> {
        let now = cx.background_executor().now();
        let url_rc: Rc<str> = match self.pictures.get_key_value(url) {
            Some((existing, _)) => existing.clone(),
            None => Rc::from(url),
        };
        let prepared = if visible { self.opening.as_mut().and_then(|opening| opening.request(url, fit)) } else { None };
        if let Some(Prepared::Ready(picture)) = prepared {
            // Already here before the first paint. Only art that arrives later needs to fade in.
            let since = now.checked_sub(Duration::from_secs(1)).unwrap_or(now);
            self.store_picture_slot(url_rc, fit, Slot::ready(picture, since), now, None, false);
            return self.show_held(url, fit, now);
        }

        let (pictures, owned_url, own_rc) = (self.backend.pictures.clone(), url.to_owned(), url_rc.clone());
        let load = async move {
            if let Some(Prepared::Pending(job)) = prepared
                && let Ok(picture) = job.await
            {
                return Ok(picture);
            }
            pictures.load(&owned_url, fit).await
        };
        let is_speculative = preheat_key.is_some();
        let task = self.fetch_if(load, cx, move |store, picture, cx| {
            let now = cx.background_executor().now();
            let ok = picture.is_ok();
            let slot = match picture {
                Ok(picture) => Slot::ready(picture, now),
                Err(error) => {
                    tracing::debug!("no picture: {error:#}");
                    Slot::Failed
                }
            };
            let visible = store.store_picture_slot(own_rc, fit, slot, now, None, is_speculative);
            if ok
                && let Some(key) = preheat_key
                && let Some(entry) = store.preheat.get_mut(&key)
            {
                entry.completed_any = true;
            }
            if store.cached_bytes > MOST_BYTES
                || store.preheat_bytes > PREHEAT_MAX_BYTES
                || store.failed_count > MOST_FAILED
            {
                store.evict_pictures(now);
            }
            store.schedule_heap_purge(cx);
            if visible {
                store.schedule_picture_notify(cx);
            }
            false
        });
        self.store_picture_slot(url_rc, fit, Slot::Loading { _task: task, visible }, now, preheat_key, is_speculative);
        None
    }

    fn held(&mut self, url: &str, fit: Fit) -> Option<&mut Held> {
        self.pictures.get_mut(url)?.iter_mut().find(|(own, _)| *own == fit).map(|(_, held)| held)
    }

    fn held_ref(&self, url: &str, fit: Fit) -> Option<&Held> {
        self.pictures.get(url)?.iter().find(|(own, _)| *own == fit).map(|(_, held)| held)
    }

    fn preheat_warm_in_flight(&self) -> usize {
        self.preheat.values().map(|entry| entry.warm_tasks.len()).sum()
    }

    fn preheat_meta_in_flight(&self) -> usize {
        self.preheat
            .values()
            .map(|entry| usize::from(entry.lookup_task.is_some()) + usize::from(entry.meta_task.is_some()))
            .sum()
    }

    fn preheat_decode_in_flight(&self) -> usize {
        self.preheat
            .values()
            .flat_map(|entry| entry.decode_targets.iter())
            .filter(|(url, fit)| {
                self.held_ref(url, *fit).is_some_and(|held| matches!(held.slot, Slot::Loading { visible: false, .. }))
            })
            .count()
    }

    fn clear_preheat(&mut self) {
        let keys: Vec<u64> = self.preheat.keys().copied().collect();
        for key in keys {
            self.preheat_cancel(key);
        }
    }

    /// Tier-0 Preheat: strictly local-only (warms remembered disk metadata into RAM + URL size variants; zero network).
    pub fn preheat_t0(&mut self, title: &Rc<Title>, _cx: &mut Context<Self>) {
        if title.is_file() {
            return;
        }
        for url in &title.wide {
            let _ = self.addresses.variants(url);
        }
        let _ = self.backend.catalog.warm_remembered_title(title);
    }

    /// Tier-1 Preheat: cancelable raw-byte warm (`w1280`-capped art + logo, zero decode RAM) + art lookup + overview meta.
    /// Never calls `store.badge()`, AniList GraphQL, MDBList/OMDb, IMDb GraphQL, `List::Similar`, fillers, add-ons, or P2P.
    /// Returns `false` when it had to leave all of it for later.
    pub fn preheat_t1(
        &mut self,
        key: u64,
        title: &Rc<Title>,
        art: &[String],
        logo: Option<&str>,
        header_extent: [u32; 2],
        cx: &mut Context<Self>,
    ) -> bool {
        if title.is_file() {
            return true;
        }
        if self.is_resizing() || self.visible_loading_count > PREHEAT_VISIBLE_PAUSE {
            return false;
        }
        let (mut has_started, mut is_put_off) = (false, false);
        let wanted_w = header_extent[0].clamp(1, SPECULATIVE_MAX_WIDTH);
        let mut urls_to_warm: Vec<String> = Vec::with_capacity(2);
        for url in art {
            let variants = self.addresses.variants(url);
            let Some(best) = pick_size_url(&variants, wanted_w) else { continue };
            let failed = self
                .pictures
                .get(best)
                .is_some_and(|entries| entries.iter().any(|(_, held)| matches!(held.slot, Slot::Failed)));
            if failed {
                continue;
            }
            urls_to_warm.push(best.to_owned());
            break;
        }
        if let Some(logo) = logo {
            urls_to_warm.push(logo.to_owned());
        }

        self.preheat.entry(key).or_default();
        for url in urls_to_warm {
            if self.backend.pictures.is_cached_on_disk(&url) {
                if let Some(entry) = self.preheat.get_mut(&key) {
                    entry.completed_any = true;
                }
                continue;
            }
            if self.preheat.get(&key).is_some_and(|entry| entry.warm_tasks.contains_key(&url)) {
                continue;
            }
            if self.preheat_warm_in_flight() >= PREHEAT_MAX_WARM {
                is_put_off = true;
                break;
            }
            let (pictures, owned_url, remove_url) = (self.backend.pictures.clone(), url.clone(), url.clone());
            let task = self.fetch_if(async move { pictures.warm_bytes(&owned_url).await }, cx, move |store, res, _| {
                if let Some(entry) = store.preheat.get_mut(&key) {
                    entry.warm_tasks.remove(&remove_url);
                    if matches!(res, Ok(true)) {
                        entry.completed_any = true;
                    }
                }
                false
            });
            if let Some(entry) = self.preheat.get_mut(&key) {
                entry.warm_tasks.insert(url, task);
            }
            has_started = true;
        }

        let catalog = &self.backend.catalog;
        if catalog.is_anilist_only(title) || catalog.is_rate_limited() {
            return self.has_taken(key, has_started, is_put_off);
        }

        // Art/ID lookup if missing and within the speculative metadata concurrency cap.
        if catalog.is_worth_a_look(title)
            && self.preheat.get(&key).is_some_and(|entry| entry.lookup_task.is_none())
            && self.preheat_meta_in_flight() < PREHEAT_MAX_META
            && let Some(art_key) = title.art_key()
            && !self.looking.contains(&art_key)
        {
            if self.looking.len() >= MOST_LOOKING {
                self.looking.clear();
            }
            self.looking.insert(art_key.clone());
            let (catalog, own_title) = (self.backend.catalog.clone(), Title::clone(title));
            let task = self.fetch_if(async move { catalog.look_up(&own_title).await }, cx, move |store, art, _| {
                if let Some(entry) = store.preheat.get_mut(&key) {
                    entry.lookup_task = None;
                    if art.is_some() {
                        entry.completed_any = true;
                    }
                }
                let Some(art) = art else { return false };
                let mut changed = false;
                for listing in store.lists.values_mut() {
                    for at in 0..listing.titles.len() {
                        if listing.titles[at].art_key().as_deref() == Some(art_key.as_str()) {
                            Rc::make_mut(&mut Rc::make_mut(&mut listing.titles)[at]).learn(&art);
                            changed = true;
                        }
                    }
                }
                changed
            });
            if let Some(entry) = self.preheat.get_mut(&key) {
                entry.lookup_task = Some(task);
            }
            has_started = true;
        }

        // Overview metadata (MetaMask::Overview — 1 req, non-AniList only).
        if !self.backend.catalog.has_remembered_title(title)
            && self.preheat.get(&key).is_some_and(|entry| entry.meta_task.is_none())
        {
            if self.preheat_meta_in_flight() >= PREHEAT_MAX_META {
                return self.has_taken(key, has_started, true);
            }
            let (catalog, own_title) = (self.backend.catalog.clone(), Title::clone(title));
            let task = self.fetch_if(
                async move { catalog.preheat_overview_for_title(&own_title).await },
                cx,
                move |store, res, _| {
                    if let Some(entry) = store.preheat.get_mut(&key) {
                        if entry.meta_task.as_ref().is_some_and(|(tier, _)| *tier == 1) {
                            entry.meta_task = None;
                        }
                        if matches!(res, Ok(true)) {
                            entry.completed_any = true;
                        }
                    }
                    false
                },
            );
            if let Some(entry) = self.preheat.get_mut(&key) {
                entry.meta_task = Some((1, task));
            }
            has_started = true;
        }
        self.has_taken(key, has_started, is_put_off)
    }

    /// Tier-2 Preheat: cancelable `w1280`-capped header backdrop + header logo decode (gated by decoder headroom
    /// and 12/24 MiB speculative RAM budget) + full `Catalog::preheat_title` (non-AniList only).
    /// Returns `false` when it had to leave all of it for later.
    #[allow(clippy::too_many_arguments)]
    pub fn preheat_t2(
        &mut self,
        key: u64,
        title: &Rc<Title>,
        art: &[String],
        logo: Option<&str>,
        header_extent: [u32; 2],
        logo_extent: [u32; 2],
        cx: &mut Context<Self>,
    ) -> bool {
        if title.is_file() {
            return true;
        }
        if self.is_resizing() || self.visible_loading_count > PREHEAT_VISIBLE_PAUSE {
            return false;
        }
        let (mut has_started, mut is_put_off) = (false, false);
        let now = cx.background_executor().now();
        self.preheat.entry(key).or_default();

        // 1. Capped header backdrop decode (`w1280` max width on ALL platforms).
        let header_fit = capped_fit(
            Fit::Cover { width: header_extent[0].max(1), height: header_extent[1].max(1) },
            SPECULATIVE_MAX_WIDTH,
        );
        let wanted_w = match header_fit {
            Fit::Cover { width, .. } => width,
            _ => SPECULATIVE_MAX_WIDTH,
        };
        let mut header_url: Option<String> = None;
        for url in art {
            let variants = self.addresses.variants(url);
            let Some(best) = pick_size_url(&variants, wanted_w) else { continue };
            if self.held_ref(best, header_fit).is_some_and(|held| matches!(held.slot, Slot::Failed)) {
                continue;
            }
            header_url = Some(best.to_owned());
            break;
        }
        let logo_fit = Fit::Logo { width: logo_extent[0].max(1), height: logo_extent[1].max(1) };

        let decode_candidates = [header_url.map(|url| (url, header_fit)), logo.map(|url| (url.to_owned(), logo_fit))];
        for (url, fit) in decode_candidates.into_iter().flatten() {
            if let Some(held) = self.held(&url, fit) {
                held.used = now;
                if matches!(held.slot, Slot::Loading { visible: false, .. }) {
                    held.preheat_key = Some(key);
                } else if matches!(held.slot, Slot::Ready { .. })
                    && let Some(entry) = self.preheat.get_mut(&key)
                {
                    entry.completed_any = true;
                }
                continue;
            }
            if self.backend.pictures.decoder_headroom() <= 1
                || self.preheat_bytes >= PREHEAT_MAX_BYTES
                || self.preheat_decode_in_flight() >= PREHEAT_MAX_DECODE
            {
                is_put_off = true;
                break;
            }
            self.start_picture(&url, fit, false, Some(key), cx);
            has_started = true;
            let url_rc: Rc<str> = match self.pictures.get_key_value(url.as_str()) {
                Some((existing, _)) => existing.clone(),
                None => Rc::from(url.as_str()),
            };
            if let Some(entry) = self.preheat.get_mut(&key)
                && !entry.decode_targets.iter().any(|(u, f)| u.as_ref() == url_rc.as_ref() && *f == fit)
            {
                entry.decode_targets.push((url_rc, fit));
            }
        }

        // 2. Full `Catalog::preheat_title` (<= 1 concurrent, non-AniList only, capped at 4 speculative MEM_METAS).
        let catalog = &self.backend.catalog;
        if catalog.is_anilist_only(title) || catalog.is_rate_limited() || catalog.has_full_remembered_title(title) {
            return self.has_taken(key, has_started, is_put_off);
        }
        // Upgrade an in-flight T1 overview task on the same key to T2 full meta without double-counting.
        let upgrading_own = self.preheat.get(&key).is_some_and(|e| e.meta_task.as_ref().is_some_and(|(t, _)| *t == 1));
        let already_t2 = self.preheat.get(&key).is_some_and(|e| e.meta_task.as_ref().is_some_and(|(t, _)| *t >= 2));
        if already_t2 {
            return self.has_taken(key, has_started, is_put_off);
        }
        if !upgrading_own && self.preheat_meta_in_flight() >= PREHEAT_MAX_META {
            return self.has_taken(key, has_started, true);
        }
        if upgrading_own && let Some(entry) = self.preheat.get_mut(&key) {
            entry.meta_task = None;
        }
        let (catalog, own_title) = (self.backend.catalog.clone(), Title::clone(title));
        let task = self.fetch_if(
            async move { catalog.preheat_title_for_title(&own_title).await },
            cx,
            move |store, res, _| {
                if let Some(entry) = store.preheat.get_mut(&key) {
                    if entry.meta_task.as_ref().is_some_and(|(tier, _)| *tier == 2) {
                        entry.meta_task = None;
                    }
                    if matches!(res, Ok(true)) {
                        entry.completed_any = true;
                    }
                }
                false
            },
        );
        if let Some(entry) = self.preheat.get_mut(&key) {
            entry.meta_task = Some((2, task));
        }
        true
    }

    /// Whether a preheat counts as begun. One that was put off whole leaves no entry behind.
    fn has_taken(&mut self, key: u64, has_started: bool, is_put_off: bool) -> bool {
        if has_started || !is_put_off {
            return true;
        }
        if self.preheat_status(key) == PreheatSlotStatus::Idle {
            self.preheat.remove(&key);
        }
        false
    }

    /// Pictures in view that are still loading.
    pub fn visible_loading(&self) -> usize {
        self.visible_loading_count
    }

    pub fn is_preheat_memory_full(&self) -> bool {
        self.preheat_bytes >= PREHEAT_MAX_BYTES
    }

    /// Cancels all in-flight speculative tasks for `key` cleanly on posterior collapse.
    pub fn preheat_cancel(&mut self, key: u64) {
        let Some(entry) = self.preheat.remove(&key) else { return };
        // Dropping `warm_tasks`, `lookup_task`, and `meta_task` aborts their underlying Tokio tasks via `Fetch::drop`.
        drop(entry.warm_tasks);
        drop(entry.lookup_task);
        drop(entry.meta_task);
        for (url, fit) in entry.decode_targets {
            let mut removed_slot = None;
            if let Some(entries) = self.pictures.get_mut(url.as_ref()) {
                if let Some(pos) = entries.iter().position(|(f, _)| *f == fit) {
                    let (_, held) = &mut entries[pos];
                    if held.preheat_key == Some(key) {
                        held.preheat_key = None;
                    }
                    if matches!(held.slot, Slot::Loading { visible: false, .. }) {
                        let (_, removed) = entries.swap_remove(pos);
                        removed_slot = Some((removed.slot, removed.speculative));
                    }
                }
                if entries.is_empty() {
                    self.pictures.remove(url.as_ref());
                }
            }
            if let Some((slot, speculative)) = removed_slot {
                self.account_removed(&slot, speculative);
            }
        }
    }

    /// Current status of a Preheat target key (`Idle | Fetching | Ready`).
    pub fn preheat_status(&self, key: u64) -> PreheatSlotStatus {
        let Some(entry) = self.preheat.get(&key) else {
            return PreheatSlotStatus::Idle;
        };
        let decode_loading = entry
            .decode_targets
            .iter()
            .any(|(url, fit)| self.held_ref(url, *fit).is_some_and(|held| matches!(held.slot, Slot::Loading { .. })));
        if !entry.warm_tasks.is_empty() || entry.lookup_task.is_some() || entry.meta_task.is_some() || decode_loading {
            return PreheatSlotStatus::Fetching;
        }
        let decode_ready = entry
            .decode_targets
            .iter()
            .any(|(url, fit)| self.held_ref(url, *fit).is_some_and(|held| matches!(held.slot, Slot::Ready { .. })));
        if entry.completed_any || decode_ready { PreheatSlotStatus::Ready } else { PreheatSlotStatus::Idle }
    }

    /// Total decoded BGRA bytes currently held speculatively by Preheat (excludes promoted visible pictures).
    pub fn preheat_held_bytes(&self) -> usize {
        self.preheat_bytes
    }

    /// Fast sync check returning `(is_cached_t1, is_cached_t2)` for `Target` metadata & HUD reporting.
    pub fn preheat_is_cached(&self, title: &Title, art: &[String]) -> (bool, bool) {
        let mut t1_art = art.is_empty();
        let mut t2_art = art.is_empty();
        for url in art {
            let best_owned: Option<String>;
            let best: &str = if let Some(variants) = self.addresses.0.get(url) {
                match pick_size_url(variants, SPECULATIVE_MAX_WIDTH) {
                    Some(chosen) => chosen,
                    None => continue,
                }
            } else {
                best_owned = Some(capped_size_url(url, SPECULATIVE_MAX_WIDTH, Some(SPECULATIVE_MAX_WIDTH)));
                best_owned.as_deref().unwrap_or(url.as_str())
            };
            if self.backend.pictures.is_cached_on_disk(best) {
                t1_art = true;
            }
            if let Some(entries) = self.pictures.get(best) {
                for (fit, held) in entries {
                    if matches!(held.slot, Slot::Ready { .. }) {
                        t1_art = true;
                        if matches!(fit, Fit::Cover { width, .. } if *width >= 680) {
                            t2_art = true;
                        }
                    }
                }
            }
            if t1_art && t2_art {
                break;
            }
        }
        let meta_exempt = title.is_file() || self.backend.catalog.is_anilist_only(title);
        let t1_meta = meta_exempt || self.backend.catalog.has_remembered_title(title);
        let t2_meta = meta_exempt || self.backend.catalog.has_full_remembered_title(title);
        (t1_art && t1_meta, t2_art && t2_meta)
    }

    /// Start offscreen cards after all visible rows have had a chance to request their pictures.
    /// A card that comes into view before completion joins the same request and asks for a redraw.
    pub fn preload(&mut self, urls: &[String], fit: Fit, cx: &mut Context<Self>) {
        if self.is_resizing() {
            return;
        }
        for url in urls {
            let variants = self.addresses.variants(url);
            let Some(best) = pick_size_url(&variants, wanted_width(fit)) else { continue };
            if self.preload_url(best, fit, cx) {
                break;
            }
        }
    }

    /// False if this address already failed and we should try the next one.
    pub fn preload_url(&mut self, url: &str, fit: Fit, cx: &mut Context<Self>) -> bool {
        if let Some(held) = self.held(url, fit) {
            held.used = cx.background_executor().now();
            return !matches!(held.slot, Slot::Failed);
        }
        let store = cx.weak_entity();
        let url = url.to_owned();
        cx.defer(move |cx| {
            store
                .update(cx, |store, cx| {
                    if store.held(&url, fit).is_none() {
                        store.start_picture(&url, fit, false, None, cx);
                    }
                })
                .ok();
        });
        true
    }

    /// The picture at `url` as `fit` wants it, or meanwhile in another size that is there.
    pub fn picture(&mut self, url: &str, fit: Fit, cx: &mut Context<Self>) -> Shown {
        let fit = if self.is_resizing() {
            self.pictures.get(url).and_then(|entries| resize_fit(entries, fit)).unwrap_or(fit)
        } else {
            fit
        };
        let now = cx.background_executor().now();
        if let Some(shown) = self.show_held(url, fit, now) {
            match shown {
                Shown::Waiting => {}
                shown => return shown,
            }
        } else if let Some(shown) = self.start_picture(url, fit, true, None, cx) {
            return shown;
        }
        let other = self.latest.get(url).filter(|other| same_shape(**other, fit)).copied();
        if let Some(other) = other
            && let Some(held) = self.held(url, other)
            && let Slot::Ready { data, since } = &held.slot
        {
            let (data, since) = (data.clone(), *since);
            held.used = now;
            self.held(url, fit).expect("just requested").stand_in = Some(since);
            return Shown::Ready { data, since };
        }
        Shown::Waiting
    }

    /// The first picture of `urls` that can be had, in the smallest size that is large enough.
    pub fn first_picture(&mut self, urls: &[String], fit: Fit, cx: &mut Context<Self>) -> Shown {
        let wanted = wanted_width(fit);
        for url in urls {
            let sizes = self.addresses.variants(url);
            let Some(best) = pick_size_url(&sizes, wanted) else { continue };
            match self.picture(best, fit, cx) {
                Shown::Missing => {}
                Shown::Waiting => {
                    // What the card of the same title shows is there already, most of the time.
                    let has_shapes = matches!(fit, Fit::Cover { .. } | Fit::Veiled { .. });
                    let smaller = has_shapes.then(|| sizes.iter().rev().find_map(|(_, url)| self.any_size(url)));
                    let Some(Shown::Ready { data, since }) = smaller.flatten() else { return Shown::Waiting };
                    if let Some(held) = self.held(best, fit) {
                        held.stand_in = Some(since);
                    }
                    return Shown::Ready { data, since };
                }
                ready => return ready,
            }
        }
        Shown::Missing
    }

    fn any_size(&self, url: &str) -> Option<Shown> {
        let fit = self.latest.get(url).filter(|fit| matches!(fit, Fit::Cover { .. }))?;
        let entries = self.pictures.get(url)?;
        let (_, held) = entries.iter().find(|(f, _)| f == fit)?;
        match &held.slot {
            Slot::Ready { data, since } => Some(Shown::Ready { data: data.clone(), since: *since }),
            _ => None,
        }
    }

    /// Called when the window draws or becomes covered. O(1) fast-path when nothing is due.
    pub fn tidy(&mut self, now: Instant) {
        let due = self.last_tidy.is_none_or(|last| now.saturating_duration_since(last) >= TIDY_INTERVAL);
        if !due {
            return;
        }
        self.last_tidy = Some(now);
        if self.loading_count > 0 {
            let mut dropped_loading = 0usize;
            let mut dropped_visible = 0usize;
            self.pictures.retain(|_, entries| {
                entries.retain(|(_, held)| {
                    let drop = should_drop_loading(held, now);
                    if drop {
                        dropped_loading += 1;
                        if matches!(held.slot, Slot::Loading { visible: true, .. }) {
                            dropped_visible += 1;
                        }
                    }
                    !drop
                });
                !entries.is_empty()
            });
            self.loading_count = self.loading_count.saturating_sub(dropped_loading);
            self.visible_loading_count = self.visible_loading_count.saturating_sub(dropped_visible);
        }
        if self.cached_bytes > MOST_BYTES || self.preheat_bytes > PREHEAT_MAX_BYTES || self.failed_count > MOST_FAILED {
            self.evict_pictures(now);
        }
    }

    /// Evicts oldest unused picture entries (and capped speculative / failed entries) until under budget.
    pub fn evict_pictures(&mut self, now: Instant) {
        if self.preheat_bytes > PREHEAT_MAX_BYTES {
            let target = PREHEAT_MAX_BYTES * 3 / 4;
            let mut spec: Vec<(Instant, Rc<str>, Fit, usize)> = Vec::new();
            for (url, entries) in &self.pictures {
                for (fit, held) in entries {
                    if held.speculative
                        && let Slot::Ready { data, .. } = &held.slot
                    {
                        spec.push((held.used, url.clone(), *fit, data.byte_len()));
                    }
                }
            }
            spec.sort_by_key(|(used, ..)| *used);
            for (_, url, fit, bytes) in spec {
                if self.preheat_bytes <= target {
                    break;
                }
                if self.latest.get(url.as_ref()) == Some(&fit) {
                    self.latest.remove(url.as_ref());
                }
                if let Some(entries) = self.pictures.get_mut(url.as_ref()) {
                    entries.retain(|(f, _)| *f != fit);
                    if entries.is_empty() {
                        self.pictures.remove(url.as_ref());
                    }
                }
                self.cached_bytes = self.cached_bytes.saturating_sub(bytes);
                self.preheat_bytes = self.preheat_bytes.saturating_sub(bytes);
            }
        }
        if self.cached_bytes > MOST_BYTES {
            let target = MOST_BYTES * 3 / 4;
            let mut unseen: Vec<(bool, Instant, Rc<str>, Fit, usize)> = Vec::new();
            for (url, entries) in &self.pictures {
                for (fit, held) in entries {
                    if let Slot::Ready { data, .. } = &held.slot
                        && (held.speculative || now.saturating_duration_since(held.used) > PATIENCE)
                    {
                        unseen.push((held.speculative, held.used, url.clone(), *fit, data.byte_len()));
                    }
                }
            }
            // Evict speculative entries ahead of user-viewed entries.
            unseen.sort_by_key(|(speculative, used, ..)| (!*speculative, *used));
            for (speculative, _, url, fit, bytes) in unseen {
                if self.cached_bytes <= target {
                    break;
                }
                if self.latest.get(url.as_ref()) == Some(&fit) {
                    self.latest.remove(url.as_ref());
                }
                if let Some(entries) = self.pictures.get_mut(url.as_ref()) {
                    entries.retain(|(f, _)| *f != fit);
                    if entries.is_empty() {
                        self.pictures.remove(url.as_ref());
                    }
                }
                self.cached_bytes = self.cached_bytes.saturating_sub(bytes);
                if speculative {
                    self.preheat_bytes = self.preheat_bytes.saturating_sub(bytes);
                }
            }
        }
        if self.failed_count > MOST_FAILED {
            let target = MOST_FAILED * 3 / 4;
            let mut failed: Vec<(Instant, Rc<str>, Fit)> = Vec::new();
            for (url, entries) in &self.pictures {
                for (fit, held) in entries {
                    if matches!(held.slot, Slot::Failed) {
                        failed.push((held.used, url.clone(), *fit));
                    }
                }
            }
            failed.sort_by_key(|(used, ..)| *used);
            for (_, url, fit) in failed {
                if self.failed_count <= target {
                    break;
                }
                if let Some(entries) = self.pictures.get_mut(url.as_ref()) {
                    entries.retain(|(f, _)| *f != fit);
                    if entries.is_empty() {
                        self.pictures.remove(url.as_ref());
                    }
                }
                self.failed_count = self.failed_count.saturating_sub(1);
            }
        }
    }
}

/// Whether a `Slot::Loading` entry has gone untouched long enough to be reaped by `Store::tidy`.
/// Active Preheat slots stay alive while touched (up to `PREHEAT_STALE_PATIENCE`).
fn should_drop_loading(held: &Held, now: Instant) -> bool {
    if !matches!(held.slot, Slot::Loading { .. }) {
        return false;
    }
    let limit = if held.preheat_key.is_some() { PREHEAT_STALE_PATIENCE } else { PATIENCE };
    now.saturating_duration_since(held.used) >= limit
}

/// How fast a download comes, as it was lately.
struct Pace {
    received: u64,
    at: Instant,
    speed: Option<f64>,
}

impl Pace {
    /// It takes about this many seconds until a new speed is told.
    const SLOW: f64 = 3.0;

    fn new(received: u64, at: Instant) -> Self {
        Self { received, at, speed: None }
    }

    fn go_on(&mut self, received: u64, at: Instant) {
        let time = at.saturating_duration_since(self.at).as_secs_f64();
        // Too little time says nothing.
        if time < 0.2 {
            return;
        }
        let now = received.saturating_sub(self.received) as f64 / time;
        let part = 1.0 - (-time / Self::SLOW).exp();
        self.speed = Some(self.speed.map_or(now, |before| before + (now - before) * part));
        (self.received, self.at) = (received, at);
    }
}

fn downloads_same(now: &[Download], before: &[Entry]) -> bool {
    if now.len() != before.len() {
        return false;
    }
    now.iter().zip(before.iter()).all(|(a, entry)| {
        entry.download.as_deref().is_some_and(|b| {
            a.id == b.id
                && a.state == b.state
                && a.received == b.received
                && a.total == b.total
                && a.error == b.error
                && a.file == b.file
        })
    })
}

/// How it stands with all titles. What the user never said is taken from what they watched and what they keep.
fn stands(
    marked: &HashMap<String, Rc<Marked>>,
    history: &[library::Progress],
    mine: &[Entry],
    watched: f64,
    in_numbers: bool,
) -> Vec<(Option<Status>, Entry)> {
    let said = marked.iter().map(|(id, marked)| {
        let entry = Entry::of(Rc::new(Title::from_mark(id, marked))).marked(Some(marked.clone()), in_numbers);
        (marked.at(), marked.status(), entry)
    });
    let done = history.iter().filter(|progress| !marked.contains_key(&progress.meta_id)).map(|progress| {
        let is_over = progress.ty == "movie" && progress.finished(watched);
        let status = if is_over { Status::Completed } else { Status::Watching };
        (progress.updated_at, Some(status), Entry::of(Rc::new(Title::from_progress(progress))))
    });
    let mut all: Vec<_> = said.chain(done.filter(|(.., entry)| !entry.title.is_file())).collect();
    all.sort_by_key(|(at, ..)| std::cmp::Reverse(*at));
    let known: HashSet<_> = all.iter().map(|(.., entry)| &entry.title.id).collect();
    let plans = mine
        .iter()
        .filter(|entry| !known.contains(&entry.title.id))
        .map(|entry| (Some(Status::Planned), entry.clone()));
    let plans: Vec<_> = plans.collect();
    all.into_iter().map(|(_, status, entry)| (status, entry)).chain(plans).collect()
}

/// Pick the nearest ready size, or keep one decode running while the first picture arrives.
/// Keep logos, plain covers and covers with a blurred lower edge separate.
fn resize_fit(entries: &[(Fit, Held)], wanted: Fit) -> Option<Fit> {
    let candidates = entries.iter().filter_map(|(fit, held)| {
        let distance = match (*fit, wanted) {
            (Fit::Cover { width, height }, Fit::Cover { width: w, height: h })
            | (Fit::Veiled { width, height }, Fit::Veiled { width: w, height: h })
            | (Fit::Logo { width, height }, Fit::Logo { width: w, height: h }) => {
                width.abs_diff(w).saturating_add(height.abs_diff(h))
            }
            _ => return None,
        };
        let pending = match held.slot {
            Slot::Ready { .. } => false,
            Slot::Loading { .. } => true,
            Slot::Failed => return None,
        };
        Some(((pending, distance), *fit))
    });
    candidates.min_by_key(|(key, _)| *key).map(|(_, fit)| fit)
}

fn wanted_width(fit: Fit) -> u32 {
    match fit {
        Fit::Cover { width, .. } | Fit::Veiled { width, .. } => capped(width),
        Fit::Logo { .. } | Fit::Icon { .. } | Fit::Whole | Fit::Wash { .. } | Fit::Blurred => 0,
    }
}

/// Picks the smallest available server variant that covers `wanted` pixels.
fn pick_size_url(sizes: &[(u32, String)], wanted: u32) -> Option<&str> {
    // A little too small is not seen, and much faster.
    sizes
        .iter()
        .find(|(width, _)| f64::from(*width) >= 0.86 * f64::from(wanted))
        .or_else(|| sizes.last())
        .map(|(_, url)| url.as_str())
}

/// Whether a picture made for `other` looks right where `wanted` goes.
fn same_shape(other: Fit, wanted: Fit) -> bool {
    match (other, wanted) {
        (Fit::Cover { width, height }, Fit::Cover { width: wide, height: high })
        | (Fit::Veiled { width, height }, Fit::Veiled { width: wide, height: high }) => {
            let ratio = |width: u32, height: u32| f64::from(width) / f64::from(height.max(1));
            (ratio(width, height) / ratio(wide, high) - 1.0).abs() < 0.04
        }
        (Fit::Logo { .. }, Fit::Logo { .. }) => true,
        (other, wanted) => other == wanted,
    }
}

/// What went wrong, in words for the user.
pub fn plain_words(error: &anyhow::Error) -> SharedString {
    let text = format!("{error:#}").to_lowercase();
    if text.contains("401") || text.contains("unauthorized") {
        t("TMDB did not accept the key. You can change it in Settings.").into()
    } else if text.contains("429") || text.contains("too many") {
        t("The catalog is busy. Try again in a minute.").into()
    } else if text.contains("dns") || text.contains("connect") || text.contains("timed out") || text.contains("timeout")
    {
        t("No connection to the catalog.").into()
    } else {
        t("This could not be loaded.").into()
    }
}

#[cfg(test)]
mod picture_tests {
    use super::*;

    fn held(slot: Slot) -> Held {
        Held { slot, used: Instant::now(), stand_in: None, preheat_key: None, speculative: false }
    }

    fn pending() -> Held {
        held(Slot::Loading { _task: Task::ready(()), visible: false })
    }

    #[test]
    fn a_card_becoming_visible_promotes_its_pending_preload() {
        let mut card = pending();
        let now = card.used + PATIENCE;
        let (shown, became_visible, promoted_bytes) = card.show(now);
        assert!(matches!(shown, Shown::Waiting));
        assert!(became_visible);
        assert_eq!(promoted_bytes, 0);
        assert!(matches!(card.slot, Slot::Loading { visible: true, .. }));
        assert_eq!(card.used, now);
    }

    #[test]
    fn active_preheat_loading_survives_normal_patience_until_canceled_or_stale() {
        let mut slot = pending();
        slot.preheat_key = Some(42);
        slot.speculative = true;
        // Normal PATIENCE (400ms) must NOT reap an active Preheat slot.
        assert!(!should_drop_loading(&slot, slot.used + PATIENCE + Duration::from_millis(100)));
        // Once untouched beyond PREHEAT_STALE_PATIENCE (2.5s), it expires safely.
        assert!(should_drop_loading(&slot, slot.used + PREHEAT_STALE_PATIENCE));
        // Once canceled (`preheat_key` cleared), normal PATIENCE applies immediately.
        slot.preheat_key = None;
        assert!(should_drop_loading(&slot, slot.used + PATIENCE));
    }

    #[test]
    fn showing_speculative_ready_picture_promotes_it_out_of_preheat_budget() {
        let data = Rc::new(ImageData::new(10, 10, vec![255; 400]));
        let mut slot = Held {
            slot: Slot::Ready { data, since: Instant::now() },
            used: Instant::now(),
            stand_in: None,
            preheat_key: Some(7),
            speculative: true,
        };
        let (shown, became_visible, promoted_bytes) = slot.show(Instant::now());
        assert!(matches!(shown, Shown::Ready { .. }));
        assert!(!became_visible);
        assert_eq!(promoted_bytes, 400);
        assert!(!slot.speculative);
        assert_eq!(slot.preheat_key, None);
    }

    #[test]
    fn resizing_uses_the_nearest_ready_picture_with_the_right_effect() {
        let cover = |width| Fit::Cover { width, height: 100 };
        let ready = || held(Slot::Ready { data: Rc::new(ImageData::new(1, 1, vec![255; 4])), since: Instant::now() });
        let entries = [
            (cover(100), ready()),
            (cover(500), ready()),
            (cover(110), pending()),
            (cover(115), held(Slot::Failed)),
            (Fit::Logo { width: 120, height: 100 }, ready()),
        ];
        assert_eq!(resize_fit(&entries, cover(120)), Some(cover(100)));
        assert_eq!(resize_fit(&entries, cover(480)), Some(cover(500)));
        assert_eq!(resize_fit(&entries[2..], cover(120)), Some(cover(110)));
        assert_eq!(resize_fit(&entries[3..], cover(120)), None);
        assert_eq!(resize_fit(&entries, Fit::Veiled { width: 100, height: 100 }), None);
        assert_eq!(resize_fit(&entries, Fit::Blurred), None);
    }

    #[test]
    fn repeated_draws_share_addresses_but_still_choose_the_requested_size() {
        let mut cache = Addresses::default();
        let url = "https://image.tmdb.org/t/p/w780/hero.jpg";
        let variants = cache.variants(url);
        assert!(Rc::ptr_eq(&variants, &cache.variants(url)));
        assert_eq!(pick_size_url(&variants, 320), Some(url));
        assert!(pick_size_url(&variants, 1200).unwrap().contains("/w1280/"));
        for i in 0..MOST_ADDRESSES {
            cache.variants(&i.to_string());
        }
        assert!(cache.0.len() <= MOST_ADDRESSES);
        assert_eq!(cache.variants(url), variants);
    }
}

#[cfg(test)]
mod pace_tests {
    use super::{Pace, capped, pick_size_url};
    use polarity_backend::pictures::sizes;
    use std::time::{Duration, Instant};

    #[test]
    fn retina_hero_backdrop_stays_capped_on_macos() {
        let tmdb = sizes("https://image.tmdb.org/t/p/w780/hero.jpg");
        let chosen = pick_size_url(&tmdb, capped(2400)).unwrap();
        if cfg!(target_os = "macos") {
            assert!(chosen.contains("/w1280/"), "expected w1280 on macOS, got {chosen}");
        } else {
            assert!(chosen.contains("/original/"), "expected original on non-macOS, got {chosen}");
        }
        // Smaller card widths still pick w780 on all platforms.
        let card = pick_size_url(&tmdb, capped(570)).unwrap();
        assert!(card.contains("/w780/"), "expected w780 for card, got {card}");
    }

    #[test]
    fn the_speed_of_a_download_is_calm() {
        let start = Instant::now();
        let mut pace = Pace::new(0, start);
        pace.go_on(1_000, start + Duration::from_millis(100));
        assert_eq!(pace.speed, None, "that was too short to tell");
        for second in 1..=10 {
            pace.go_on(second * 5_000_000, start + Duration::from_secs(second));
        }
        let steady = pace.speed.unwrap();
        assert!((steady - 5e6).abs() < 1e4);
        pace.go_on(50_000_000, start + Duration::from_secs(11));
        let after = pace.speed.unwrap();
        assert!(after > 0.6 * steady && after < steady, "one second without anything is not the end");
    }
}
