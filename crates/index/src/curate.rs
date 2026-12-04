//! Turning raw upstream lists into shelves worth browsing.
//!
//! Cinemeta only really knows one ordering — what's popular on IMDb right now —
//! so every shelf built straight from it shows the same few dozen titles. Here
//! a wide pool of candidates (several pages, popularity order) is re-ranked per
//! shelf: popular-but-not-the-obvious, best rated, new, hidden gems, classics,
//! and "more like this". A small per-day jitter reshuffles near-ties so the
//! shelves change from day to day but hold still within one.

use std::time::{SystemTime, UNIX_EPOCH};

use polar_addon::MetaPreview;

/// Days since the Unix epoch (UTC). The rotation seed.
pub fn today() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() / 86_400).unwrap_or(0)
}

/// Civil date for a day number (Howard Hinnant's `civil_from_days`).
pub fn ymd(day: u64) -> (i32, u32, u32) {
    let z = day as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let y = (yoe + era * 400 + i64::from(m <= 2)) as i32;
    (y, m, d)
}

/// `YYYY-MM-DD` for a day number.
pub fn date(day: u64) -> String {
    let (y, m, d) = ymd(day);
    format!("{y:04}-{m:02}-{d:02}")
}

/// A stable pseudo-random number in `[0, 1)` for (day, key). FNV-1a.
pub fn noise(day: u64, key: &str) -> f64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in day.to_le_bytes().iter().chain(key.as_bytes()) {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    (h % 1_000_000) as f64 / 1_000_000.0
}

fn rating(m: &MetaPreview) -> Option<f64> {
    m.imdb_rating.as_deref()?.parse().ok().filter(|r: &f64| *r > 0.0)
}

fn year(m: &MetaPreview) -> Option<i32> {
    m.release_info.as_deref()?.get(..4)?.parse().ok()
}

/// 0..1, where 1 is a great rating. Unrated titles count as middling.
fn quality(m: &MetaPreview) -> f64 {
    rating(m).map_or(0.35, |r| ((r - 5.0) / 4.0).clamp(0.0, 1.0))
}

/// Drop repeats, keeping the first (most popular) occurrence.
pub fn dedupe(items: impl IntoIterator<Item = MetaPreview>) -> Vec<MetaPreview> {
    let mut seen = std::collections::HashSet::new();
    items.into_iter().filter(|m| seen.insert(m.id.clone())).collect()
}

/// Catalog ids built by re-ranking a popularity-ordered pool.
pub fn is_curated(id: &str) -> bool {
    matches!(id, "popular" | "top_rated" | "new" | "gems")
}

/// Rank `pool` (most popular first) for the shelf `id`.
pub fn curate(id: &str, pool: &[MetaPreview], day: u64) -> Vec<MetaPreview> {
    let n = pool.len().max(1) as f64;
    let inv_n = 1.0 / n;
    let this_year = ymd(day).0;
    let mut scored: Vec<(f64, &MetaPreview)> = Vec::with_capacity(pool.len().min(128));
    match id {
        "popular" => {
            for (rank, m) in pool.iter().enumerate().skip(15) {
                let r = rating(m);
                if r.is_some_and(|v| v < 6.0) {
                    continue;
                }
                let pop = 1.0 - rank as f64 * inv_n;
                let jitter = noise(day, &m.id) - 0.5;
                let q = r.map_or(0.35, |v| ((v - 5.0) / 4.0).clamp(0.0, 1.0));
                let recency = year(m).map_or(0.3, |y| (1.0 - f64::from(this_year - y) / 12.0).clamp(0.0, 1.0));
                scored.push((0.45 * pop + 0.35 * q + 0.35 * recency + 0.3 * jitter, m));
            }
        }
        "top_rated" => {
            for (rank, m) in pool.iter().enumerate() {
                let Some(r) = rating(m).filter(|r| *r >= 7.5) else { continue };
                let pop = 1.0 - rank as f64 * inv_n;
                let jitter = noise(day, &m.id) - 0.5;
                scored.push((r + 0.2 * pop + 0.15 * jitter, m));
            }
        }
        "new" => {
            let min_year = this_year - 1;
            for (rank, m) in pool.iter().enumerate() {
                if year(m).is_none_or(|y| y < min_year) {
                    continue;
                }
                let pop = 1.0 - rank as f64 * inv_n;
                let jitter = noise(day, &m.id) - 0.5;
                scored.push((pop + 0.25 * quality(m) + 0.25 * jitter, m));
            }
        }
        "gems" => {
            for m in pool.iter().skip(80) {
                let Some(r) = rating(m).filter(|r| (7.2..8.5).contains(r)) else { continue };
                let jitter = noise(day, &m.id) - 0.5;
                scored.push((r + 0.6 * jitter, m));
            }
        }
        _ => return Vec::new(),
    }
    scored.sort_unstable_by(|a, b| b.0.total_cmp(&a.0));
    scored.into_iter().map(|(_, m)| m.clone()).collect()
}

/// Genres whose pools feed one day's "Classics" (when no genre is asked for).
pub fn classic_genres(ty: &str, day: u64, count: usize) -> Vec<&'static str> {
    let mut genres: Vec<&'static str> = if ty == "series" {
        vec!["Drama", "Comedy", "Crime", "Sci-Fi", "Animation", "Mystery", "Fantasy", "Adventure"]
    } else {
        vec![
            "Crime",
            "Drama",
            "Comedy",
            "Sci-Fi",
            "Thriller",
            "Adventure",
            "Romance",
            "Western",
            "War",
            "Mystery",
            "Horror",
            "Animation",
            "Fantasy",
        ]
    };
    genres.sort_by(|a, b| noise(day, a).total_cmp(&noise(day, b)));
    genres.truncate(count);
    genres
}

/// Well-loved titles from before 2010, from genre pools (so they're titles
/// people still watch, not just old ones), rotating daily.
pub fn classics(lists: &[Vec<MetaPreview>], day: u64) -> Vec<MetaPreview> {
    let mut seen: std::collections::HashSet<&str> = std::collections::HashSet::new();
    let mut scored: Vec<(f64, &MetaPreview)> = Vec::new();
    for m in lists.iter().flatten() {
        if year(m).is_none_or(|y| y >= 2010) {
            continue;
        }
        let Some(r) = rating(m).filter(|r| (7.4..8.7).contains(r)) else { continue };
        if !seen.insert(m.id.as_str()) {
            continue;
        }
        scored.push((r + 0.7 * (noise(day, &m.id) - 0.5), m));
    }
    scored.sort_unstable_by(|a, b| b.0.total_cmp(&a.0));
    scored.into_iter().map(|(_, m)| m.clone()).collect()
}

/// "More like this" from popularity-ordered lists that know only names, genres,
/// ratings and plot summaries (Cinemeta): titles named after the seed first (its
/// sequels and spin-offs), then those whose summaries share its rarer words
/// ("emergency", "trauma") and its genres, nudged a little towards good ratings,
/// similar eras and popularity. Genres alone say little (most titles are dramas),
/// and a rating says nothing about likeness, so neither leads.
pub fn similar(seed: &MetaPreview, lists: &[Vec<MetaPreview>], day: u64) -> Vec<MetaPreview> {
    let want: Vec<&str> = seed.genres.iter().take(3).map(String::as_str).collect();
    let root = crate::similar::name_root(&seed.name);
    let seed_year = year(seed);

    // Deduplicate across pools first, keeping each title's best popularity rank (`pop` is the only
    // list-dependent score term). Avoids double-counting DF and re-scoring duplicates.
    let total_raw: usize = lists.iter().map(Vec::len).sum();
    let mut unique: Vec<(&MetaPreview, f64)> = Vec::with_capacity(total_raw.min(512));
    let mut id_to_idx: std::collections::HashMap<&str, usize> =
        std::collections::HashMap::with_capacity(total_raw.min(512));
    for list in lists {
        let inv_n = 1.0 / list.len().max(1) as f64;
        for (rank, m) in list.iter().enumerate() {
            if m.id == seed.id {
                continue;
            }
            let pop = 1.0 - rank as f64 * inv_n;
            match id_to_idx.entry(m.id.as_str()) {
                std::collections::hash_map::Entry::Occupied(e) => {
                    let slot = &mut unique[*e.get()];
                    if pop > slot.1 {
                        slot.1 = pop;
                    }
                }
                std::collections::hash_map::Entry::Vacant(e) => {
                    e.insert(unique.len());
                    unique.push((m, pop));
                }
            }
        }
    }

    // Build interned TF-IDF corpus in a single pass with zero per-title HashSets or HashMaps.
    let mut vocab: std::collections::HashMap<String, u32> = std::collections::HashMap::with_capacity(1024);
    let mut doc_freq: Vec<u32> = Vec::with_capacity(1024);
    let mut last_doc: Vec<u32> = Vec::with_capacity(1024);
    let mut all_ids: Vec<u32> = Vec::with_capacity(unique.len() * 16);
    let mut doc_ranges: Vec<(u32, u32)> = Vec::with_capacity(unique.len());
    let mut summaries = 0.0f64;

    let intern = |w: &str, doc_idx: u32, vocab: &mut std::collections::HashMap<String, u32>, doc_freq: &mut Vec<u32>, last_doc: &mut Vec<u32>| -> u32 {
        let id = if let Some(&id) = vocab.get(w) {
            id
        } else {
            let id = doc_freq.len() as u32;
            vocab.insert(w.to_owned(), id);
            doc_freq.push(0);
            last_doc.push(u32::MAX);
            id
        };
        if last_doc[id as usize] != doc_idx {
            last_doc[id as usize] = doc_idx;
            doc_freq[id as usize] += 1;
        }
        id
    };

    for (i, &(m, _)) in unique.iter().enumerate() {
        let start = all_ids.len() as u32;
        if let Some(desc) = m.description.as_deref() {
            for_each_summary_word(desc, |w| {
                let id = intern(w, i as u32, &mut vocab, &mut doc_freq, &mut last_doc);
                all_ids.push(id);
            });
        }
        let end = all_ids.len() as u32;
        if end > start {
            summaries += 1.0;
        }
        doc_ranges.push((start, end));
    }

    // Tokenize seed last into `seed_ids`.
    let seed_doc_idx = unique.len() as u32;
    let mut seed_ids: Vec<u32> = Vec::with_capacity(32);
    if let Some(desc) = seed.description.as_deref() {
        for_each_summary_word(desc, |w| {
            let id = intern(w, seed_doc_idx, &mut vocab, &mut doc_freq, &mut last_doc);
            seed_ids.push(id);
        });
    }
    if !seed_ids.is_empty() {
        summaries += 1.0;
    }

    // Precompute IDF table once for all vocabulary IDs.
    let idf_table: Vec<f64> = doc_freq
        .iter()
        .map(|&df| (summaries / f64::from(df.max(1))).ln().max(0.0))
        .collect();

    // Build dense lookup for seed term weights (O(1) array index during candidate cosine!).
    seed_ids.sort_unstable();
    let mut seed_weights: Vec<f64> = vec![0.0; doc_freq.len()];
    let mut seed_norm_sq = 0.0f64;
    let mut si = 0;
    while si < seed_ids.len() {
        let wid = seed_ids[si] as usize;
        let mut count = 1u32;
        while si + (count as usize) < seed_ids.len() && seed_ids[si + (count as usize)] as usize == wid {
            count += 1;
        }
        let w = idf_table[wid] * f64::from(count);
        seed_weights[wid] = w;
        seed_norm_sq += w * w;
        si += count as usize;
    }
    let seed_norm = seed_norm_sq.sqrt();

    let mut scored: Vec<(f64, &MetaPreview)> = Vec::with_capacity(unique.len() / 2);
    let mut tmp_ids: Vec<u32> = Vec::with_capacity(48);

    for (i, &(m, pop)) in unique.iter().enumerate() {
        let shared = m.genres.iter().filter(|g| want.iter().any(|w| w.eq_ignore_ascii_case(g))).count();
        if shared == 0 {
            continue;
        }
        let same_root = crate::similar::same_root(&root, &m.name);
        let passes_genres = !want.is_empty()
            && !(want.len() >= 2 && shared < 2 && want[0] != m.genres.first().map_or("", String::as_str));
        if !same_root && !passes_genres {
            continue;
        }

        let summary = if seed_norm == 0.0 {
            0.0
        } else {
            let (start, end) = doc_ranges[i];
            if start == end {
                0.0
            } else {
                tmp_ids.clear();
                tmp_ids.extend_from_slice(&all_ids[start as usize..end as usize]);
                tmp_ids.sort_unstable();
                let mut dot = 0.0f64;
                let mut nb_sq = 0.0f64;
                let mut j = 0;
                while j < tmp_ids.len() {
                    let wid = tmp_ids[j] as usize;
                    let mut count = 1u32;
                    while j + (count as usize) < tmp_ids.len() && tmp_ids[j + (count as usize)] as usize == wid {
                        count += 1;
                    }
                    let y = idf_table[wid] * f64::from(count);
                    nb_sq += y * y;
                    let x = seed_weights[wid];
                    if x > 0.0 {
                        dot += x * y;
                    }
                    j += count as usize;
                }
                if dot == 0.0 || nb_sq == 0.0 {
                    0.0
                } else {
                    dot / (seed_norm * nb_sq.sqrt())
                }
            }
        };

        // Named after the seed and about the same things, so not a namesake.
        let franchise = same_root && summary >= 0.08;
        if !franchise && !passes_genres {
            continue;
        }
        let overlap = if want.is_empty() { 0.0 } else { shared as f64 / want.len() as f64 };
        let era = match (seed_year, year(m)) {
            (Some(a), Some(b)) if (a - b).abs() <= 8 => 0.15,
            _ => 0.0,
        };
        let score = if franchise { 10.0 } else { 0.0 }
            + 3.0 * summary
            + 0.6 * overlap
            + 0.25 * quality(m)
            + 0.15 * pop
            + era
            + 0.1 * (noise(day, &m.id) - 0.5);
        scored.push((score, m));
    }
    scored.sort_unstable_by(|a, b| b.0.total_cmp(&a.0));
    scored.into_iter().map(|(_, m)| m.clone()).collect()
}

/// Words too common in summaries to say anything, beyond what short words and
/// rarity already leave out.
#[inline]
fn is_summary_stop(w: &str) -> bool {
    matches!(
        w,
        "about"
            | "after"
            | "their"
            | "there"
            | "these"
            | "they"
            | "this"
            | "that"
            | "with"
            | "when"
            | "where"
            | "while"
            | "which"
            | "what"
            | "from"
            | "into"
            | "must"
            | "find"
            | "finds"
            | "life"
            | "lives"
            | "world"
            | "story"
            | "becomes"
    )
}

/// Yields a summary's words (lowercased, ≥4 chars, plural "s" dropped) without heap allocation
/// for ASCII tokens ≤64 bytes.
fn for_each_summary_word(desc: &str, mut f: impl FnMut(&str)) {
    let mut stack_buf = [0u8; 64];
    for raw in desc.split(|c: char| !c.is_alphanumeric()) {
        if raw.len() < 4 {
            continue;
        }
        if raw.is_ascii() && raw.len() <= stack_buf.len() {
            let bytes = raw.as_bytes();
            let mut len = bytes.len();
            for (dst, &b) in stack_buf[..len].iter_mut().zip(bytes) {
                *dst = b.to_ascii_lowercase();
            }
            if len >= 5 && stack_buf[len - 1] == b's' && stack_buf[len - 2] != b's' {
                len -= 1;
            }
            // SAFETY: all bytes are ASCII lowercase.
            let word = std::str::from_utf8(&stack_buf[..len]).unwrap();
            if !is_summary_stop(word) {
                f(word);
            }
        } else if raw.chars().count() >= 4 {
            let low = raw.to_lowercase();
            let word = match low.strip_suffix('s') {
                Some(stem) if stem.chars().count() >= 4 && !stem.ends_with('s') => stem,
                _ => low.as_str(),
            };
            if !is_summary_stop(word) {
                f(word);
            }
        }
    }
}

/// Lightweight shared taste profile for Rust-side personalization (Apple TV / `crates/ffi` parity, #521).
#[derive(Debug, Clone, Default)]
pub struct TasteBias {
    /// Lowercase genre -> normalized affinity in `[-1.0, 1.0]`.
    pub genres: std::collections::HashMap<String, f64>,
    /// Explicitly hidden or "not interested" title IDs excluded from recommendations.
    pub hidden: std::collections::HashSet<String>,
    /// Subtle movie vs. series preference in `[-0.25, 0.25]` (positive favours movies).
    pub movie_bias: f64,
}

impl TasteBias {
    pub fn affinity(&self, m: &MetaPreview) -> f64 {
        let genre_avg = if m.genres.is_empty() || self.genres.is_empty() {
            0.0
        } else {
            let mut buf = [0u8; 32];
            let sum: f64 = m
                .genres
                .iter()
                .map(|g| {
                    let trimmed = g.trim();
                    if trimmed.is_ascii() && trimmed.len() <= buf.len() {
                        let bytes = trimmed.as_bytes();
                        for (dst, &b) in buf[..bytes.len()].iter_mut().zip(bytes) {
                            *dst = b.to_ascii_lowercase();
                        }
                        let key = std::str::from_utf8(&buf[..bytes.len()]).unwrap();
                        self.genres.get(key).copied().unwrap_or(0.0)
                    } else {
                        self.genres.get(&trimmed.to_ascii_lowercase()).copied().unwrap_or(0.0)
                    }
                })
                .sum();
            sum / m.genres.len() as f64
        };
        let type_bias = if m.ty == "movie" { self.movie_bias } else { -self.movie_bias };
        genre_avg + type_bias
    }
}

/// Personalized "More like this": filters out hidden titles and blends the profile's genre/type
/// affinity into [`similar`] so Apple TV (`crates/ffi`) and Desktop share one Rust ranker.
pub fn similar_personalized(
    seed: &MetaPreview,
    lists: &[Vec<MetaPreview>],
    day: u64,
    taste: &TasteBias,
) -> Vec<MetaPreview> {
    let base = similar(seed, lists, day);
    let n = (base.len().max(10)) as f64;
    let mut scored: Vec<(f64, MetaPreview)> = base
        .into_iter()
        .enumerate()
        .filter(|(_, m)| !taste.hidden.contains(&m.id))
        .map(|(rank, m)| {
            let base_rank = 1.0 - rank as f64 / n;
            let score = base_rank * 0.55 + taste.affinity(&m) * 0.45;
            (score, m)
        })
        .collect();
    scored.sort_by(|a, b| b.0.total_cmp(&a.0));
    scored.into_iter().map(|(_, m)| m).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mock_preview(id: &str, ty: &str, genres: &[&str], rating: &str) -> MetaPreview {
        MetaPreview {
            id: id.into(),
            ty: ty.into(),
            name: id.into(),
            poster: None,
            background: None,
            logo: None,
            logos: Vec::new(),
            description: None,
            release_info: Some("2020".into()),
            imdb_rating: Some(rating.into()),
            genres: genres.iter().map(|s| (*s).into()).collect(),
            certification: None,
        }
    }

    #[test]
    fn civil_dates() {
        assert_eq!(ymd(0), (1970, 1, 1));
        assert_eq!(date(20_757), "2026-10-31");
    }

    #[test]
    fn classic_genres_rotate_but_hold_within_a_day() {
        assert_eq!(classic_genres("movie", 100, 3), classic_genres("movie", 100, 3));
        assert!((100..110).any(|d| classic_genres("movie", d, 3) != classic_genres("movie", 100, 3)));
    }

    fn described(id: &str, name: &str, genres: &[&str], rating: &str, about: &str) -> MetaPreview {
        MetaPreview { name: name.into(), description: Some(about.into()), ..mock_preview(id, "series", genres, rating) }
    }

    #[test]
    fn similar_leads_with_the_franchise_then_shared_subjects_over_ratings() {
        let seed = described(
            "tt0000001",
            "Night Ward: Rounds",
            &["Drama"],
            "8.0",
            "Doctors in a trauma ward fight to keep patients alive.",
        );
        let acclaimed = described(
            "tt0000002",
            "Crown Affairs",
            &["Drama"],
            "9.2",
            "A royal family schemes over a crumbling estate.",
        );
        let alike = described(
            "tt0000003",
            "County Trauma",
            &["Drama"],
            "7.4",
            "Trauma doctors and nurses save patients on the night ward.",
        );
        let original = described(
            "tt0000004",
            "Night Ward",
            &["Drama"],
            "7.0",
            "A nurse joins the trauma ward of a city hospital.",
        );
        // Same name, other subject: a namesake, not the franchise.
        let namesake =
            described("tt0000020", "Night Ward", &["Drama"], "7.0", "A family keeps a secret in a small town.");
        let filler = (5..15).map(|i| {
            described(
                &format!("tt00000{i:02}"),
                &format!("Filler {i}"),
                &["Drama"],
                "7.5",
                "A family keeps a secret in a small town.",
            )
        });
        let list: Vec<MetaPreview> = [acclaimed, namesake, alike, original].into_iter().chain(filler).collect();
        let ids: Vec<String> = similar(&seed, &[list], 100).into_iter().map(|m| m.id).collect();
        assert_eq!(ids[..2], ["tt0000004", "tt0000003"]);
        let pos = |id: &str| ids.iter().position(|i| i == id).unwrap();
        assert!(pos("tt0000003") < pos("tt0000002"));
        assert!(pos("tt0000020") > 2);
    }

    #[test]
    fn personalized_similar_respects_taste_and_hides_dismissed_titles() {
        let seed = mock_preview("tt0000001", "movie", &["Drama", "Sci-Fi"], "8.0");
        let a = mock_preview("tt0000002", "movie", &["Drama", "Sci-Fi"], "7.8");
        let b = mock_preview("tt0000003", "movie", &["Drama", "Sci-Fi", "Thriller"], "7.8");
        let hidden = mock_preview("tt0000004", "movie", &["Drama", "Sci-Fi"], "8.5");
        let mut taste = TasteBias::default();
        taste.genres.insert("thriller".into(), 1.0);
        taste.hidden.insert("tt0000004".into());

        let ranked = similar_personalized(&seed, &[vec![hidden, a, b]], 100, &taste);
        let ids: Vec<&str> = ranked.iter().map(|m| m.id.as_str()).collect();
        assert!(!ids.contains(&"tt0000004"));
        assert_eq!(ids[0], "tt0000003");
    }
}
