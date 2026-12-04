//! The local half of account sync: what changed since the last push, and
//! merging what was pulled. Knows nothing about the server.
//!
//! Conflicts resolve last-write-wins per record on the client timestamps:
//! a library item's last change or removal time, a progress row's
//! `updated_at`, an anime link's `updated_at`.

use std::collections::{BTreeSet, HashMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::identity::{is_imdb, AnimeLink};
use crate::space::{Dirty, LibraryItem, Progress, Space};

/// A library record as it travels over sync: present or a removal.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncLibraryItem {
    pub id: String,
    #[serde(rename = "type")]
    pub ty: String,
    pub name: String,
    pub poster: Option<String>,
    pub added_at: u64,
    pub deleted: bool,
    pub updated_at: u64,
}

impl SyncLibraryItem {
    pub fn present(i: &LibraryItem) -> Self {
        Self {
            id: i.id.clone(),
            ty: i.ty.clone(),
            name: i.name.clone(),
            poster: i.poster.clone(),
            added_at: i.added_at,
            deleted: false,
            updated_at: i.changed_at(),
        }
    }

    pub fn removal(id: &str, at: u64) -> Self {
        Self {
            id: id.to_owned(),
            ty: String::new(),
            name: String::new(),
            poster: None,
            added_at: at,
            deleted: true,
            updated_at: at,
        }
    }
}

#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Changes {
    pub library: Vec<SyncLibraryItem>,
    pub progress: Vec<Progress>,
    pub links: Vec<AnimeLink>,
}

/// What reached the server: each record's key and the time it carried, so a
/// record changed again meanwhile stays unpushed.
#[derive(Debug, Default, Clone, Deserialize)]
#[serde(default)]
pub struct Pushed {
    pub library: Vec<(String, u64)>,
    pub progress: Vec<(String, u64)>,
    pub links: Vec<(u32, u64)>,
}

impl Space {
    /// What changed here and hasn't reached the server yet.
    pub fn unpushed(&self) -> Changes {
        let Some(dirty) = &self.dirty else { return self.changes_since(self.pushed_at) };
        let library = dirty
            .library
            .iter()
            .filter_map(|id| match (self.library.get(id), self.removed.get(id)) {
                (Some(i), _) => Some(SyncLibraryItem::present(i)),
                (None, Some(&at)) => Some(SyncLibraryItem::removal(id, at)),
                (None, None) => None,
            })
            .collect();
        let progress = dirty.progress.iter().filter_map(|v| self.progress.get(v)).cloned().collect();
        let links = dirty.links.iter().filter_map(|a| self.links.get(a)).cloned().collect();
        Changes { library, progress, links }
    }

    /// The set of unpushed records, worked out from `pushed_at` the first time
    /// (stores written before it).
    pub(crate) fn dirty_mut(&mut self) -> &mut Dirty {
        if self.dirty.is_none() {
            let since = self.pushed_at;
            let mut library: BTreeSet<String> =
                self.library.values().filter(|i| i.changed_at() >= since).map(|i| i.id.clone()).collect();
            library.extend(self.removed.iter().filter(|(_, &at)| at >= since).map(|(id, _)| id.clone()));
            let progress =
                self.progress.values().filter(|p| p.updated_at >= since).map(|p| p.video_id.clone()).collect();
            let links = self.links.values().filter(|l| l.updated_at >= since).map(|l| l.anilist).collect();
            self.dirty = Some(Dirty { library, progress, links });
        }
        self.dirty.as_mut().expect("dirty initialized above")
    }

    /// These reached the server: no longer unpushed, unless changed again since.
    pub fn mark_pushed(&mut self, pushed: &Pushed) {
        self.dirty_mut();
        let Some(dirty) = self.dirty.as_mut() else { return };
        for (id, at) in &pushed.library {
            let now = self.library.get(id).map(LibraryItem::changed_at).or_else(|| self.removed.get(id).copied());
            if now.is_none_or(|now| now == *at) {
                dirty.library.remove(id);
            }
        }
        for (v, at) in &pushed.progress {
            if self.progress.get(v).is_none_or(|p| p.updated_at == *at) {
                dirty.progress.remove(v);
            }
        }
        for (a, at) in &pushed.links {
            if self.links.get(a).is_none_or(|l| l.updated_at == *at) {
                dirty.links.remove(a);
            }
        }
    }

    /// Everything here still has to reach the server (copied in at first sign-in).
    pub fn mark_all_unpushed(&mut self) {
        self.dirty = Some(Dirty {
            library: self.library.keys().chain(self.removed.keys()).cloned().collect(),
            progress: self.progress.keys().cloned().collect(),
            links: self.links.keys().copied().collect(),
        });
    }

    /// Everything changed locally at or after `since` (ms).
    pub fn changes_since(&self, since: u64) -> Changes {
        let mut library: Vec<_> =
            self.library.values().filter(|i| i.changed_at() >= since).map(SyncLibraryItem::present).collect();
        library.extend(
            self.removed.iter().filter(|(_, &at)| at >= since).map(|(id, &at)| SyncLibraryItem::removal(id, at)),
        );
        let progress = self.progress.values().filter(|p| p.updated_at >= since).cloned().collect();
        let links = self.links.values().filter(|l| l.updated_at >= since).cloned().collect();
        Changes { library, progress, links }
    }

    /// Copies another space's library, history and links in (first sign-in
    /// on a device that was used signed out).
    pub fn import(&mut self, other: &Space) -> bool {
        let library = other.library.values().map(SyncLibraryItem::present).collect();
        let progress = other.progress.values().cloned().collect();
        let links = other.links.values().cloned().collect();
        self.merge(Changes { library, progress, links })
    }

    /// Merges changes pulled from the server. Links go first, so rows
    /// arriving under an alias land on their canonical id. Returns whether
    /// anything changed.
    pub fn merge(&mut self, changes: Changes) -> bool {
        // Before anything pulled moves a time past `pushed_at` (stores from before `dirty`).
        self.dirty_mut();
        let mut changed = false;
        let mut new_links = false;
        let mut displaced = Vec::new();
        for link in changes.links {
            if !link.is_valid() {
                continue;
            }
            if self.links.get(&link.anilist).is_some_and(|l| l.updated_at >= link.updated_at) {
                continue;
            }
            if let Some(old) = self.insert_link_raw(link) {
                displaced.push(old);
            }
            new_links = true;
        }
        if !displaced.is_empty() {
            self.unkey_many(&displaced);
        }
        // Only index local progress display metadata for the specific meta_ids pulled without names,
        // avoiding cloning metadata for the entire watch history on incremental pulls.
        let mut needed: HashSet<&str> = HashSet::new();
        for i in &changes.library {
            if !i.deleted && i.name.is_empty() && !self.library.get(&i.id).is_some_and(|l| !l.name.is_empty()) {
                needed.insert(i.id.as_str());
            }
        }
        for p in &changes.progress {
            if p.name.is_empty() && !self.progress.contains_key(&p.video_id) {
                needed.insert(p.meta_id.as_str());
            }
        }
        let mut prog_display: HashMap<String, (String, Option<String>, Option<String>)> =
            HashMap::with_capacity(needed.len());
        if !needed.is_empty() {
            for p in self.progress.values() {
                if !p.name.is_empty() && needed.contains(p.meta_id.as_str()) && !prog_display.contains_key(&p.meta_id) {
                    prog_display.insert(p.meta_id.clone(), (p.name.clone(), p.poster.clone(), p.background.clone()));
                    if prog_display.len() == needed.len() {
                        break;
                    }
                }
            }
        }
        drop(needed);

        let mut saw_non_imdb = false;
        for item in changes.library {
            let local =
                self.library.get(&item.id).map(LibraryItem::changed_at).max(self.removed.get(&item.id).copied());
            if local.is_some_and(|l| item.updated_at <= l) {
                continue;
            }
            changed = true;
            if item.deleted {
                self.library.remove(&item.id);
                self.removed.insert(item.id, item.updated_at);
            } else {
                if !is_imdb(&item.id) {
                    saw_non_imdb = true;
                }
                self.removed.remove(&item.id);
                let updated_at = if item.updated_at > item.added_at { item.updated_at } else { 0 };
                // The account keeps no names or pictures: keep what this device knows.
                let (name, poster) = if item.name.is_empty() {
                    self.library
                        .get(&item.id)
                        .filter(|i| !i.name.is_empty())
                        .map(|i| (i.name.clone(), i.poster.clone()))
                        .or_else(|| prog_display.get(&item.id).map(|(n, p, _)| (n.clone(), p.clone())))
                        .unwrap_or_default()
                } else {
                    (item.name, item.poster)
                };
                self.library.insert(
                    item.id.clone(),
                    LibraryItem { id: item.id, ty: item.ty, name, poster, added_at: item.added_at, updated_at },
                );
            }
        }
        for mut p in changes.progress {
            let local = self.progress.get(&p.video_id);
            if local.is_some_and(|l| l.updated_at >= p.updated_at) {
                continue;
            }
            if !is_imdb(&p.meta_id) {
                saw_non_imdb = true;
            }
            // The source isn't synced (its URL is large and often expires),
            // so keep this device's own for resuming.
            if p.stream.is_none() {
                p.stream = local.and_then(|l| l.stream.clone());
            }
            // Nor names or pictures: this video's own, else the title's from elsewhere on this device.
            if p.name.is_empty() {
                if let Some(l) = local {
                    p.name = l.name.clone();
                    p.poster = l.poster.clone();
                    p.background = l.background.clone();
                    p.episode_title = l.episode_title.clone();
                } else if let Some((name, poster, background)) = prog_display.get(&p.meta_id) {
                    p.name = name.clone();
                    p.poster = poster.clone();
                    p.background = background.clone();
                } else if let Some(i) = self.library.get(&p.meta_id).filter(|i| !i.name.is_empty()) {
                    p.name = i.name.clone();
                    p.poster = i.poster.clone();
                }
            } else if !prog_display.contains_key(&p.meta_id) {
                prog_display.insert(p.meta_id.clone(), (p.name.clone(), p.poster.clone(), p.background.clone()));
            }
            changed = true;
            self.progress.insert(p.video_id.clone(), p);
        }
        if new_links || (changed && saw_non_imdb && !self.links.is_empty()) {
            self.rekey();
        }
        changed || new_links
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::space::tests::{item, link, progress, put_lib, put_prog};

    fn sync_item(id: &str, at: u64, deleted: bool) -> SyncLibraryItem {
        SyncLibraryItem { deleted, ..SyncLibraryItem::present(&item(id, at)) }
    }
    fn pull(s: &mut Space, library: Vec<SyncLibraryItem>, progress: Vec<Progress>) -> bool {
        s.merge(Changes { library, progress, links: vec![] })
    }
    fn pushed(c: &Changes) -> Pushed {
        Pushed {
            library: c.library.iter().map(|i| (i.id.clone(), i.updated_at)).collect(),
            progress: c.progress.iter().map(|p| (p.video_id.clone(), p.updated_at)).collect(),
            links: c.links.iter().map(|l| (l.anilist, l.updated_at)).collect(),
        }
    }

    #[test]
    fn merge_conflict_resolution_streams_and_display_preservation() {
        let mut s = Space::default();
        assert!(pull(&mut s, vec![sync_item("a", 10, false)], vec![]) && s.library.contains_key("a"));
        assert!(
            pull(&mut s, vec![sync_item("a", 20, true)], vec![])
                && !s.library.contains_key("a")
                && s.removed.get("a") == Some(&20)
        );

        let mut s = Space::default();
        pull(&mut s, vec![sync_item("a", 30, false)], vec![progress("tt1", "v", 50, 40.0)]);
        assert!(!pull(&mut s, vec![sync_item("a", 20, true)], vec![progress("tt1", "v", 40, 5.0)]));
        assert!(s.library.contains_key("a") && s.progress["v"].position == 40.0);

        let mut s = Space::default();
        s.removed.insert("a".into(), 50);
        assert!(!pull(&mut s, vec![sync_item("a", 40, false)], vec![]) && !s.library.contains_key("a"));

        let mut s = Space::default();
        let mut local = progress("tt1", "v", 10, 5.0);
        local.stream = Some(serde_json::from_str(r#"{"url":"https://example.com/a.mkv"}"#).unwrap());
        pull(&mut s, vec![], vec![local]);
        assert!(pull(&mut s, vec![], vec![progress("tt1", "v", 20, 30.0)]));
        assert!(s.progress["v"].position == 30.0 && s.progress["v"].stream.is_some());

        let mut s = Space::default();
        let mine =
            LibraryItem { name: "One".into(), poster: Some("https://example.com/p.jpg".into()), ..item("tt1", 10) };
        let watched = Progress {
            name: "One".into(),
            background: Some("https://example.com/b.jpg".into()),
            episode_title: Some("Pilot".into()),
            ..progress("tt1", "tt1:1:1", 10, 5.0)
        };
        pull(&mut s, vec![SyncLibraryItem::present(&mine)], vec![watched]);
        let bare = SyncLibraryItem { name: String::new(), poster: None, ..sync_item("tt1", 20, false) };
        let same = Progress { name: String::new(), ..progress("tt1", "tt1:1:1", 20, 9.0) };
        let next = Progress { name: String::new(), ..progress("tt1", "tt1:1:2", 21, 1.0) };
        let unknown = Progress { name: String::new(), ..progress("tt2", "tt2", 21, 1.0) };
        assert!(pull(&mut s, vec![bare], vec![same, next, unknown]));
        assert_eq!(
            (s.library["tt1"].name.as_str(), s.library["tt1"].poster.as_deref()),
            ("One", Some("https://example.com/p.jpg"))
        );
        assert_eq!(
            (s.progress["tt1:1:1"].episode_title.as_deref(), s.progress["tt1:1:1"].position),
            (Some("Pilot"), 9.0)
        );
        assert_eq!(
            (
                s.progress["tt1:1:2"].name.as_str(),
                s.progress["tt1:1:2"].background.as_deref(),
                &s.progress["tt1:1:2"].episode_title
            ),
            ("One", Some("https://example.com/b.jpg"), &None)
        );
        assert_eq!(s.progress["tt2"].name, "");
    }

    #[test]
    fn dirty_tracking_clocks_legacy_stores_and_link_convergence() {
        let mut s = Space { dirty: Some(Dirty::default()), ..Space::default() };
        pull(&mut s, vec![sync_item("a", 10, false)], vec![progress("tt1", "tt1", 20, 100.0)]);
        let c = s.unpushed();
        assert!(c.library.is_empty() && c.progress.is_empty());

        let mut s = Space::default();
        s.library_toggle(item("a", 0), 10);
        s.progress_save(vec![progress("tt1", "tt1", 0, 100.0)], 10);
        let sent = s.unpushed();
        assert_eq!((sent.library.len(), sent.progress.len()), (1, 1));
        s.progress_save(vec![progress("tt1", "tt1", 0, 200.0)], 11);
        s.mark_pushed(&pushed(&sent));
        let left = s.unpushed();
        assert!(left.library.is_empty() && left.progress.len() == 1 && left.progress[0].position == 200.0);

        let mut s = Space::default();
        s.progress_save(vec![progress("tt1", "tt1", 0, 100.0)], 1_000);
        s.mark_pushed(&pushed(&s.unpushed()));
        s.progress_save(vec![progress("tt2", "tt2", 0, 100.0)], 500);
        assert_eq!(s.unpushed().progress.len(), 1);

        let mut s = Space::default();
        put_lib(&mut s, "old", 10);
        put_lib(&mut s, "new", 60);
        s.pushed_at = 50;
        assert_eq!(s.unpushed().library.len(), 1);
        pull(&mut s, vec![sync_item("pulled", 70, false)], vec![]);
        assert_eq!(s.unpushed().library.iter().map(|i| i.id.as_str()).collect::<Vec<_>>(), ["new"]);

        let mut s = Space::default();
        s.library_toggle(item("a", 0), 10);
        s.mark_pushed(&pushed(&s.unpushed()));
        s.library_toggle(item("a", 0), 20);
        assert!(s.unpushed().library[0].deleted && s.unpushed().library[0].updated_at == 20);
        s.library_toggle(item("b", 0), 30);
        let mut profile = Space::default();
        profile.import(&s);
        profile.mark_all_unpushed();
        assert_eq!(profile.unpushed().library.len(), 1);

        let mut s = Space::default();
        put_lib(&mut s, "kitsu:5", 10);
        s.pushed_at = 50;
        s.link_anime(link(1, "tt9", Some(5), 70));
        let c = s.unpushed();
        let mut lib: Vec<_> = c.library.iter().map(|i| (i.id.as_str(), i.deleted, i.updated_at)).collect();
        lib.sort();
        assert_eq!((c.links.len(), lib), (1, vec![("kitsu:5", true, 70), ("tt9", false, 70)]));

        let mut s = Space::default();
        s.link_anime(link(1, "tt9", Some(5), 1));
        pull(&mut s, vec![sync_item("kitsu:5", 10, false)], vec![progress("kitsu:5", "kitsu:5:2", 10, 100.0)]);
        assert!(
            s.library.contains_key("tt9")
                && !s.library.contains_key("kitsu:5")
                && s.progress["kitsu:5:2"].meta_id == "tt9"
        );

        let mut a = Space::default();
        put_lib(&mut a, "kitsu:5", 10);
        put_prog(&mut a, "kitsu:5", "kitsu:5:1", 10, 100.0);
        let mut b = a.clone();
        a.link_anime(link(1, "tt9", Some(5), 30));
        assert!(b.merge(a.changes_since(20)));
        assert_eq!((&a.library, &a.removed, b.progress["kitsu:5:1"].meta_id.as_str()), (&b.library, &b.removed, "tt9"));
        assert!(!a.merge(b.changes_since(20)));

        let mut a = Space::default();
        put_lib(&mut a, "kitsu:5", 10);
        put_prog(&mut a, "kitsu:5", "kitsu:5:1", 10, 100.0);
        put_lib(&mut a, "tt9", 5);
        let mut b = a.clone();
        a.link_anime(link(1, "tt9", Some(5), 30));
        b.merge(a.changes_since(20));
        assert_eq!(b.progress["kitsu:5:1"].meta_id, "tt9");
        assert!(a.unlink_anime(1, 40));
        let removal = a.changes_since(35);
        assert!(removal.links.iter().any(|l| l.anilist == 1 && l.removed));
        assert!(b.merge(removal) && b.links[&1].removed && b.progress["kitsu:5:1"].meta_id == "kitsu:5");
        assert_eq!((&a.library, &a.removed), (&b.library, &b.removed));
        assert!(b.library.contains_key("kitsu:5") && b.library.contains_key("tt9") && !a.merge(b.changes_since(35)));

        let mut local = Space::default();
        put_lib(&mut local, "tt9", 10);
        local.link_anime(link(1, "tt9", Some(5), 1));
        let mut profile = Space::default();
        put_lib(&mut profile, "kitsu:5", 5);
        assert!(profile.import(&local) && profile.library.len() == 1 && profile.library["tt9"].added_at == 5);
    }
}
