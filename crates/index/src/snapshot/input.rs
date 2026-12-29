//! Decode the two JSONL formats without making optional Wikidata facets
//! mandatory or projecting away details from operator-supplied metadata.

use polar_addon::{Meta, MetaDetails, MetaPreview, Video};
use serde::Deserialize;
use serde_json::Value;

use super::Signals;
use crate::{cert_bucket_label, curate, fold_latin_to_ascii, is_valid_imdb_id, parse_day, CANONICAL_GENRES};

pub(super) fn parse(line: &[u8], today: u64) -> Option<(Meta, Signals)> {
    let mut row: Value = serde_json::from_slice(line).ok()?;
    let id = text(&row["id"])?;
    if !is_valid_imdb_id(id) {
        return None;
    }
    let mut meta = if text(&row["name"]).is_some() { normalized(&mut row)? } else { from_v2(&row, id)? };
    let p = &mut meta.preview;
    if !matches!(p.ty.as_str(), "movie" | "series") {
        return None;
    }
    p.id = p.id.trim().to_owned();
    p.name = p.name.trim().to_owned();
    p.genres = genres(&p.genres);
    let signals = Signals::read(&row, &meta, today);
    Some((meta, signals))
}

fn normalized(row: &mut Value) -> Option<Meta> {
    // Keep an incomplete episode from discarding a whole series.
    let fields = row.as_object_mut()?;
    fields.retain(|_, v| !v.is_null());
    let videos = fields.remove("videos");
    for key in ["imdbRating", "runtime"] {
        if row[key].is_number() {
            row[key] = Value::String(row[key].to_string());
        }
    }
    let mut meta = Meta::deserialize(&*row).ok()?;
    if meta.preview.release_info.is_none() {
        meta.preview.release_info = meta
            .details
            .released
            .as_deref()
            .and_then(|date| date.get(..4))
            .filter(|s| s.bytes().all(|b| b.is_ascii_digit()))
            .map(str::to_owned);
    }
    if let (Some(Value::Array(episodes)), "series") = (videos, meta.preview.ty.as_str()) {
        let id = meta.preview.id.trim();
        for mut episode in episodes {
            let (Some(s), Some(e)) = (episode["season"].as_u64(), episode["episode"].as_u64()) else { continue };
            episode["id"] = Value::String(format!("{id}:{s}:{e}"));
            if let Ok(video) = serde_json::from_value::<Video>(episode) {
                meta.videos.push(video);
            }
        }
    }
    Some(meta)
}

fn from_v2(row: &Value, id: &str) -> Option<Meta> {
    let title = text(&row["title"])?;
    let minutes = integer(&row["runtime"]).filter(|n| (1..=600).contains(n));
    let description = text(&row["description"]);
    let mut genres = strings(&row["wikidata_genres"]);
    let ty = match text(&row["type"])? {
        "movie" => "movie",
        "series" => "series",
        "anime" => {
            // Same film/series heuristic as build_index.py.
            genres.push("Animation".into());
            let desc = description.unwrap_or_default().to_ascii_lowercase();
            if desc.contains("film")
                || desc.contains("movie")
                || (minutes.is_some_and(|n| n >= 55) && !desc.contains("series"))
            {
                "movie"
            } else {
                "series"
            }
        }
        _ => return None,
    };
    let mut director = strings(&row["directors"]);
    if director.is_empty() {
        director = strings(&row["creators"]);
    }
    if director.is_empty() {
        director.extend(text(&row["director_or_creator"]).map(str::to_owned));
    }
    let mut countries = strings(&row["countries"]);
    if countries.is_empty() {
        countries.extend(text(&row["country"]).map(str::to_owned));
    }
    let mut studios = strings(&row["studios"]);
    studios.extend(strings(&row["networks"]));
    Some(Meta {
        preview: MetaPreview {
            id: id.into(),
            ty: ty.into(),
            name: title.into(),
            poster: Some(format!("https://images.metahub.space/poster/medium/{id}/img")),
            background: Some(format!("https://images.metahub.space/background/large/{id}/img")),
            description: description.map(str::to_owned),
            release_info: integer(&row["year"]).filter(|y| (1880..=2100).contains(y)).map(|y| y.to_string()),
            genres,
            certification: integer(&row["cert_bucket"])
                .and_then(|n| cert_bucket_label(n.try_into().ok()?))
                .map(str::to_owned),
            ..Default::default()
        },
        runtime: minutes.map(|n| format!("{n} min")),
        cast: strings(&row["cast"]),
        director,
        details: MetaDetails {
            original_language: text(&row["orig_lang"]).map(str::to_owned),
            other_titles: strings(&row["alt_titles"]),
            countries,
            studios,
            writers: strings(&row["writers"]),
            tmdb_id: integer(&row["tmdb_id"]).filter(|n| *n > 0),
            awards: integer(&row["awards"]).filter(|n| *n > 0).map(|n| n.to_string()),
            ..Default::default()
        },
        ..Default::default()
    })
}

fn text(v: &Value) -> Option<&str> {
    v.as_str().map(str::trim).filter(|s| !s.is_empty())
}

fn strings(v: &Value) -> Vec<String> {
    v.as_array().into_iter().flatten().filter_map(text).map(str::to_owned).collect()
}

fn integer(v: &Value) -> Option<u64> {
    v.as_u64().or_else(|| text(v)?.parse().ok())
}

pub(super) fn fold(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut space = false;
    for c in fold_latin_to_ascii(s).chars() {
        match c {
            '\'' | '’' | '\u{0300}'..='\u{036f}' => {}
            c if c.is_alphanumeric() => {
                if space && !out.is_empty() {
                    out.push(' ');
                }
                out.push(c);
                space = false;
            }
            _ => space = true,
        }
    }
    out
}

// Wikidata labels can express several genres in one phrase, e.g.
// "romantic comedy film". Match whole words so "award" never becomes War.
fn canonical(label: &str) -> Vec<&'static str> {
    fold(label)
        .replace("science fiction", "scifi")
        .replace("sci fi", "scifi")
        .split_whitespace()
        .filter_map(|word| {
            Some(match word {
                "scifi" => "Sci-Fi",
                "animated" | "anime" => "Animation",
                "romantic" => "Romance",
                "historical" => "History",
                "musical" => "Music",
                "sitcom" | "satire" => "Comedy",
                "childrens" | "kids" => "Family",
                "detective" => "Mystery",
                "superhero" => "Action",
                _ => CANONICAL_GENRES.iter().copied().find(|g| g.eq_ignore_ascii_case(word))?,
            })
        })
        .collect()
}

pub(super) fn genre_key(label: &str) -> String {
    match canonical(label).as_slice() {
        [genre] => fold(genre),
        _ => fold(label),
    }
}

fn genres(labels: &[String]) -> Vec<String> {
    let mut result: Vec<String> = Vec::new();
    for label in labels.iter().map(|g| g.trim()).filter(|g| !g.is_empty()) {
        let mut names = canonical(label);
        if names.is_empty() {
            names.push(label);
        }
        for g in names {
            if !result.iter().any(|existing| existing.eq_ignore_ascii_case(g)) {
                result.push(g.to_owned());
            }
        }
    }
    result
}

fn runtime(value: &str) -> Option<u32> {
    let raw = value.trim().to_ascii_lowercase();
    let raw =
        ["minutes", "minute", "mins", "min", "m"].iter().find_map(|unit| raw.strip_suffix(unit)).unwrap_or(&raw).trim();
    let minutes = if let Some((hours, rest)) = raw.split_once('h') {
        let h = hours.trim().parse::<u32>().ok()?;
        let m = if rest.trim().is_empty() { 0 } else { rest.trim().parse().ok()? };
        h.checked_mul(60)?.checked_add(m)?
    } else {
        raw.parse().ok()?
    };
    (minutes > 0).then_some(minutes)
}

fn weight(count: u64, scale: f64) -> f64 {
    ((count as f64).ln_1p() / scale.ln_1p()).min(1.0)
}

impl Signals {
    fn read(row: &Value, meta: &Meta, today: u64) -> Self {
        let p = &meta.preview;
        let current = curate::ymd(today).0;
        let date = meta.details.released.as_deref().and_then(parse_day);
        let year = date
            .map(|d| curate::ymd(d).0)
            .or_else(|| p.release_info.as_deref()?.trim().get(..4)?.parse().ok())
            .filter(|y| (1880..=current).contains(y));
        let released = year
            .filter(|y| *y >= current - 1)
            .and_then(|y| date.or_else(|| parse_day(&format!("{y}-01-01"))))
            .filter(|day| *day <= today);
        let freshness = year.map_or(0.0, |y| 1.0 / (1.0 + f64::from(current - y)));
        let fraction = |key: &str| row[key].as_f64().filter(|n| (0.0..=1.0).contains(n));
        let votes = meta.details.votes.unwrap_or_default();
        let links = weight(integer(&row["sitelinks"]).unwrap_or_default(), 150.0);
        let reach = fraction("notability").unwrap_or(links).max(weight(votes, 1_000_000.0));
        let views = weight(integer(&row["recent_views"]).unwrap_or_default(), 3_000_000.0);
        let awards = weight(integer(&row["awards"]).unwrap_or_default(), 12.0);
        let tags = row["award_tags"].as_array().map_or(0, |tags| tags.len().min(3));
        // Same award, tag and visibility weights as Smart Search's build_index.py.
        let acclaim = fraction("acclaim").unwrap_or_else(|| {
            if links + awards == 0.0 && tags == 0 {
                return 0.0;
            }
            (0.42 + 0.33 * awards + 0.05 * tags as f64 + 0.16 * links + 0.08 * views).min(1.0)
        });
        let rating =
            p.imdb_rating.as_deref().and_then(|s| s.trim().parse::<f64>().ok()).filter(|r| *r > 0.0 && *r <= 10.0);
        let quality = rating.map_or(acclaim, |rating| rating / 10.0);
        let gem = rating.map_or(acclaim >= 0.5, |r| r >= 7.2) && reach < 0.75 && views < 0.75;
        Self {
            year,
            released,
            minutes: meta.runtime.as_deref().and_then(runtime),
            reach,
            views,
            quality,
            gem,
            freshness,
        }
    }
}
