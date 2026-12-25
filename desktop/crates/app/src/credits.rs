//! Who tells the app what it knows.

use polarity_backend::words::t;

/// TMDB asks for these words.
pub const NOTICE: &str =
    "This application uses TMDB and the TMDB APIs but is not endorsed, certified, or otherwise approved by TMDB.";

/// What the services one can sign in to ask for.
// In every language.
pub const ACCOUNTS: &str =
    "Uses the APIs of Trakt, Simkl, AniList and MyAnimeList, but is not endorsed or certified by any of them.";

/// Each with what comes from it.
pub fn credits() -> [(&'static str, &'static str); 22] {
    [
        ("TMDB", t("Films, shows, people and artwork, with your own key")),
        ("Cinemeta and Metahub (Stremio)", t("Films, shows and artwork")),
        ("IMDb", t("Search, trailers and what people think of episodes")),
        ("AniList", t("The anime catalog")),
        ("MyAnimeList, via Jikan", t("Anime AniList does not have")),
        ("TheTVDB", t("Which episode of an anime is which")),
        ("ani.zip", t("Names and pictures of anime episodes")),
        ("Fribb/anime-lists", t("Which anime belongs to which show")),
        ("Anime Filler List", t("Which episodes are fillers")),
        ("AniSkip and IntroDB", t("Where intros and credits are")),
        ("OpenSubtitles", t("Subtitles")),
        ("MDBList", t("Scores from Rotten Tomatoes, Metacritic, Letterboxd and others")),
        ("OMDb", t("Scores from Rotten Tomatoes and Metacritic, and prizes")),
        ("Seekr", t("Pictures of the film as you point at the timeline")),
        ("Letterboxd", t("The lists you bring from there")),
        ("Wikidata", t("What titles are about, for searches that describe them")),
        ("static-retrieval-mrl-en-v1 (Sentence Transformers)", t("The words of such searches")),
        ("Simkl and Trakt", t("What you watched there, from simkl.com and trakt.tv")),
        ("Notionists by Zoish and Thumbs by DiceBear", t("The pictures of the profiles")),
        ("Jebulon, Wikimedia Commons (CC0)", t("The clouds behind the subtitles in Settings")),
        ("flag-icons by Panayiotis Lipiridis (MIT)", t("The flags beside languages")),
        ("Simple Icons", t("The marks of other services, which belong to them")),
    ]
}
