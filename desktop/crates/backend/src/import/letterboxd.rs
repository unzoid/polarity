//! The files somebody gets when they export their data from Letterboxd, and lists there that everybody can see.
//! Films only have a name and a year in them, so they are looked for in the catalog.

use super::Problem;
use crate::title::Title;
use chrono::{Local, NaiveDate, TimeZone as _};
use std::collections::HashMap;

/// The tables with films in them, the ones that say most first.
const TABLES: [&str; 4] = ["watched.csv", "diary.csv", "ratings.csv", "watchlist.csv"];
/// What was deleted, and lists. They have tables of the same names.
const ELSEWHERE: [&str; 4] = ["deleted", "orphaned", "lists", "likes"];
/// A page of a list shows a hundred, and a playlist holds five hundred.
const MOST_PAGES: u32 = 5;
const MOST_FILMS: usize = 500;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Film {
    pub name: String,
    pub year: Option<u16>,
    /// When it was put on the watchlist, in milliseconds since 1970.
    pub wanted: Option<u64>,
    pub watched: Option<u64>,
    /// Halves of a star, from 1 to 10.
    pub halves: Option<u8>,
}

#[derive(Debug, Default, PartialEq)]
pub struct List {
    pub name: String,
    pub films: Vec<Film>,
}

pub fn is_table(path: &str) -> bool {
    let path = path.to_lowercase();
    let mut parts = path.rsplit('/');
    parts.next().is_some_and(|name| TABLES.contains(&name)) && !parts.any(|folder| ELSEWHERE.contains(&folder))
}

/// What people would say is the same name.
fn same(name: &str) -> String {
    let words = name.replace('&', " and ").to_lowercase();
    words.split(|letter: char| !letter.is_alphanumeric()).filter(|word| !word.is_empty()).collect::<Vec<_>>().join(" ")
}

fn rows(text: &str) -> Vec<Vec<String>> {
    let (mut rows, mut row, mut field, mut is_quoted) = (Vec::new(), Vec::new(), String::new(), false);
    let mut letters = text.trim_start_matches('\u{feff}').chars().peekable();
    while let Some(letter) = letters.next() {
        match letter {
            '"' if is_quoted && letters.next_if_eq(&'"').is_some() => field.push('"'),
            '"' => is_quoted = !is_quoted,
            _ if is_quoted => field.push(letter),
            ',' => row.push(std::mem::take(&mut field)),
            '\r' => {}
            '\n' => {
                row.push(std::mem::take(&mut field));
                rows.push(std::mem::take(&mut row));
            }
            _ => field.push(letter),
        }
    }
    row.push(field);
    rows.push(row);
    rows.retain(|row| row.iter().any(|field| !field.trim().is_empty()));
    rows
}

/// The middle of a day, so that it is that day everywhere nearby.
fn day(text: &str) -> Option<u64> {
    let day = text.get(..10)?.parse::<NaiveDate>().ok()?;
    let noon = Local.from_local_datetime(&day.and_hms_opt(12, 0, 0)?).earliest()?;
    u64::try_from(noon.timestamp_millis()).ok()
}

/// The films in the tables. `None` if none of them is one of Letterboxd.
pub fn read(mut tables: Vec<(String, String)>) -> Option<Vec<Film>> {
    tables.retain(|(path, _)| is_table(path));
    // The one closest to the top is the real one.
    tables.sort_by_key(|(path, _)| path.matches('/').count());
    let mut at = HashMap::new();
    let mut films: Vec<Film> = Vec::new();
    let mut is_any = false;
    for name in TABLES {
        let Some((_, text)) = tables.iter().find(|(path, _)| path.to_lowercase().ends_with(name)) else { continue };
        let rows = rows(text);
        let Some((head, rows)) = rows.split_first() else { continue };
        let column = |name: &str| head.iter().position(|title| title.trim().eq_ignore_ascii_case(name));
        let Some(names) = column("name") else { continue };
        is_any = true;
        let (year, date, watched, rating) = (column("year"), column("date"), column("watched date"), column("rating"));
        for row in rows {
            let field = |column: Option<usize>| {
                column.and_then(|column| row.get(column)).map(|field| field.trim()).filter(|field| !field.is_empty())
            };
            let Some(title) = field(Some(names)) else { continue };
            let year = field(year).and_then(|year| year.parse().ok());
            let place = *at.entry((same(title), year)).or_insert_with(|| {
                films.push(Film { name: title.to_owned(), year, ..Film::default() });
                films.len() - 1
            });
            let film = &mut films[place];
            let date = field(date).and_then(day).unwrap_or(0);
            if name == "watchlist.csv" {
                film.wanted = film.wanted.max(Some(date));
            } else {
                film.watched = film.watched.max(Some(field(watched).and_then(day).unwrap_or(date)));
            }
            if name == "ratings.csv" {
                let stars = field(rating).and_then(|stars| stars.parse::<f32>().ok());
                film.halves = stars.map(|stars| (stars * 2.0).round() as u8).filter(|halves| (1..=10).contains(halves));
            }
        }
    }
    is_any.then_some(films)
}

/// The one among what a search found that is the film.
pub fn pick(film: &Film, found: Vec<Title>) -> Option<Title> {
    let name = same(&film.name);
    let mut found: Vec<_> =
        found.into_iter().filter(|title| title.imdb.is_some() && same(&title.name) == name).collect();
    if let Some(year) = film.year {
        // Some say the year of a festival, others that of the cinemas.
        found.retain(|title| title.year.is_some_and(|own| own.abs_diff(year) <= 1));
        found.sort_by_key(|title| title.year.map(|own| own.abs_diff(year)));
    }
    found.into_iter().next()
}

/// Whose list a link leads to, and what it is called there.
fn address(link: &str) -> Option<(String, String)> {
    let link = bare(link);
    let path = link.strip_prefix("www.").unwrap_or(link).strip_prefix("letterboxd.com/")?;
    let mut parts = path.split(['?', '#']).next()?.split('/').filter(|part| !part.is_empty());
    let (user, kind, list) = (parts.next()?, parts.next()?, parts.next()?);
    let is_fine = |part: &str| {
        part.len() <= 100 && part.bytes().all(|letter| letter.is_ascii_alphanumeric() || matches!(letter, b'-' | b'_'))
    };
    (kind == "list" && is_fine(user) && is_fine(list)).then(|| (user.to_owned(), list.to_owned()))
}

fn bare(link: &str) -> &str {
    let link = link.trim();
    link.strip_prefix("https://").or_else(|| link.strip_prefix("http://")).unwrap_or(link)
}

/// The short links their share button gives.
fn is_short(link: &str) -> bool {
    bare(link)
        .strip_prefix("boxd.it/")
        .is_some_and(|code| !code.is_empty() && code.bytes().all(|letter| letter.is_ascii_alphanumeric()))
}

/// Reads a list, one page after another.
pub async fn read_list(http: &reqwest::Client, link: &str) -> Result<List, Problem> {
    let silent = |error: reqwest::Error| {
        tracing::info!("the list was not read: {}", error.without_url());
        Problem::Silent
    };
    let (user, slug) = match address(link) {
        Some(address) => address,
        None if is_short(link) => {
            let answer = http.get(format!("https://{}", bare(link))).send().await.map_err(silent)?;
            address(answer.url().as_str()).ok_or(Problem::NoList)?
        }
        None => return Err(Problem::NoList),
    };
    let base = format!("https://letterboxd.com/{user}/list/{slug}/");
    let mut list = List::default();
    for page in 1..=MOST_PAGES {
        let link = if page == 1 { base.clone() } else { format!("{base}page/{page}/") };
        let answer = http.get(link).send().await.map_err(silent)?;
        match answer.status().as_u16() {
            200 => {}
            404 => return Err(Problem::NoList),
            status => {
                tracing::info!("the list was refused with {status}");
                return Err(Problem::Silent);
            }
        }
        let text = answer.text().await.map_err(silent)?;
        let read = read_page(&text);
        if page == 1 {
            list.name = if read.name.is_empty() { slug.replace('-', " ") } else { read.name };
        }
        list.films.extend(read.films);
        if !text.contains(&format!("/page/{}/", page + 1)) {
            break;
        }
    }
    list.films.truncate(MOST_FILMS);
    if list.films.is_empty() { Err(Problem::NoList) } else { Ok(list) }
}

fn read_page(page: &str) -> List {
    let after = |text: &str, start: &str| {
        let text = &text[text.find(start)? + start.len()..];
        Some(plain(&text[..text.find('"')?]))
    };
    let name = after(page, r#"<meta property="og:title" content=""#).unwrap_or_default().trim().to_owned();
    let items = page.split(r#"<li class="posteritem"#).skip(1).map(|item| item.split("</li>").next().unwrap_or(item));
    let films = items.filter_map(|item| after(item, r#"data-item-name=""#)).map(|name| {
        let (name, year) = split_year(name.trim());
        Film { name: name.to_owned(), year, ..Film::default() }
    });
    List { name, films: films.filter(|film| !film.name.is_empty()).collect() }
}

/// `Nosferatu (1922)`
fn split_year(name: &str) -> (&str, Option<u16>) {
    let split = name.strip_suffix(')').and_then(|name| name.rsplit_once(" ("));
    match split {
        Some((name, year)) if year.len() == 4 && year.bytes().all(|digit| digit.is_ascii_digit()) => {
            (name.trim(), year.parse().ok())
        }
        _ => (name, None),
    }
}

/// The text without the marks pages write some letters with.
fn plain(text: &str) -> String {
    let mut all = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        all.push_str(&rest[..at]);
        rest = &rest[at..];
        let mark = rest.find(';').filter(|end| *end <= 12).and_then(|end| Some((letter(&rest[1..end])?, end)));
        let (letter, end) = mark.unwrap_or(('&', 0));
        all.push(letter);
        rest = &rest[end + 1..];
    }
    all + rest
}

fn letter(mark: &str) -> Option<char> {
    match mark {
        "amp" => Some('&'),
        "lt" => Some('<'),
        "gt" => Some('>'),
        "quot" => Some('"'),
        "apos" => Some('\''),
        "nbsp" => Some(' '),
        _ => {
            let number = mark.strip_prefix('#')?;
            let number = match number.strip_prefix(['x', 'X']) {
                Some(number) => u32::from_str_radix(number, 16),
                None => number.parse(),
            };
            number.ok().and_then(char::from_u32)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn title(name: &str, year: u16, imdb: &str) -> Title {
        serde_json::from_value(serde_json::json!({
            "kind": "movie", "id": imdb, "imdb": imdb, "tmdb": null, "name": name, "year": year, "rating": null, "genres": [],
            "overview": null, "certification": null, "wide": [], "logo": null, "anime": false, "note": null
        }))
        .unwrap()
    }

    #[test]
    fn all_tables_say_something_about_a_film() {
        let table = |name: &str, text: &str| (format!("export/{name}"), text.to_owned());
        let films = read(vec![
            table("lists/watched.csv", "Name\nNot this one"),
            table("watched.csv", "Date,Name,Year,Letterboxd URI\r\n2024-01-05,\"One, \"\"Two\"\"\",1999,x\r\n"),
            table("diary.csv", "Date,Name,Year,Letterboxd URI,Rating,Rewatch,Tags,Watched Date\n2024-02-01,\"One, \"\"Two\"\"\",1999,x,4.5,,,2024-01-31\n"),
            table("ratings.csv", "Date,Name,Year,Letterboxd URI,Rating\n2024-01-05,\"One, \"\"Two\"\"\",1999,x,4.5\n"),
            table("watchlist.csv", "Date,Name,Year,Letterboxd URI\n2024-03-01,Three,,x\n"),
        ])
        .unwrap();
        assert_eq!(films.len(), 2);
        assert_eq!((films[0].name.as_str(), films[0].year, films[0].halves), ("One, \"Two\"", Some(1999), Some(9)));
        assert_eq!((films[0].watched, films[0].wanted), (day("2024-01-31"), None));
        assert_eq!((films[1].watched, films[1].wanted, films[1].year), (None, day("2024-03-01"), None));
        assert_eq!(read(vec![("other.csv".into(), "Name\nOne".into())]), None);
    }

    #[test]
    fn the_film_of_that_year_is_picked() {
        let film = |year| Film { name: "Fire & Ice".into(), year, ..Film::default() };
        let found = || {
            vec![
                title("Fire and Ice", 2008, "tt3"),
                title("Fire and Ice", 1984, "tt2"),
                title("Fire and Ice", 1983, "tt1"),
                title("Ice", 1983, "tt4"),
            ]
        };
        let picked = |year| pick(&film(year), found()).map(|title| title.id);
        assert_eq!(picked(Some(1983)).as_deref(), Some("tt1"));
        assert_eq!(picked(Some(2009)).as_deref(), Some("tt3"));
        assert_eq!(picked(Some(1950)), None);
        assert_eq!(picked(None).as_deref(), Some("tt3"), "the first one is the likeliest");
    }

    #[test]
    fn only_links_to_lists_are_followed() {
        let there = Some(("someone".to_owned(), "a-made-up-list".to_owned()));
        assert_eq!(address("https://letterboxd.com/someone/list/a-made-up-list/"), there);
        assert_eq!(address(" www.letterboxd.com/someone/list/a-made-up-list/page/2/?x=1 "), there);
        for link in [
            "https://letterboxd.com/film/x/",
            "https://letterboxd.com.example.com/someone/list/x/",
            "https://letterboxd.com/a b/list/x/",
            "",
        ] {
            assert_eq!(address(link), None, "{link}");
        }
        assert!(is_short("https://boxd.it/abC1") && !is_short("https://boxd.it/a/b"));
    }

    #[test]
    fn a_page_has_its_films_in_order() {
        let page = r#"<meta property="og:title" content="Silent &amp; Early" /><li class="posteritem"><div data-item-name="Nosferatu (1922)"></div></li>
            <li class="posteritem"><div data-item-name="Two Friends&#039; Cut &bogus; (Long)"></div></li><li class="posteritem"></li>
            <div data-item-name="Not On It (2001)"></div>"#;
        let list = read_page(page);
        assert_eq!(list.name, "Silent & Early");
        let films: Vec<_> = list.films.iter().map(|film| (film.name.as_str(), film.year)).collect();
        assert_eq!(films, [("Nosferatu", Some(1922)), ("Two Friends' Cut &bogus; (Long)", None)]);
    }
}
