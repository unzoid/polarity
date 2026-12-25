//! The few words a title can have on its picture. Most have none, and none has more than one.

use crate::backend::Backend;
use crate::catalog::{Catalog, List};
use crate::say;
use crate::title::{Kind, Meta, Title};
use crate::tmdb::Shelf;
use crate::words::t;
use chrono::{NaiveDate, TimeDelta};
use std::collections::BTreeMap;
use std::sync::Arc;
use tokio::sync::Semaphore;

/// For how many days a season is new, and how many before it is one to look forward to.
const NEW: i64 = 21;
const SOON: i64 = 60;
/// Only this many of the most popular titles have a place worth telling, and only the first few of them one that is news.
const PLACES: usize = 10;
const HIGHEST: usize = 3;
/// Pages have many titles, and a show is asked for whole.
static LOOKS: Semaphore = Semaphore::const_new(2);

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Prize {
    Oscar,
    Emmy,
    GoldenGlobe,
    Bafta,
}

/// What is told first where there is only room for a few is the least one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Badge {
    /// A season after the first one began these days.
    New(u32),
    Soon(u32),
    /// Where it stands among the most popular ones of its kind, from 1.
    Top(Kind, usize),
    Won(Prize),
}

impl Badge {
    pub fn words(self) -> String {
        match self {
            Self::New(_) => t("New Season").to_owned(),
            Self::Soon(season) => say!("Season {season} Coming Soon"; season = season),
            Self::Top(Kind::Movie, place) => say!("#{place} in Movies"; place = place),
            Self::Top(Kind::Series, place) => say!("#{place} in Shows"; place = place),
            Self::Won(Prize::Oscar) => t("Oscar Winner").to_owned(),
            Self::Won(Prize::Emmy) => t("Emmy Winner").to_owned(),
            Self::Won(Prize::GoldenGlobe) => t("Golden Globe Winner").to_owned(),
            Self::Won(Prize::Bafta) => t("BAFTA Winner").to_owned(),
        }
    }

    /// Whether it is worth telling without being asked.
    fn is_news(self) -> bool {
        matches!(self, Self::New(_) | Self::Soon(_)) || matches!(self, Self::Top(_, place) if place <= HIGHEST)
    }

    /// What is news comes first, and a prize from long ago last.
    fn of(meta: Option<&Meta>, place: Option<(Kind, usize)>, season: Option<u32>, today: NaiveDate) -> Option<Self> {
        meta.and_then(|meta| of_seasons(meta, season, today))
            .or(place.map(|(kind, place)| Self::Top(kind, place)))
            .or_else(|| meta?.details.awards.as_deref().and_then(prize).map(Self::Won))
    }
}

/// `own` is the only season that counts, for anime that is listed season by season.
fn of_seasons(meta: &Meta, own: Option<u32>, today: NaiveDate) -> Option<Badge> {
    let mut first: BTreeMap<u32, NaiveDate> = BTreeMap::new();
    for video in meta.videos.iter().filter(|video| video.season > 1 && own.is_none_or(|own| own == video.season)) {
        if let Some(day) = video.released.as_deref().and_then(|day| day.get(..10)?.parse::<NaiveDate>().ok()) {
            first.entry(video.season).and_modify(|first| *first = day.min(*first)).or_insert(day);
        }
    }
    let is_new = |day: NaiveDate| day <= today && day > today - TimeDelta::days(NEW);
    let is_soon = |day: NaiveDate| day > today && day <= today + TimeDelta::days(SOON);
    let find =
        |is_it: &dyn Fn(NaiveDate) -> bool| first.iter().find(|(_, day)| is_it(**day)).map(|(season, _)| *season);
    find(&is_new).map(Badge::New).or_else(|| find(&is_soon).map(Badge::Soon))
}

/// The best known prize that was won, and not only one it was nominated for. It is told like
/// `Won 4 Oscars. 159 wins & 220 nominations total`.
fn prize(told: &str) -> Option<Prize> {
    let won = told.split('.').map(str::trim).find_map(|words| words.strip_prefix("Won "))?;
    [("Oscar", Prize::Oscar), ("Emmy", Prize::Emmy), ("Golden Globe", Prize::GoldenGlobe), ("BAFTA", Prize::Bafta)]
        .into_iter()
        .find_map(|(name, prize)| won.contains(name).then_some(prize))
}

impl Catalog {
    /// Where a title is among the most popular ones of its kind, if that is far up.
    async fn place(self: &Arc<Self>, title: &Title) -> Option<usize> {
        let list = List::Titles { kind: title.kind, shelf: Shelf::Popular, genre: None };
        let titles = match self.whole(&list) {
            Some(page) => page.titles,
            None => self.fetch_all(&list, None).await.ok()?.titles,
        };
        let is_it = |other: &Title| {
            other.id == title.id
                || title.imdb.is_some() && other.imdb == title.imdb
                || title.tmdb.is_some() && other.tmdb == title.tmdb
        };
        titles.iter().take(PLACES).position(is_it).map(|index| index + 1)
    }
}

/// Such as `new 3`, `top 8` or `won`, for a look at each of them.
fn example(told: &str, kind: Kind) -> Option<Badge> {
    let (what, number) = told.split_once(' ').unwrap_or((told, "2"));
    let number: u32 = number.parse().ok()?;
    match what {
        "new" => Some(Badge::New(number)),
        "soon" => Some(Badge::Soon(number)),
        "top" => Some(Badge::Top(kind, number as usize)),
        "won" => Some(Badge::Won(Prize::Emmy)),
        _ => None,
    }
}

impl Backend {
    /// The same if it is news. Less is looked up for that.
    pub async fn news(self: Arc<Self>, title: Title) -> Option<Badge> {
        let _turn = LOOKS.acquire().await.ok()?;
        let badge = if crate::scores::stand_in("POLARITY_BADGES").is_some() {
            self.badge(title).await
        } else if title.anime {
            // Where anime is listed there is a limit for how often one may ask.
            None
        } else if title.kind == Kind::Movie {
            self.catalog.place(&title).await.map(|place| Badge::Top(title.kind, place))
        } else {
            self.badge(title).await
        };
        badge.filter(|badge| badge.is_news())
    }

    /// What is worth telling about a title at first sight.
    pub async fn badge(self: Arc<Self>, title: Title) -> Option<Badge> {
        if title.is_file() {
            return None;
        }
        if let Some(told) = crate::scores::stand_in("POLARITY_BADGES") {
            return example(told[&title.name].as_str()?, title.kind);
        }
        let id = self.catalog.id_of(&title).await;
        let meta = match self.catalog.remembered_title(title.kind, &id) {
            Some((meta, true)) => Some(meta),
            known => self.catalog.title(title.kind, &id).await.ok().or(known.map(|(meta, _)| meta)),
        };
        let place = self.catalog.place(&title).await.map(|place| (title.kind, place));
        Badge::of(meta.as_ref(), place, title.season, crate::calendar::today())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn show(episodes: &[(u32, u32, &str)], awards: Option<&str>) -> Meta {
        let videos: Vec<_> = episodes
            .iter()
            .map(|(season, episode, day)| {
                serde_json::json!({
                    "id": format!("tt1:{season}:{episode}"), "title": "", "season": season, "episode": episode, "released": day,
                })
            })
            .collect();
        let mut meta: Meta =
            serde_json::from_value(serde_json::json!({"id": "tt1", "type": "series", "name": "A", "videos": videos}))
                .unwrap();
        meta.details.awards = awards.map(str::to_owned);
        meta
    }

    fn day(day: &str) -> NaiveDate {
        day.parse().unwrap()
    }

    #[test]
    fn a_season_is_news_only_around_its_beginning() {
        let of = |episodes: &[(u32, u32, &str)], own| of_seasons(&show(episodes, None), own, day("2026-12-24"));
        let first = (1, 1, "2024-01-01T00:00:00.000Z");
        assert_eq!(of(&[first, (2, 1, "2026-12-20"), (2, 2, "2026-12-27")], None), Some(Badge::New(2)));
        assert_eq!(of(&[first, (2, 1, "2027-01-20")], None), Some(Badge::Soon(2)));
        assert_eq!(of(&[first, (2, 1, "2027-06-20")], None), None, "nobody waits that long");
        assert_eq!(of(&[first, (2, 1, "2026-11-01"), (2, 9, "2026-12-23")], None), None, "it is on for weeks");
        assert_eq!(of(&[first, (2, 1, "2026-12-20"), (3, 1, "2027-06-01")], None), Some(Badge::New(2)));
        assert_eq!(of(&[(1, 1, "2026-12-23")], None), None, "all of the show is new");
        assert_eq!(of(&[(2, 1, "2026-12-20")], Some(1)), None, "the card is about another season");
    }

    #[test]
    fn only_great_prizes_that_were_won_count() {
        assert_eq!(prize("Won 4 Oscars. 159 wins & 220 nominations total"), Some(Prize::Oscar));
        assert_eq!(prize("Won 16 Primetime Emmys. 169 wins & 269 nominations total."), Some(Prize::Emmy));
        assert_eq!(prize("Won 1 BAFTA Film Award. 3 wins"), Some(Prize::Bafta));
        assert_eq!(prize("Nominated for 7 Oscars. 21 wins & 42 nominations total"), None);
        assert_eq!(prize("12 wins & 3 nominations"), None);
        assert_eq!(prize("Won 2 prizes."), None);
    }

    #[test]
    fn there_is_one_at_most_and_news_come_first() {
        let today = day("2026-12-24");
        let is_new = show(&[(3, 1, "2026-12-20")], Some("Won 1 Oscar."));
        let is_old = show(&[(3, 1, "2020-12-20")], Some("Won 1 Oscar."));
        let place = Some((Kind::Series, 3));
        assert_eq!(Badge::of(Some(&is_new), place, None, today), Some(Badge::New(3)));
        assert_eq!(Badge::of(Some(&is_old), place, None, today), Some(Badge::Top(Kind::Series, 3)));
        assert_eq!(Badge::of(Some(&is_old), None, None, today), Some(Badge::Won(Prize::Oscar)));
        assert_eq!(Badge::of(None, None, None, today), None);
    }
}
