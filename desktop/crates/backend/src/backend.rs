//! One of these runs behind the window: the core Polarity had before, with connections, catalogs and
//! pictures of this app around it.

use crate::catalog::Catalog;
use crate::diary::Now;
use crate::downloads::{self, Ear};
use crate::folders::Folders;
use crate::friends::Desk;
use crate::http;
use crate::languages;
use crate::lists::Services;
use crate::log;
use crate::marks::Book;
use crate::memory::Kept;
use crate::party::Line;
use crate::pictures::Pictures;
use crate::presence::Profile;
use crate::queue::Queue;
use crate::takeover;
use crate::title::Title;
use crate::torrents::Torrents;
use crate::trials::Trials;
use futures::FutureExt as _;
pub use polar_app::store::Settings;
use polar_app::trackers::TrackerService;
use polar_app::{AppCore, ArcSecretStore, PlatformPaths};
use polar_index::Indexer;
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;
use tokio::runtime::Runtime;
use tokio::sync::Notify;
use tokio::task::{AbortHandle, JoinHandle};

pub struct Backend {
    pub(crate) runtime: Runtime,
    pub(crate) http: reqwest::Client,
    pub core: Arc<AppCore>,
    pub catalog: Arc<Catalog>,
    pub pictures: Arc<Pictures>,
    pub torrents: Torrents,
    /// How it went with the sources of before.
    pub trials: Trials,
    pub(crate) folders: Folders,
    pub(crate) kept: Arc<Kept>,
    /// Told whenever something about the downloads is different.
    pub(crate) changes: Arc<Notify>,
    /// Somebody signs in to an account elsewhere.
    pub(crate) signing: Mutex<Option<AbortHandle>>,
    pub(crate) secrets: ArcSecretStore,
    pub(crate) book: Arc<Book>,
    /// Told whenever a mark is different.
    pub(crate) marked: Notify,
    pub(crate) services: Services,
    /// Whose sign-in a service did not take.
    pub(crate) refused: Arc<Mutex<HashSet<TrackerService>>>,
    /// The accounts are asked and told one after the other.
    pub(crate) syncing: tokio::sync::Mutex<()>,
    /// Somebody tells them of the changes in a moment.
    pub(crate) is_telling: AtomicBool,
    /// Only one renews a sign-in at a time.
    pub(crate) renewing: tokio::sync::Mutex<()>,
    /// What plays, until the diaries are shown it.
    pub(crate) live: Mutex<Option<Now>>,
    pub(crate) is_showing: AtomicBool,
    /// What they were shown last.
    pub(crate) shown: Mutex<Option<Now>>,
    pub(crate) profile: Mutex<Profile>,
    /// Told whenever something about the account is different.
    pub(crate) at_home: Notify,
    /// Told whenever something is different that other devices want to know, which they do not while it is behind.
    pub(crate) own: Arc<Notify>,
    pub(crate) is_behind: Arc<AtomicBool>,
    pub(crate) is_syncing: AtomicBool,
    /// Why the account and this device are not the same.
    pub(crate) problem: Mutex<Option<String>>,
    /// The settings somebody had until they signed in.
    pub(crate) before: Mutex<Option<Settings>>,
    /// Told whenever something in the watch party is different.
    pub(crate) party: Arc<Notify>,
    pub(crate) line: Mutex<Line>,
    pub(crate) desk: Desk,
    pub(crate) queue: Queue,
}

/// The core with every one of its services on `http`.
pub fn open_core(
    folders: &Folders,
    secrets: ArcSecretStore,
    http: &reqwest::Client,
    ear: Ear,
) -> anyhow::Result<Arc<AppCore>> {
    let cache = &folders.cache;
    // The core makes the folder it is told here at once. That for films is made with the first one.
    let paths = PlatformPaths::new(folders.data.clone(), cache.clone(), folders.data.clone());
    let ear = Arc::new(ear);
    let films = downloads::open(&folders.downloads, folders.films.clone(), ear.clone());
    let mut core = AppCore::open_with_downloads(paths, secrets.clone(), ear, films)?;
    let own = Arc::get_mut(&mut core).expect("nobody else has the new core yet");
    own.addons = polar_addon::AddonClient::with_client(http.clone()).with_disk_cache(cache.join("addon-http-cache"));
    own.anime_lists = polar_anime::AnimeLists::with_client(cache.clone(), http.clone());
    own.anime_catalog = polar_anime::AnimeCatalog::with_client(cache.clone(), http.clone());
    own.fillers = polar_anime::Fillers::with_client(cache.clone(), http.clone());
    own.trackers = polar_app::trackers::TrackerManager::new(secrets, http.clone());
    own.aniskip = polar_anime::AniSkip::with_client(http.clone());
    own.introdb = polar_app::introdb::IntroDb::with_client(http.clone());
    own.smart_search = polar_index::SmartSearch::with_client(cache.clone(), http.clone());
    connect_index(&core, http);
    Ok(core)
}

/// The core makes itself a new index when settings change. This is that index on `http`.
pub(crate) fn connect_index(core: &AppCore, http: &reqwest::Client) {
    let index =
        Indexer::with_client(core.settings().index_config(), http.clone()).with_smart_search(core.smart_search.clone());
    *core.indexer.write().unwrap_or_else(PoisonError::into_inner) = Arc::new(index);
}

impl Backend {
    pub fn open(folders: Folders, secrets: ArcSecretStore) -> anyhow::Result<Arc<Self>> {
        let mut builder = tokio::runtime::Builder::new_multi_thread();
        builder.worker_threads(2).thread_name("backend").enable_all();
        #[cfg(target_os = "macos")]
        builder.max_blocking_threads(8).thread_keep_alive(Duration::from_secs(2));
        let runtime = builder.build()?;
        // Some services start tasks of their own as they are made.
        let _inside = runtime.enter();
        let http = http::builder().build()?;
        let is_new = !takeover::STORES.iter().any(|name| folders.data.join(name).exists());
        let is_owed = takeover::take_over(&folders, &secrets);
        downloads::gather(&folders);
        let (changes, interrupted) = (Arc::new(Notify::new()), downloads::interrupted(&folders.downloads));
        let ear = Ear { downloads: changes.clone(), ..Ear::default() };
        let (own, is_behind, party) = (ear.own.clone(), ear.is_behind.clone(), ear.party.clone());
        let core = open_core(&folders, secrets.clone(), &http, ear)?;
        if is_new {
            // Nobody is surprised by a source they did not see.
            core.update_settings(Settings { auto_pick_source: false, ..core.settings() })?;
        }
        let kept = Kept::open(&folders.data, is_owed);
        let catalog = Arc::new(Catalog::open(core.clone(), http.clone(), folders.cache.join("catalog"), kept.clone()));
        let pictures = Arc::new(Pictures::new(http::public_builder().build()?, folders.cache.join("pictures")));
        drop(_inside);
        if !interrupted.is_empty() {
            let resuming = Arc::downgrade(&core);
            runtime.spawn(async move {
                tokio::time::sleep(Duration::from_millis(500)).await;
                if let Some(core) = resuming.upgrade() {
                    interrupted.iter().for_each(|video| core.download_resume(video));
                }
            });
        }
        let tidying = Arc::downgrade(&pictures);
        runtime.spawn(async move {
            tokio::time::sleep(Duration::from_secs(20)).await;
            if let Some(pictures) = tidying.upgrade() {
                tokio::task::spawn_blocking(move || pictures.tidy()).await.ok();
            }
        });
        let torrents = Torrents::new(folders.cache.join("torrents"));
        let queue = Queue::open(&folders.data);
        let trials = Trials::open(&folders.data);
        let signing = Mutex::default();
        // Discord hears nothing of a look or a test.
        let profile = option_env!("POLARITY_DISCORD").filter(|_| folders.is_real).unwrap_or_default().to_owned();
        let book = Arc::new(Book::open(&folders.data, &core.account_status().active_space));
        let backend = Self {
            runtime,
            http,
            core,
            catalog,
            pictures,
            torrents,
            trials,
            folders,
            kept,
            changes,
            signing,
            secrets,
            book,
            marked: Notify::new(),
            services: Services::default(),
            refused: Arc::default(),
            syncing: tokio::sync::Mutex::default(),
            is_telling: AtomicBool::new(false),
            renewing: tokio::sync::Mutex::default(),
            live: Mutex::default(),
            is_showing: AtomicBool::new(false),
            shown: Mutex::default(),
            profile: Mutex::new(Profile::new(profile)),
            at_home: Notify::new(),
            own,
            is_behind,
            is_syncing: AtomicBool::new(false),
            problem: Mutex::default(),
            before: Mutex::default(),
            party,
            line: Mutex::default(),
            desk: Desk::default(),
            queue,
        };
        backend.know_accounts();
        backend.know_household();
        backend.learn_anime();
        let backend = Arc::new(backend);
        if let Some(came_over) = backend.with_memory(|memory| memory.came_over) {
            backend.tidy_former(came_over);
        }
        backend.claim_links_at_first();
        backend.add_own_addons();
        if backend.with_memory(|memory| memory.owes_step) {
            let own = backend.clone();
            backend.spawn(async move { own.end_owed_step().await });
        }
        Ok(backend)
    }

    /// Takes away what the app before this one left, once nobody waits for a page any more.
    fn tidy_former(self: &Arc<Self>, came_over: u64) {
        let spaces =
            self.core.store.lock().unwrap_or_else(PoisonError::into_inner).data.spaces.keys().cloned().collect();
        let (folders, secrets, own) = (self.folders.clone(), self.secrets.clone(), Arc::downgrade(self));
        self.spawn(async move {
            tokio::time::sleep(Duration::from_secs(20)).await;
            let spaces: Vec<String> = spaces;
            let tidying = tokio::task::spawn_blocking(move || takeover::tidy(&folders, &secrets, &spaces, came_over));
            if let (Ok(true), Some(own)) = (tidying.await, own.upgrade()) {
                own.remember(|memory| memory.came_over = None);
            }
        });
    }

    /// Runs `work` away from the window. The handle can be awaited anywhere.
    pub fn spawn<T: Send + 'static>(&self, work: impl Future<Output = T> + Send + 'static) -> JoinHandle<T> {
        self.runtime.spawn(work)
    }

    pub fn change_settings(&self, change: impl FnOnce(&mut Settings)) -> anyhow::Result<()> {
        let mut settings = self.core.settings();
        let index = |settings: &Settings| {
            (settings.tmdb_key.clone(), settings.tmdb_enabled, settings.language.clone(), settings.tmdb_modules.clone())
        };
        let before = index(&settings);
        change(&mut settings);
        let other_index = index(&settings) != before;
        let _inside = self.runtime.enter();
        self.core.update_settings(settings)?;
        if other_index {
            connect_index(&self.core, &self.http);
        }
        self.learn_anime();
        Ok(())
    }

    /// Gets the list of all anime at hand for [`Self::is_anime`], if that matters.
    fn learn_anime(&self) {
        if languages::tells_anime(&self.core.settings()) {
            let core = self.core.clone();
            self.spawn(async move { core.anime_lists.with_local_lookup(|_| ()).await });
        }
    }

    /// Whether a title is anime, also where a list of all shows had it. `id` is what it is kept by.
    pub fn is_anime(&self, title: &Title, id: &str) -> bool {
        if title.anime || !languages::tells_anime(&self.core.settings()) {
            return title.anime;
        }
        let _inside = self.runtime.enter();
        let looked =
            self.core.anime_lists.with_local_lookup(|known| known.is_some_and(|known| known.is_anime_imdb(id)));
        // What isn't at hand yet is not worth a wait.
        looked.now_or_never().unwrap_or(false)
    }

    pub fn log_file(&self) -> PathBuf {
        self.folders.logs.join(log::NAME)
    }

    /// Writes down whatever is not on the disk yet.
    pub fn finish(self: &Arc<Self>) {
        self.catalog.keep_art();
        self.kept.flush();
        self.book.write();
        if let Err(error) = self.core.flush() {
            tracing::error!("could not save: {error}");
        }
        // What was fetched goes away, if that takes no longer than somebody waits for a window to close.
        let telling = async {
            // The other devices go on where this one stopped.
            if self.is_behind.load(Ordering::Acquire) {
                self.clone().sync_account().await;
            }
        };
        self.leave_party();
        let telling = async {
            // Before anything that takes longer, since friends see somebody who is not there until then.
            self.leave_friends().await;
            telling.await;
            self.hang_up().await;
        };
        let ending = async {
            tokio::time::timeout(Duration::from_secs(3), futures::future::join(self.torrents.finish(), telling)).await
        };
        self.runtime.block_on(ending).ok();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_anime_is_known_away_from_the_runtime() {
        let root = std::env::temp_dir().join(format!("polarity-anime-{}", std::process::id()));
        let folders = Folders::under(root.clone());
        std::fs::create_dir_all(&folders.cache).unwrap();
        std::fs::write(
            folders.cache.join("anime-list-mini.json"),
            r#"[{"type":"TV","anilist_id":1,"imdb_id":["tt0000001"]}]"#,
        )
        .unwrap();
        let backend = Backend::open(folders, ArcSecretStore::unavailable()).unwrap();
        let title = Title::of_file("a.mkv".as_ref());
        assert!(!backend.is_anime(&title, "tt0000001"), "it doesn't matter yet");
        backend.change_settings(|settings| settings.anime_audio_language = "ja".into()).unwrap();
        let start = std::time::Instant::now();
        while !backend.is_anime(&title, "tt0000001") {
            assert!(start.elapsed() < Duration::from_secs(10), "never known");
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(!backend.is_anime(&title, "tt0000002"));
        drop(backend);
        std::fs::remove_dir_all(root).ok();
    }
}
