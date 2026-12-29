use super::*;
use serde_json::json;
use std::fmt::Write;

fn read(rows: &str) -> Snapshot {
    Snapshot::read(rows.as_bytes(), crate::parse_day("2026-03-15").unwrap()).unwrap()
}

fn ids(page: Vec<MetaPreview>) -> Vec<String> {
    page.into_iter().map(|p| p.id).collect()
}

#[test]
fn v2_facets_and_anime_mapping_survive_incomplete_rows() {
    let rows = r#"
        {"type":"movie","id":"tt001","title":"Quiet Quay","year":1995,"runtime":98,"wikidata_genres":["romantic comedy film","comedy","animated film"],"director_or_creator":"Quill","cast":["Pen",null,""],"orig_lang":"fr","country":"FR","cert_bucket":2,"tmdb_id":13,"alt_titles":["Quai"],"awards":2,"acclaim":0.95}
        {"type":"anime","id":"tt002","title":"Dusk","runtime":80,"year":"?","wikidata_genres":null}
        {"type":"anime","id":"tt003","title":"Day","runtime":60,"description":"animated series"}
        {"type":"series","id":"tt004","title":"Noon","creators":["Fern"],"networks":["Low Tide"],"runtime":0}
    "#;
    let data = read(rows);
    assert_eq!(data.len(), 4);
    let film = data.get("movie", "tt001").unwrap();
    assert_eq!(film.preview.genres, ["Romance", "Comedy", "Animation"]);
    assert_eq!(film.preview.certification.as_deref(), Some("PG"));
    assert_eq!(film.preview.release_info.as_deref(), Some("1995"));
    assert!(film.preview.poster.as_deref().unwrap().ends_with("/tt001/img"));
    assert!(film.preview.imdb_rating.is_none());
    assert_eq!(film.runtime.as_deref(), Some("98 min"));
    assert_eq!(film.details.tmdb_id, Some(13));
    assert_eq!(film.details.countries, ["FR"]);
    assert_eq!(film.details.other_titles, ["Quai"]);
    assert_eq!(film.cast, ["Pen"]);
    assert_eq!(film.director, ["Quill"]);
    assert_eq!(data.get("movie", "tt002").unwrap().preview.genres, ["Animation"]);
    assert!(data.get("series", "tt003").is_some());
    let show = data.meta("series", "tt004").unwrap();
    assert_eq!(show.director, ["Fern"]);
    assert_eq!(show.details.studios, ["Low Tide"]);
    assert!(show.videos.is_empty() && show.runtime.is_none());
    assert!(data.meta("movie", "tt004").is_none());
}

#[test]
fn normalized_series_keeps_details_and_uses_its_own_episode_ids() {
    let row = json!({
        "id":"tt17", "name":"Lantern", "type":"series", "releaseInfo":"2016–2020",
        "poster":"poster.png", "imdbRating":"8.1", "runtime":"27 min",
        "details":{"originalTitle":"Lamp", "otherTitles":["Torch"],"seasons":2,"votes":400},
        "videos":[
            {"id":"tt17:0:2", "title":"Special", "season":0, "episode":2, "overview":"The first light."},
            {"title":"Incomplete"}, null,
            {"id":"tt19:2:4", "title":"Mist", "season":2, "episode":4}
        ]
    });
    let data = read(&row.to_string());
    let show = data.meta("series", "tt17").unwrap();
    assert_eq!(show.videos.len(), 2);
    assert_eq!(show.videos[0].id, "tt17:0:2");
    assert_eq!(show.videos[0].overview.as_deref(), Some("The first light."));
    assert_eq!(show.videos[1].id, "tt17:2:4");
    assert_eq!(show.details.votes, Some(400));
    assert_eq!(show.preview.poster.as_deref(), Some("poster.png"));
    assert_eq!(data.titles().count(), 1);
    for q in ["lamp", "torch", "lantern"] {
        assert_eq!(ids(data.catalog("series", "search", 0, None, Some(q))), ["tt17"]);
    }
}

#[test]
fn malformed_rows_and_duplicates_do_not_shadow_valid_records() {
    let invalid = r#"
        broken
        {"id":"tmdb:123","type":"movie","title":"Wrong id"}
        {"id":"tt1:1:2","type":"series","name":"Episode id"}
        {"id":"tt2","type":"movie","title":"  "}
        {"id":"tt3","type":"other","name":"Unsupported"}
    "#;
    assert!(Snapshot::read(invalid.as_bytes(), 0).is_err());
    assert!(Snapshot::read(&b""[..], 0).is_err());
    let mut dirty = vec![b'x'; MAX_LINE as usize + 8];
    dirty.extend_from_slice(b"\n\xff\n");
    dirty.extend_from_slice(invalid.as_bytes());
    dirty.extend_from_slice(b"\xef\xbb\xbf{\"id\":\"tt2\",\"type\":\"movie\",\"title\":\"A\"}\r\n");
    dirty.extend_from_slice(br#"{"id":"tt2","type":"movie","title":"B"}"#);
    let data = Snapshot::read(&dirty[..], 0).unwrap();
    assert_eq!(data.len(), 1);
    assert_eq!(data.get("movie", "tt2").unwrap().preview.name, "A");
}

#[test]
fn search_folds_aliases_and_filters_before_paging() {
    let data = read(
        r#"
        {"id":"tt1","type":"movie","title":"Cloud Café","sitelinks":150,"wikidata_genres":["science fiction film"]}
        {"id":"tt2","type":"movie","title":"Café-Noir","wikidata_genres":["Sci-Fi"]}
        {"id":"tt3","type":"movie","title":"Tea","alt_titles":["Café","喫茶店"],"wikidata_genres":["Drama"]}
        {"id":"tt4","type":"movie","title":"Decafeteria"}
        {"id":"tt5","type":"series","name":"Cafe"}
    "#,
    );
    let query = |skip, genre, q| ids(data.catalog("movie", "search", skip, genre, Some(q)));
    assert_eq!(query(0, None, " CAFE\u{301} "), ["tt3", "tt2", "tt1", "tt4"]);
    assert_eq!(query(1, Some("science fiction"), "café"), ["tt1"]);
    assert_eq!(query(0, Some("sci-fi"), "Cafe NOIR"), ["tt2"]);
    assert_eq!(query(0, None, "喫茶店"), ["tt3"]);
    let oversized = "x".repeat(257);
    for q in [" ", "---", "tea cafe", &oversized] {
        assert!(query(0, None, q).is_empty());
    }
    assert!(query(MAX_SKIP + 1, None, "cafe").is_empty());
    assert!(data.catalog("movie", "popular", 0, Some(&"x".repeat(129)), None).is_empty());
    assert!(data.catalog("other", "popular", 0, None, None).is_empty());
    assert!(data.catalog("movie", "unknown", 0, None, None).is_empty());
}

#[test]
fn distinct_signals_drive_existing_catalogs_without_making_up_ratings() {
    let data = read(
        r#"
        {"id":"tt1","type":"movie","title":"The Staple","year":2002,"sitelinks":150,"acclaim":0.79}
        {"id":"tt2","type":"movie","title":"The Wave","year":2025,"recent_views":3000000,"sitelinks":8}
        {"id":"tt3","type":"movie","name":"The Find","releaseInfo":"2024","imdbRating":"9.2","details":{"votes":400}}
        {"id":"tt4","type":"movie","name":"Today","details":{"released":"2026-03-15"}}
        {"id":"tt5","type":"movie","name":"Tomorrow","details":{"released":"2026-03-16"}}
    "#,
    );
    let shelf = |id| ids(data.catalog("movie", id, 0, None, None));
    assert_eq!(shelf("popular")[0], "tt1");
    assert_eq!(shelf("trending")[0], "tt2");
    assert_eq!(shelf("top_rated")[0], "tt3");
    assert_eq!(shelf("classics"), ["tt1"]);
    assert_eq!(shelf("new"), ["tt4", "tt2"]);
    assert_eq!(shelf("gems")[0], "tt3");
}

#[test]
fn discoveries_respect_runtime_boundaries_genre_synonyms_and_missing_values() {
    let data = read(
        r#"
        {"id":"tt1","type":"movie","name":"One","runtime":"1h 40m","genres":["Sci-Fi","science fiction","SCI FI"]}
        {"id":"tt2","type":"movie","title":"Two","runtime":101,"wikidata_genres":["comedy-drama film"]}
        {"id":"tt3","type":"movie","name":"Three","runtime":"2h"}
        {"id":"tt4","type":"movie","name":"Four","genres":["","  "]}
        {"id":"tt5","type":"series","title":"Five","runtime":30}
        {"id":"tt6","type":"series","name":"Six","runtime":"31 min"}
        {"id":"tt7","type":"series","name":"Seven","runtime":"unknown"}
    "#,
    );
    assert_eq!(ids(data.catalog("movie", "short", 0, None, None)), ["tt1"]);
    assert_eq!(ids(data.catalog("series", "short", 0, None, None)), ["tt5"]);
    assert_eq!(ids(data.catalog("movie", "crossovers", 0, None, None)), ["tt2"]);
    assert!(data.catalog("movie", "timecapsule", 0, None, None).is_empty());
}

#[test]
fn pages_interleave_decades_and_stay_disjoint_across_requests() {
    let mut rows = String::new();
    for i in 0..96 {
        let year = 1975 + (i % 3) * 10;
        let genre = if i % 4 == 0 { "War" } else { "Drama" };
        writeln!(
            rows,
            r#"{{"id":"tt{i}","type":"movie","title":"Ink {i}","year":{year},"wikidata_genres":["{genre}"]}}"#
        )
        .unwrap();
    }
    let data = read(&rows);
    let page = |skip| data.catalog("movie", "timecapsule", skip, Some("Drama"), None);
    let first = page(0);
    let decades: std::collections::HashSet<_> = first.iter().take(3).map(|p| &p.release_info).collect();
    assert_eq!(decades.len(), 3);
    assert_eq!(first.len(), PAGE);
    assert_eq!(ids(first), ids(page(0)));
    assert_eq!(ids(page(7))[..PAGE - 7], ids(page(0))[7..]);
    let all: Vec<_> = (0..4).flat_map(|i| ids(page(i * PAGE_SIZE))).collect();
    assert_eq!(all.len(), 72);
    assert_eq!(all.iter().collect::<std::collections::HashSet<_>>().len(), all.len());
    let shelf = &data.movies["timecapsule"];
    assert_ne!(shelf.page(0, |_| true, 0), shelf.page(0, |_| true, 1));
}

#[test]
#[ignore = "large synthetic snapshot for checking load and query costs"]
fn large_snapshot() {
    use std::time::Instant;
    let mut rows = String::new();
    for i in 0..100_000 {
        let year = 1950 + i % 76;
        let links = (i * 13) % 141;
        writeln!(rows, r#"{{"id":"tt{i:07}","type":"movie","title":"The Reach {i}","year":{year},"sitelinks":{links},"runtime":90,"wikidata_genres":["crime film","action film"],"alt_titles":["The Bay {i}"]}}"#).unwrap();
    }
    let start = Instant::now();
    let data = read(&rows);
    eprintln!("Loaded {} rows in {:?}", data.len(), start.elapsed());
    assert_eq!(data.len(), 100_000);
    for (id, genre, query, expected) in [
        ("popular", None, None, PAGE),
        ("timecapsule", Some("Drama"), None, 0),
        ("search", None, Some("bay"), PAGE),
        ("search", None, Some("unmatched"), 0),
    ] {
        let start = Instant::now();
        let result = data.catalog("movie", id, MAX_SKIP, genre, query);
        eprintln!("{id} {query:?} in {:?}", start.elapsed());
        assert_eq!(result.len(), expected);
    }
}
