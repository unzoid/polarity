import { t, type PlainKey } from "../i18n";

/**
 * Where the app's data comes from, for Settings → About → Credits. TMDB and
 * TheTVDB ask for theirs; the rest are courtesy. docs/data-sources.md lists
 * every source. Swapping a source means
 * changing its entry here too. Bundled artwork whose licence asks for credit
 * (Twemoji's flags, CC BY 4.0) is credited here as well (docs/licensing.md).
 */
export interface Credit {
  name: string;
  /** Its site; none when it has no page of its own. */
  url?: string;
  /** What the app takes from it. */
  readonly use: string;
}

/** TMDB's required notice, in the words of its API terms of use (themoviedb.org/api-terms-of-use). */
export const TMDB_NOTICE = "This application uses TMDB and the TMDB APIs but is not endorsed, certified, or otherwise approved by TMDB.";

/** Trakt's required line for apps using its API (developer.trakt.tv, API use policy). */
export const TRAKT_NOTICE = "Polarity is not endorsed or certified by Trakt.";

/** Simkl's mark beside "View on Simkl" (#319): whose it is and where the file came from. */
export const SIMKL_MARK_CREDIT =
  "The Simkl mark is a trademark of Simkl, shown unchanged from the file its API rules provide (api.simkl.org/api-rules); Polarity is not endorsed by Simkl.";

const credit = (name: string, getUse: () => string, url?: string): Credit => {
  const entry = (url ? { name, url } : { name }) as Credit;
  Object.defineProperty(entry, "use", { enumerable: true, get: getUse });
  return entry;
};

const plainCredit = (name: string, key: PlainKey, url?: string): Credit => credit(name, () => t(key), url);

export const CREDITS: Credit[] = [
  plainCredit("TMDB", "settings.about.credit.tmdb", "https://www.themoviedb.org"),
  plainCredit("Cinemeta (Stremio)", "settings.about.credit.cinemeta", "https://www.stremio.com"),
  plainCredit("IMDb", "settings.about.credit.imdb", "https://www.imdb.com"),
  plainCredit("AniList", "settings.about.credit.anilist", "https://anilist.co"),
  plainCredit("ani.zip", "settings.about.credit.aniZip"),
  plainCredit("Fribb/anime-lists", "settings.about.credit.fribb", "https://github.com/Fribb/anime-lists"),
  plainCredit("TheTVDB", "settings.about.credit.thetvdb", "https://thetvdb.com"),
  plainCredit("MyAnimeList, via Jikan", "settings.about.credit.jikan", "https://jikan.moe"),
  plainCredit("MyAnimeList", "settings.about.credit.mal", "https://myanimelist.net"),
  credit("Trakt", () => t("settings.about.credit.trakt", { notice: TRAKT_NOTICE }), "https://trakt.tv"),
  credit("Simkl", () => t("settings.about.credit.simkl", { notice: SIMKL_MARK_CREDIT }), "https://simkl.com"),
  plainCredit("Anime Filler List", "settings.about.credit.animeFillerList", "https://www.animefillerlist.com"),
  plainCredit("AniSkip", "settings.about.credit.aniskip", "https://aniskip.com"),
  plainCredit("IntroDB", "settings.about.credit.introdb", "https://introdb.app"),
  plainCredit("MDBList", "settings.about.credit.mdblist", "https://mdblist.com"),
  plainCredit("OMDb", "settings.about.credit.omdb", "https://www.omdbapi.com"),
  plainCredit("Seekr", "settings.about.credit.seekr", "https://seekr.tv"),
  plainCredit("OpenSubtitles", "settings.about.credit.openSubtitles", "https://www.opensubtitles.com"),
  plainCredit("Twemoji", "settings.about.credit.twemoji", "https://github.com/twitter/twemoji"),
  plainCredit("Wikidata", "settings.about.credit.wikidata", "https://www.wikidata.org"),
  plainCredit(
    "static-retrieval-mrl-en-v1 (Sentence Transformers)",
    "settings.about.credit.sentenceTransformers",
    "https://huggingface.co/sentence-transformers/static-retrieval-mrl-en-v1",
  ),
];
