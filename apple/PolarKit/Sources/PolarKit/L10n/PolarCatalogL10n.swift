import Foundation
import PolarFFI

/// Localizes built-in Rust catalog shelves, Discover catalogs, and canonical genre slugs
/// for iOS 17+ and tvOS 17+ while preserving unknown/custom add-on titles verbatim.
///
/// Canonical English genre slugs (e.g. `"Sci-Fi"`, `"Action"`) must remain untranslated
/// when passed to TMDB / Rust / add-on APIs; call `genreLabel(_:)` strictly for display.
public enum PolarCatalogL10n: Sendable {
    // MARK: - Media Kind Labels

    /// Localized singular media-kind badge (`"Show"` or `"Movie"`).
    public static func mediaKindLabel(_ kind: String) -> String {
        if kind == "series" {
            return PolarL10n.string("apple_browse.show", defaultValue: "Show")
        }
        return L10n.Media.movie
    }

    // MARK: - Rust Shelf Localization

    /// Localizes a Rust `Shelf` descriptor (`home_shelves` / `todays_shelves` or synthetic
    /// Home/Discover/Section shelves), falling back cleanly to `shelf.title` for custom add-ons.
    public static func shelfTitle(_ shelf: Shelf) -> String {
        switch shelf.kind {
        case .because:
            return becauseShelfTitle(rawTitle: shelf.title)
        case .catalog:
            return catalogShelfTitle(shelf)
        }
    }

    /// Localizes standard string shelf IDs (e.g. `continue_watching`, `trending_movies`,
    /// `trending_tv`, `popular_movies`, `popular_tv`, `top_movies`, `top_tv`, `anime_trending`,
    /// `anime_popular`, `genre:<id>`), falling back to `fallback` for custom/unknown IDs.
    public static func shelfTitle(id: String, fallback: String) -> String {
        let trimmed = id.trimmingCharacters(in: .whitespacesAndNewlines)
        let normalized = trimmed.lowercased()

        if normalized.hasPrefix("genre:") {
            let slug = String(trimmed.dropFirst("genre:".count))
            return localizedKnownGenre(slug) ?? fallback
        }

        switch normalized {
        case "continue_watching":
            return L10n.Browse.continueWatching
        case "trending_movies":
            return PolarL10n.string("apple_browse.shelfTrendingMovies", defaultValue: "Trending Movies")
        case "trending_tv", "trending_series":
            return PolarL10n.string("apple_browse.shelfTrendingSeries", defaultValue: "Trending Series")
        case "popular_movies":
            return PolarL10n.string("apple_browse.shelfPopularMovies", defaultValue: "Popular Movies")
        case "popular_tv", "popular_series":
            return PolarL10n.string("apple_browse.shelfPopularSeries", defaultValue: "Popular Series")
        case "top_movies", "top_rated_movies":
            return PolarL10n.string("apple_browse.shelfTopRatedMovies", defaultValue: "Top Rated Movies")
        case "top_tv", "top_series", "top_rated_series":
            return PolarL10n.string("apple_browse.shelfTopRatedSeries", defaultValue: "Top Rated Series")
        case "new_movies":
            return PolarL10n.string("apple_browse.shelfNewMovies", defaultValue: "New Movies")
        case "new_tv", "new_series":
            return PolarL10n.string("apple_browse.shelfNewSeries", defaultValue: "New Series")
        case "gems_movies", "hidden_gems":
            return PolarL10n.string("apple_browse.shelfHiddenGems", defaultValue: "Hidden Gems")
        case "gems_tv", "gems_series":
            return PolarL10n.string("apple_browse.shelfHiddenGemSeries", defaultValue: "Hidden Gem Series")
        case "classics_movies":
            return PolarL10n.string("apple_browse.shelfClassicMovies", defaultValue: "Classic Movies")
        case "classics_tv", "classics_series":
            return PolarL10n.string("apple_browse.shelfClassicSeries", defaultValue: "Classic Series")
        case "anime_trending":
            return L10n.Anime.trending
        case "anime_popular":
            return L10n.Anime.popular
        case "anime_top_rated":
            return L10n.Anime.topRated
        case "anime_this_season":
            return L10n.Anime.thisSeason
        case "anime_upcoming":
            return L10n.Anime.upcoming
        case "anime_movies":
            return L10n.Anime.movies
        case "anime_airing_today":
            return L10n.Anime.airingToday
        default:
            return fallback
        }
    }

    // MARK: - Discover CatalogInfo Localization

    /// Localizes a built-in Rust `CatalogInfo` by `(kind, id)`, falling back to `catalog.title`.
    public static func catalogTitle(_ catalog: CatalogInfo) -> String {
        catalogTitle(kind: catalog.kind, id: catalog.id, fallback: catalog.title)
    }

    /// Localizes a built-in Discover catalog by `(kind, id)`, falling back to `fallback`.
    public static func catalogTitle(kind: String, id: String, fallback: String) -> String {
        switch (kind, id) {
        case ("movie", "trending"):
            return PolarL10n.string("apple_browse.shelfTrendingMovies", defaultValue: "Trending Movies")
        case ("movie", "popular"):
            return PolarL10n.string("apple_browse.shelfPopularMovies", defaultValue: "Popular Movies")
        case ("movie", "new"):
            return PolarL10n.string("apple_browse.shelfNewMovies", defaultValue: "New Movies")
        case ("movie", "top_rated"):
            return PolarL10n.string("apple_browse.shelfTopRatedMovies", defaultValue: "Top Rated Movies")
        case ("movie", "gems"):
            return PolarL10n.string("apple_browse.catalogHiddenGemMovies", defaultValue: "Hidden Gem Movies")
        case ("movie", "classics"):
            return PolarL10n.string("apple_browse.shelfClassicMovies", defaultValue: "Classic Movies")
        case ("series", "trending"):
            return PolarL10n.string("apple_browse.shelfTrendingSeries", defaultValue: "Trending Series")
        case ("series", "popular"):
            return PolarL10n.string("apple_browse.shelfPopularSeries", defaultValue: "Popular Series")
        case ("series", "new"):
            return PolarL10n.string("apple_browse.shelfNewSeries", defaultValue: "New Series")
        case ("series", "top_rated"):
            return PolarL10n.string("apple_browse.shelfTopRatedSeries", defaultValue: "Top Rated Series")
        case ("series", "gems"):
            return PolarL10n.string("apple_browse.shelfHiddenGemSeries", defaultValue: "Hidden Gem Series")
        case ("series", "classics"):
            return PolarL10n.string("apple_browse.shelfClassicSeries", defaultValue: "Classic Series")
        default:
            return fallback
        }
    }

    /// Localizes a `CatalogDestination` title live on language switches when it represents a
    /// built-in catalog, while keeping custom add-on or explicit titles intact.
    public static func destinationTitle(_ destination: CatalogDestination) -> String {
        guard destination.seedId == nil, destination.genre == nil else {
            return destination.title
        }
        if destination.contentType == "movie", destination.catalogId == "gems",
           destination.title == "Hidden Gems" {
            return PolarL10n.string("apple_browse.shelfHiddenGems", defaultValue: "Hidden Gems")
        }
        if destination.title == "New Releases" {
            return PolarL10n.string("apple_browse.shelfNewReleases", defaultValue: "New Releases")
        }
        if destination.title == "Critically Acclaimed" {
            return PolarL10n.string("apple_browse.shelfCriticallyAcclaimed", defaultValue: "Critically Acclaimed")
        }
        if destination.title == "Classics" {
            return PolarL10n.string("apple_browse.shelfClassics", defaultValue: "Classics")
        }
        if destination.title == "Trending Shows" {
            return PolarL10n.string("apple_browse.shelfTrendingShows", defaultValue: "Trending Shows")
        }
        if destination.title == "Popular Shows" {
            return PolarL10n.string("apple_browse.shelfPopularShows", defaultValue: "Popular Shows")
        }
        return catalogTitle(
            kind: destination.contentType,
            id: destination.catalogId,
            fallback: destination.title
        )
    }

    // MARK: - Composed Editorial Shelf Titles (Home / Discover / Genre Section)

    public static func popularGenreShelfTitle(genre: String, contentType: String) -> String {
        let g = genreLabel(genre)
        if contentType == "movie" {
            return PolarL10n.format("apple_browse.shelfGenrePopularMovies", defaultValue: "Popular %1$@ Movies", g)
        }
        return PolarL10n.format("apple_browse.shelfGenrePopularShows", defaultValue: "Popular %1$@ Shows", g)
    }

    public static func newGenreShelfTitle(genre: String, contentType: String) -> String {
        let g = genreLabel(genre)
        if contentType == "movie" {
            return PolarL10n.format("apple_browse.shelfGenreNewMovies", defaultValue: "New %1$@ Movies", g)
        }
        return PolarL10n.format("apple_browse.shelfGenreNewShows", defaultValue: "New %1$@ Shows", g)
    }

    public static func topRatedGenreShelfTitle(genre: String, contentType: String) -> String {
        let g = genreLabel(genre)
        if contentType == "movie" {
            return PolarL10n.format("apple_browse.shelfGenreTopRatedMovies", defaultValue: "Top Rated %1$@ Movies", g)
        }
        return PolarL10n.format("apple_browse.shelfGenreTopRatedShows", defaultValue: "Top Rated %1$@ Shows", g)
    }

    public static func acclaimedGenreShelfTitle(genre: String, contentType: String) -> String {
        let g = genreLabel(genre)
        if contentType == "movie" {
            return PolarL10n.format("apple_browse.shelfGenreAcclaimedMovies", defaultValue: "Critically Acclaimed %1$@ Movies", g)
        }
        return PolarL10n.format("apple_browse.shelfGenreAcclaimedShows", defaultValue: "Critically Acclaimed %1$@ Shows", g)
    }

    public static func acclaimedGenreOnlyShelfTitle(genre: String) -> String {
        let g = genreLabel(genre)
        return PolarL10n.format("apple_browse.shelfGenreAcclaimed", defaultValue: "Critically Acclaimed %1$@", g)
    }

    public static func newGenreReleasesShelfTitle(genre: String) -> String {
        let g = genreLabel(genre)
        return PolarL10n.format("apple_browse.shelfGenreNewReleases", defaultValue: "New %1$@ Releases", g)
    }

    public static func extraGenreShelfTitle(genre: String, contentType: String) -> String {
        let g = genreLabel(genre)
        if contentType == "movie" {
            return PolarL10n.format("apple_browse.shelfGenreMovies", defaultValue: "%1$@ Movies", g)
        }
        return PolarL10n.format("apple_browse.shelfGenreShows", defaultValue: "%1$@ Shows", g)
    }

    public static func discoverEditorialShelfTitle(
        catalogId: String,
        contentType: String,
        fallback: String = ""
    ) -> String {
        switch (contentType, catalogId) {
        case ("movie", "trending"):
            return PolarL10n.string("apple_browse.shelfTrendingMovies", defaultValue: "Trending Movies")
        case ("series", "trending"):
            return PolarL10n.string("apple_browse.shelfTrendingShows", defaultValue: "Trending Shows")
        case ("movie", "popular"):
            return PolarL10n.string("apple_browse.shelfPopularMovies", defaultValue: "Popular Movies")
        case ("series", "popular"):
            return PolarL10n.string("apple_browse.shelfPopularShows", defaultValue: "Popular Shows")
        case (_, "new"):
            return PolarL10n.string("apple_browse.shelfNewReleases", defaultValue: "New Releases")
        case (_, "top_rated"):
            return PolarL10n.string("apple_browse.shelfCriticallyAcclaimed", defaultValue: "Critically Acclaimed")
        case (_, "gems"):
            return PolarL10n.string("apple_browse.shelfHiddenGems", defaultValue: "Hidden Gems")
        case (_, "classics"):
            return PolarL10n.string("apple_browse.shelfClassics", defaultValue: "Classics")
        default:
            return fallback
        }
    }

    // MARK: - Canonical Genre Slug Localization

    /// Localizes a canonical English genre slug for display, falling back to `genre` verbatim
    /// for any custom add-on genre.
    public static func genreLabel(_ genre: String) -> String {
        localizedKnownGenre(genre) ?? genre
    }

    private static func localizedKnownGenre(_ raw: String) -> String? {
        let key = raw.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        switch key {
        case "action":
            return PolarL10n.string("apple_browse.genreAction", defaultValue: "Action")
        case "action & adventure":
            return PolarL10n.string("apple_browse.genreActionAdventure", defaultValue: "Action & Adventure")
        case "adventure":
            return PolarL10n.string("apple_browse.genreAdventure", defaultValue: "Adventure")
        case "animation":
            return PolarL10n.string("apple_browse.genreAnimation", defaultValue: "Animation")
        case "comedy":
            return PolarL10n.string("apple_browse.genreComedy", defaultValue: "Comedy")
        case "crime":
            return PolarL10n.string("apple_browse.genreCrime", defaultValue: "Crime")
        case "documentary":
            return PolarL10n.string("apple_browse.genreDocumentary", defaultValue: "Documentary")
        case "drama":
            return PolarL10n.string("apple_browse.genreDrama", defaultValue: "Drama")
        case "family":
            return PolarL10n.string("apple_browse.genreFamily", defaultValue: "Family")
        case "fantasy":
            return PolarL10n.string("apple_browse.genreFantasy", defaultValue: "Fantasy")
        case "history":
            return PolarL10n.string("apple_browse.genreHistory", defaultValue: "History")
        case "horror":
            return PolarL10n.string("apple_browse.genreHorror", defaultValue: "Horror")
        case "isekai":
            return PolarL10n.string("apple_browse.genreIsekai", defaultValue: "Isekai")
        case "iyashikei":
            return PolarL10n.string("apple_browse.genreIyashikei", defaultValue: "Iyashikei")
        case "kids":
            return PolarL10n.string("apple_browse.genreKids", defaultValue: "Kids")
        case "mecha":
            return PolarL10n.string("apple_browse.genreMecha", defaultValue: "Mecha")
        case "music":
            return PolarL10n.string("apple_browse.genreMusic", defaultValue: "Music")
        case "mystery":
            return PolarL10n.string("apple_browse.genreMystery", defaultValue: "Mystery")
        case "news":
            return PolarL10n.string("apple_browse.genreNews", defaultValue: "News")
        case "psychological":
            return PolarL10n.string("apple_browse.genrePsychological", defaultValue: "Psychological")
        case "reality":
            return PolarL10n.string("apple_browse.genreReality", defaultValue: "Reality")
        case "romance":
            return PolarL10n.string("apple_browse.genreRomance", defaultValue: "Romance")
        case "sci-fi", "science fiction":
            return PolarL10n.string("apple_browse.genreSciFi", defaultValue: "Sci-Fi")
        case "sci-fi & fantasy":
            return PolarL10n.string("apple_browse.genreSciFiFantasy", defaultValue: "Sci-Fi & Fantasy")
        case "shounen":
            return PolarL10n.string("apple_browse.genreShounen", defaultValue: "Shounen")
        case "slice of life":
            return PolarL10n.string("apple_browse.genreSliceOfLife", defaultValue: "Slice of Life")
        case "soap":
            return PolarL10n.string("apple_browse.genreSoap", defaultValue: "Soap")
        case "sports":
            return PolarL10n.string("apple_browse.genreSports", defaultValue: "Sports")
        case "supernatural":
            return PolarL10n.string("apple_browse.genreSupernatural", defaultValue: "Supernatural")
        case "talk":
            return PolarL10n.string("apple_browse.genreTalk", defaultValue: "Talk")
        case "thriller":
            return PolarL10n.string("apple_browse.genreThriller", defaultValue: "Thriller")
        case "tv movie":
            return PolarL10n.string("apple_browse.genreTvMovie", defaultValue: "TV Movie")
        case "war":
            return PolarL10n.string("apple_browse.genreWar", defaultValue: "War")
        case "war & politics":
            return PolarL10n.string("apple_browse.genreWarPolitics", defaultValue: "War & Politics")
        case "western":
            return PolarL10n.string("apple_browse.genreWestern", defaultValue: "Western")
        default:
            return nil
        }
    }

    // MARK: - Private Rust Shelf Resolvers

    private static func becauseShelfTitle(rawTitle: String) -> String {
        let watchedPrefix = "Because you watched "
        if rawTitle.hasPrefix(watchedPrefix) {
            let name = String(rawTitle.dropFirst(watchedPrefix.count))
            return L10n.Browse.becauseYouWatched(title: name)
        }
        let savedPrefix = "Because you saved "
        if rawTitle.hasPrefix(savedPrefix) {
            let name = String(rawTitle.dropFirst(savedPrefix.count))
            return PolarL10n.format(
                "apple_browse.becauseYouSaved",
                defaultValue: "Because you saved %1$@",
                name
            )
        }
        return rawTitle
    }

    private static func catalogShelfTitle(_ shelf: Shelf) -> String {
        // 1. Rust `todays_shelves` keys (`catalog/{type}/{id}` or `catalog/{type}/popular/{genre}`).
        if shelf.key.hasPrefix("catalog/") {
            if let genre = shelf.genre, !genre.isEmpty {
                return rustGenreShelfTitle(contentType: shelf.contentType, genre: genre) ?? shelf.title
            }
            return rustHomeCatalogShelfTitle(contentType: shelf.contentType, catalogId: shelf.catalogId) ?? shelf.title
        }

        // 2. HomeView genre filter shelves (`genre:{type}:{popular|new|top}:{genre}`).
        if shelf.key.hasPrefix("genre:"), let genre = shelf.genre, !genre.isEmpty {
            switch shelf.catalogId {
            case "popular":
                return popularGenreShelfTitle(genre: genre, contentType: shelf.contentType)
            case "new":
                return newGenreShelfTitle(genre: genre, contentType: shelf.contentType)
            case "top_rated":
                return acclaimedGenreShelfTitle(genre: genre, contentType: shelf.contentType)
            default:
                return shelf.title
            }
        }

        // 3. HomeView type-extra shelves (`extra:{type}:popular:{genre}`).
        if shelf.key.hasPrefix("extra:"), let genre = shelf.genre, !genre.isEmpty {
            return extraGenreShelfTitle(genre: genre, contentType: shelf.contentType)
        }

        // 4. DiscoverView editorial shelves (`disc:{type}:...`).
        if shelf.key.hasPrefix("disc:") {
            if let genre = shelf.genre, !genre.isEmpty {
                switch shelf.catalogId {
                case "popular":
                    return popularGenreShelfTitle(genre: genre, contentType: shelf.contentType)
                case "top_rated":
                    return topRatedGenreShelfTitle(genre: genre, contentType: shelf.contentType)
                case "new":
                    return newGenreReleasesShelfTitle(genre: genre)
                default:
                    return shelf.title
                }
            }
            return discoverEditorialShelfTitle(
                catalogId: shelf.catalogId,
                contentType: shelf.contentType,
                fallback: shelf.title
            )
        }

        // 5. NetflixGenreSectionView shelves (`sect:{type}:...`).
        if shelf.key.hasPrefix("sect:"), let genre = shelf.genre, !genre.isEmpty {
            switch shelf.catalogId {
            case "popular":
                return popularGenreShelfTitle(genre: genre, contentType: shelf.contentType)
            case "top_rated":
                return acclaimedGenreOnlyShelfTitle(genre: genre)
            case "new":
                return newGenreReleasesShelfTitle(genre: genre)
            default:
                return shelf.title
            }
        }

        // 6. Standard string shelf IDs or custom add-on fallback.
        return shelfTitle(id: shelf.key, fallback: shelf.title)
    }

    private static func rustHomeCatalogShelfTitle(contentType: String, catalogId: String) -> String? {
        switch (contentType, catalogId) {
        case ("movie", "trending"):
            return PolarL10n.string("apple_browse.shelfTrendingMovies", defaultValue: "Trending Movies")
        case ("series", "trending"):
            return PolarL10n.string("apple_browse.shelfTrendingSeries", defaultValue: "Trending Series")
        case ("movie", "popular"):
            return PolarL10n.string("apple_browse.shelfPopularMovies", defaultValue: "Popular Movies")
        case ("series", "popular"):
            return PolarL10n.string("apple_browse.shelfPopularSeries", defaultValue: "Popular Series")
        case ("movie", "new"):
            return PolarL10n.string("apple_browse.shelfNewMovies", defaultValue: "New Movies")
        case ("series", "new"):
            return PolarL10n.string("apple_browse.shelfNewSeries", defaultValue: "New Series")
        case ("movie", "top_rated"):
            return PolarL10n.string("apple_browse.shelfTopRatedMovies", defaultValue: "Top Rated Movies")
        case ("series", "top_rated"):
            return PolarL10n.string("apple_browse.shelfTopRatedSeries", defaultValue: "Top Rated Series")
        case ("movie", "gems"):
            return PolarL10n.string("apple_browse.shelfHiddenGems", defaultValue: "Hidden Gems")
        case ("series", "gems"):
            return PolarL10n.string("apple_browse.shelfHiddenGemSeries", defaultValue: "Hidden Gem Series")
        case ("movie", "classics"):
            return PolarL10n.string("apple_browse.shelfClassicMovies", defaultValue: "Classic Movies")
        case ("series", "classics"):
            return PolarL10n.string("apple_browse.shelfClassicSeries", defaultValue: "Classic Series")
        default:
            return nil
        }
    }

    /// Exact 17 `GENRE_SHELVES` defined in `crates/app/src/catalog.rs`.
    private static func rustGenreShelfTitle(contentType: String, genre: String) -> String? {
        switch (contentType, genre.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()) {
        case ("movie", "action"):
            return PolarL10n.string("apple_browse.shelfGenreMovieAction", defaultValue: "Action & Adventure")
        case ("movie", "sci-fi"):
            return PolarL10n.string("apple_browse.shelfGenreMovieSciFi", defaultValue: "Sci-Fi Movies")
        case ("movie", "animation"):
            return PolarL10n.string("apple_browse.shelfGenreMovieAnimation", defaultValue: "Animated Movies")
        case ("movie", "comedy"):
            return PolarL10n.string("apple_browse.shelfGenreMovieComedy", defaultValue: "Comedy Movies")
        case ("movie", "horror"):
            return PolarL10n.string("apple_browse.shelfGenreMovieHorror", defaultValue: "Horror Movies")
        case ("movie", "thriller"):
            return PolarL10n.string("apple_browse.shelfGenreMovieThriller", defaultValue: "Thrillers")
        case ("movie", "romance"):
            return PolarL10n.string("apple_browse.shelfGenreMovieRomance", defaultValue: "Romance Movies")
        case ("movie", "crime"):
            return PolarL10n.string("apple_browse.shelfGenreMovieCrime", defaultValue: "Crime Movies")
        case ("movie", "fantasy"):
            return PolarL10n.string("apple_browse.shelfGenreMovieFantasy", defaultValue: "Fantasy Movies")
        case ("movie", "documentary"):
            return PolarL10n.string("apple_browse.shelfGenreMovieDocumentary", defaultValue: "Documentaries")
        case ("series", "comedy"):
            return PolarL10n.string("apple_browse.shelfGenreSeriesComedy", defaultValue: "Comedy Series")
        case ("series", "crime"):
            return PolarL10n.string("apple_browse.shelfGenreSeriesCrime", defaultValue: "Crime Series")
        case ("series", "drama"):
            return PolarL10n.string("apple_browse.shelfGenreSeriesDrama", defaultValue: "Drama Series")
        case ("series", "sci-fi"):
            return PolarL10n.string("apple_browse.shelfGenreSeriesSciFi", defaultValue: "Sci-Fi & Fantasy Series")
        case ("series", "animation"):
            return PolarL10n.string("apple_browse.shelfGenreSeriesAnimation", defaultValue: "Animated Series")
        case ("series", "mystery"):
            return PolarL10n.string("apple_browse.shelfGenreSeriesMystery", defaultValue: "Mystery Series")
        case ("series", "documentary"):
            return PolarL10n.string("apple_browse.shelfGenreSeriesDocumentary", defaultValue: "Docuseries")
        default:
            return nil
        }
    }
}
