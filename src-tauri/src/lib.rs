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
mod keychain;
mod letterboxd;
mod library_export;
mod local_files;
mod logging;
mod mal;
mod media_session;
mod native_back;
mod native_dialogs;
mod native_tabs;
mod notifications;
mod passkey;
mod player;
mod streamcheck;
mod stremio_links;
mod sync;
mod torrent;
mod trailers;
mod ttl_cache;
mod yt_embed;

pub(crate) use polar_app::{introdb, locks, ratings, seekr, store};

use std::ops::Deref;
use std::sync::{Arc, OnceLock};

use polar_app::{AppCore, AppEvent, EventSink, PlatformPaths};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};

use crate::locks::Locked;

/// Bridges [`polar_app::AppEvent`] notifications from the shared [`AppCore`] to the Tauri WebView.
struct TauriEventSink(AppHandle);

#[derive(Clone, Serialize)]
struct ProbePayload<'a> {
    id: u32,
    event: &'a polar_addon::probe::ProbeEvent,
}

#[derive(Clone, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[allow(clippy::enum_variant_names)]
enum CoreEventPayload<'a> {
    LibraryChanged,
    ProgressChanged { meta_id: &'a str },
    AddonsChanged,
    SettingsChanged,
    AccountChanged,
    PlaylistsChanged,
    DownloadsChanged,
    PartyChanged,
    TrackersChanged,
}

impl EventSink for TauriEventSink {
    fn emit(&self, event: AppEvent) {
        match event {
            AppEvent::Probe { id, event } => {
                let _ = self.0.emit("player://probe", ProbePayload { id, event: &event });
            }
            AppEvent::LibraryChanged => {
                let _ = self.0.emit("core://event", CoreEventPayload::LibraryChanged);
            }
            AppEvent::ProgressChanged { meta_id } => {
                let _ = self.0.emit("core://event", CoreEventPayload::ProgressChanged { meta_id: &meta_id });
            }
            AppEvent::AddonsChanged => {
                let _ = self.0.emit("core://event", CoreEventPayload::AddonsChanged);
            }
            AppEvent::SettingsChanged => {
                let _ = self.0.emit("core://event", CoreEventPayload::SettingsChanged);
            }
            AppEvent::AccountChanged => {
                let _ = self.0.emit("core://event", CoreEventPayload::AccountChanged);
            }
            AppEvent::PlaylistsChanged => {
                let _ = self.0.emit("core://event", CoreEventPayload::PlaylistsChanged);
            }
            AppEvent::DownloadsChanged => {
                let _ = self.0.emit("core://event", CoreEventPayload::DownloadsChanged);
            }
            AppEvent::PartyChanged => {
                let _ = self.0.emit("core://event", CoreEventPayload::PartyChanged);
            }
            AppEvent::TrackersChanged => {
                let _ = self.0.emit("core://event", CoreEventPayload::TrackersChanged);
            }
        }
    }
}

pub struct AppState {
    /// Unified Tauri-free application core shared with `crates/ffi` (`PolarKit`).
    pub core: Arc<AppCore>,
    pub mpv: player::Mpv,
    /// A linked MyAnimeList list's requests (#84).
    pub mal: mal::Mal,
    /// Logos and backdrops fetched for measuring where CORS refuses them (#354); built lazily on first use.
    pictures: OnceLock<polar_addon::pictures::Pictures>,
}

impl Deref for AppState {
    type Target = AppCore;

    fn deref(&self) -> &Self::Target {
        &self.core
    }
}

impl AppState {
    /// Returns the shared [`polar_app::AppCore`] engine backing this Tauri shell.
    pub fn core(&self) -> &Arc<AppCore> {
        &self.core
    }

    pub fn pictures(&self) -> &polar_addon::pictures::Pictures {
        self.pictures.get_or_init(polar_addon::pictures::Pictures::default)
    }

    /// Changes the store and has it written after `AppCore`'s debounce delay. The change
    /// stays in memory either way; the error says it may not reach the disk
    /// (read-only session, or the last write failed).
    pub fn persist(&self, f: impl FnOnce(&mut store::Data)) -> commands::Result<()> {
        self.core.persist(f).map_err(Into::into)
    }

    /// Like [`Self::persist`], but skips scheduling a disk write when `f` returns `false`.
    pub fn persist_if(&self, f: impl FnOnce(&mut store::Data) -> bool) -> commands::Result<bool> {
        self.core.persist_if(f).map_err(Into::into)
    }

    /// [`Self::persist`] for a change someone made (a setting, the library, an
    /// add-on): written at once instead of debounced, so it isn't
    /// lost if the app is ended right after. Progress and sync keep the delay.
    pub fn persist_now(&self, f: impl FnOnce(&mut store::Data)) -> commands::Result<()> {
        self.core.persist_now(f).map_err(Into::into)
    }

    /// Like [`Self::persist_now`], but skips scheduling a disk write when `f` returns `false`.
    pub fn persist_now_if(&self, f: impl FnOnce(&mut store::Data) -> bool) -> commands::Result<bool> {
        self.core.persist_now_if(f).map_err(Into::into)
    }
}

/// The app used to be called Rustio (identifier `app.rustio.desktop`); bring
/// its data file over the first time Polarity starts.
fn migrate_legacy_store(dir: &std::path::Path) {
    let polar_json = dir.join("polar.json");
    let polarity_json = dir.join("polarity.json");
    if polarity_json.exists() || polar_json.exists() {
        return;
    }
    let Some(old) = dir.parent().map(|p| p.join("app.rustio.desktop").join("rustio.json")) else {
        return;
    };
    if old.exists() {
        let _ = std::fs::create_dir_all(dir);
        let _ = std::fs::copy(old, polarity_json);
    }
}

/// Addons that come with the app: subtitles work out of the box.
pub(crate) use polar_app::store::BUNDLED_ADDONS;

/// Install each bundled addon the first time the app runs with it. Offline
/// launches try again next time; one the user has removed stays removed.
async fn install_bundled_addons(app: tauri::AppHandle) {
    let state = app.state::<AppState>();
    let pending: Vec<&str> = {
        let store = state.store.locked();
        BUNDLED_ADDONS.iter().copied().filter(|url| !store.data.bundled_addons.iter().any(|u| u == url)).collect()
    };
    for url in pending {
        let manifest_url = polar_addon::normalize_manifest_url(url);
        let manifest = match state.addons.manifest(&manifest_url).await {
            Ok(m) => m,
            Err(e) => {
                tracing::info!("bundled add-on not installed yet, next launch tries again: {e}");
                continue;
            }
        };
        let saved = state.persist(|data| {
            if !data.addons.iter().any(|a| a.manifest.id == manifest.id) {
                data.addons.push(store::InstalledAddon { manifest_url, manifest, disabled: false });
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
            migrate_legacy_store(&dir);
            let events: Arc<dyn EventSink> = Arc::new(TauriEventSink(app.handle().clone()));
            let downloads_mgr = downloads::manage(app.handle(), &dir, events.clone())?;
            local_files::manage(app.handle())?;
            notifications::manage(app.handle());
            let cache = app.path().app_cache_dir()?;
            #[cfg(target_os = "android")]
            {
                player::set_scratch_dir(cache.join("mpv"));
                player::preload();
            }
            let paths = PlatformPaths::new(dir, cache.clone(), downloads_mgr.dir());
            let core = AppCore::open_with_downloads(paths, keychain::secret_store(), events, downloads_mgr)
                .map_err(|e| Box::new(e) as Box<dyn std::error::Error>)?;
            app.manage(AppState {
                core,
                mpv: player::Mpv::default(),
                mal: mal::Mal::default(),
                pictures: OnceLock::new(),
            });
            // Warm the local anime id/franchise index, smart search index, and stream addon sockets off the UI thread.
            let warm_handle = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                let st = warm_handle.state::<AppState>();
                tokio::join!(
                    st.anime_lists.warm(),
                    st.smart_search.warm(),
                    st.core.preconnect_stream_addons(),
                );
            });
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
            commands::is_anime,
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
            player::mpv_warm,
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
            player::player_set_cursor_hidden,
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
            // Never leave an orphaned mpv behind, nor a change unwritten, nor a torrent cache.
            if let tauri::RunEvent::Exit = event {
                let state = app.state::<AppState>();
                state.mpv.kill();
                let _ = state.core().flush();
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
