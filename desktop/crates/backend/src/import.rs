//! What the user made, as a file they keep, and what they bring in files from here and elsewhere.

mod letterboxd;
mod stremio;
mod zip;

use crate::backend::Backend;
use crate::keep;
use crate::marks::{Mark, Marked, Status};
use crate::title::{Kind, Title};
use futures::StreamExt as _;
use polar_app::store::InstalledAddon;
use polar_library::LibraryItem;
use polar_library::export::{Export, ExportPlaylist, ExportPlaylistItem, ExportProgress};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// How many titles are looked up at the same time.
const AT_ONCE: usize = 2;
const LARGEST: u64 = 200 * 1024 * 1024;

/// What can be in a file.
#[derive(Debug)]
enum Found {
    Backup(Box<Export>),
    Films(Vec<letterboxd::Film>),
    Stremio(stremio::Kept),
}

/// How much came along.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Brought {
    pub titles: usize,
    pub watched: usize,
    pub playlists: usize,
    pub addons: usize,
    /// What the catalog has no title for.
    pub missing: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Problem {
    /// It is none of the files that are known here.
    Unknown,
    /// A newer version wrote it.
    Newer,
    /// The link is not one to a list that everybody can see.
    NoList,
    /// Nobody answered.
    Silent,
    NotSaved,
}

/// How many of all titles were looked up.
pub trait Tells: Fn(usize, usize) + Send + Sync + 'static {}
impl<F: Fn(usize, usize) + Send + Sync + 'static> Tells for F {}

impl Backend {
    /// Writes the list, what was watched and the playlists. Links of add-ons, sources and keys are not in it.
    pub fn back_up(&self, file: &Path) -> anyhow::Result<()> {
        let playlists = self.core.playlists().into_iter().map(|list| ExportPlaylist {
            id: list.id,
            name: list.name,
            updated_at: list.updated_at,
            items: list
                .items
                .into_iter()
                .map(|item| ExportPlaylistItem { id: item.id, ty: item.ty, name: item.name, poster: item.poster })
                .collect(),
        });
        let playlists = playlists.collect();
        let space = {
            let store = self.core.store.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            store.data.space().cloned().unwrap_or_default()
        };
        keep::write_json(file, &Export::of(&space, playlists, polar_app::store::now()))?;
        Ok(())
    }

    /// Brings what is in `files`, whichever app wrote them. What is here already and newer stays.
    pub async fn import(self: Arc<Self>, files: Vec<PathBuf>, tells: impl Tells) -> Result<Brought, Problem> {
        let found = tokio::task::spawn_blocking(move || read(&files)).await.map_err(|_| Problem::Unknown)??;
        match found {
            Found::Backup(export) => self.take(*export, Brought::default()),
            Found::Films(films) => self.take_films(films, tells).await,
            Found::Stremio(kept) => self.take_stremio(kept, tells).await,
        }
    }

    /// Makes a playlist of a list on Letterboxd that everybody can see.
    pub async fn import_list(self: Arc<Self>, link: String, tells: impl Tells) -> Result<Brought, Problem> {
        let list = letterboxd::read_list(&self.http, &link).await?;
        let count = list.films.len();
        let mut found = self.look_up_films(list.films, true, tells).await?;
        found.sort_by_key(|(at, ..)| *at);
        let mut brought = Brought::default();
        let mut items = Vec::with_capacity(count);
        for (_, film, title) in found {
            match title {
                Some(title) => items.push(ExportPlaylistItem {
                    id: title.id.clone(),
                    ty: title.kind.name().into(),
                    name: Some(title.name),
                    poster: None,
                }),
                None => brought.missing.push(film.name),
            }
        }
        // The last one that was added to a playlist is shown first.
        items.reverse();
        let mut export = empty();
        if !items.is_empty() {
            export.playlists.push(ExportPlaylist { id: String::new(), name: list.name, updated_at: 0, items });
        }
        self.take(export, brought)
    }

    /// Adds all of it at once.
    fn take(&self, mut export: Export, mut brought: Brought) -> Result<Brought, Problem> {
        let playlists = std::mem::take(&mut export.playlists);
        let now = polar_app::store::now();
        let mut counts = (0, 0);
        let kept = self.core.persist_now(|data| {
            let (titles, watched, _) = export.import_into(data.space_mut(), now);
            counts = (titles, watched);
        });
        if let Err(error) = kept {
            tracing::error!("what was brought was not saved: {error}");
            return Err(Problem::NotSaved);
        }
        (brought.titles, brought.watched) = counts;
        if !playlists.is_empty() {
            let before = self.playlist_sizes();
            let lists = playlists.into_iter().map(|list| {
                let items = list.items.into_iter().map(|item| polar_app::playlists::PlaylistItem {
                    id: item.id,
                    ty: item.ty,
                    name: item.name,
                    poster: item.poster,
                });
                (list.name, items.collect())
            });
            if let Err(error) = self.core.playlists_import_batch(lists.collect()) {
                tracing::error!("the playlists were not saved: {error}");
                return Err(Problem::NotSaved);
            }
            // One of the same name gets those it does not have yet.
            brought.playlists = self.playlist_sizes().iter().filter(|(id, size)| before.get(*id) != Some(size)).count();
        }
        self.own_files_stay();
        Ok(brought)
    }

    fn playlist_sizes(&self) -> HashMap<String, usize> {
        self.core.playlists().into_iter().map(|list| (list.id, list.items.len())).collect()
    }

    async fn take_films(self: &Arc<Self>, films: Vec<letterboxd::Film>, tells: impl Tells) -> Result<Brought, Problem> {
        let mut export = empty();
        let mut brought = Brought::default();
        let mut scores = Vec::new();
        for (_, film, title) in self.look_up_films(films, false, tells).await? {
            let Some(title) = title else {
                brought.missing.push(film.name);
                continue;
            };
            if let Some(at) = film.wanted {
                export.library.push(LibraryItem {
                    id: title.id.clone(),
                    ty: title.kind.name().into(),
                    name: title.name.clone(),
                    poster: None,
                    added_at: at,
                    updated_at: 0,
                });
            }
            if let Some(at) = film.watched {
                export.progress.push(seen(&title.id, &title.id, &title, at));
                if let Some(halves) = film.halves {
                    scores.push((title, halves, at));
                }
            }
        }
        let brought = self.take(export, brought)?;
        {
            let mut page = self.book.open_page();
            for (title, halves, at) in scores {
                // What was said here counts more.
                if !page.titles.contains_key(&title.id) {
                    let mark = Mark { score: halves * 10, status: Some(Status::Completed), at, ..Mark::default() };
                    page.put(&title.id, Marked::of(&title), mark);
                }
            }
        }
        self.book.write();
        Ok(brought)
    }

    /// Finds the titles of films. They come in the order in which they were found.
    async fn look_up_films(
        self: &Arc<Self>,
        films: Vec<letterboxd::Film>,
        shows_too: bool,
        tells: impl Tells,
    ) -> Result<Vec<(usize, letterboxd::Film, Option<Title>)>, Problem> {
        let all = films.len();
        let looks = films.into_iter().enumerate().map(|(at, film)| async move {
            let title = self.look_up_film(&film, shows_too).await;
            (at, film, title)
        });
        let mut looks = std::pin::pin!(futures::stream::iter(looks).buffer_unordered(AT_ONCE));
        let mut found = Vec::with_capacity(all);
        let mut silent = 0;
        while let Some((at, film, title)) = looks.next().await {
            let title = title.unwrap_or_else(|error| {
                tracing::info!("a film was not looked up: {error:#}");
                silent += 1;
                None
            });
            // Without a connection every one of them would be called missing.
            if silent > 5 && silent == found.len() + 1 {
                return Err(Problem::Silent);
            }
            found.push((at, film, title));
            tells(found.len(), all);
        }
        if silent > 0 && silent == all { Err(Problem::Silent) } else { Ok(found) }
    }

    async fn look_up_film(&self, film: &letterboxd::Film, shows_too: bool) -> anyhow::Result<Option<Title>> {
        let films = self.catalog.named(Kind::Movie, &film.name).await?;
        if let Some(title) = letterboxd::pick(film, films) {
            return Ok(Some(title));
        }
        if !shows_too {
            return Ok(None);
        }
        Ok(letterboxd::pick(film, self.catalog.named(Kind::Series, &film.name).await?))
    }

    async fn take_stremio(self: &Arc<Self>, kept: stremio::Kept, tells: impl Tells) -> Result<Brought, Problem> {
        let mut export = empty();
        let mut brought = Brought::default();
        let shows = kept.items.iter().filter(|item| item.needs_episodes()).count();
        let items = kept.items.into_iter().map(|item| async move {
            let meta = if item.needs_episodes() { self.catalog.title(Kind::Series, &item.id).await.ok() } else { None };
            (item, meta)
        });
        let mut items = std::pin::pin!(futures::stream::iter(items).buffer_unordered(AT_ONCE));
        let mut looked = 0;
        while let Some((item, meta)) = items.next().await {
            if item.needs_episodes() {
                looked += 1;
                tells(looked, shows);
            }
            if item.is_kept {
                export.library.push(item.on_list());
            }
            match item.watched_with(meta.as_ref()) {
                Some(watched) => export.progress.extend(watched),
                None => brought.missing.push(item.name),
            }
        }
        let addons = self.core.persist_now(|data| {
            let before = data.addons.len();
            for (link, manifest) in kept.addons {
                let is_known = data.addons.iter().any(|own| own.manifest_url == link || own.manifest.id == manifest.id);
                if !is_known {
                    data.addons.push(InstalledAddon { manifest_url: link, manifest, disabled: false });
                }
            }
            brought.addons = data.addons.len() - before;
        });
        if addons.is_err() {
            return Err(Problem::NotSaved);
        }
        self.take(export, brought)
    }
}

fn empty() -> Export {
    Export::of(&polar_library::Space::default(), Vec::new(), 0)
}

/// Says that a film was seen to its end.
fn seen(id: &str, video: &str, title: &Title, at: u64) -> ExportProgress {
    ExportProgress {
        meta_id: id.to_owned(),
        video_id: video.to_owned(),
        ty: title.kind.name().to_owned(),
        name: title.name.clone(),
        poster: None,
        background: title.wide.first().cloned(),
        season: None,
        episode: None,
        episode_title: None,
        position: 1.0,
        duration: 1.0,
        updated_at: at,
    }
}

fn read(files: &[PathBuf]) -> Result<Found, Problem> {
    let mut tables = Vec::new();
    for file in files {
        let is_small = std::fs::metadata(file).is_ok_and(|about| about.len() <= LARGEST);
        let bytes =
            if is_small { std::fs::read(file).map_err(|_| Problem::Unknown)? } else { return Err(Problem::Unknown) };
        if bytes.starts_with(b"PK") {
            tables.extend(zip::texts(&bytes, letterboxd::is_table).ok_or(Problem::Unknown)?);
            continue;
        }
        let text = String::from_utf8_lossy(&bytes).into_owned();
        if text.trim_start_matches('\u{feff}').trim_start().starts_with(['{', '[']) {
            return read_json(text.trim_start_matches('\u{feff}'));
        }
        tables.push((file.file_name().unwrap_or_default().to_string_lossy().into_owned(), text));
    }
    letterboxd::read(tables).map(Found::Films).ok_or(Problem::Unknown)
}

fn read_json(text: &str) -> Result<Found, Problem> {
    let value: serde_json::Value = serde_json::from_str(text).map_err(|_| Problem::Unknown)?;
    if value["app"] == polar_library::export::EXPORT_APP {
        if value["version"].as_u64().is_some_and(|version| version > u64::from(polar_library::export::EXPORT_VERSION)) {
            return Err(Problem::Newer);
        }
        return Export::read(text).map(|export| Found::Backup(Box::new(export))).map_err(|_| Problem::Unknown);
    }
    stremio::read(&value).map(Found::Stremio).ok_or(Problem::Unknown)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::folders::Folders;

    fn backend(name: &str) -> (Arc<Backend>, PathBuf) {
        let root = std::env::temp_dir().join(format!("polarity-import-{name}-{}", std::process::id()));
        std::fs::remove_dir_all(&root).ok();
        (Backend::open(Folders::under(root.clone()), polar_app::ArcSecretStore::unavailable()).unwrap(), root)
    }

    #[test]
    fn a_backup_brings_all_of_it_to_another_computer_once() {
        let ((here, first), (there, second)) = (backend("here"), backend("there"));
        let title: Title = serde_json::from_value(serde_json::json!({
            "kind": "movie", "id": "tt1", "imdb": "tt1", "tmdb": null, "name": "One", "year": 2001, "rating": null, "genres": [],
            "overview": null, "certification": null, "wide": [], "logo": null, "anime": false, "note": null
        }))
        .unwrap();
        here.toggle_kept(&title, "tt1");
        here.mark(&title, "tt1", None, true);
        here.new_playlist("Rainy Days", &[(&title, "tt1")]);
        let file = first.join("backup.json");
        here.back_up(&file).unwrap();
        let bring = || {
            let work = there.spawn(there.clone().import(vec![file.clone()], |_, _| {}));
            futures::executor::block_on(work).unwrap().unwrap()
        };
        assert_eq!(bring(), Brought { titles: 1, watched: 1, playlists: 1, ..Brought::default() });
        assert!(there.is_kept("tt1"));
        assert_eq!(there.core.playlists()[0].items.len(), 1);
        assert_eq!(bring(), Brought::default(), "nothing comes twice");
        drop((here, there));
        for root in [first, second] {
            std::fs::remove_dir_all(root).ok();
        }
    }

    #[test]
    fn other_files_are_told_apart() {
        assert_eq!(
            read_json(r#"{"app":"polarity","version":99,"library":[],"progress":[]}"#).unwrap_err(),
            Problem::Newer
        );
        assert_eq!(read_json(r#"{"name":"something"}"#).unwrap_err(), Problem::Unknown);
        assert_eq!(read_json("[1").unwrap_err(), Problem::Unknown);
        assert!(matches!(read_json(r#"{"library":[]}"#), Ok(Found::Stremio(_))));
    }
}
