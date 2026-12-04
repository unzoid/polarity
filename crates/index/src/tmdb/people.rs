//! People and extras from TMDB: a person's page (`/person/{id}` with `combined_credits`), the crew of a
//! title's details named by id, and a title's other videos.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use futures::stream::{self, StreamExt};
use polar_addon::{Extra, MetaPreview, Person};
use serde::Deserialize;

use super::{non_empty, CreatorEntry, CrewMember, Item, Lookup, Tmdb, VideoEntry, IMG, IN_FLIGHT};
use crate::person::{PersonHit, PersonPage, Role};
use crate::Result;

/// Titles a person acts in that their page keeps.
const ACTING: usize = 30;
/// Titles a person directed or created that their page keeps.
const DIRECTING: usize = 15;
/// Titles a person wrote that their page keeps.
const WRITING: usize = 15;
/// People returned by a search query.
const MAX_PEOPLE_HITS: usize = 12;
/// IMDb-id lookups for a person's titles in flight at once (bounded globally by `Tmdb::limit`).
const LOOKUPS_AT_ONCE: usize = IN_FLIGHT;
/// A title's extras kept.
const MAX_EXTRAS: usize = 20;
/// Crew kept per title (directors, creators, writers).
const MAX_CREW: usize = 12;
/// TMDB's TV genres News, Reality and Talk: appearances as oneself, not roles.
const NOT_ROLES: [u32; 3] = [10763, 10764, 10767];

#[derive(Deserialize, Default)]
struct Credits {
    #[serde(default)]
    cast: Vec<Credit>,
    #[serde(default)]
    crew: Vec<Credit>,
}

#[derive(Clone, Deserialize)]
struct Credit {
    #[serde(default)]
    media_type: String,
    #[serde(default)]
    vote_count: Option<f64>,
    #[serde(default)]
    character: Option<String>,
    #[serde(default)]
    job: Option<String>,
    /// A show's episodes they're credited in.
    #[serde(default)]
    episode_count: Option<u32>,
    #[serde(flatten)]
    item: Item,
}

impl Credit {
    /// The app's type for it; anything not a show is a film.
    fn ty(&self) -> &'static str {
        if self.media_type == "tv" {
            "series"
        } else {
            "movie"
        }
    }

    /// (is a show, TMDB id): one title, whichever list it's in.
    fn key(&self) -> (bool, u64) {
        (self.media_type == "tv", self.item.id)
    }

    /// A role, not an appearance as oneself (a talk show's guest, a documentary's "Self").
    fn is_role(&self) -> bool {
        if self.ty() == "series" && self.item.genre_ids.iter().any(|g| NOT_ROLES.contains(g)) {
            return false;
        }
        let character = self.character.as_deref().unwrap_or("").trim().to_ascii_lowercase();
        !(character == "self"
            || character == "himself"
            || character == "herself"
            || character == "themselves"
            || character.starts_with("self ")
            || character.starts_with("self-")
            || character.starts_with("himself ")
            || character.starts_with("herself "))
    }

    fn directs(&self) -> bool {
        matches!(self.job.as_deref(), Some("Director" | "Creator"))
    }

    fn writes(&self) -> bool {
        matches!(self.job.as_deref(), Some("Screenplay" | "Writer" | "Story" | "Novel" | "Teleplay"))
    }
}

#[derive(Deserialize)]
struct PersonSearchItem {
    id: Option<u64>,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    adult: bool,
    #[serde(default)]
    popularity: f64,
    #[serde(default)]
    profile_path: Option<String>,
    #[serde(default)]
    known_for_department: Option<String>,
}

#[derive(Deserialize)]
struct PeoplePaged {
    #[serde(default)]
    results: Vec<PersonSearchItem>,
}

#[derive(Deserialize)]
struct PersonDetailPayload {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    profile_path: Option<String>,
    #[serde(default)]
    biography: Option<String>,
    #[serde(default)]
    birthday: Option<String>,
    #[serde(default)]
    deathday: Option<String>,
    #[serde(default)]
    place_of_birth: Option<String>,
    #[serde(default)]
    known_for_department: Option<String>,
    #[serde(default)]
    combined_credits: Credits,
}

impl Tmdb {
    /// People matching `query`, most popular first (adult entries skipped).
    pub async fn search_people(&self, query: &str) -> Result<Vec<PersonHit>> {
        let list: PeoplePaged = self.get("/search/person", &[("query", query), ("include_adult", "false")]).await?;
        let mut hits: Vec<(f64, PersonHit)> = list
            .results
            .into_iter()
            .filter(|p| !p.adult)
            .filter_map(|p| {
                let id = p.id?;
                let name = non_empty(p.name)?;
                Some((
                    p.popularity,
                    PersonHit {
                        id,
                        name,
                        photo: non_empty(p.profile_path).map(|path| format!("{IMG}/w185{path}")),
                        known_for: non_empty(p.known_for_department),
                    },
                ))
            })
            .collect();
        hits.sort_by(|a, b| b.0.total_cmp(&a.0));
        Ok(hits.into_iter().take(MAX_PEOPLE_HITS).map(|(_, h)| h).collect())
    }

    /// A person's page: who they are, then the titles they act in, directed, and wrote, each most
    /// notable first (by TMDB's vote count) and kept to those with an IMDb id. Deserializes
    /// `combined_credits` directly (zero Value DOM clone/double-parse) and tolerates individual
    /// credit lookup errors when other credits succeed.
    pub async fn person(&self, id: u64) -> Result<PersonPage> {
        let d: PersonDetailPayload =
            self.get(&format!("/person/{id}"), &[("append_to_response", "combined_credits")]).await?;
        let acting = notable_owned(d.combined_credits.cast, ACTING, Credit::is_role);
        let directing = notable_ref(&d.combined_credits.crew, DIRECTING, Credit::directs);
        let writing = notable_owned(d.combined_credits.crew, WRITING, Credit::writes);

        // A title in multiple lists is looked up once, passing its `original_language` to avoid
        // a 2nd sequential `/images` RTT.
        let mut seen = HashSet::new();
        let wanted: Vec<(bool, u64, Option<String>)> = acting
            .iter()
            .chain(&directing)
            .chain(&writing)
            .filter_map(|c| {
                let (series, tmdb_id) = c.key();
                seen.insert((series, tmdb_id)).then(|| (series, tmdb_id, c.item.original_language.clone()))
            })
            .collect();
        let results = stream::iter(wanted)
            .map(|(series, tmdb_id, lang)| async move {
                let res = self.lookup_with_lang(if series { "series" } else { "movie" }, tmdb_id, lang.as_deref()).await;
                ((series, tmdb_id), res)
            })
            .buffered(LOOKUPS_AT_ONCE)
            .collect::<Vec<_>>()
            .await;

        let mut found: HashMap<(bool, u64), Arc<Lookup>> = HashMap::with_capacity(results.len());
        let mut first_err = None;
        for (k, r) in results {
            match r {
                Ok(l) => {
                    found.insert(k, l);
                }
                Err(crate::IndexError::NotFound) => {}
                Err(e) => {
                    first_err.get_or_insert(e);
                }
            }
        }
        if found.is_empty() {
            if let Some(e) = first_err {
                return Err(e);
            }
        }
        let mut roles = Vec::new();
        let acting = previews(acting, "acting", &found, &mut roles);
        let directing = previews(directing, "directing", &found, &mut roles);
        let writing = previews(writing, "writing", &found, &mut roles);
        Ok(PersonPage {
            id,
            name: non_empty(d.name).unwrap_or_default(),
            photo: non_empty(d.profile_path).map(|p| format!("{IMG}/w342{p}")),
            biography: non_empty(d.biography).map(|b| b.trim().to_owned()).filter(|b| !b.is_empty()),
            born: non_empty(d.birthday),
            died: non_empty(d.deathday),
            birthplace: non_empty(d.place_of_birth),
            known_for: non_empty(d.known_for_department),
            acting,
            directing,
            writing,
            roles,
        })
    }
}

/// The credits as the app's titles, those without an IMDb id left out, each one's part added to `roles`.
fn previews(
    list: Vec<Credit>,
    kind: &str,
    found: &HashMap<(bool, u64), Arc<Lookup>>,
    roles: &mut Vec<Role>,
) -> Vec<MetaPreview> {
    list.into_iter()
        .filter_map(|c| {
            let l = found.get(&c.key())?;
            let ty = c.ty();
            let id = l.imdb_id.clone()?;
            roles.push(role(&c, kind, &id));
            Some(c.item.into_preview(ty, id, l.logos.clone()))
        })
        .collect()
}

/// What a credit says they did: the character (acting) or the job, and a show's episode count.
fn role(c: &Credit, kind: &str, id: &str) -> Role {
    let name = if kind == "acting" { c.character.as_deref() } else { c.job.as_deref() };
    Role {
        id: id.to_owned(),
        list: kind.to_owned(),
        name: name.map(str::trim).filter(|n| !n.is_empty()).map(str::to_owned),
        episodes: c.episode_count.filter(|&n| n > 0 && c.ty() == "series"),
    }
}

/// The credits `keep` lets through, each title once, most voted on first (TMDB's order among equals), at
/// most `take`.
fn notable_owned(list: Vec<Credit>, take: usize, keep: fn(&Credit) -> bool) -> Vec<Credit> {
    let mut seen = HashSet::new();
    let mut kept: Vec<Credit> = list.into_iter().filter(|c| keep(c) && seen.insert(c.key())).collect();
    // Stable, so equals keep TMDB's order.
    kept.sort_by(|a, b| b.vote_count.unwrap_or(0.0).total_cmp(&a.vote_count.unwrap_or(0.0)));
    kept.truncate(take);
    kept
}

/// Like [`notable_owned`], borrowing `list` to avoid cloning the entire `crew` vector.
fn notable_ref(list: &[Credit], take: usize, keep: fn(&Credit) -> bool) -> Vec<Credit> {
    let mut seen = HashSet::new();
    let mut kept: Vec<&Credit> = list.iter().filter(|c| keep(c) && seen.insert(c.key())).collect();
    kept.sort_by(|a, b| b.vote_count.unwrap_or(0.0).total_cmp(&a.vote_count.unwrap_or(0.0)));
    kept.into_iter().take(take).cloned().collect()
}

/// A title's directors (a show's creators) and writers from its details, each once with their TMDB id and
/// job (in `character`), for their names to open their pages.
pub(super) fn crew_typed(created_by: &[CreatorEntry], crew_list: &[CrewMember], is_series: bool) -> Vec<Person> {
    let mut out: Vec<Person> = Vec::with_capacity(MAX_CREW);
    let mut add = |id: Option<u64>, name: Option<&str>, profile_path: Option<&str>, job: &str| {
        if out.len() >= MAX_CREW {
            return;
        }
        let (Some(id), Some(name)) = (id, name.filter(|s| !s.is_empty())) else { return };
        if out.iter().any(|o| o.tmdb_id == Some(id)) {
            return;
        }
        out.push(Person {
            name: name.to_owned(),
            character: Some(job.to_owned()),
            photo: profile_path.filter(|s| !s.is_empty()).map(|path| format!("{IMG}/w185{path}")),
            tmdb_id: Some(id),
        });
    };
    if is_series {
        for p in created_by {
            add(p.id, p.name.as_deref(), p.profile_path.as_deref(), "Creator");
        }
    }
    for c in crew_list.iter().filter(|c| c.job.as_deref() == Some("Director")) {
        add(c.id, c.name.as_deref(), c.profile_path.as_deref(), "Director");
    }
    for c in crew_list.iter().filter(|c| matches!(c.job.as_deref(), Some("Screenplay" | "Writer" | "Story" | "Novel"))) {
        add(c.id, c.name.as_deref(), c.profile_path.as_deref(), "Writer");
    }
    out
}

/// A title's other videos from TMDB's `videos`: YouTube ones with a name, leaving out `trailer` (the one the
/// title's Trailer button plays), official ones first, then trailers, teasers, featurettes, behind the
/// scenes, clips and bloopers, otherwise in TMDB's order.
pub(super) fn extras_typed(videos: &[VideoEntry], trailer: Option<&str>) -> Vec<Extra> {
    let rank = |kind: &str| match kind {
        "Trailer" => 0u8,
        "Teaser" => 1,
        "Featurette" => 2,
        "Behind the Scenes" => 3,
        "Clip" => 4,
        "Bloopers" => 5,
        _ => 6,
    };
    let mut found: Vec<(bool, u8, Extra)> = videos
        .iter()
        .filter(|v| v.site.as_deref() == Some("YouTube"))
        .filter_map(|v| {
            let key = v.key.as_deref().filter(|s| !s.is_empty() && Some(*s) != trailer)?.to_owned();
            let kind = v.kind.as_deref().filter(|s| !s.is_empty()).unwrap_or("Video").to_owned();
            let name = v.name.as_deref().filter(|s| !s.is_empty()).map(str::to_owned).unwrap_or_else(|| kind.clone());
            Some((!v.official, rank(&kind), Extra { name, kind, key }))
        })
        .collect();
    found.sort_by_key(|(unofficial, rank, _)| (*unofficial, *rank));
    let mut seen = HashSet::new();
    found.into_iter().map(|(_, _, e)| e).filter(|e| seen.insert(e.key.clone())).take(MAX_EXTRAS).collect()
}

#[cfg(test)]
fn crew(d: &serde_json::Value, is_series: bool) -> Vec<Person> {
    let created_by: Vec<CreatorEntry> = serde_json::from_value(d["created_by"].clone()).unwrap_or_default();
    let crew_list: Vec<CrewMember> = serde_json::from_value(d["credits"]["crew"].clone()).unwrap_or_default();
    crew_typed(&created_by, &crew_list, is_series)
}

#[cfg(test)]
fn extras(videos: &serde_json::Value, trailer: Option<&str>) -> Vec<Extra> {
    let list: Vec<VideoEntry> = serde_json::from_value(videos.clone()).unwrap_or_default();
    extras_typed(&list, trailer)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};

    #[test]
    fn extras_are_youtube_official_first_without_the_trailer() {
        let v = |key: &str, ty: &str, official: bool| json!({ "site": "YouTube", "key": key, "type": ty, "official": official, "name": format!("{ty} {key}") });
        let videos = json!([
            v("fanclip", "Clip", false),
            v("main", "Trailer", true),
            v("making", "Behind the Scenes", true),
            v("clip", "Clip", true),
            v("feat", "Featurette", true),
            v("second", "Trailer", true),
            { "site": "Vimeo", "key": "elsewhere", "type": "Featurette", "official": true },
            v("main", "Trailer", true),
        ]);
        let keys: Vec<String> = extras(&videos, Some("main")).into_iter().map(|e| e.key).collect();
        assert_eq!(keys, ["second", "feat", "making", "clip", "fanclip"]);
        let first = &extras(&videos, Some("main"))[0];
        assert_eq!((first.name.as_str(), first.kind.as_str()), ("Trailer second", "Trailer"));
        assert!(extras(&json!(null), None).is_empty());
    }

    #[test]
    fn writing_credits_match_writer_jobs() {
        let mk = |job: &str| Credit {
            media_type: "movie".into(),
            vote_count: Some(100.0),
            character: None,
            job: Some(job.into()),
            episode_count: None,
            item: Item {
                id: 1,
                title: Some("Example".into()),
                name: None,
                poster_path: None,
                backdrop_path: None,
                overview: None,
                release_date: None,
                first_air_date: None,
                vote_average: None,
                vote_count: None,
                original_language: None,
                genre_ids: vec![],
            },
        };
        assert!(mk("Screenplay").writes());
        assert!(mk("Writer").writes());
        assert!(mk("Story").writes());
        assert!(mk("Teleplay").writes());
        assert!(!mk("Director").writes());
    }

    #[test]
    fn crew_names_directors_and_writers_by_id_once() {
        let d = json!({
            "created_by": [{ "id": 7, "name": "Ines Marchetti", "profile_path": "/im.jpg" }],
            "credits": { "crew": [
                { "id": 7, "name": "Ines Marchetti", "job": "Director" },
                { "id": 8, "name": "Paul Achebe", "job": "Screenplay" },
                { "name": "No Id", "job": "Director" },
                { "id": 9, "name": "Grip Person", "job": "Key Grip" },
            ]},
        });
        let series = crew(&d, true);
        let named: Vec<(u64, &str)> =
            series.iter().map(|p| (p.tmdb_id.unwrap(), p.character.as_deref().unwrap())).collect();
        assert_eq!(named, [(7, "Creator"), (8, "Writer")]);
        assert_eq!(series[0].photo.as_deref(), Some("https://image.tmdb.org/t/p/w185/im.jpg"));
        // A film's director comes from the credits.
        assert_eq!(crew(&d, false)[0].character.as_deref(), Some("Director"));
    }

    #[test]
    fn a_role_is_the_character_or_the_job_with_a_shows_episodes() {
        let credit = |v: Value| serde_json::from_value::<Credit>(v).unwrap();
        let show = credit(json!({ "id": 1, "media_type": "tv", "character": " Nora ", "episode_count": 12 }));
        let r = role(&show, "acting", "tt0000001");
        assert_eq!(
            (r.id.as_str(), r.list.as_str(), r.name.as_deref(), r.episodes),
            ("tt0000001", "acting", Some("Nora"), Some(12))
        );
        let film =
            credit(json!({ "id": 2, "media_type": "movie", "character": "", "job": "Director", "episode_count": 3 }));
        let r = role(&film, "acting", "tt0000002");
        assert_eq!((r.name, r.episodes), (None, None));
        assert_eq!(role(&film, "directing", "tt0000002").name.as_deref(), Some("Director"));
    }

    #[test]
    fn roles_leave_out_appearances_as_oneself() {
        let credit = |v: Value| serde_json::from_value::<Credit>(v).unwrap();
        assert!(credit(json!({ "id": 1, "media_type": "movie", "character": "Nora" })).is_role());
        assert!(!credit(json!({ "id": 1, "media_type": "movie", "character": "Self - Host" })).is_role());
        assert!(!credit(json!({ "id": 1, "media_type": "movie", "character": "Herself" })).is_role());
        assert!(!credit(json!({ "id": 1, "media_type": "tv", "character": "Guest", "genre_ids": [10767] })).is_role());
        assert!(credit(json!({ "id": 1, "media_type": "tv", "character": "Elias", "genre_ids": [18] })).is_role());
    }
}
