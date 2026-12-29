//! Read-only, local JSONL catalogs for the standalone server. Only row numbers
//! are repeated across shelves. Ranking and title folding happen at load time.

mod input;

use std::collections::{HashMap, VecDeque};
use std::fs::File;
use std::io::{BufRead, BufReader, Read};
use std::path::Path;

use polar_addon::{Meta, MetaPreview};

use crate::{curate, is_valid_imdb_id, CANONICAL_GENRES, CATALOGS, MAX_SKIP, PAGE_SIZE};

const PAGE: usize = PAGE_SIZE as usize;
const MAX_LINE: u64 = 8 * 1024 * 1024;

/// One local catalog, shared by every request until the operator reloads it.
#[derive(Default)]
pub struct Snapshot {
    titles: Vec<Meta>,
    by_id: HashMap<String, usize>,
    by_genre: HashMap<String, Vec<usize>>,
    search_keys: Vec<String>,
    movies: HashMap<&'static str, Shelf>,
    series: HashMap<&'static str, Shelf>,
}

impl Snapshot {
    /// Accepts Smart Search catalog_v2 rows and flattened polar_addon::Meta
    /// objects in the same file. The first valid row for each IMDb id wins.
    pub fn load(path: &Path) -> Result<Self, String> {
        let file = File::open(path).map_err(|e| format!("cannot open catalog snapshot ({e})"))?;
        Self::read(BufReader::new(file), curate::today())
    }

    fn read(mut reader: impl BufRead, today: u64) -> Result<Self, String> {
        let mut snapshot = Self::default();
        let mut scores = Vec::new();
        let mut skipped = 0usize;
        let mut line = Vec::new();
        let io_error = |e| format!("cannot read catalog snapshot ({e})");
        loop {
            line.clear();
            let size = reader.by_ref().take(MAX_LINE + 1).read_until(b'\n', &mut line).map_err(io_error)?;
            if size == 0 {
                break;
            }
            if size as u64 > MAX_LINE {
                if !line.ends_with(b"\n") {
                    reader.skip_until(b'\n').map_err(io_error)?;
                }
                skipped += 1;
                continue;
            }
            let bytes = line.trim_ascii();
            let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes).trim_ascii_start();
            if bytes.is_empty() {
                continue;
            }
            let Some((meta, score)) = input::parse(bytes, today) else {
                skipped += 1;
                continue;
            };
            if snapshot.by_id.contains_key(&meta.preview.id) {
                skipped += 1;
                continue;
            }
            let index = snapshot.len();
            snapshot.by_id.insert(meta.preview.id.clone(), index);
            for label in &meta.preview.genres {
                snapshot.by_genre.entry(input::fold(label)).or_default().push(index);
            }
            snapshot.search_keys.push(search_key(&meta));
            snapshot.titles.push(meta);
            scores.push(score);
        }
        if snapshot.is_empty() {
            return Err(format!("catalog snapshot contains no valid IMDb movie or series records ({skipped} skipped)"));
        }
        if skipped > 0 {
            tracing::warn!(skipped, "ignored invalid, duplicate or oversized catalog records");
        }
        for id in CATALOGS.iter().map(|&(id, _)| id).chain(["short", "crossovers", "timecapsule"]) {
            snapshot.movies.insert(id, Shelf::rank(id, "movie", &snapshot.titles, &scores));
            snapshot.series.insert(id, Shelf::rank(id, "series", &snapshot.titles, &scores));
        }
        Ok(snapshot)
    }

    pub fn len(&self) -> usize {
        self.titles.len()
    }

    pub fn is_empty(&self) -> bool {
        self.titles.is_empty()
    }

    pub fn titles(&self) -> impl Iterator<Item = &Meta> {
        self.titles.iter()
    }

    pub fn meta(&self, ty: &str, id: &str) -> Option<Meta> {
        self.get(ty, id).cloned()
    }

    pub fn get(&self, ty: &str, id: &str) -> Option<&Meta> {
        if !is_valid_imdb_id(id) {
            return None;
        }
        let meta = &self.titles[*self.by_id.get(id)?];
        (meta.preview.ty == ty).then_some(meta)
    }

    /// Search is global within the requested type, as on the live backend.
    /// Apply genre and search before counting the exact skip offset.
    pub fn catalog(
        &self,
        ty: &str,
        id: &str,
        skip: u32,
        genre: Option<&str>,
        search: Option<&str>,
    ) -> Vec<MetaPreview> {
        if skip > MAX_SKIP || genre.is_some_and(|s| s.len() > 128) || search.is_some_and(|s| s.len() > 256) {
            return Vec::new();
        }
        let shelves = match ty {
            "movie" => &self.movies,
            "series" => &self.series,
            _ => return Vec::new(),
        };
        // Row numbers are appended in ascending order. Membership checks
        // avoid touching full metadata even for rare genre/decade pairs.
        let members = match genre.map(str::trim).filter(|s| !s.is_empty()) {
            Some(g) => {
                let Some(rows) = self.by_genre.get(&input::genre_key(g)) else { return Vec::new() };
                Some(rows)
            }
            None => None,
        };
        let matches = |i| members.is_none_or(|rows| rows.binary_search(&i).is_ok());
        let skip = skip as usize;
        let indices = if let Some(q) = search {
            let query = input::fold(q);
            if query.is_empty() {
                return Vec::new();
            }
            let Some(Shelf::Ordered(popular)) = shelves.get("popular") else { return Vec::new() };
            self.search(popular, &query, skip, matches)
        } else {
            let Some(shelf) = shelves.get(id) else { return Vec::new() };
            shelf.page(skip, matches, curate::today())
        };
        indices.into_iter().map(|i| self.titles[i].preview.clone()).collect()
    }

    fn search(&self, popular: &[usize], query: &str, skip: usize, matches: impl Fn(usize) -> bool) -> Vec<usize> {
        // Keep only the reachable prefix of each relevance tier. Popularity
        // breaks ties, so neither a heap nor a full match sort is necessary.
        let mut tiers: [Vec<usize>; 4] = Default::default();
        let limit = skip + PAGE;
        for &i in popular {
            if !matches(i) {
                continue;
            }
            let Some(tier) = relevance(&self.search_keys[i], query) else { continue };
            if tiers[tier].len() < limit {
                tiers[tier].push(i);
            }
            if tiers[0].len() == limit {
                break;
            }
        }
        tiers.into_iter().flatten().skip(skip).take(PAGE).collect()
    }
}

// Each line is a separate name. No query can contain a newline after folding.
fn relevance(key: &str, query: &str) -> Option<usize> {
    key.match_indices(query)
        .map(|(at, _)| {
            let prefix = &key[..at];
            let suffix = &key[at + query.len()..];
            if prefix.is_empty() || prefix.ends_with('\n') {
                if suffix.is_empty() || suffix.starts_with('\n') {
                    0
                } else {
                    1
                }
            } else if prefix.ends_with(' ') {
                2
            } else {
                3
            }
        })
        .min()
}

fn search_key(meta: &Meta) -> String {
    let mut key = input::fold(&meta.preview.name);
    for alias in meta.details.original_title.iter().chain(&meta.details.other_titles) {
        key.push('\n');
        key.push_str(&input::fold(alias));
    }
    key
}

/// Reach, views, quality and freshness are unit-scale ranking estimates.
/// They never become displayed IMDb ratings.
struct Signals {
    year: Option<i32>,
    released: Option<u64>,
    minutes: Option<u32>,
    reach: f64,
    views: f64,
    quality: f64,
    gem: bool,
    freshness: f64,
}

impl Signals {
    fn score(&self, id: &str, preview: &MetaPreview) -> Option<f64> {
        let popular = 0.70 * self.reach + 0.20 * self.views + 0.10 * self.quality;
        let favorite = 0.65 * self.quality + 0.35 * popular;
        let short_limit = if preview.ty == "movie" { 100 } else { 30 };
        match id {
            "trending" => Some(0.55 * self.views + 0.30 * self.freshness + 0.15 * popular),
            "popular" => Some(popular),
            "top_rated" if self.quality > 0.0 => Some(self.quality + 0.02 * popular),
            "new" => Some(self.released? as f64 + popular),
            "gems" if self.gem => Some(self.quality - 0.30 * popular),
            "classics" if self.year? < 2010 => Some(favorite),
            "short" if self.minutes? <= short_limit => Some(favorite),
            "crossovers" if preview.genres.len() >= 2 => Some(favorite + 0.05 * preview.genres.len().min(4) as f64),
            "timecapsule" if self.year.is_some() => Some(favorite),
            _ => None,
        }
    }
}

enum Shelf {
    Ordered(Vec<usize>),
    Mixed(Vec<Vec<usize>>),
}

impl Shelf {
    fn rank(id: &str, ty: &str, titles: &[Meta], signals: &[Signals]) -> Self {
        let mut ranked: Vec<_> = titles
            .iter()
            .zip(signals)
            .enumerate()
            .filter(|(_, (m, _))| m.preview.ty == ty)
            .filter_map(|(i, (m, s))| Some((i, s.score(id, &m.preview)?)))
            .collect();
        ranked.sort_unstable_by(|&(a, x), &(b, y)| {
            y.total_cmp(&x).then_with(|| titles[a].preview.id.cmp(&titles[b].preview.id))
        });
        if matches!(id, "popular" | "trending" | "new" | "top_rated") {
            return Self::Ordered(ranked.into_iter().map(|(i, _)| i).collect());
        }
        // Keep groups in order of their best result. A title gets one slot
        // even when it matches multiple genres.
        let mut groups: Vec<Vec<usize>> = Vec::new();
        let mut slots = HashMap::new();
        for (i, _) in ranked {
            let key = if id == "timecapsule" {
                signals[i].year.unwrap_or_default() as usize / 10
            } else {
                let first = titles[i].preview.genres.first().map(String::as_str);
                CANONICAL_GENRES.iter().position(|g| Some(*g) == first).unwrap_or(CANONICAL_GENRES.len())
            };
            let slot = slots.entry(key).or_insert_with(|| {
                groups.push(Vec::new());
                groups.len() - 1
            });
            groups[*slot].push(i);
        }
        Self::Mixed(groups)
    }

    fn page(&self, skip: usize, matches: impl Fn(usize) -> bool, day: u64) -> Vec<usize> {
        match self {
            Self::Ordered(rows) => rows.iter().copied().filter(|&i| matches(i)).skip(skip).take(PAGE).collect(),
            Self::Mixed(groups) => {
                // Rotate small bands of similarly ranked titles daily, then
                // interleave after filtering so even narrow genres span eras.
                let mut queues: VecDeque<_> = groups
                    .iter()
                    .map(|group| {
                        group
                            .chunks(6)
                            .flat_map(|band| {
                                let offset = if band.len() == 6 { day as usize % 6 } else { 0 };
                                band[offset..].iter().chain(&band[..offset])
                            })
                            .copied()
                            .filter(|&i| matches(i))
                    })
                    .collect();
                std::iter::from_fn(|| loop {
                    let mut group = queues.pop_front()?;
                    if let Some(i) = group.next() {
                        queues.push_back(group);
                        return Some(i);
                    }
                })
                .skip(skip)
                .take(PAGE)
                .collect()
            }
        }
    }
}

#[cfg(test)]
mod tests;
