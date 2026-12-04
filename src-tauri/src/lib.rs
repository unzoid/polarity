mod art_focus;
#[cfg(any(windows, test))]
mod automation;
mod cast;
mod commands;
mod controllers;
mod deep_link;
mod dev_channel;
mod discord;
mod disk;
mod downloads;
mod episode_ratings;
mod external_player;
mod introdb;
mod keychain;
mod letterboxd;
mod library_export;
mod local_files;
mod locks;
mod logging;
mod mal;
mod media_session;
mod native_back;
mod native_dialogs;
mod native_tabs;
mod notifications;
mod passkey;
mod player;
mod ratings;
mod seekr;
mod store;
mod streamcheck;
mod stremio_links;
mod sync;
mod torrent;
mod trailers;
mod ttl_cache;
mod yt_embed;

use std::sync::{Arc, Mutex, OnceLock, RwLock};

use polar_addon::AddonClient;
use polar_index::{IndexConfig, Indexer};
use polar_library::saver::{write_atomic, Saver};
use tauri::Manager;

use crate::locks::ReadWrite;

pub struct AppState {
    /// Swapped wholesale when the TMDB key changes.
    pub indexer: RwLock<Arc<Indexer>>,
    pub addons: AddonClient,
    /// Subtitle URLs the addons listed: the only ones `subtitle_vtt` fetches.
    pub subtitle_urls: polar_addon::offered::Offered,
    /// Change it through [`AppState::persist`], which gets it written.
    /// `RwLock` so concurrent read-only IPC commands never serialize behind each other.
    pub store: Arc<RwLock<store::Store>>,
    /// Writes `store` to disk in the background.
    pub saver: Saver,
    /// Where `store`'s API keys and add-on links are kept (#195).
    pub vault: Arc<Mutex<keychain::Vault>>,
    pub seekr: seekr::Seekr,
    pub mpv: player::Mpv,
    pub introdb: introdb::IntroDb,
    /// A linked MyAnimeList list's requests (#84).
    pub mal: mal::Mal,
    pub ratings: ratings::RatingsClient,
    /// Filler and recap episodes, cached in the app's cache folder.
    pub fillers: polar_anime::Fillers,
    /// Local O(1) cross-id and franchise index (Fribb/anime-lists), in the same folder.
    pub anime_lists: polar_anime::AnimeLists,
    /// Show-first anime catalog, seasonal feeds, schedules and characters (Jikan + disk cache).
    pub anime_catalog: polar_anime::AnimeCatalog,
    /// Local <2 ms hybrid natural-language search index (`polar-search-v1.bin` in cache).
    pub smart_search: polar_index::SmartSearch,
    /// Logos and backdrops fetched for measuring where CORS refuses them (#354); built lazily on first use.
    pictures: OnceLock<polar_addon::pictures::Pictures>,
}

impl AppState {
    pub fn indexer(&self) -> Arc<Indexer> {
        self.indexer.reading().clone()
    }

    pub fn pictures(&self) -> &polar_addon::pictures::Pictures {
        self.pictures.get_or_init(polar_addon::pictures::Pictures::default)
    }

    /// Changes the store and has it written within [`SAVE_DELAY`]. The change
    /// stays in memory either way; the error says it may not reach the disk
    /// (read-only session, or the last write failed).
    pub fn persist(&self, f: impl FnOnce(&mut store::Data)) -> commands::Result<()> {
        self.change(
            |d| {
                f(d);
                true
            },
            false,
        )
        .map(|_| ())
    }

    /// Like [`Self::persist`], but skips scheduling a disk write when `f` returns `false`.
    pub fn persist_if(&self, f: impl FnOnce(&mut store::Data) -> bool) -> commands::Result<bool> {
        self.change(f, false)
    }

    /// [`Self::persist`] for a change someone made (a setting, the library, an
    /// add-on): written at once instead of within [`SAVE_DELAY`], so it isn't
    /// lost if the app is ended right after. Progress and sync keep the delay.
    pub fn persist_now(&self, f: impl FnOnce(&mut store::Data)) -> commands::Result<()> {
        self.change(
            |d| {
                f(d);
                true
            },
            true,
        )
        .map(|_| ())
    }

    /// Like [`Self::persist_now`], but skips scheduling a disk write when `f` returns `false`.
    pub fn persist_now_if(&self, f: impl FnOnce(&mut store::Data) -> bool) -> commands::Result<bool> {
        self.change(f, true)
    }

    fn change(&self, f: impl FnOnce(&mut store::Data) -> bool, now: bool) -> commands::Result<bool> {
        let (changed, problem) = {
            let mut store = self.store.writing();
            let changed = f(&mut store.data);
            (changed, store.problem().map(str::to_owned))
        };
        if !changed {
            return Ok(false);
        }
        if let Some(problem) = problem {
            return Err(commands::CmdError::Save(format!("could not save: not saved: {problem}")));
        }
        if now {
            self.saver.mark_now();
        } else {
            self.saver.mark();
        }
        match self.saver.error() {
            Some(e) => Err(commands::CmdError::Save(format!("could not save: {e}"))),
            None => Ok(true),
        }
    }
}

/// How long changes gather before `polarity.json` is written: the player saves
/// progress every 5 s, so at most one write each time.
const SAVE_DELAY: std::time::Duration = std::time::Duration::from_secs(2);

/// The background writer for `store`: takes a snapshot under a shared read lock (no disk I/O
/// there), moves its keys and add-on links into the keychain without building a full-store
/// `serde_json::Value` DOM, and serializes once to disk.
fn store_saver(store: Arc<RwLock<store::Store>>, vault: Arc<Mutex<keychain::Vault>>) -> Saver {
    Saver::spawn(SAVE_DELAY, move || {
        let (path, mut data) = {
            // A panic elsewhere mid-change still leaves data worth keeping.
            let store = store.reading();
            (store.path().to_owned(), store.clone_data()?)
        };
        keychain::take_secrets_data(&vault, &mut data);
        let bytes = serde_json::to_vec(&data).map_err(|e| e.to_string())?;
        write_atomic(&path, &bytes).map_err(|e| {
            tracing::warn!("{} wasn't saved: {e}", path.display());
            e.to_string()
        })
    })
}

pub fn index_config(settings: &store::Settings) -> IndexConfig {
    IndexConfig {
        // Turned off in Settings → Services: no TMDB at all, its key (or the environment's) left unused.
        tmdb_key: settings
            .tmdb_enabled
            .then(|| settings.tmdb_key.clone().or_else(|| std::env::var("TMDB_API_KEY").ok()))
            .flatten(),
        language: Some(settings.language.clone()),
        tmdb_modules: settings.tmdb_modules.clone(),
    }
}

/// The data file, `polarity.json` (#40): taken over once from `polar.json`, its name before. While
/// that can't be done (the old file can't be read, the disk is full), the old one stays in use.
fn data_file(dir: &std::path::Path) -> std::path::PathBuf {
    let (path, done) = polar_library::moved::take_over_or_keep(&dir.join("polar.json"), &dir.join("polarity.json"));
    match done {
        Ok(polar_library::moved::TakeOver::Nothing) => {}
        Ok(_) => tracing::info!("polar.json is now polarity.json"),
        Err(e) => tracing::warn!("couldn't rename polar.json to polarity.json, next start tries again: {e}"),
    }
    path
}

/// The app used to be called Rustio (identifier `app.rustio.desktop`); bring
/// its data file over the first time Polarity starts.
fn migrate_legacy_store(dir: &std::path::Path, path: &std::path::Path) {
    if path.exists() {
        return;
    }
    let Some(old) = dir.parent().map(|p| p.join("app.rustio.desktop").join("rustio.json")) else {
        return;
    };
    if old.exists() {
        let _ = std::fs::create_dir_all(dir);
        let _ = std::fs::copy(old, path);
    }
}

/// Addons that come with the app: subtitles work out of the box.
pub(crate) const BUNDLED_ADDONS: &[&str] = &["https://opensubtitles-v3.strem.io/manifest.json"];

/// Install each bundled addon the first time the app runs with it. Offline
/// launches try again next time; one the user has removed stays removed.
async fn install_bundled_addons(app: tauri::AppHandle) {
    let state = app.state::<AppState>();
    let pending: Vec<&str> = {
        let store = state.store.reading();
        BUNDLED_ADDONS.iter().copied().filter(|url| !store.data.bundled_addons.iter().any(|u| u == url)).collect()
    };
    for url in pending {
        let manifest = match state.addons.manifest(url).await {
            Ok(m) => m,
            Err(e) => {
                tracing::info!("bundled add-on not installed yet, next launch tries again: {e}");
                continue;
            }
        };
        let saved = state.persist(|data| {
            if !data.addons.iter().any(|a| a.manifest.id == manifest.id) {
                data.addons.push(store::InstalledAddon { manifest_url: url.into(), manifest, disabled: false });
            }
            data.bundled_addons.push(url.into());
        });
        if let Err(e) = saved {
            tracing::warn!("bundled add-on not saved: {e}");
        }
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let builder = tauri::Builder::default();
    // First, so a second launch (a polarity:// link opened while Polarity runs, or the app started again) hands over
    // to the running app before anything starts; the running window comes to the front.
    #[cfg(desktop)]
    let builder = builder
        .plugin(tauri_plugin_single_instance::init(|app, args, _| {
            deep_link::from_args(app, &args);
            if let Some(w) = app.get_webview_window("main") {
                let _ = w.unminimize();
                let _ = w.set_focus();
            }
        }))
        .plugin(tauri_plugin_deep_link::init());
    builder
        .plugin(tauri_plugin_opener::init())
        .on_window_event(|window, event| {
            // Videos dropped on the window open in the player (#204).
            if let tauri::WindowEvent::DragDrop(tauri::DragDropEvent::Drop { paths, .. }) = event {
                local_files::dropped(window.app_handle(), paths.clone());
            }
        })
        .setup(|app| {
            logging::init(&app.path().app_log_dir()?, app.path().home_dir().ok().as_deref());
            tracing::info!("Polarity {} starting", app.package_info().version);
            #[cfg(desktop)]
            {
                app.handle().plugin(tauri_plugin_updater::Builder::new().build())?;
                app.handle().plugin(tauri_plugin_process::init())?;
                app.handle().plugin(tauri_plugin_dialog::init())?;
                // Before the links: one may be Discord starting Polarity for a join.
                let handle = app.handle().clone();
                discord::init(move |secret| deep_link::from_discord(&handle, &secret));
                deep_link::init(app);
            }
            let dir = app.path().app_data_dir()?;
            let path = data_file(&dir);
            migrate_legacy_store(&dir, &path);
            downloads::manage(app.handle(), &dir)?;
            local_files::manage(app.handle())?;
            notifications::manage(app.handle());
            let mut store = store::Store::load(path);
            let (vault, secrets) = keychain::open_vault(&store.data);
            store.data.fill_secrets(&secrets);
            let store = Arc::new(RwLock::new(store));
            let vault = Arc::new(Mutex::new(vault));
            let cache = app.path().app_cache_dir()?;
            #[cfg(target_os = "android")]
            {
                player::set_scratch_dir(cache.join("mpv"));
                player::preload();
            }
            let http = polar_addon::shared_http_client();
            let indexer = Indexer::with_client(index_config(&store.reading().data.settings), http.clone());
            app.manage(AppState {
                indexer: RwLock::new(Arc::new(indexer)),
                addons: AddonClient::with_client(http.clone()),
                subtitle_urls: Default::default(),
                saver: store_saver(store.clone(), vault.clone()),
                vault,
                store,
                seekr: seekr::Seekr::with_client(http.clone()),
                mpv: player::Mpv::default(),
                introdb: introdb::IntroDb::with_client(http.clone()),
                mal: mal::Mal::default(),
                ratings: ratings::RatingsClient::with_client(http.clone()),
                fillers: polar_anime::Fillers::with_client(cache.clone(), http.clone()),
                anime_lists: polar_anime::AnimeLists::with_client(cache.clone(), http.clone()),
                anime_catalog: polar_anime::AnimeCatalog::with_client(cache.clone(), http.clone()),
                smart_search: polar_index::SmartSearch::with_client(cache.clone(), http),
                pictures: OnceLock::new(),
            });
            // Warm the local anime id/franchise index and smart search index off the UI thread.
            let warm_handle = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                let st = warm_handle.state::<AppState>();
                tokio::join!(st.anime_lists.warm(), st.smart_search.warm());
            });
            #[cfg(not(target_os = "ios"))]
            torrent::manage(app.handle(), cache);
            // The system's Now Playing controls reach mpv through it (player/background.rs).
            player::background::set_app(app.handle());
            app.manage(controllers::Controllers::default());
            app.manage(cast::Cast::default());
            controllers::watch(app.handle().clone());
            let handle = app.handle().clone();
            tauri::async_runtime::spawn(async move { install_bundled_addons(handle).await });
            #[cfg(windows)]
            automation::create_main_window(app)?;
            // A dev build's window says it's the dev build, in the taskbar and window lists (dev_channel.rs).
            if dev_channel::DEV {
                if let Some(w) = app.get_webview_window("main") {
                    let _ = w.set_title(dev_channel::TITLE);
                }
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::store_problem,
            commands::catalog,
            commands::recommend,
            commands::collection,
            commands::search,
            commands::smart_search,
            commands::smart_search_v2,
            commands::hydrate_smart_hits,
            commands::search_movies,
            commands::meta,
            commands::meta_display,
            commands::imdb_for_tmdb,
            commands::episode_orders,
            commands::episode_order,
            commands::person,
            commands::streams,
            commands::resolve_stream,
            torrent::torrent_open,
            torrent::torrent_close,
            commands::subtitles,
            commands::subtitle_vtt,
            commands::picture_bytes,
            commands::seek_previews,
            commands::seekr_validate,
            commands::skip_segments,
            commands::mal_api,
            commands::mal_token,
            commands::ratings,
            commands::episode_ratings,
            commands::letterboxd_list,
            commands::addons_list,
            commands::addon_catalog,
            commands::addons_bundled,
            commands::addon_preview,
            commands::addon_install,
            commands::addon_remove,
            commands::addon_set_enabled,
            commands::addon_reorder,
            commands::library_list,
            commands::library_toggle,
            commands::progress_for,
            commands::progress_save,
            commands::progress_save_many,
            commands::library_import,
            library_export::library_export,
            library_export::anime_links_import,
            commands::continue_watching,
            commands::watch_history,
            commands::link_anime,
            commands::unlink_anime,
            commands::anime_links,
            commands::settings_get,
            commands::settings_set,
            commands::settings_reset,
            commands::settings_defaults,
            commands::open_external,
            passkey::passkey_handoff,
            passkey::passkey_handoff_cancel,
            commands::window_can_pin,
            commands::anime_episode_flags,
            commands::anime_ids,
            commands::anime_home,
            commands::anime_shelf,
            commands::anime_schedule,
            commands::anime_browse,
            commands::anime_show_info,
            commands::anime_characters,
            commands::anime_details,
            commands::anime_cache,
            commands::anime_cache_clear,
            commands::trailer,
            commands::youtube_embed_origin,
            dev_channel::dev_build_feed,
            keychain::keychain_get,
            keychain::keychain_set,
            keychain::keychain_delete,
            keychain::secrets_place,
            downloads::downloads_list,
            downloads::download_start,
            downloads::download_pause,
            downloads::download_resume,
            downloads::download_remove,
            downloads::download_reveal,
            downloads::downloads_storage,
            downloads::downloads_volumes,
            downloads::downloads_set_folder,
            downloads::downloads_pick_folder,
            controllers::controllers_list,
            sync::space_activate,
            sync::space_import_local,
            sync::space_forget,
            sync::sync_changes,
            sync::sync_mark_pushed,
            sync::sync_apply,
            sync::space_untitled,
            sync::space_fill_display,
            player::mpv_available,
            player::mpv_thumbs_available,
            player::mpv_thumb,
            player::mpv_load,
            player::mpv_lookahead,
            local_files::local_pick,
            local_files::local_folder,
            local_files::local_recent,
            local_files::local_reopen,
            local_files::local_seen,
            local_files::local_forget,
            streamcheck::stream_probe,
            streamcheck::stream_ready,
            discord::discord_available,
            discord::discord_presence,
            deep_link::deep_links_take,
            stremio_links::stremio_links_set,
            player::mpv_command,
            player::mpv_set,
            player::mpv_tune,
            player::mpv_stop,
            player::mpv_snapshot,
            player::mpv_screenshot,
            player::mpv_screenshot_reveal,
            player::mpv_config_folder,
            player::mpv_subtitle_pick,
            media_session::media_session,
            external_player::external_players,
            external_player::external_play,
            cast::cast_devices,
            cast::cast_play,
            cast::cast_control,
            cast::cast_stop,
            player::player_system_bars,
            player::player_keep_awake,
            player::background::now_playing,
            player::player_brightness,
            player::player_set_brightness,
            native_tabs::native_tabs,
            native_back::native_back,
            art_focus::art_focus,
            native_dialogs::native_dialog,
            native_dialogs::native_share,
            notifications::notifications_permission,
            notifications::notifications_request,
            notifications::notifications_show,
            notifications::notifications_plan,
            notifications::notifications_take_launch,
        ])
        .build(tauri::generate_context!())
        .expect("error while building polar")
        .run(|app, event| {
            // iOS takes the hardware decoder away in the background: back in the foreground, it's asked for again.
            #[cfg(target_os = "ios")]
            if let tauri::RunEvent::WindowEvent { event, .. } = &event {
                match event {
                    tauri::WindowEvent::Suspended => player::note_decoder(app),
                    tauri::WindowEvent::Resumed => player::hardware_decoding_back(app),
                    _ => {}
                }
            }
            // Never leave an orphaned mpv behind, nor a change unwritten, nor a torrent cache.
            if let tauri::RunEvent::Exit = event {
                let state = app.state::<AppState>();
                state.mpv.kill();
                state.saver.flush();
                if let Some(d) = app.try_state::<Arc<downloads::Downloads>>() {
                    d.flush();
                }
                if let Some(lf) = app.try_state::<Arc<local_files::LocalFiles>>() {
                    lf.flush();
                }
                torrent::shutdown(app);
            }
        });
}
