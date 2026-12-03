//! Shared Home shelf rotation and Discover catalog/genre descriptors ported from
//! `src/lib/catalog/{shelves,genres}.ts`.

use std::collections::HashSet;

use polar_addon::MetaPreview;

pub const BROWSE_GENRES_MOVIE: &[&str] = &[
    "Action",
    "Adventure",
    "Animation",
    "Comedy",
    "Crime",
    "Documentary",
    "Drama",
    "Family",
    "Fantasy",
    "History",
    "Horror",
    "Music",
    "Mystery",
    "Romance",
    "Sci-Fi",
    "Thriller",
    "War",
    "Western",
];

pub const BROWSE_GENRES_SERIES: &[&str] = &[
    "Action",
    "Animation",
    "Comedy",
    "Crime",
    "Documentary",
    "Drama",
    "Family",
    "Mystery",
    "Sci-Fi",
    "War",
    "Western",
];

pub const SEARCH_GENRES: &[&str] =
    &["Action", "Comedy", "Drama", "Horror", "Sci-Fi", "Thriller", "Romance", "Documentary"];

pub const SEARCH_ANIME: &[&str] = &["Isekai", "Shounen", "Slice of Life", "Mecha", "Iyashikei", "Psychological"];

pub fn browse_genres(kind: &str) -> &'static [&'static str] {
    if kind == "series" {
        BROWSE_GENRES_SERIES
    } else {
        BROWSE_GENRES_MOVIE
    }
}

/// Resolves a typed genre query (`"sci fi"`, `"docs"`, `"horror"`) to its canonical genre name.
pub fn genre_of(query: &str) -> Option<&'static str> {
    let q: String =
        query.trim().to_ascii_lowercase().chars().filter(|c| !c.is_whitespace() && *c != '_' && *c != '-').collect();
    if q.is_empty() {
        return None;
    }
    match q.as_str() {
        "scifi" | "sciencefiction" => return Some("Sci-Fi"),
        "animated" => return Some("Animation"),
        "docs" | "documentaries" => return Some("Documentary"),
        _ => {}
    }
    let singular = q.strip_suffix('s').unwrap_or(&q);
    BROWSE_GENRES_MOVIE.iter().copied().find(|g| {
        let norm: String = g.to_ascii_lowercase().chars().filter(|c| *c != '-').collect();
        norm == q || norm == singular
    })
}

/// Standard Discover catalogs exposed by `crates/index`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CatalogDescriptor {
    pub id: String,
    pub kind: String,
    pub title: String,
}

pub fn discover_catalogs(kind: &str) -> Vec<CatalogDescriptor> {
    let label = if kind == "series" { "Series" } else { "Movies" };
    [
        ("trending", format!("Trending {label}")),
        ("popular", format!("Popular {label}")),
        ("new", format!("New {label}")),
        ("top_rated", format!("Top Rated {label}")),
        ("gems", format!("Hidden Gem {label}")),
        ("classics", format!("Classic {label}")),
    ]
    .into_iter()
    .map(|(id, title)| CatalogDescriptor { id: id.to_owned(), kind: kind.to_owned(), title })
    .collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CardShape {
    Poster,
    Landscape,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShelfKind {
    Catalog,
    Because,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShelfDescriptor {
    pub key: String,
    pub kind: ShelfKind,
    pub content_type: String,
    pub catalog_id: String,
    pub genre: Option<String>,
    pub seed_id: Option<String>,
    pub title: String,
    pub shape: CardShape,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SeedSource {
    Watched,
    Saved,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Seed {
    pub content_type: String,
    pub id: String,
    pub name: String,
    pub source: SeedSource,
}

const GENRE_SHELVES: &[(&str, &str, &str)] = &[
    ("movie", "Action", "Action & Adventure"),
    ("movie", "Sci-Fi", "Sci-Fi Movies"),
    ("movie", "Animation", "Animated Movies"),
    ("movie", "Comedy", "Comedy Movies"),
    ("movie", "Horror", "Horror Movies"),
    ("movie", "Thriller", "Thrillers"),
    ("movie", "Romance", "Romance Movies"),
    ("movie", "Crime", "Crime Movies"),
    ("movie", "Fantasy", "Fantasy Movies"),
    ("movie", "Documentary", "Documentaries"),
    ("series", "Comedy", "Comedy Series"),
    ("series", "Crime", "Crime Series"),
    ("series", "Drama", "Drama Series"),
    ("series", "Sci-Fi", "Sci-Fi & Fantasy Series"),
    ("series", "Animation", "Animated Series"),
    ("series", "Mystery", "Mystery Series"),
    ("series", "Documentary", "Docuseries"),
];

/// Deterministic FNV-1a daily noise in `[0, 1)`, matching `shelves.ts::dailyNoise`.
fn daily_noise(day: u64, key: &str) -> f64 {
    let mut h: u32 = 2_166_136_261u32 ^ (day as u32);
    for b in key.bytes() {
        h ^= b as u32;
        h = h.wrapping_mul(16_777_619);
    }
    (h as f64) / 4_294_967_296.0
}

/// Builds the day's alternating Home shelf descriptors (`day` = Unix days since 1970-01-01).
pub fn todays_shelves(seeds: &[Seed], day: u64) -> Vec<ShelfDescriptor> {
    let mut genres: Vec<(&str, &str, &str)> = GENRE_SHELVES.to_vec();
    genres.sort_by(|a, b| {
        let ka = format!("{}{}", a.0, a.1);
        let kb = format!("{}{}", b.0, b.1);
        daily_noise(day, &ka).total_cmp(&daily_noise(day, &kb))
    });

    let genre = |i: usize, shape: CardShape| {
        let (ty, g, title) = genres[i];
        ShelfDescriptor {
            key: format!("catalog/{ty}/popular/{g}"),
            kind: ShelfKind::Catalog,
            content_type: ty.to_owned(),
            catalog_id: "popular".to_owned(),
            genre: Some(g.to_owned()),
            seed_id: None,
            title: title.to_owned(),
            shape,
        }
    };
    let catalog = |ty: &str, id: &str, title: &str, shape: CardShape| ShelfDescriptor {
        key: format!("catalog/{ty}/{id}"),
        kind: ShelfKind::Catalog,
        content_type: ty.to_owned(),
        catalog_id: id.to_owned(),
        genre: None,
        seed_id: None,
        title: title.to_owned(),
        shape,
    };
    let because = |i: usize, shape: CardShape| -> Option<ShelfDescriptor> {
        let seed = seeds.get(i)?;
        let verb = match seed.source {
            SeedSource::Saved => "Because you saved",
            SeedSource::Watched => "Because you watched",
        };
        Some(ShelfDescriptor {
            key: format!("recommend/{}/{}", seed.content_type, seed.id),
            kind: ShelfKind::Because,
            content_type: seed.content_type.clone(),
            catalog_id: "recommend".to_owned(),
            genre: None,
            seed_id: Some(seed.id.clone()),
            title: format!("{verb} {}", seed.name),
            shape,
        })
    };

    let mut out = Vec::with_capacity(19);
    if let Some(s) = because(0, CardShape::Landscape) {
        out.push(s);
    }
    out.push(catalog("series", "trending", "Trending Series", CardShape::Landscape));
    out.push(catalog("movie", "new", "New Movies", CardShape::Poster));
    out.push(genre(0, CardShape::Landscape));
    out.push(catalog("series", "popular", "Popular Series", CardShape::Poster));
    if let Some(s) = because(1, CardShape::Landscape) {
        out.push(s);
    }
    out.push(catalog("movie", "popular", "Popular Movies", CardShape::Poster));
    out.push(genre(1, CardShape::Landscape));
    out.push(catalog("movie", "gems", "Hidden Gems", CardShape::Poster));
    out.push(genre(2, CardShape::Landscape));
    out.push(catalog("series", "new", "New Series", CardShape::Poster));
    out.push(genre(3, CardShape::Landscape));
    out.push(catalog("movie", "classics", "Classic Movies", CardShape::Poster));
    out.push(catalog("series", "top_rated", "Top Rated Series", CardShape::Landscape));
    out.push(genre(4, CardShape::Poster));
    out.push(catalog("series", "gems", "Hidden Gem Series", CardShape::Landscape));
    out.push(catalog("movie", "top_rated", "Top Rated Movies", CardShape::Poster));
    out.push(genre(5, CardShape::Landscape));
    out.push(catalog("series", "classics", "Classic Series", CardShape::Poster));
    out
}

/// Interleaves trending series and movies that have full hero artwork (max 7 items).
pub fn pick_featured(series: &[MetaPreview], movies: &[MetaPreview]) -> Vec<MetaPreview> {
    let pick = |list: &[MetaPreview]| -> Vec<MetaPreview> {
        list.iter()
            .filter(|m| m.background.is_some() && m.description.as_deref().is_some_and(|d| !d.is_empty()))
            .take(4)
            .cloned()
            .collect()
    };
    let s = pick(series);
    let m = pick(movies);
    let mut out = Vec::with_capacity(7);
    for i in 0..s.len().max(m.len()) {
        if let Some(item) = s.get(i) {
            out.push(item.clone());
        }
        if out.len() >= 7 {
            break;
        }
        if let Some(item) = m.get(i) {
            out.push(item.clone());
        }
        if out.len() >= 7 {
            break;
        }
    }
    out
}

/// Alternates trending series and movies that have both poster and backdrop, excluding `skip_ids`.
pub fn trending_picks(
    series: &[MetaPreview],
    movies: &[MetaPreview],
    skip_ids: &[String],
    size: usize,
) -> Vec<MetaPreview> {
    let skip: HashSet<&str> = skip_ids.iter().map(String::as_str).collect();
    let s: Vec<&MetaPreview> = series
        .iter()
        .filter(|m| m.poster.is_some() && m.background.is_some() && !skip.contains(m.id.as_str()))
        .collect();
    let m: Vec<&MetaPreview> = movies
        .iter()
        .filter(|m| m.poster.is_some() && m.background.is_some() && !skip.contains(m.id.as_str()))
        .collect();
    let mut out = Vec::with_capacity(size);
    for i in 0..s.len().max(m.len()) {
        if out.len() >= size {
            break;
        }
        if let Some(item) = s.get(i) {
            out.push((*item).clone());
        }
        if out.len() >= size {
            break;
        }
        if let Some(item) = m.get(i) {
            out.push((*item).clone());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn preview(id: &str, ty: &str) -> MetaPreview {
        serde_json::from_value(serde_json::json!({
            "id": id,
            "type": ty,
            "name": id,
            "poster": "https://media.example.com/poster.jpg",
            "background": "https://media.example.com/bg.jpg",
            "description": "An open film."
        }))
        .unwrap()
    }

    #[test]
    fn genre_aliases_resolve_cleanly() {
        assert_eq!(genre_of("sci fi"), Some("Sci-Fi"));
        assert_eq!(genre_of("docs"), Some("Documentary"));
        assert_eq!(genre_of("Horrors"), Some("Horror"));
        assert_eq!(genre_of(""), None);
    }

    #[test]
    fn todays_shelves_is_deterministic_per_day_and_includes_seeds() {
        let seeds = vec![
            Seed {
                content_type: "movie".into(),
                id: "tt0000001".into(),
                name: "Big Buck Bunny".into(),
                source: SeedSource::Watched,
            },
            Seed {
                content_type: "series".into(),
                id: "tt0000002".into(),
                name: "Open Series".into(),
                source: SeedSource::Saved,
            },
        ];
        let a = todays_shelves(&seeds, 20_000);
        let b = todays_shelves(&seeds, 20_000);
        assert_eq!(a, b);
        assert_eq!(a.len(), 19);
        assert_eq!(a[0].title, "Because you watched Big Buck Bunny");
        assert_eq!(a[5].title, "Because you saved Open Series");
    }

    #[test]
    fn featured_and_trending_interleave_and_skip() {
        let series = vec![preview("tt0000001", "series"), preview("tt0000003", "series")];
        let movies = vec![preview("tt0000002", "movie"), preview("tt0000004", "movie")];
        let featured = pick_featured(&series, &movies);
        let ids: Vec<&str> = featured.iter().map(|m| m.id.as_str()).collect();
        assert_eq!(ids, vec!["tt0000001", "tt0000002", "tt0000003", "tt0000004"]);

        let picks = trending_picks(&series, &movies, &["tt0000001".into()], 2);
        let pick_ids: Vec<&str> = picks.iter().map(|m| m.id.as_str()).collect();
        assert_eq!(pick_ids, vec!["tt0000003", "tt0000002"]);
    }
}
