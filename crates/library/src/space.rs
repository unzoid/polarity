//! One person's library, watch progress and anime links, and the operations
//! on them. Every title is kept under its canonical id (see `identity`):
//! writes canonicalise the id they are given, and recording an anime link
//! moves what was kept under its other ids onto the canonical one.

use std::cell::OnceCell;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt;
use std::sync::RwLock;

use serde::{Deserialize, Serialize};

use crate::identity::{is_imdb, Aliases, AnimeLink};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryItem {
    pub id: String,
    #[serde(rename = "type")]
    pub ty: String,
    pub name: String,
    pub poster: Option<String>,
    pub added_at: u64,
    /// Last change (ms) when it differs from `added_at`, e.g. the item was
    /// moved onto its canonical id. 0 = never changed since added.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub updated_at: u64,
}

fn is_zero(n: &u64) -> bool {
    *n == 0
}

impl LibraryItem {
    /// When the item last changed: what sync compares.
    pub fn changed_at(&self) -> u64 {
        self.added_at.max(self.updated_at)
    }
}

/// Progress for one playable video (a movie id, `tt…:s:e` or `kitsu:N:e`).
/// The video id stays what it was played under; `meta_id` is the title's
/// canonical id.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Progress {
    pub meta_id: String,
    pub video_id: String,
    #[serde(rename = "type")]
    pub ty: String,
    pub name: String,
    pub background: Option<String>,
    pub poster: Option<String>,
    pub season: Option<u32>,
    pub episode: Option<u32>,
    pub episode_title: Option<String>,
    /// The source that was playing, so resume uses the same file (and timings).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stream: Option<polar_addon::Stream>,
    /// Seconds.
    pub position: f64,
    pub duration: f64,
    pub updated_at: u64,
}

impl Progress {
    pub fn fraction(&self) -> f64 {
        if self.duration > 0.0 {
            (self.position / self.duration).clamp(0.0, 1.0)
        } else {
            0.0
        }
    }

    /// Past the watched threshold (Settings → Playback), e.g. 0.92.
    pub fn finished(&self, threshold: f64) -> bool {
        self.fraction() >= threshold
    }

    /// Far enough in to count as started (resumable, in history).
    pub fn started(&self) -> bool {
        self.position > 30.0
    }
}

/// How many titles Continue Watching shows.
pub const CONTINUE_LIMIT: usize = 20;
/// How many titles the Library's "Watched" shelf shows.
pub const HISTORY_LIMIT: usize = 200;

/// Records changed on this device and not yet on the server, by key. Pulled
/// changes never land here, so they aren't sent back; a clock that steps
/// back can't hide an edit either.
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Dirty {
    /// Library ids, in the library or removed.
    pub library: BTreeSet<String>,
    /// Progress video ids.
    pub progress: BTreeSet<String>,
    /// AniList ids.
    pub links: BTreeSet<u32>,
}

/// Cached `Aliases` keyed by a 128-bit fingerprint of `Space::links`, so even
/// direct mutations to the `pub links` map never observe stale aliases.
#[derive(Default)]
pub(crate) struct AliasCache(RwLock<Option<(u128, Aliases)>>);

impl Clone for AliasCache {
    fn clone(&self) -> Self {
        let cached = self.0.read().ok().and_then(|g| g.clone());
        Self(RwLock::new(cached))
    }
}

impl fmt::Debug for AliasCache {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("AliasCache(..)")
    }
}

fn links_fingerprint(links: &BTreeMap<u32, AnimeLink>) -> u128 {
    let mut h1: u64 = 0xcbf2_9ce4_8422_2325 ^ (links.len() as u64);
    let mut h2: u64 = 0x8422_2325_cbf2_9ce4 ^ ((links.len() as u64).rotate_left(32));
    #[inline]
    fn mix(h1: &mut u64, h2: &mut u64, v: u64) {
        *h1 = (*h1 ^ v).wrapping_mul(0x0000_0100_0000_01b3);
        *h2 = (*h2 ^ v.rotate_left(17)).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    }
    for (k, l) in links {
        mix(&mut h1, &mut h2, (*k as u64) | (u64::from(l.removed) << 63));
        mix(&mut h1, &mut h2, l.updated_at);
        mix(&mut h1, &mut h2, l.mal.map_or(u64::MAX, u64::from));
        mix(&mut h1, &mut h2, l.kitsu.map_or(u64::MAX, u64::from));
        for &b in l.canonical.as_bytes() {
            mix(&mut h1, &mut h2, u64::from(b));
        }
        mix(&mut h1, &mut h2, 0xff);
    }
    (u128::from(h1) << 64) | u128::from(h2)
}

/// One person's library and watch history: the signed-out "local" space, or
/// one per account profile. Each is a full offline copy; sync only moves
/// changes between it and the server.
#[derive(Debug, Default, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Space {
    pub library: HashMap<String, LibraryItem>,
    /// Removed library items → when (ms), so removals sync too.
    pub removed: HashMap<String, u64>,
    pub progress: HashMap<String, Progress>,
    /// AniList id → what Polarity knows about that entry.
    pub links: BTreeMap<u32, AnimeLink>,
    /// Stores written before `dirty`: the local clock (ms) of the last push.
    /// Read once, to work out what was still unpushed.
    pub pushed_at: u64,
    /// What changed here and hasn't reached the server (critique H2). `None`
    /// in stores written before it: then what changed since `pushed_at`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dirty: Option<Dirty>,
    /// Server cursor of the last pull (opaque to Rust).
    pub pulled_at: Option<String>,
    #[serde(skip)]
    pub(crate) alias_cache: AliasCache,
}

impl Space {
    pub fn aliases(&self) -> Aliases {
        if self.links.is_empty() {
            return Aliases::default();
        }
        let fp = links_fingerprint(&self.links);
        if let Ok(guard) = self.alias_cache.0.read() {
            if let Some((cached_fp, aliases)) = guard.as_ref() {
                if *cached_fp == fp {
                    return aliases.clone();
                }
            }
        }
        let built = Aliases::from_links(self.links.values());
        if let Ok(mut guard) = self.alias_cache.0.write() {
            *guard = Some((fp, built.clone()));
        }
        built
    }

    pub(crate) fn invalidate_aliases(&mut self) {
        if let Ok(slot) = self.alias_cache.0.get_mut() {
            *slot = None;
        }
    }

    /// Drops saved stream URLs/hints from progress entries at or above `watched`
    /// so dead resume streams don't accumulate in `polarity.json`. Returns how many were cleared.
    pub fn prune_finished_streams(&mut self, watched: f64) -> usize {
        let mut pruned = 0;
        for p in self.progress.values_mut() {
            if p.stream.is_some() && p.finished(watched) {
                p.stream = None;
                pruned += 1;
            }
        }
        pruned
    }

    /// Library items, newest first.
    pub fn library_list(&self) -> Vec<LibraryItem> {
        let mut items: Vec<_> = self.library.values().cloned().collect();
        items.sort_unstable_by(|a, b| b.added_at.cmp(&a.added_at).then_with(|| a.id.cmp(&b.id)));
        items
    }

    /// Adds the item, or removes it if it is there. Returns whether it is in
    /// the library afterwards.
    pub fn library_toggle(&mut self, mut item: LibraryItem, at: u64) -> bool {
        if !self.links.is_empty() && !is_imdb(&item.id) {
            let aliases = self.aliases();
            let canonical = aliases.canonical(&item.id);
            if canonical != item.id {
                item.id = canonical.to_owned();
            }
        }
        self.dirty_mut().library.insert(item.id.clone());
        if self.library.remove(&item.id).is_some() {
            self.removed.insert(item.id, at);
            false
        } else {
            self.removed.remove(&item.id);
            item.added_at = at;
            item.updated_at = 0;
            self.library.insert(item.id.clone(), item);
            true
        }
    }

    /// Every progress entry for one title (all episodes of a series), under
    /// whichever of its ids it is asked for.
    pub fn progress_for(&self, meta_id: &str) -> Vec<Progress> {
        if self.links.is_empty() {
            return self.progress.values().filter(|p| p.meta_id == meta_id).cloned().collect();
        }
        if is_imdb(meta_id) {
            let aliases_cell: OnceCell<Aliases> = OnceCell::new();
            return self
                .progress
                .values()
                .filter(|p| {
                    p.meta_id == meta_id
                        || (!is_imdb(&p.meta_id) && aliases_cell.get_or_init(|| self.aliases()).canonical(&p.meta_id) == meta_id)
                })
                .cloned()
                .collect();
        }
        let aliases = self.aliases();
        let id = aliases.canonical(meta_id);
        self.progress
            .values()
            .filter(|p| p.meta_id == id || (!is_imdb(&p.meta_id) && aliases.canonical(&p.meta_id) == id))
            .cloned()
            .collect()
    }

    /// Saves entries in order, the last one counting as the title's latest.
    pub fn progress_save(&mut self, entries: Vec<Progress>, at: u64) {
        if entries.is_empty() {
            return;
        }
        let aliases = if !self.links.is_empty() && entries.iter().any(|p| !is_imdb(&p.meta_id)) {
            Some(self.aliases())
        } else {
            None
        };
        self.dirty_mut();
        let dirty = self.dirty.as_mut().expect("dirty initialized above");
        for (i, mut p) in entries.into_iter().enumerate() {
            if let Some(aliases) = &aliases {
                if !is_imdb(&p.meta_id) {
                    let canonical = aliases.canonical(&p.meta_id);
                    if canonical != p.meta_id {
                        p.meta_id = canonical.to_owned();
                    }
                }
            }
            if p.stream.is_some() && p.duration > 0.0 && p.position >= p.duration * 0.98 {
                p.stream = None;
            }
            p.updated_at = at + i as u64;
            if !dirty.progress.contains(&p.video_id) {
                dirty.progress.insert(p.video_id.clone());
            }
            self.progress.insert(p.video_id.clone(), p);
        }
    }

    /// The latest video per title, among those `keep` accepts, filtered by `post` and capped to `limit` newest first.
    fn latest_per_title_top(
        &self,
        keep: impl Fn(&Progress) -> bool,
        post: impl Fn(&Progress) -> bool,
        limit: usize,
    ) -> Vec<Progress> {
        let cmp =
            |a: &&Progress, b: &&Progress| b.updated_at.cmp(&a.updated_at).then_with(|| a.video_id.cmp(&b.video_id));
        let aliases_cell: OnceCell<Aliases> = OnceCell::new();
        let has_links = !self.links.is_empty();
        let mut latest: HashMap<&str, &Progress> = HashMap::with_capacity((self.progress.len() / 4).clamp(16, 512));
        for p in self.progress.values() {
            if !keep(p) {
                continue;
            }
            let key: &str = if !has_links || is_imdb(&p.meta_id) {
                p.meta_id.as_str()
            } else {
                aliases_cell.get_or_init(|| self.aliases()).canonical(&p.meta_id)
            };
            match latest.entry(key) {
                std::collections::hash_map::Entry::Vacant(e) => {
                    e.insert(p);
                }
                std::collections::hash_map::Entry::Occupied(mut e) => {
                    let slot = e.get_mut();
                    if p.updated_at > slot.updated_at
                        || (p.updated_at == slot.updated_at && p.video_id > slot.video_id)
                    {
                        *slot = p;
                    }
                }
            }
        }
        let mut refs: Vec<&Progress> = latest.into_values().filter(|p| post(p)).collect();
        if refs.len() > limit && limit > 0 {
            refs.select_nth_unstable_by(limit - 1, cmp);
            refs.truncate(limit);
        }
        refs.sort_unstable_by(cmp);
        refs.into_iter().cloned().collect()
    }

    /// Latest unfinished video per title, newest first. Only videos watched past the start
    /// count: opening another episode for a few seconds doesn't take the show out (test
    /// report 1, item 4); its latest started video still decides, finished or not.
    pub fn continue_watching(&self, watched: f64) -> Vec<Progress> {
        self.latest_per_title_top(Progress::started, |p| !p.finished(watched), CONTINUE_LIMIT)
    }

    /// Everything watched: the latest video per title, finished or well under
    /// way, newest first.
    pub fn watch_history(&self, watched: f64) -> Vec<Progress> {
        self.latest_per_title_top(|p| p.finished(watched) || p.started(), |_| true, HISTORY_LIMIT)
    }

    /// Records a link and moves what was kept under its other ids onto the
    /// canonical one. An older decision about the same AniList entry than the
    /// one already kept is ignored. Returns whether anything changed.
    pub fn link_anime(&mut self, link: AnimeLink) -> bool {
        if !link.is_valid() {
            return false;
        }
        match self.links.get(&link.anilist) {
            Some(old) if old.updated_at > link.updated_at || *old == link => return false,
            _ => {}
        }
        self.dirty_mut().links.insert(link.anilist);
        self.put_link(link);
        self.rekey();
        true
    }

    /// Takes the entry's stored link back (#335): it plays from what the id lists or the title
    /// search find again. The removal is kept as a link marked removed, so it syncs, and what the
    /// link had moved onto its IMDb title goes back (`unkey`). Returns whether there was a link.
    pub fn unlink_anime(&mut self, anilist: u32, at: u64) -> bool {
        let Some(old) = self.links.get(&anilist).filter(|l| !l.removed && l.updated_at < at) else { return false };
        let removal = AnimeLink { removed: true, updated_at: at, ..old.clone() };
        self.dirty_mut().links.insert(anilist);
        self.put_link(removal);
        self.rekey();
        true
    }

    /// Stores a link that replaces the entry's, and when the entry's IMDb title changes (another
    /// pick, or the link removed), moves back what the old link had moved onto it. The caller re-keys.
    pub(crate) fn put_link(&mut self, link: AnimeLink) {
        if let Some((old, at)) = self.insert_link_raw(link) {
            self.unkey_many(&[(old, at)]);
        }
    }

    /// Inserts `link` and returns the displaced link + timestamp if its IMDb canonical target changed.
    pub(crate) fn insert_link_raw(&mut self, link: AnimeLink) -> Option<(AnimeLink, u64)> {
        self.invalidate_aliases();
        let at = link.updated_at;
        let target = (!link.removed).then(|| link.canonical.clone());
        let old = self.links.insert(link.anilist, link)?;
        if !old.removed && target.as_deref() != Some(old.canonical.as_str()) {
            Some((old, at))
        } else {
            None
        }
    }

    /// Batched undo of displaced links (`#335`): computes `Aliases` once and scans `self.progress`
    /// once across all displaced IMDb targets instead of `O(K * (L log L + P))`.
    pub(crate) fn unkey_many(&mut self, displaced: &[(AnimeLink, u64)]) {
        let mut active: Vec<(&AnimeLink, u64, Vec<String>)> = Vec::new();
        for (old, at) in displaced {
            if is_imdb(&old.canonical) {
                let mut ids = Vec::with_capacity(3);
                old.for_each_alias(|alias, _| ids.push(alias));
                active.push((old, *at, ids));
            }
        }
        if active.is_empty() {
            return;
        }
        let aliases = self.aliases();

        // Single pass over progress for all displaced links.
        let mut by_from: HashMap<&str, Vec<&[String]>> = HashMap::with_capacity(active.len());
        for (old, _, ids) in &active {
            by_from.entry(old.canonical.as_str()).or_default().push(ids.as_slice());
        }
        let mut moved = Vec::new();
        for p in self.progress.values_mut() {
            let Some(id_lists) = by_from.get(p.meta_id.as_str()) else { continue };
            let title = video_title(&p.video_id);
            if id_lists.iter().any(|ids| ids.iter().any(|i| i == title)) {
                let new_meta = aliases.canonical(title);
                if new_meta != p.meta_id {
                    p.meta_id = new_meta.to_owned();
                    moved.push(p.video_id.clone());
                }
            }
        }
        if !moved.is_empty() {
            self.dirty_mut().progress.extend(moved);
        }

        // Library unkeying (O(1) map lookups per displaced link).
        for (old, at, ids) in active {
            let from = old.canonical.as_str();
            let Some(item) = self.library.get(from).filter(|i| i.updated_at > 0) else { continue };
            let stamp = |id: &String| self.removed.get(id.as_str()).copied();
            let (came_from, merged) = match ids.iter().find_map(|i| match stamp(i) {
                Some(gone) if gone == item.updated_at => Some((i, false)),
                Some(gone) if gone + 1 == item.updated_at => Some((i, true)),
                _ => None,
            }) {
                Some(found) => found,
                None => continue,
            };
            let id = aliases.canonical(came_from).to_owned();
            if id == from {
                continue;
            }
            let mut item = item.clone();
            let at = at.max(item.changed_at() + 1);
            self.dirty_mut().library.insert(id.clone());
            // Merged with the series' own item: that one stays, the show's comes back beside it.
            if !merged {
                self.library.remove(from);
                self.dirty_mut().library.insert(from.to_owned());
                self.removed.insert(from.to_owned(), at);
            }
            if let Some(kept) = self.library.get(&id) {
                item.added_at = item.added_at.min(kept.added_at);
            }
            item.id = id.clone();
            item.updated_at = at;
            self.removed.remove(&id);
            self.library.insert(id, item);
        }
    }

    /// Whether `link` has to be kept (#102). Most say only what the anime id lists already say
    /// (`listed`, the IMDb id the lists give the entry), which every device works out the same way;
    /// those are left out, saving a row and a sync write each. Kept: a link that differs from the
    /// lists (a title search, a Kitsu-only show, a correction, a choice), one this profile already
    /// has (so it stays current), and any for a show with library items or progress under its ids,
    /// so a later change in the lists can't move what's already there.
    pub fn needs_link(&self, link: &AnimeLink, listed: Option<&str>) -> bool {
        if self.links.contains_key(&link.anilist) || listed != Some(link.canonical.as_str()) {
            return true;
        }
        if self.library.contains_key(&link.canonical) || self.removed.contains_key(&link.canonical) {
            return true;
        }
        let mut ids: Vec<String> = Vec::with_capacity(4);
        ids.push(link.canonical.clone());
        let mut in_library_or_removed = false;
        link.for_each_alias(|alias, _| {
            if self.library.contains_key(&alias) || self.removed.contains_key(&alias) {
                in_library_or_removed = true;
            }
            ids.push(alias);
        });
        if in_library_or_removed {
            return true;
        }
        self.progress.values().any(|p| ids.iter().any(|i| i == &p.meta_id))
    }

    /// Moves every library item and progress row kept under an alias onto
    /// its canonical id. The same links give the same result on every device.
    ///
    /// A library item moved this way is stamped with the newest link's time
    /// (or its own, if later), so it reaches the server under its new id,
    /// and its old id is marked removed at that time so the old row is
    /// deleted there. The stamp depends only on the data, so a device that
    /// re-keys after pulling reaches exactly what the linking device pushed. When the canonical id already has an item, they
    /// become one, added at the earlier time and stamped one ms later. An item removed under its
    /// canonical id after it was last changed stays removed. Progress keeps
    /// its video id and time; only its `meta_id` changes.
    pub fn rekey(&mut self) -> bool {
        if self.links.is_empty() {
            return false;
        }
        // IMDb ids are never aliases: if nothing in library or progress uses a non-IMDb key,
        // rekeying is a guaranteed no-op without building `Aliases` or initializing `dirty`.
        let has_non_imdb =
            self.library.keys().any(|k| !is_imdb(k)) || self.progress.values().any(|p| !is_imdb(&p.meta_id));
        if !has_non_imdb {
            return false;
        }
        let aliases = self.aliases();
        if aliases.is_empty() {
            return false;
        }
        let links_at = self.links.values().map(|l| l.updated_at).max().unwrap_or(0);
        let mut changed = false;

        let mut moving: Vec<String> = self
            .library
            .keys()
            .filter(|k| !is_imdb(k) && aliases.canonical(k) != k.as_str())
            .cloned()
            .collect();
        if !moving.is_empty() {
            self.dirty_mut();
            moving.sort_unstable();
            for old_id in moving {
                let Some(mut item) = self.library.remove(&old_id) else { continue };
                changed = true;
                let id = aliases.canonical(&item.id).to_owned();
                let dirty_lib = &mut self.dirty.as_mut().expect("dirty initialized above").library;
                dirty_lib.insert(old_id.clone());
                dirty_lib.insert(id.clone());
                let at = links_at.max(item.changed_at());
                let gone = self.removed.entry(old_id).or_default();
                *gone = (*gone).max(at);
                if self.removed.get(&id).is_some_and(|&gone| gone >= item.changed_at()) {
                    continue;
                }
                item.id = id.clone();
                item.updated_at = at;
                if let Some(kept) = self.library.get(&id) {
                    // One ms past the old id's removal: `unkey` tells a merge from a move by it.
                    item.updated_at = at + 1;
                    item.added_at = item.added_at.min(kept.added_at);
                    if kept.changed_at() >= item.changed_at() {
                        item.name = kept.name.clone();
                        item.poster = kept.poster.clone().or(item.poster);
                        item.ty = kept.ty.clone();
                    }
                }
                self.removed.remove(&id);
                self.library.insert(id, item);
            }
        }

        let mut moved = Vec::new();
        for p in self.progress.values_mut() {
            if is_imdb(&p.meta_id) {
                continue;
            }
            let id = aliases.canonical(&p.meta_id);
            if id != p.meta_id {
                p.meta_id = id.to_owned();
                moved.push(p.video_id.clone());
                changed = true;
            }
        }
        // The server keeps progress per title, so it goes up under its new one.
        if !moved.is_empty() {
            self.dirty_mut().progress.extend(moved);
        }
        changed
    }

    /// Adds what another app exported, keeping its times: a library item only if it isn't here
    /// and wasn't removed here after it was added there, a progress entry only over an older one
    /// (or none). Importing the same records again changes nothing. Entries without a time get
    /// `at`. Returns how many library items and progress entries were added.
    pub fn import_exported(&mut self, library: Vec<LibraryItem>, progress: Vec<Progress>, at: u64) -> (usize, usize) {
        let aliases = if !self.links.is_empty()
            && (library.iter().any(|i| !is_imdb(&i.id)) || progress.iter().any(|p| !is_imdb(&p.meta_id)))
        {
            Some(self.aliases())
        } else {
            None
        };
        let mut added = (0, 0);
        for mut item in library {
            if let Some(aliases) = &aliases {
                if !is_imdb(&item.id) {
                    let canonical = aliases.canonical(&item.id);
                    if canonical != item.id {
                        item.id = canonical.to_owned();
                    }
                }
            }
            if item.added_at == 0 {
                item.added_at = at;
            }
            item.updated_at = 0;
            if self.library.contains_key(&item.id)
                || self.removed.get(&item.id).is_some_and(|&gone| gone >= item.added_at)
            {
                continue;
            }
            self.dirty_mut().library.insert(item.id.clone());
            self.removed.remove(&item.id);
            self.library.insert(item.id.clone(), item);
            added.0 += 1;
        }
        for mut p in progress {
            if let Some(aliases) = &aliases {
                if !is_imdb(&p.meta_id) {
                    let canonical = aliases.canonical(&p.meta_id);
                    if canonical != p.meta_id {
                        p.meta_id = canonical.to_owned();
                    }
                }
            }
            if p.updated_at == 0 {
                p.updated_at = at;
            }
            if self.progress.get(&p.video_id).is_some_and(|kept| kept.updated_at >= p.updated_at) {
                continue;
            }
            self.dirty_mut().progress.insert(p.video_id.clone());
            self.progress.insert(p.video_id.clone(), p);
            added.1 += 1;
        }
        added
    }

    /// Adds anime links from a Polarity export, keeping their times: one only over an older
    /// decision about the same entry (or none). Removed links and ones no store keys by are left
    /// out. Re-keys once if any was added. Returns how many were added.
    pub fn import_links(&mut self, links: Vec<AnimeLink>) -> usize {
        let mut added = 0;
        let mut displaced = Vec::new();
        for link in links {
            if link.removed
                || !link.is_valid()
                || self.links.get(&link.anilist).is_some_and(|old| old.updated_at >= link.updated_at)
            {
                continue;
            }
            self.dirty_mut().links.insert(link.anilist);
            if let Some(old) = self.insert_link_raw(link) {
                displaced.push(old);
            }
            added += 1;
        }
        if !displaced.is_empty() {
            self.unkey_many(&displaced);
        }
        if added > 0 {
            self.rekey();
        }
        added
    }
}

/// The title a video id was played under: `tt1` for `tt1:1:2`, `kitsu:5` for `kitsu:5:3`.
fn video_title(video_id: &str) -> &str {
    let mut parts = video_id.splitn(3, ':');
    let first = parts.next().unwrap_or_default();
    match (first, parts.next()) {
        ("kitsu" | "anilist" | "mal", Some(n)) => &video_id[..first.len() + 1 + n.len()],
        _ => first,
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub fn item(id: &str, at: u64) -> LibraryItem {
        LibraryItem { id: id.into(), ty: "series".into(), name: id.into(), poster: None, added_at: at, updated_at: 0 }
    }

    pub fn progress(meta: &str, video: &str, at: u64, pos: f64) -> Progress {
        Progress {
            meta_id: meta.into(),
            video_id: video.into(),
            ty: "series".into(),
            name: "x".into(),
            background: None,
            poster: None,
            season: None,
            episode: None,
            episode_title: None,
            stream: None,
            position: pos,
            duration: 1000.0,
            updated_at: at,
        }
    }

    pub fn link(anilist: u32, canonical: &str, kitsu: Option<u32>, at: u64) -> AnimeLink {
        AnimeLink { canonical: canonical.into(), anilist, mal: None, kitsu, updated_at: at, removed: false }
    }

    #[test]
    fn a_link_the_lists_already_give_is_kept_only_once_the_show_is_used() {
        let mut s = Space::default();
        let plain = link(7, "tt0000001", Some(70), 1);
        // The lists say the same, and nothing is kept under the show's ids: nothing to store.
        assert!(!s.needs_link(&plain, Some("tt0000001")));
        // The lists say another title, or none (a title search, a Kitsu-only show): stored.
        assert!(s.needs_link(&plain, Some("tt0000002")));
        assert!(s.needs_link(&plain, None));
        assert!(s.needs_link(&link(7, "kitsu:70", None, 1), Some("tt0000001")));
        // In the library, with progress, or saved under one of its other ids: stored.
        s.library_toggle(item("tt0000001", 0), 10);
        assert!(s.needs_link(&plain, Some("tt0000001")));
        s.library_toggle(item("tt0000001", 0), 20);
        let mut s = Space::default();
        s.progress_save(vec![progress("tt0000001", "tt0000001:1:1", 0, 10.0)], 30);
        assert!(s.needs_link(&plain, Some("tt0000001")));
        let mut s = Space::default();
        s.library_toggle(item("kitsu:70", 0), 10);
        assert!(s.needs_link(&plain, Some("tt0000001")));
        // One the profile already has stays current.
        let mut s = Space::default();
        assert!(s.link_anime(link(7, "tt0000001", None, 1)));
        assert!(s.needs_link(&plain, Some("tt0000001")));
    }

    #[test]
    fn import_keeps_times_never_overwrites_newer_and_is_idempotent() {
        let mut s = Space::default();
        s.library_toggle(item("tt1", 0), 50);
        s.library_toggle(item("tt2", 0), 60);
        s.library_toggle(item("tt2", 0), 70);
        s.progress_save(vec![progress("tt3", "tt3:1:1", 0, 10.0)], 500);
        let library = vec![item("tt1", 5), item("tt2", 40), item("tt2b", 80), item("tt4", 0)];
        let rows = vec![progress("tt3", "tt3:1:1", 400, 900.0), progress("tt3", "tt3:1:2", 450, 1000.0)];

        assert_eq!(s.import_exported(library.clone(), rows.clone(), 1000), (2, 1));
        assert_eq!(s.library["tt1"].added_at, 50, "already in the library: left alone");
        assert!(!s.library.contains_key("tt2"), "removed here after it was added there");
        assert_eq!(s.library["tt2b"].added_at, 80);
        assert_eq!(s.library["tt4"].added_at, 1000, "no time: the import's");
        assert_eq!(s.progress["tt3:1:1"].position, 10.0, "newer here: kept");
        assert_eq!(s.progress["tt3:1:2"].updated_at, 450);
        assert!(s.dirty.as_ref().unwrap().progress.contains("tt3:1:2"));
        assert!(s.dirty.as_ref().unwrap().library.contains("tt2b"));

        let before = (s.library.clone(), s.progress.len());
        assert_eq!(s.import_exported(library, rows, 2000), (0, 0));
        assert_eq!((s.library.clone(), s.progress.len()), before);
    }

    #[test]
    fn toggle_adds_then_removes_and_records_the_removal() {
        let mut s = Space::default();
        assert!(s.library_toggle(item("tt1", 0), 10));
        assert_eq!(s.library["tt1"].added_at, 10);
        assert!(!s.library_toggle(item("tt1", 0), 20));
        assert_eq!(s.removed["tt1"], 20);
        assert!(s.library_toggle(item("tt1", 0), 30));
        assert!(!s.removed.contains_key("tt1"));
    }

    #[test]
    fn writes_use_the_canonical_id() {
        let mut s = Space::default();
        s.link_anime(link(1, "tt9", Some(5), 1));
        assert!(s.library_toggle(item("kitsu:5", 0), 10));
        assert!(s.library.contains_key("tt9"));
        s.progress_save(vec![progress("anilist:1", "kitsu:5:3", 0, 100.0)], 20);
        let p = &s.progress["kitsu:5:3"];
        assert_eq!((p.meta_id.as_str(), p.updated_at), ("tt9", 20));
        assert_eq!(s.progress_for("kitsu:5").len(), 1);
        assert_eq!(s.progress_for("anilist:1").len(), 1);
    }

    #[test]
    fn save_many_orders_entries() {
        let mut s = Space::default();
        s.progress_save(vec![progress("tt1", "tt1:1:1", 0, 0.0), progress("tt1", "tt1:1:2", 0, 0.0)], 100);
        assert_eq!(s.progress["tt1:1:1"].updated_at, 100);
        assert_eq!(s.progress["tt1:1:2"].updated_at, 101);
    }

    #[test]
    fn linking_merges_library_items_into_one() {
        let mut s = Space::default();
        s.library.insert("kitsu:5".into(), item("kitsu:5", 10));
        s.library.insert("tt9".into(), item("tt9", 20));
        assert!(s.link_anime(link(1, "tt9", Some(5), 40)));
        assert_eq!(s.library.len(), 1);
        let it = &s.library["tt9"];
        assert_eq!((it.added_at, it.updated_at), (10, 41));
        assert_eq!(s.removed["kitsu:5"], 40);
    }

    #[test]
    fn linking_moves_progress_without_touching_video_ids_or_times() {
        let mut s = Space::default();
        s.progress.insert("kitsu:5:1".into(), progress("kitsu:5", "kitsu:5:1", 10, 500.0));
        s.progress.insert("tt9:1:2".into(), progress("tt9", "tt9:1:2", 20, 100.0));
        s.link_anime(link(1, "tt9", Some(5), 40));
        assert_eq!(s.progress["kitsu:5:1"].meta_id, "tt9");
        assert_eq!(s.progress["kitsu:5:1"].updated_at, 10);
        // One title in Continue Watching, its latest episode.
        let cw = s.continue_watching(0.92);
        assert_eq!(cw.len(), 1);
        assert_eq!(cw[0].video_id, "tt9:1:2");
    }

    #[test]
    fn a_brief_look_at_another_episode_keeps_the_show_in_continue_watching() {
        // Test report 1, item 4: halfway through S1E2, then S2E1 and S2E2 opened for a few seconds.
        let mut s = Space::default();
        s.progress.insert("tt9:1:1".into(), progress("tt9", "tt9:1:1", 10, 990.0));
        s.progress.insert("tt9:1:2".into(), progress("tt9", "tt9:1:2", 20, 400.0));
        s.progress.insert("tt9:2:1".into(), progress("tt9", "tt9:2:1", 30, 12.0));
        s.progress.insert("tt9:2:2".into(), progress("tt9", "tt9:2:2", 40, 1.0));
        let cw: Vec<_> = s.continue_watching(0.92).into_iter().map(|p| p.video_id).collect();
        assert_eq!(cw, ["tt9:1:2"]);
        // Watching on past 30 s makes that episode the one to resume.
        s.progress.insert("tt9:2:2".into(), progress("tt9", "tt9:2:2", 50, 31.0));
        let cw: Vec<_> = s.continue_watching(0.92).into_iter().map(|p| p.video_id).collect();
        assert_eq!(cw, ["tt9:2:2"]);
    }

    #[test]
    fn a_title_removed_under_its_canonical_id_stays_removed() {
        let mut s = Space::default();
        s.library.insert("kitsu:5".into(), item("kitsu:5", 10));
        s.removed.insert("tt9".into(), 20);
        s.link_anime(link(1, "tt9", Some(5), 30));
        assert!(s.library.is_empty());
        assert_eq!(s.removed["kitsu:5"], 30);
    }

    #[test]
    fn two_imdb_shows_are_never_joined() {
        let mut s = Space::default();
        s.library.insert("tt1".into(), item("tt1", 10));
        s.library.insert("tt2".into(), item("tt2", 10));
        // A bad link claiming tt2 as an alias can't be expressed: aliases come
        // from anilist/mal/kitsu only. Re-linking an entry moves only those.
        s.link_anime(link(1, "tt1", None, 1));
        s.link_anime(link(1, "tt2", None, 2));
        assert!(s.library.contains_key("tt1") && s.library.contains_key("tt2"));
    }

    #[test]
    fn newer_link_for_an_entry_wins_and_older_is_ignored() {
        let mut s = Space::default();
        assert!(s.link_anime(link(1, "tt2", None, 20)));
        assert!(!s.link_anime(link(1, "tt1", None, 10)));
        assert_eq!(s.links[&1].canonical, "tt2");
        assert!(!s.link_anime(link(1, "anilist:1", None, 30)));
    }

    #[test]
    fn chains_move_everything_to_the_end() {
        let mut s = Space::default();
        s.library.insert("kitsu:5".into(), item("kitsu:5", 10));
        s.progress.insert("kitsu:5:1".into(), progress("kitsu:5", "kitsu:5:1", 10, 100.0));
        s.link_anime(link(2, "kitsu:5", None, 1));
        assert!(s.library.contains_key("kitsu:5"));
        s.link_anime(link(3, "tt9", Some(5), 2));
        assert!(s.library.contains_key("tt9") && !s.library.contains_key("kitsu:5"));
        assert_eq!(s.progress_for("anilist:2").len(), 1);
    }

    #[test]
    fn rekeying_is_deterministic() {
        let build = |order: &[(u32, &str, Option<u32>, u64)]| {
            let mut s = Space::default();
            s.library.insert("kitsu:5".into(), item("kitsu:5", 10));
            s.library.insert("kitsu:6".into(), item("kitsu:6", 15));
            for &(a, c, k, t) in order {
                s.link_anime(link(a, c, k, t));
            }
            let mut keys: Vec<_> = s.library.values().map(|i| (i.id.clone(), i.added_at)).collect();
            keys.sort();
            keys
        };
        let a = build(&[(1, "tt9", Some(5), 1), (2, "tt9", Some(6), 2)]);
        let b = build(&[(2, "tt9", Some(6), 2), (1, "tt9", Some(5), 1)]);
        assert_eq!(a, b);
        assert_eq!(a, vec![("tt9".to_string(), 10)]);
    }

    /// An entry Polarity plays as `kitsu:5`, kept in the library with an episode watched, and the
    /// series `tt0000002` (another show) with its own item and episode.
    fn kitsu_show_and_another_series() -> Space {
        let mut s = Space::default();
        s.library.insert("kitsu:5".into(), item("kitsu:5", 10));
        s.progress.insert("kitsu:5:1".into(), progress("kitsu:5", "kitsu:5:1", 10, 500.0));
        s.library.insert("tt0000002".into(), item("tt0000002", 5));
        s.progress.insert("tt0000002:1:1".into(), progress("tt0000002", "tt0000002:1:1", 5, 300.0));
        s
    }

    fn assert_back_on(s: &Space, id: &str) {
        assert!(s.library.contains_key(id), "the show's item is under {id}");
        assert_eq!(s.progress["kitsu:5:1"].meta_id, id);
        assert_eq!(s.progress_for(id).len(), 1);
        // The other series keeps its own item and episode, and nothing of the show.
        assert_eq!(s.library["tt0000002"].added_at, 5);
        assert_eq!(
            s.progress_for("tt0000002").iter().map(|p| p.video_id.as_str()).collect::<Vec<_>>(),
            ["tt0000002:1:1"]
        );
    }

    #[test]
    fn a_wrong_pick_moves_the_show_onto_the_picked_series() {
        let mut s = Space::default();
        s.library.insert("kitsu:5".into(), item("kitsu:5", 10));
        s.progress.insert("kitsu:5:1".into(), progress("kitsu:5", "kitsu:5:1", 10, 500.0));
        assert!(s.link_anime(link(1, "tt0000002", Some(5), 40)));
        assert!(s.library.contains_key("tt0000002") && !s.library.contains_key("kitsu:5"));
        assert_eq!(s.progress["kitsu:5:1"].meta_id, "tt0000002");
    }

    #[test]
    fn undoing_a_wrong_pick_puts_the_show_back() {
        let mut s = kitsu_show_and_another_series();
        assert!(s.link_anime(link(1, "kitsu:5", None, 20)));
        s.link_anime(link(1, "tt0000002", Some(5), 40));
        // Undo: the link from before the pick, made again.
        assert!(s.link_anime(link(1, "kitsu:5", None, 50)));
        assert_back_on(&s, "kitsu:5");
        assert_eq!(s.library["kitsu:5"].added_at, 5, "merged, the earlier time stays");
    }

    #[test]
    fn undoing_a_wrong_pick_leaves_nothing_under_the_picked_series() {
        let mut s = Space::default();
        s.library.insert("kitsu:5".into(), item("kitsu:5", 10));
        s.progress.insert("kitsu:5:1".into(), progress("kitsu:5", "kitsu:5:1", 10, 500.0));
        s.link_anime(link(1, "tt0000002", Some(5), 40));
        assert!(s.unlink_anime(1, 50));
        assert_eq!(s.library.keys().collect::<Vec<_>>(), ["kitsu:5"]);
        assert_eq!(s.library["kitsu:5"].added_at, 10);
        assert_eq!(s.removed["tt0000002"], 50, "the moved row goes from the server too");
        assert!(!s.removed.contains_key("kitsu:5"));
        assert_eq!(s.progress["kitsu:5:1"].meta_id, "kitsu:5");
        let dirty = s.dirty.as_ref().unwrap();
        assert!(dirty.library.contains("kitsu:5") && dirty.library.contains("tt0000002"));
        assert!(dirty.progress.contains("kitsu:5:1") && dirty.links.contains(&1));
    }

    #[test]
    fn using_polaritys_match_after_a_wrong_pick_puts_the_show_back() {
        let mut s = kitsu_show_and_another_series();
        s.link_anime(link(1, "tt0000002", Some(5), 40));
        assert!(s.unlink_anime(1, 50));
        assert!(s.links[&1].removed);
        assert_back_on(&s, "kitsu:5");
        // The removed link says nothing: the show's ids lead nowhere until a new link.
        assert_eq!(s.aliases().canonical("anilist:1"), "anilist:1");
        assert!(!s.unlink_anime(1, 60), "nothing left to take back");
        // The title search then finds the right series, stored as a link like any other.
        assert!(s.link_anime(link(1, "tt0000003", Some(5), 70)));
        assert_back_on(&s, "tt0000003");
    }

    #[test]
    fn a_second_pick_moves_the_show_from_the_wrong_series_to_the_right_one() {
        let mut s = kitsu_show_and_another_series();
        s.link_anime(link(1, "tt0000002", Some(5), 40));
        s.link_anime(link(1, "tt0000003", Some(5), 50));
        assert_back_on(&s, "tt0000003");
        assert!(!s.library.contains_key("kitsu:5"));
    }

    #[test]
    fn a_wrong_pick_over_a_found_series_leaves_both_series_as_they_were() {
        // The title search had found the right series. The IMDb ids never join: its item stays,
        // and only the episode played under the show's Kitsu id follows the pick, and comes back.
        let mut s = Space::default();
        s.link_anime(link(1, "tt0000003", Some(5), 20));
        s.library_toggle(item("tt0000003", 0), 30);
        s.progress_save(vec![progress("tt0000003", "kitsu:5:1", 0, 500.0)], 31);
        s.library.insert("tt0000002".into(), item("tt0000002", 5));
        s.link_anime(link(1, "tt0000002", Some(5), 40));
        assert_eq!(s.progress["kitsu:5:1"].meta_id, "tt0000002");
        assert!(s.library.contains_key("tt0000003"));
        for fix in [true, false] {
            let mut s = s.clone();
            if fix {
                s.link_anime(link(1, "tt0000003", Some(5), 50));
            } else {
                // Played as `kitsu:5` until the title search finds the series again and links it.
                s.unlink_anime(1, 50);
                assert_eq!(s.progress["kitsu:5:1"].meta_id, "kitsu:5");
                s.link_anime(link(1, "tt0000003", Some(5), 60));
            }
            assert!(s.library.contains_key("tt0000003") && s.library.contains_key("tt0000002"));
            assert_eq!(s.progress["kitsu:5:1"].meta_id, "tt0000003");
        }
    }

    #[test]
    fn a_title_video_id_names_the_title_it_was_played_under() {
        assert_eq!(video_title("tt0000001:1:2"), "tt0000001");
        assert_eq!(video_title("tt0000001"), "tt0000001");
        assert_eq!(video_title("kitsu:5:3"), "kitsu:5");
        assert_eq!(video_title("kitsu:5"), "kitsu:5");
    }

    #[test]
    fn history_and_continue_watching_filter_and_order() {
        let mut s = Space::default();
        s.progress.insert("a".into(), progress("tt1", "a", 10, 990.0)); // finished
        s.progress.insert("b".into(), progress("tt2", "b", 20, 500.0)); // under way
        s.progress.insert("c".into(), progress("tt3", "c", 30, 5.0)); // barely started
        let cw: Vec<_> = s.continue_watching(0.92).into_iter().map(|p| p.video_id).collect();
        assert_eq!(cw, ["b"]);
        let h: Vec<_> = s.watch_history(0.92).into_iter().map(|p| p.video_id).collect();
        assert_eq!(h, ["b", "a"]);
    }

    #[test]
    fn alias_cache_refreshes_on_direct_links_mutation_and_prunes_finished_streams() {
        let mut s = Space::default();
        s.links.insert(1, link(1, "tt0000001", Some(10), 1));
        assert_eq!(s.aliases().canonical("kitsu:10"), "tt0000001");
        // Direct pub-field mutation must not observe stale cached aliases.
        s.links.insert(1, link(1, "tt0000002", Some(10), 2));
        assert_eq!(s.aliases().canonical("kitsu:10"), "tt0000002");

        let mut p_done = progress("tt0000001", "tt0000001:1:1", 10, 960.0);
        p_done.stream = Some(polar_addon::Stream { url: Some("https://media.example.com/a.mkv".into()), ..Default::default() });
        let mut p_mid = progress("tt0000001", "tt0000001:1:2", 20, 400.0);
        p_mid.stream = Some(polar_addon::Stream { url: Some("https://media.example.com/b.mkv".into()), ..Default::default() });
        s.progress.insert(p_done.video_id.clone(), p_done);
        s.progress.insert(p_mid.video_id.clone(), p_mid);
        assert_eq!(s.prune_finished_streams(0.92), 1);
        assert!(s.progress["tt0000001:1:1"].stream.is_none());
        assert!(s.progress["tt0000001:1:2"].stream.is_some());
    }
}
