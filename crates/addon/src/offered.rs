//! URLs an addon offered, so a command that fetches by URL for the web view
//! (subtitles) fetches only those and can't be pointed at the LAN or this
//! machine by the page.

use std::collections::HashSet;
use std::sync::{PoisonError, RwLock};

/// Upper bound on tracked subtitle URLs across two generational buckets so old URLs rotate
/// out smoothly without ever cliff-evicting the currently playing video's subtitle list.
const MAX: usize = 4096;
const HALF_MAX: usize = MAX / 2;

#[derive(Default)]
struct Generations {
    current: HashSet<String>,
    previous: HashSet<String>,
}

#[derive(Default)]
pub struct Offered {
    urls: RwLock<Generations>,
}

impl Offered {
    pub fn offer<'a>(&self, urls: impl IntoIterator<Item = &'a str>) {
        let mut g = self.urls.write().unwrap_or_else(PoisonError::into_inner);
        for url in urls {
            if g.current.contains(url) {
                continue;
            }
            if g.current.len() >= HALF_MAX {
                let Generations { current, previous } = &mut *g;
                std::mem::swap(previous, current);
                current.clear();
            }
            g.current.insert(url.to_owned());
        }
    }

    pub fn was_offered(&self, url: &str) -> bool {
        let g = self.urls.read().unwrap_or_else(PoisonError::into_inner);
        g.current.contains(url) || g.previous.contains(url)
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        let g = self.urls.read().unwrap_or_else(PoisonError::into_inner);
        g.current.len() + g.previous.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_was_offered() {
        let offered = Offered::default();
        offered.offer(["https://subs.example/a.srt"]);
        assert!(offered.was_offered("https://subs.example/a.srt"));
        assert!(!offered.was_offered("http://127.0.0.1:8080/admin"));
        assert!(!offered.was_offered("https://subs.example/a.srt?x"));
    }

    #[test]
    fn stays_bounded() {
        let offered = Offered::default();
        let urls: Vec<String> = (0..MAX + 10).map(|i| format!("https://s/{i}")).collect();
        offered.offer(urls.iter().map(String::as_str));
        assert!(offered.len() <= MAX);
        assert!(offered.was_offered(&urls[MAX + 9]));
        // Recent entries from the previous generation survive rotation (no cliff eviction).
        assert!(offered.was_offered(&urls[MAX - 1]));
    }
}
