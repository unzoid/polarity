//! Finds titles by what somebody remembers or wants of them. All of it happens on this computer, with a
//! list that is fetched once a week.

use crate::catalog::Catalog;
use crate::title::Title;
use polar_addon::MetaPreview;
use polar_app::AppCore;
use polar_index::{SmartIntent, SmartSearchRequest, should_lead_with_smart};
use std::sync::{Arc, Mutex, OnceLock, PoisonError, Weak};
use std::time::{Duration, Instant};

const MOST: usize = 30;
const DESCRIBED_CAP: usize = 32;
const DESCRIBED_TTL: Duration = Duration::from_secs(60 * 60);

struct DescribedEntry {
    core: Weak<AppCore>,
    words: String,
    at: Instant,
    titles: Vec<Title>,
}

fn described_cache() -> &'static Mutex<Vec<DescribedEntry>> {
    static CACHE: OnceLock<Mutex<Vec<DescribedEntry>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(Vec::new()))
}

/// Whether `words` rather describe something than name it, when these are the names that were found.
pub fn describes<'a>(words: &str, movies: impl Iterator<Item = &'a str>, shows: impl Iterator<Item = &'a str>) -> bool {
    if is_like(words) {
        return true;
    }
    let named = |name: &str| MetaPreview { name: name.to_owned(), ..MetaPreview::default() };
    should_lead_with_smart(words, &movies.map(named).collect::<Vec<_>>(), &shows.map(named).collect::<Vec<_>>())
}

/// Whether the words ask for more of the kind of a title, as in `like: heat`.
pub fn is_like(words: &str) -> bool {
    words.trim_start().get(..5).is_some_and(|start| start.eq_ignore_ascii_case("like:"))
}

impl Catalog {
    /// Fetches the list if it is not here or old.
    pub async fn learn_to_describe(&self) {
        self.learned.get_or_init(|| self.core.smart_search.warm()).await;
    }

    /// What fits `words`, the best first. Nothing if they are the name of something.
    pub(crate) async fn described(&self, words: &str) -> Vec<Title> {
        let core_weak = Arc::downgrade(&self.core);
        {
            let mut cache = described_cache().lock().unwrap_or_else(PoisonError::into_inner);
            cache.retain(|entry| entry.core.strong_count() > 0 && entry.at.elapsed() < DESCRIBED_TTL);
            if let Some(pos) = cache.iter().position(|entry| entry.core.ptr_eq(&core_weak) && entry.words == words) {
                let entry = cache.remove(pos);
                let titles = entry.titles.clone();
                cache.push(entry);
                return titles;
            }
        }
        if self.core.smart_search.count().await == 0 {
            self.learn_to_describe().await;
        }
        let found = self.core.smart_search_v2(&SmartSearchRequest::simple(words, MOST)).await;
        let titles: Vec<Title> = if matches!(found.intent, SmartIntent::ExactTitle { .. }) {
            Vec::new()
        } else {
            let title = |hit: &polar_index::SmartHit| Title {
                tmdb: hit.tmdb_id,
                anime: hit.media_type == "anime",
                ..Title::from_preview(hit.to_meta_preview())
            };
            found.hits.iter().map(title).collect()
        };
        {
            let mut cache = described_cache().lock().unwrap_or_else(PoisonError::into_inner);
            cache.retain(|entry| entry.core.strong_count() > 0 && entry.at.elapsed() < DESCRIBED_TTL);
            if let Some(pos) = cache.iter().position(|entry| entry.core.ptr_eq(&core_weak) && entry.words == words) {
                cache.remove(pos);
            }
            if cache.len() >= DESCRIBED_CAP {
                cache.remove(0);
            }
            cache.push(DescribedEntry {
                core: core_weak,
                words: words.to_owned(),
                at: Instant::now(),
                titles: titles.clone(),
            });
        }
        titles
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_that_was_found_is_no_description() {
        let is = |words: &str, movies: &[&str]| describes(words, movies.iter().copied(), std::iter::empty());
        assert!(!is("the matrix", &["The Matrix", "The Matrix Reloaded"]));
        assert!(!is("matr", &["Matrix"]));
        assert!(is("something funny with a heist from the nineties", &["Another film"]));
        assert!(is("films like nothing else", &[]));
        assert!(is("like: heat", &["Like Heat"]) && !is_like("likely"));
    }

    #[test]
    #[ignore = "fetches the list"]
    fn a_description_finds_something() {
        use crate::backend::Backend;
        use crate::folders::Folders;
        let root = std::env::temp_dir().join("polarity-smart");
        let backend = Backend::open(Folders::under(root), polar_app::ArcSecretStore::unavailable()).unwrap();
        for words in [
            "dune",
            "brekaing bad",
            "john",
            "space",
            "time loop movies",
            "cozy anime about cooking",
            "like interstellar but scary",
            "short comedies from the 90s",
            "tom hanks",
            "the bear",
            "war",
        ] {
            let at = std::time::Instant::now();
            let found = backend.runtime.block_on(backend.catalog.described(words));
            let names: Vec<_> =
                found.iter().take(6).map(|title| format!("{} ({:?} {})", title.name, title.year, title.id)).collect();
            println!("{words}: {} in {:?}: {}", found.len(), at.elapsed(), names.join(", "));
        }
    }
}
