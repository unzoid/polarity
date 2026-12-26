//! The Polarity before this one was a page in a web view, which kept much of what is the user's. The first start
//! after the update puts that where this app looks, before anything else opens those files. Nobody has to do
//! anything for it, and what was stopped in the middle goes on at the next start.

#[cfg(any(windows, test))]
mod leveldb;
#[cfg(any(not(windows), test))]
mod webkit;

use crate::ages::Limit;
use crate::channel::IS_DEV;
use crate::dev_database;
use crate::folders::Folders;
use crate::keep;
use crate::languages::normalize_language;
use crate::memory::{self, Memory, Torrenting};
use crate::security::{level, session_of, verified};
use crate::sync::now;
use crate::title::Title;
use crate::words::{self, t};
use anyhow::Context as _;
use polar_account::{Doc, Lock, LockPending, Profile, ProfilePrivate, SavedSettingsState};
use polar_app::ArcSecretStore;
use polar_app::account::TakenAccount;
use polar_app::core::MAX_SECRET_ENTRY;
use polar_app::playlists::{MAX_PLAYLISTS, Playlist, PlaylistItem, PlaylistSpace};
use polar_app::store::LOCAL_SPACE;
use polar_library::keychain::{Chunked, StoreError};
use polar_library::saver::write_atomic;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// The sign-in, as the older app filed it.
const SESSION: &str = "polar.auth";
/// The passphrase and the keys of a profile, by its id.
const PRIVATE: &str = "polar.sync.";
/// The file of all titles, by the name it has and by the one it had once.
pub(crate) const STORES: [&str; 2] = ["polarity.json", "polar.json"];
/// All as it was, should somebody ever miss something.
const BEFORE: &str = "polarity.before.json";
const DAY: Duration = Duration::from_secs(24 * 60 * 60);
/// How long the files that only the older app reads stay, for somebody who goes back to it.
const PATIENCE: Duration = DAY.saturating_mul(30);
/// How long each start tries again, before the app goes on without.
const TRIES: Duration = DAY.saturating_mul(3);
/// The files that were opened, with where they were stopped.
const FILES: &str = "recent-files.json";

/// What the older app fetched and this one would fetch again.
const FETCHED: [&str; 8] = [
    "addon-http-cache",
    "anilist",
    "anime-catalog",
    "anime-list-mini.json",
    "anime-list-mini.json.meta",
    "fillers.json",
    "polar-search-v1.bin",
    "polar-search-v2.bin",
];
/// What it fetched for films, up to twenty gigabytes.
const FILMS: [&str; 3] = ["torrent-cache", "mpv-shaders", "mpv"];
/// On Linux its web view kept all of this beside the files of the app.
const WEB: [&str; 10] = [
    "localstorage",
    "storage",
    "databases",
    "serviceworkers",
    "mediakeys",
    "deviceidhashsalts",
    "itp",
    "WebKitCache",
    "CacheStorage",
    "hsts-storage.sqlite",
];

/// What the page kept, by the names it gave them.
struct Kept(HashMap<String, String>);

impl Kept {
    fn text(&self, name: &str) -> Option<&str> {
        self.0.get(name).map(String::as_str)
    }

    fn value(&self, name: &str) -> Value {
        self.text(name).and_then(|text| serde_json::from_str(text).ok()).unwrap_or_default()
    }

    /// All whose names begin alike, by the rest of the name.
    fn each(&self, start: &str) -> impl Iterator<Item = (&str, Value)> {
        self.0.keys().filter_map(move |name| Some((name.strip_prefix(start)?, self.value(name))))
    }
}

fn read<T: DeserializeOwned>(value: &Value) -> Option<T> {
    serde_json::from_value(value.clone()).ok()
}

/// Brings all of it along, once. Returns whether the next start has to try again. Until then nothing of this
/// app's own may be written, which is how it knows.
pub(crate) fn take_over(folders: &Folders, secrets: &ArcSecretStore) -> bool {
    if folders.data.join(memory::FILE).exists() {
        return false;
    }
    let Err(error) = bring(folders, secrets) else { return false };
    let first = std::fs::metadata(folders.data.join(BEFORE)).and_then(|before| before.modified()).ok();
    let is_over = first.and_then(|first| first.elapsed().ok()).is_some_and(|since| since > TRIES);
    tracing::error!("not all of the app before this one came over: {error:#}");
    !is_over
}

fn bring(folders: &Folders, secrets: &ArcSecretStore) -> anyhow::Result<()> {
    let Some(store) = STORES.map(|name| folders.data.join(name)).into_iter().find(|file| file.is_file()) else {
        return Ok(());
    };
    let start = Instant::now();
    let before = folders.data.join(BEFORE);
    if !before.exists() {
        // It counts from now on, and a copy has the time of the other one.
        write_atomic(&before, &std::fs::read(&store)?)?;
    }
    let kept = Kept(pages(&folders.former.web)?);
    let entries = Chunked::new(secrets.clone(), MAX_SECRET_ENTRY);
    // What the page has itself is newer, or came from where there is no keychain.
    let secret = |name: &str| match kept.text(name).map_or_else(|| entries.get(name), |_| Ok(None)) {
        Ok(Some(bytes)) => Ok(serde_json::from_slice(&bytes).unwrap_or_default()),
        Ok(None) | Err(StoreError::Unavailable(_)) => Ok(kept.value(name)),
        Err(error) => Err(error),
    };
    let mut data: Value =
        serde_json::from_slice(&std::fs::read(&store)?).context("the file of all titles is broken")?;
    let account = account(&kept, secret, data["activeSpace"].as_str().unwrap_or_default())?;
    let space = account.cache.active_profile_id.clone().unwrap_or_else(|| LOCAL_SPACE.to_owned());
    let memory = remembered(&kept, &data, &account, &space);
    // The name of a list is in this language. Tests stay with English.
    #[cfg(not(test))]
    words::choose(&memory.language);

    let lists = folders.data.join("playlists.json");
    if !lists.exists() {
        keep::write_json(&lists, &json!({ "spaces": playlists(&kept) }))?;
    }
    account.put(&folders.data, secrets.clone())?;
    if let Some(code) = kept.text(dev_database::PLACE).filter(|_| IS_DEV) {
        entries.set(dev_database::PLACE, code.as_bytes())?;
    }
    if enter(&mut data, &space) | open_files(&mut data, &space, &folders.downloads.with_file_name(FILES)) {
        write_atomic(&store, &serde_json::to_vec(&data)?)?;
    }
    move_fetched(folders);
    keep::write_json(&folders.data.join(memory::FILE), &memory)?;
    // Each time it is used it changes, and whoever comes second with the old one ends it for both.
    if account.session.is_some() {
        entries.delete(SESSION)?;
    }
    tracing::info!(
        "all of the app before this one came over: {} entries, {} profiles, {}, {} ms",
        kept.0.len(),
        account.cache.profiles.len(),
        if account.session.is_some() { "signed in" } else { "nobody signed in" },
        start.elapsed().as_millis()
    );
    Ok(())
}

fn pages(web: &Path) -> anyhow::Result<HashMap<String, String>> {
    #[cfg(windows)]
    let mut all = leveldb::read(web)?;
    #[cfg(not(windows))]
    let mut all = webkit::read(web)?;
    all.retain(|name, _| name.starts_with("polar."));
    if all.is_empty() {
        tracing::warn!("the web view of the app before this one kept nothing");
    }
    Ok(all)
}

/// Whose computer this is, with all of their profiles. `space` is what was open last.
fn account(
    kept: &Kept,
    secret: impl Fn(&str) -> Result<Value, StoreError>,
    space: &str,
) -> anyhow::Result<TakenAccount> {
    let mut account = TakenAccount::default();
    let session = secret(SESSION)?;
    // Whoever still owed the second step signs in again.
    let user = &session["user"];
    let is_in = verified(user).is_empty()
        || level(session["access_token"].as_str().unwrap_or_default()).as_deref() == Some("aal2")
        || kept.text("polar.signedInByDevice") == user["id"].as_str();
    account.session = session_of(&session).filter(|_| is_in);
    let owner = kept.text("polar.settingsOwner").unwrap_or(LOCAL_SPACE);
    if let Some(session) = &account.session {
        let profiles = kept.value(&format!("polar.profiles.{}", session.user.id));
        account.cache.profiles = profiles.as_array().into_iter().flatten().filter_map(profile).collect();
        let is_known = account.cache.profiles.iter().any(|profile| profile.id == space);
        // The settings that are here have to be those of whoever watches. Otherwise they choose again.
        account.cache.active_profile_id = (is_known && owner == space).then(|| space.to_owned());
    }
    account.cache.settings_owner = Some(owner.to_owned());

    let synced: BTreeMap<_, _> = kept.each("polar.settingsSync.").collect();
    let spaces: BTreeSet<_> = [LOCAL_SPACE]
        .into_iter()
        .chain(account.cache.profiles.iter().map(|profile| profile.id.as_str()))
        .chain(synced.keys().copied())
        .chain(kept.each("polar.secretsPassphrase.").map(|(space, _)| space))
        .map(str::to_owned)
        .collect();
    for space in spaces {
        let saved = synced.get(space.as_str()).unwrap_or(&Value::Null);
        let own = secret(&format!("{PRIVATE}{space}"))?;
        // What somebody changed after the last time it was sent. That of the owner is in the settings.
        let is_draft = space != owner && saved["draft"].is_object();
        let mut doc: Option<Doc> = read(&saved[if is_draft { "draft" } else { "doc" }]);
        let mut private = ProfilePrivate {
            secrets: is_draft.then(|| read(&own["draftSecrets"])).flatten().or_else(|| read(&own["secrets"])),
            lock: lock(&own["lock"]),
            missing_addons: read(&own["missing"]).unwrap_or_default(),
        };
        // Until some version all of this was beside the settings.
        private.secrets = private.secrets.or(doc.as_mut().and_then(|doc| doc.secrets.take()));
        if own.is_null() {
            private.missing_addons = read(&saved["missing"]).unwrap_or_default();
            if let Some(words) = kept.text(&format!("polar.secretsPassphrase.{space}")) {
                let written = serde_json::from_str(words).ok().filter(Value::is_object);
                let alone = || Lock { passphrase: Some(words.to_owned()), ..Lock::default() };
                private.lock = written.map_or_else(alone, |written| lock(&written));
            }
        }
        if private.secrets.is_some() || !private.lock.is_empty() || !private.missing_addons.is_empty() {
            account.private.insert(space.clone(), private);
        }
        if let Some(doc) = doc {
            let state = SavedSettingsState { doc, updated_at: saved["at"].as_u64().unwrap_or_default() };
            account.cache.saved_settings.insert(space, state);
        }
    }
    Ok(account)
}

fn profile(written: &Value) -> Option<Profile> {
    let mut written = written.clone();
    if let Some(lock) = written.get_mut("lock").and_then(Value::as_object_mut)
        && let Some(pin) = lock.remove("pin")
    {
        lock.insert("pinHash".to_owned(), pin);
    }
    serde_json::from_value(written).ok()
}

fn lock(written: &Value) -> Lock {
    let text = |name: &str| written[name].as_str().filter(|text| !text.is_empty()).map(str::to_owned);
    let pending = match written["pending"].as_str() {
        Some("set") => Some(LockPending::Set),
        Some("remove") => Some(LockPending::Remove),
        Some("reset") => Some(LockPending::Reset),
        _ => None,
    };
    Lock { passphrase: text("passphrase"), previous: text("previous"), pending }
}

/// The playlists of everybody. What somebody wanted to watch next is one of them from now on.
fn playlists(kept: &Kept) -> BTreeMap<String, PlaylistSpace> {
    let mut spaces: BTreeMap<_, _> = kept
        .each("polar.playlists.")
        .map(|(space, written)| {
            let lists = written["playlists"].as_array().into_iter().flatten().filter_map(read);
            let (dirty, pulled_at) = (read(&written["dirty"]).unwrap_or_default(), read(&written["pulledAt"]));
            (space.to_owned(), PlaylistSpace { playlists: lists.collect(), dirty, pulled_at })
        })
        .collect();
    for (space, queue) in kept.each("polar.playQueue.") {
        let mut items: Vec<PlaylistItem> = Vec::new();
        for title in queue.as_array().into_iter().flatten() {
            let text = |name: &str| title[name].as_str().filter(|text| !text.is_empty()).map(str::to_owned);
            let (Some(id), Some(ty)) = (text("metaId"), text("type")) else { continue };
            if !items.iter().any(|item| item.id == id) {
                items.push(PlaylistItem { id, ty, name: text("name"), poster: text("poster") });
            }
        }
        let space = spaces.entry(space.to_owned()).or_default();
        if !items.is_empty() && space.playlists.iter().filter(|list| !list.deleted).count() < MAX_PLAYLISTS {
            let id = uuid::Uuid::new_v4().to_string();
            space.dirty.push(id.clone());
            let name = t("Queue").to_owned();
            space.playlists.push(Playlist { id, name, items, updated_at: now(), deleted: false, packed: None });
        }
    }
    spaces
}

/// What the older app remembered of this computer and how somebody likes it.
fn remembered(kept: &Kept, data: &Value, account: &TakenAccount, space: &str) -> Memory {
    let prefs = kept.value("polar.prefs");
    let is = |name: &str, usual: bool| prefs[name].as_bool().unwrap_or(usual);
    let says = |name: &str| prefs[name].as_str().unwrap_or_default();
    let number = |name: &str| prefs[name].as_f64().map_or(0, |number| number.round() as u32);
    // Versions before had a switch for each of the ways to cut.
    let is_cut = match says("cropMode") {
        "" => is("autocrop", false) || is("videoFill", false),
        mode => mode != "fit",
    };
    let second = Some(normalize_language(says("secondSubtitleLanguage")));
    let language = data["settings"]["displayLanguage"].as_str().unwrap_or_default();
    let searches = [format!("polar.recentSearches.{space}"), "polar.recentSearches".to_owned()];
    let searches = searches.iter().find_map(|name| read(&kept.value(name)));
    let tries = kept.value("polar.pinTries");
    let tries = tries.as_object().into_iter().flatten().filter_map(|(profile, own)| {
        Some((profile.clone(), (own["fails"].as_u64()?.try_into().ok()?, own["until"].as_u64()?)))
    });
    // A limit that only the settings know holds for one profile. The one that is open has it here.
    let mut limits: BTreeMap<_, _> = account
        .cache
        .saved_settings
        .iter()
        .filter_map(|(space, saved)| Some((space.clone(), limit(|name| saved.doc.prefs.get(name))?)))
        .collect();
    // Missing preferences do not cancel a limit saved with the profile.
    if let Some(current) = limit(|name| prefs.get(name)) {
        limits.insert(space.to_owned(), current);
    }
    Memory {
        knows_torrents: !is("torrentNotice", true),
        volume: kept.value("polar.volume").as_f64().unwrap_or(1.0).clamp(0.0, 1.0),
        searches: searches.unwrap_or_default(),
        skips_extras: is("animeSkipFiller", false),
        shows_anime: is("animeEnabled", true),
        anime_names: read(&prefs["animeTitles"]).unwrap_or_default(),
        shows_countdowns: is("animeCardCountdown", true),
        leaves_out_large_anime: is("animeNo4k", false),
        // What goes out is asked for again, as it does not by itself here.
        torrents: Torrenting {
            room: number("torrentCacheGb"),
            down: number("torrentSpeedMbps"),
            ..Torrenting::default()
        },
        tells_episodes: is("notifyEpisodes", false),
        tells_downloads: is("notifyDownloads", false),
        lifts_voices: is("dialogueBoost", false),
        passes_sound: is("passthrough", false),
        cuts_bars: is_cut,
        fits_screen: !matches!(says("frameRateMatch"), "" | "off"),
        second_subtitles: second.filter(|language| is("secondSubtitles", false) && !language.is_empty()),
        asks_rating: is("askRating", true),
        keys: keys(&kept.value("polar.keybinds")),
        buttons: buttons(&kept.value("polar.padBindings")),
        language: if language.is_empty() { String::new() } else { words::tag_of(language).to_owned() },
        is_tv: kept.text("polar.tvMode") == Some("1"),
        presence: read(&prefs["discordPresence"]).unwrap_or_default(),
        tries: tries.collect(),
        took_along: true,
        keeps_searches: is("saveRecentSearches", true),
        pauses_hidden: is("pauseOnMinimize", false),
        flattens_hdr: says("hdrOutput") == "sdr",
        spares_graphics: !is("hwdec", true),
        has_own_mpv: is("mpvUserConfig", false),
        takes_links: is("stremioLinks", true),
        limits,
        came_over: Some(now()),
        ..Memory::default()
    }
}

fn limit<'a>(pref: impl Fn(&str) -> Option<&'a Value>) -> Option<Limit> {
    let age = pref("viewingLimit")?.as_u64().filter(|age| *age > 0)?.try_into().ok()?;
    Some(Limit { age, hides_unrated: pref("viewingHideUnrated").and_then(Value::as_bool).unwrap_or_default() })
}

/// The shortcuts that are not the ones the older app came with. What it had and this one has not is left out.
fn keys(written: &Value) -> BTreeMap<String, Vec<String>> {
    const ACTS: [(&str, &str); 16] = [
        ("playPause", "play"),
        ("seekBack", "back"),
        ("seekForward", "forward"),
        ("volumeUp", "louder"),
        ("volumeDown", "quieter"),
        ("mute", "mute"),
        ("fullscreen", "fullscreen"),
        ("fill", "crop"),
        ("skip", "skip"),
        ("nextEpisode", "next"),
        ("tracks", "subtitles"),
        ("episodes", "episodes"),
        ("sources", "sources"),
        ("toggleTv", "tv"),
        ("search", "search"),
        ("openFile", "open"),
    ];
    let own = |act: &str| Some(written[act].as_array()?.iter().filter_map(|key| stroke(key.as_str()?)).collect());
    let mut keys: BTreeMap<_, _> =
        ACTS.into_iter().filter_map(|(before, act)| Some((act.to_owned(), own(before)?))).collect();
    // The only ones that are others here, and what many hands know best.
    keys.entry("search".to_owned()).or_insert_with(|| vec!["/".to_owned(), "ctrl-k".to_owned()]);
    keys
}

/// Such as `ctrl-shift-k` for `Mod+Shift+k`.
fn stroke(written: &str) -> Option<String> {
    let mut parts: Vec<_> = written.split('+').collect();
    let key = match parts.pop()? {
        "" => return None,
        "Plus" => "+".to_owned(),
        key => key.strip_prefix("Arrow").unwrap_or(key).to_lowercase(),
    };
    let is_held = |name: &str| parts.contains(&name);
    let mut letters = key.chars();
    let is_sign = letters.next().is_some_and(|letter| !letter.is_alphanumeric()) && letters.next().is_none();
    // The key most shortcuts are made with is another one on a Mac, where it is called the same here.
    let [main, other] = if cfg!(target_os = "macos") { ["Meta", "Ctrl"] } else { ["Ctrl", "Meta"] };
    let held = [
        (is_held("Mod") || is_held(main), "ctrl-"),
        (is_held("Alt"), "alt-"),
        (is_held("Shift") && !is_sign, "shift-"),
        (is_held(other), "win-"),
    ];
    Some(held.into_iter().filter(|(is_held, _)| *is_held).map(|(_, name)| name).chain([key.as_str()]).collect())
}

/// The buttons of a controller that do the work of another one, on pages and in films.
fn buttons(written: &Value) -> BTreeMap<String, String> {
    /// Each button by its names there and here, and what the older app came with for it.
    const BUTTONS: [(&str, &str, [&str; 2]); 8] = [
        ("a", "A", ["select", "playPause"]),
        ("b", "B", ["back", "back"]),
        ("x", "X", ["options", "tracks"]),
        ("y", "Y", ["search", "episodes"]),
        ("lb", "Lb", ["prevTab", "sources"]),
        ("rb", "Rb", ["nextTab", "skipOrNext"]),
        ("view", "View", ["menu", "speed"]),
        ("menu", "Menu", ["menu", "playPause"]),
    ];
    /// The button that does each work here.
    const PAGES: &[(&str, &str)] = &[
        ("select", "A"),
        ("back", "B"),
        ("options", "X"),
        ("search", "Y"),
        ("prevTab", "Lb"),
        ("nextTab", "Rb"),
        ("menu", "Menu"),
    ];
    const FILMS: &[(&str, &str)] = &[
        ("playPause", "A"),
        ("back", "B"),
        ("tracks", "X"),
        ("episodes", "Y"),
        ("skipOrNext", "Rb"),
        ("skip", "Rb"),
        ("nextEpisode", "Rb"),
        ("sources", "View"),
    ];
    let mut changed = BTreeMap::new();
    for (index, (place, name, work)) in [("nav", "page", PAGES), ("player", "film", FILMS)].into_iter().enumerate() {
        let mut does = BUTTONS.map(|(_, button, _)| button);
        for (own, (before, _, usual)) in BUTTONS.iter().enumerate() {
            let wanted = written[place][before].as_str().filter(|wanted| *wanted != usual[index]);
            let target = wanted.and_then(|wanted| work.iter().find(|(work, _)| *work == wanted));
            // All work is always done by some button, so two of them trade theirs.
            if let Some(had) = target.and_then(|(_, target)| does.iter().position(|does| does == target)) {
                does.swap(own, had);
            }
        }
        let differs = BUTTONS.iter().zip(does).filter(|((_, button, _), does)| button != does);
        changed.extend(differs.map(|((_, button, _), does)| (format!("{name} {button}"), does.to_owned())));
    }
    changed
}

/// Lets the file of all titles begin with those of `space`. Returns whether it began with others.
fn enter(data: &mut Value, space: &str) -> bool {
    if data["activeSpace"].as_str().filter(|space| !space.is_empty()).unwrap_or(LOCAL_SPACE) == space {
        return false;
    }
    data["activeSpace"] = space.into();
    if data["spaces"][space].is_null() {
        data["spaces"][space] = json!({});
    }
    true
}

/// Files that were opened go on where they were stopped. Returns whether there are any.
fn open_files(data: &mut Value, space: &str, list: &Path) -> bool {
    let known = std::fs::read(list).ok();
    let known: Vec<Value> = known.and_then(|bytes| serde_json::from_slice(&bytes).ok()).unwrap_or_default();
    let mut has_any = false;
    for file in known {
        let (position, duration) = (file["position"].as_f64().unwrap_or(0.0), file["duration"].as_f64().unwrap_or(0.0));
        let Some(path) = file["path"].as_str().map(PathBuf::from).filter(|_| position > 0.0 && duration > 0.0) else {
            continue;
        };
        let title = Title::of_file(&path);
        let progress = &mut data["spaces"][space]["progress"][&title.id];
        if progress.is_null() {
            *progress = json!({
                "metaId": title.id, "videoId": title.id, "type": title.kind.name(), "name": title.name,
                "background": title.wide.first(), "position": position, "duration": duration, "updatedAt": file["openedAt"].as_u64().unwrap_or(0),
            });
            has_any = true;
        }
    }
    has_any
}

fn move_fetched(folders: &Folders) {
    if folders.former.cache == folders.cache || std::fs::create_dir_all(&folders.cache).is_err() {
        return;
    }
    for name in FETCHED {
        let (from, to) = (folders.former.cache.join(name), folders.cache.join(name));
        if from.exists() && !to.exists() {
            std::fs::rename(from, to).ok();
        }
    }
}

/// Takes away what only the older app read: its films at once, and all else when nobody went back to it for a
/// while. Returns whether nothing is left. `spaces` are those that had secrets of their own.
pub(crate) fn tidy(folders: &Folders, secrets: &ArcSecretStore, spaces: &[String], came_over: u64) -> bool {
    let remove = |path: PathBuf| {
        let gone = if path.is_dir() { std::fs::remove_dir_all(&path) } else { std::fs::remove_file(&path) };
        if let Err(error) = gone
            && error.kind() != std::io::ErrorKind::NotFound
        {
            tracing::warn!("something of the app before this one stays: {error}");
        }
    };
    FILMS.iter().for_each(|name| remove(folders.former.cache.join(name)));
    if now().saturating_sub(came_over) < PATIENCE.as_millis() as u64 {
        return false;
    }
    if folders.former.web == folders.data {
        WEB.iter().for_each(|name| remove(folders.data.join(name)));
    } else {
        remove(folders.former.web.clone());
    }
    remove(folders.data.join(BEFORE));
    remove(folders.downloads.with_file_name(FILES));
    remove(folders.logs.join("polar.log"));
    remove(folders.logs.join("polar.log.1"));
    let entries = Chunked::new(secrets.clone(), MAX_SECRET_ENTRY);
    for name in spaces.iter().map(|space| format!("{PRIVATE}{space}")).chain([SESSION.to_owned()]) {
        entries.delete(&name).ok();
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::Backend;
    use crate::presence::Presence;
    use crate::secrets::Forgetful;
    use base64::Engine as _;
    use polar_app::playlists::PlaylistItem;
    use polar_library::keychain::SecretStore;
    use std::sync::Arc;

    /// A web view with invented titles and people, and what was in it.
    pub const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures/older");
    const USER: &str = "cccccccc-0000-4000-8000-000000000001";
    const ROBIN: &str = "aaaaaaaa-0000-4000-8000-000000000001";
    const SAM: &str = "aaaaaaaa-0000-4000-8000-000000000002";

    /// Each name with the text the page had there.
    pub fn web() -> HashMap<String, String> {
        let file = std::fs::read(Path::new(FIXTURES).join("web.json")).unwrap();
        let all: serde_json::Map<String, Value> = serde_json::from_slice(&file).unwrap();
        let text = |value: Value| value.as_str().map_or_else(|| value.to_string(), str::to_owned);
        all.into_iter().map(|(name, value)| (name, text(value))).collect()
    }

    fn session(level: &str, factors: Value) -> Value {
        let claims = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(json!({ "aal": level }).to_string());
        json!({ "access_token": format!("a.{claims}.b"), "refresh_token": "again", "expires_at": 1_900_000_000,
            "user": { "id": USER, "email": "robin@example.com", "factors": factors } })
    }

    /// The folders of somebody who used the older app until now, with what its keychain held.
    struct Home {
        folders: Folders,
        secrets: ArcSecretStore,
        film: PathBuf,
    }

    impl Home {
        fn new(name: &str, session: &Value) -> Self {
            let folders = Folders::under(std::env::temp_dir().join(format!("polarity-{name}-{}", std::process::id())));
            std::fs::remove_dir_all(&folders.data).ok();
            let film = folders.data.join("A Film (2020).mkv");
            let title =
                |id: &str, name: &str| json!({ "id": id, "type": "movie", "name": name, "poster": null, "addedAt": 5 });
            let store = json!({
                "version": 1, "activeSpace": ROBIN,
                "settings": { "seekStep": 15, "displayLanguage": "pt-BR", "autoPickSource": true },
                "addons": [{ "manifestUrl": "https://example.org/manifest.json",
                    "manifest": { "id": "org.example", "version": "1.0.0", "name": "Example" } }],
                "spaces": {
                    "local": { "library": { "tt0000009": title("tt0000009", "Before the account") } },
                    ROBIN: { "library": { "tt0000001": title("tt0000001", "One") }, "progress": { "tt0000001": {
                        "metaId": "tt0000001", "videoId": "tt0000001", "type": "movie", "name": "One", "position": 600.0,
                        "duration": 6000.0, "updatedAt": 7 } } },
                },
            });
            for (file, content) in [
                ("polarity.json", store),
                ("recent-files.json", json!([{ "path": film, "position": 300.0, "duration": 3000.0, "openedAt": 9 }])),
                ("former/anime-list-mini.json", json!([])),
                ("former/torrent-cache/film", json!(null)),
                ("logs/polar.log", json!(null)),
            ] {
                let file = folders.data.join(file);
                std::fs::create_dir_all(file.parent().unwrap()).unwrap();
                std::fs::write(file, content.to_string()).unwrap();
            }
            let within = Path::new("Default/Local Storage/leveldb");
            std::fs::create_dir_all(folders.former.web.join(within)).unwrap();
            for file in std::fs::read_dir(Path::new(FIXTURES).join("web").join(within)).unwrap().flatten() {
                std::fs::copy(file.path(), folders.former.web.join(within).join(file.file_name())).unwrap();
            }
            drop(webkit::tests::write(&folders.former.web.join("storage/localstorage.sqlite3"), &web()));

            let secrets = ArcSecretStore::new(Arc::new(Forgetful::default()));
            let entries = Chunked::new(secrets.clone(), MAX_SECRET_ENTRY);
            for (name, value) in [
                (SESSION.to_owned(), session.clone()),
                (
                    format!("{PRIVATE}{ROBIN}"),
                    json!({ "missing": ["https://example.org/other"],
                    "lock": { "passphrase": "words", "previous": "old words", "pending": "reset" },
                    "secrets": { "keys": { "tmdbKey": "invented" }, "addons": [] } }),
                ),
                (
                    format!("{PRIVATE}{SAM}"),
                    json!({ "missing": [], "lock": {},
                    "secrets": { "keys": { "tmdbKey": "sent" }, "addons": [] },
                    "draftSecrets": { "keys": { "tmdbKey": "changed after that" }, "addons": [] } }),
                ),
            ] {
                entries.set(&name, value.to_string().as_bytes()).unwrap();
            }
            Self { folders, secrets, film }
        }

        fn open(&self) -> Arc<Backend> {
            let backend = Backend::open(self.folders.clone(), self.secrets.clone()).unwrap();
            // Nobody answers there.
            assert!(backend.core.configure_account("http://127.0.0.1:9", "key"));
            backend
        }

        fn entry(&self, name: &str) -> Option<Value> {
            let bytes = Chunked::new(self.secrets.clone(), MAX_SECRET_ENTRY).get(name).unwrap()?;
            Some(serde_json::from_slice(&bytes).unwrap())
        }
    }

    impl Drop for Home {
        fn drop(&mut self) {
            std::fs::remove_dir_all(&self.folders.data).ok();
        }
    }

    #[test]
    fn everything_of_the_older_app_is_there_after_the_update() {
        let home = Home::new("takeover", &session("aal1", json!([])));
        let backend = home.open();

        let household = backend.household().expect("they are still signed in");
        assert_eq!(household.email.as_deref(), Some("robin@example.com"));
        let status = backend.core.account_status();
        assert_eq!((status.active_space.as_str(), status.active_profile_id.as_deref()), (ROBIN, Some(ROBIN)));
        let names: Vec<_> = household.viewers.iter().map(|viewer| (viewer.name.as_str(), viewer.has_pin)).collect();
        assert_eq!(names, [("Robin", false), ("Sam", true)]);
        assert_eq!(household.viewers[1].limit, Some(Limit { age: 12, hides_unrated: true }));

        assert!(backend.is_kept("tt0000001") && !backend.is_kept("tt0000009"));
        let going: Vec<_> = backend.core.continue_watching().into_iter().map(|entry| entry.name).collect();
        assert_eq!(going.len(), 2, "the file goes on too: {going:?}");
        let file = Title::of_file(&home.film).id;
        assert_eq!(backend.left_at(&file, &file), Some(300.0));
        let lists = backend.core.playlists();
        let lists: Vec<_> = lists.iter().map(|list| (list.name.as_str(), list.items.len())).collect();
        assert_eq!(lists, [("Queue", 2), ("Für später", 2)], "two episodes of a show are one title");
        assert_eq!(backend.core.settings().seek_step, 15);
        assert!(backend.core.settings().auto_pick_source, "it is only another for whoever is new");
        assert_eq!(backend.core.addons().len(), 1);

        let memory = backend.memory();
        let came_over = memory.came_over;
        assert!(came_over.is_some_and(|when| now() - when < 60_000));
        let expected = Memory {
            knows_torrents: true,
            volume: 0.4,
            searches: vec!["Café".into(), "日本語".into()],
            skips_extras: true,
            tells_episodes: true,
            tells_downloads: true,
            lifts_voices: true,
            cuts_bars: true,
            fits_screen: true,
            second_subtitles: Some("nl".into()),
            asks_rating: false,
            keys: BTreeMap::from([
                ("fullscreen".into(), vec!["ctrl-shift-f".into(), "+".into()]),
                ("mute".into(), vec!["a".into()]),
                ("search".into(), vec!["/".into(), "ctrl-k".into()]),
            ]),
            buttons: BTreeMap::from([
                ("page X".into(), "Y".into()),
                ("page Y".into(), "X".into()),
                ("film Y".into(), "View".into()),
                ("film View".into(), "Y".into()),
            ]),
            language: "pt".into(),
            presence: Presence::Title,
            tries: BTreeMap::from([(SAM.into(), (3, 1_900_000_000_000))]),
            took_along: true,
            pauses_hidden: true,
            flattens_hdr: true,
            spares_graphics: true,
            takes_links: true,
            came_over,
            ..Memory::default()
        };
        assert_eq!(memory, expected);

        // What each profile had in the keychain is where this app looks, and the sign-in is only there once.
        assert_eq!(home.entry(SESSION), None);
        let own = |space: &str| home.entry(&format!("polar.account.private.{space}")).unwrap();
        assert_eq!(own(ROBIN)["lock"]["passphrase"], "words");
        assert_eq!(own(ROBIN)["secrets"]["keys"]["tmdbKey"], "invented");
        assert_eq!(own(SAM)["secrets"]["keys"]["tmdbKey"], "changed after that");
        let account: Value =
            serde_json::from_slice(&std::fs::read(home.folders.data.join("account.json")).unwrap()).unwrap();
        let saved = |space: &str| account["savedSettings"][space]["doc"]["settings"]["seekStep"].clone();
        assert_eq!((saved(ROBIN), saved(SAM), saved(LOCAL_SPACE)), (json!(15), json!(30), json!(5)));
        assert!(home.folders.cache.join("anime-list-mini.json").exists());

        // Once is enough, whatever the web view has by then.
        backend.remember(|memory| memory.volume = 0.7);
        drop(backend);
        let backend = home.open();
        assert_eq!(backend.memory(), Memory { volume: 0.7, ..expected });
        assert_eq!(backend.core.playlists().len(), 2);
        drop(backend);

        let spaces = [ROBIN.to_owned(), SAM.to_owned()];
        let (films, web) = (home.folders.former.cache.join("torrent-cache"), &home.folders.former.web);
        assert!(!tidy(&home.folders, &home.secrets, &spaces, now()));
        assert!(!films.exists() && web.exists() && home.folders.data.join(BEFORE).exists());
        assert!(tidy(&home.folders, &home.secrets, &spaces, now() - PATIENCE.as_millis() as u64));
        assert!(!web.exists() && !home.folders.data.join(BEFORE).exists());
        assert_eq!(home.entry(&format!("{PRIVATE}{SAM}")), None);
        assert!(home.folders.data.join("polarity.json").exists());
        assert!(home.entry(&format!("polar.account.private.{SAM}")).is_some());
    }

    #[test]
    fn whoever_owes_the_second_step_signs_in_again() {
        let factors = json!([{ "id": "f", "factor_type": "totp", "status": "verified" }]);
        let home = Home::new("takeover-step", &session("aal1", factors.clone()));
        let backend = home.open();
        assert!(backend.household().is_none_or(|household| household.email.is_none()));
        assert_eq!(backend.core.account_status().active_space, LOCAL_SPACE);
        assert!(backend.is_kept("tt0000009"), "what they had before the account");
        assert!(home.entry(SESSION).is_some(), "the older app can still ask for the step");
        drop(backend);

        let home = Home::new("takeover-stepped", &session("aal2", factors));
        assert_eq!(home.open().household().unwrap().email.as_deref(), Some("robin@example.com"));
    }

    #[test]
    fn what_could_not_be_read_comes_at_the_next_start() {
        struct Shut;
        impl SecretStore for Shut {
            fn get(&self, _: &str) -> Result<Option<Vec<u8>>, StoreError> {
                Err(StoreError::Failed("shut".into()))
            }
            fn set(&self, _: &str, _: &[u8]) -> Result<(), StoreError> {
                Err(StoreError::Failed("shut".into()))
            }
            fn delete(&self, _: &str) -> Result<(), StoreError> {
                Err(StoreError::Failed("shut".into()))
            }
        }
        let home = Home::new("takeover-later", &session("aal1", json!([])));
        let own = home.folders.data.join(memory::FILE);
        let backend = Backend::open(home.folders.clone(), ArcSecretStore::new(Arc::new(Shut))).unwrap();
        assert!(backend.import_pending());
        backend.remember(|memory| memory.volume = 0.9);
        assert_eq!(backend.memory().volume, 0.9, "it can be used all the same");
        drop(backend);
        assert!(!own.exists());
        let backend = home.open();
        assert!(!backend.import_pending());
        assert!(own.exists());
        assert_eq!((backend.memory().volume, backend.core.playlists().len()), (0.4, 2));
        assert!(backend.household().is_some());
    }

    #[test]
    fn a_damaged_database_is_retried_without_replacing_the_backup() {
        let home = Home::new("takeover-repair", &session("aal1", json!([])));
        let folders = &home.folders;
        let file = folders.former.web.join(if cfg!(windows) {
            "Default/Local Storage/leveldb/000007.ldb"
        } else {
            "storage/localstorage.sqlite3"
        });
        let original = std::fs::read(&file).ok();
        let store = std::fs::read(folders.data.join(STORES[0])).unwrap();
        std::fs::write(&file, "broken").unwrap();
        assert!(take_over(folders, &home.secrets));
        assert!(!folders.data.join(memory::FILE).exists());
        assert_eq!(std::fs::read(folders.data.join(BEFORE)).unwrap(), store);
        match original {
            Some(bytes) => std::fs::write(&file, bytes).unwrap(),
            None => std::fs::remove_file(&file).unwrap(),
        }
        assert!(!take_over(folders, &home.secrets));
        assert_eq!(home.open().memory().volume, 0.4);
        assert_eq!(std::fs::read(folders.data.join(BEFORE)).unwrap(), store);
    }

    #[test]
    fn somebody_new_has_nothing_to_take_over() {
        let folders = Folders::under(std::env::temp_dir().join(format!("polarity-new-{}", std::process::id())));
        let backend = Backend::open(folders.clone(), ArcSecretStore::unavailable()).unwrap();
        assert_eq!(backend.memory(), Memory::default());
        assert!(!backend.core.settings().auto_pick_source);
        drop(backend);
        assert!(folders.data.join(memory::FILE).exists(), "the next start looks for nothing");
        assert!(!folders.data.join(BEFORE).exists());
        std::fs::remove_dir_all(folders.data).ok();
    }

    #[test]
    fn limits_stay_wherever_they_were_set() {
        let kept = Kept(HashMap::from([(
            "polar.prefs".to_owned(),
            json!({ "viewingLimit": 14, "viewingHideUnrated": true, "autocrop": true }).to_string(),
        )]));
        let mut account = TakenAccount::default();
        for (space, age) in [(ROBIN, 9), (SAM, 12), ("nobody", 0)] {
            let doc = json!({ "settings": {}, "keybinds": {}, "prefs": { "viewingLimit": age } });
            let saved = SavedSettingsState { doc: serde_json::from_value(doc).unwrap(), updated_at: 0 };
            account.cache.saved_settings.insert(space.to_owned(), saved);
        }
        let memory = remembered(&kept, &json!({}), &account, ROBIN);
        let limit = |age, hides_unrated| Limit { age, hides_unrated };
        // The settings that are open are newer than what was sent of them.
        let expected = [(ROBIN.to_owned(), limit(14, true)), (SAM.to_owned(), limit(12, false))];
        assert_eq!(memory.limits, BTreeMap::from(expected));
        let missing = remembered(&Kept(HashMap::new()), &json!({}), &account, ROBIN);
        assert_eq!(missing.limits[ROBIN], limit(9, false));
        assert!(memory.cuts_bars && memory.takes_links && memory.keeps_searches);
        assert_eq!((memory.volume, memory.language.as_str()), (1.0, ""));
    }

    #[test]
    fn shortcuts_are_written_as_this_app_knows_them() {
        for (before, after) in [
            ("k", Some("k")),
            ("Space", Some("space")),
            ("ArrowLeft", Some("left")),
            ("Mod+Shift+k", Some("ctrl-shift-k")),
            ("Alt+Enter", Some("alt-enter")),
            ("Plus", Some("+")),
            ("Shift+Plus", Some("+")),
            ("Ctrl+-", Some(if cfg!(target_os = "macos") { "win--" } else { "ctrl--" })),
            ("F10", Some("f10")),
            ("", None),
        ] {
            assert_eq!(stroke(before).as_deref(), after, "{before}");
        }
        let keys = keys(&json!({ "search": ["Mod+p"], "playPause": [], "commandPalette": ["Mod+k"] }));
        assert_eq!(keys, BTreeMap::from([("search".into(), vec!["ctrl-p".into()]), ("play".into(), vec![])]));
    }

    #[test]
    fn a_queue_is_a_playlist_unless_there_are_too_many() {
        let lists = |count: usize| {
            let list = |index: usize| json!({ "id": index.to_string(), "name": "list", "updatedAt": 1 });
            let all: Vec<_> = (0..count).map(list).collect();
            Kept(HashMap::from([
                ("polar.playlists.local".to_owned(), json!({ "playlists": all, "dirty": [] }).to_string()),
                (
                    "polar.playQueue.local".to_owned(),
                    json!([{ "metaId": "tt1", "type": "movie", "name": "One" }]).to_string(),
                ),
                ("polar.playQueue.empty".to_owned(), "[]".to_owned()),
            ]))
        };
        let some = playlists(&lists(1));
        let queue = some["local"].playlists.last().unwrap();
        assert_eq!(
            queue.items,
            [PlaylistItem { id: "tt1".into(), ty: "movie".into(), name: Some("One".into()), poster: None }]
        );
        assert_eq!(some["local"].dirty, [queue.id.as_str()], "the account hears of it");
        assert!(some["empty"].playlists.is_empty());
        assert_eq!(playlists(&lists(MAX_PLAYLISTS))["local"].playlists.len(), MAX_PLAYLISTS);
    }
}
