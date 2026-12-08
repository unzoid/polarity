import { t, type TranslateFn } from "../i18n";
import type { ContentType } from "../types";

/**
 * Genres you can browse by, per type: the names the index's catalogs take
 * (crates/index tmdb.rs `genre_id`). TV has fewer: TMDB folds some together.
 */
export const BROWSE_GENRES: Record<ContentType, string[]> = {
  movie: ["Action", "Adventure", "Animation", "Comedy", "Crime", "Documentary", "Drama", "Family", "Fantasy", "History", "Horror", "Music", "Mystery", "Romance", "Sci-Fi", "Thriller", "War", "Western"],
  series: ["Action", "Animation", "Comedy", "Crime", "Documentary", "Drama", "Family", "Mystery", "Sci-Fi", "War", "Western"],
};

/** Every genre either type has, for Search. */
export const ALL_GENRES = [...new Set([...BROWSE_GENRES.movie, ...BROWSE_GENRES.series])].sort();

/** A handful to start a search from (the navbar's suggestions, the phone's Search page); every genre is in Movies, Series and Anime → Browse. */
export const SEARCH_GENRES = ["Action", "Comedy", "Drama", "Horror", "Sci-Fi", "Thriller", "Romance", "Documentary"];
export const SEARCH_ANIME = ["Isekai", "Shounen", "Slice of Life", "Mecha", "Iyashikei", "Psychological"];

/** Returns the localized display label for a canonical English genre slug, falling back to the raw name. */
export function genreLabel(genre: string, translate: TranslateFn = t): string {
  switch (genre) {
    case "Action": return translate("browse.genre.action");
    case "Adventure": return translate("browse.genre.adventure");
    case "Animation": return translate("browse.genre.animation");
    case "Comedy": return translate("browse.genre.comedy");
    case "Crime": return translate("browse.genre.crime");
    case "Documentary": return translate("browse.genre.documentary");
    case "Drama": return translate("browse.genre.drama");
    case "Family": return translate("browse.genre.family");
    case "Fantasy": return translate("browse.genre.fantasy");
    case "History": return translate("browse.genre.history");
    case "Horror": return translate("browse.genre.horror");
    case "Isekai": return translate("browse.genre.isekai");
    case "Iyashikei": return translate("browse.genre.iyashikei");
    case "Mecha": return translate("browse.genre.mecha");
    case "Music": return translate("browse.genre.music");
    case "Mystery": return translate("browse.genre.mystery");
    case "Psychological": return translate("browse.genre.psychological");
    case "Romance": return translate("browse.genre.romance");
    case "Sci-Fi": return translate("browse.genre.sciFi");
    case "Shounen": return translate("browse.genre.shounen");
    case "Slice of Life": return translate("browse.genre.sliceOfLife");
    case "Thriller": return translate("browse.genre.thriller");
    case "War": return translate("browse.genre.war");
    case "Western": return translate("browse.genre.western");
    default: return genre;
  }
}

/** The genre a search names outright ("horror", "sci fi", or active locale label), if any. */
export function genreOf(query: string): string | undefined {
  const q = query.trim().toLowerCase().replace(/[\s_-]+/g, "");
  if (!q) return undefined;
  const alias: Record<string, string> = { scifi: "Sci-Fi", sciencefiction: "Sci-Fi", animated: "Animation", docs: "Documentary", documentaries: "Documentary" };
  return (
    alias[q] ??
    ALL_GENRES.find((g) => {
      const enNorm = g.toLowerCase().replace(/[\s_-]+/g, "");
      if (enNorm === q.replace(/s$/, "") || g.toLowerCase().replace(/-/g, "") === q) return true;
      const locNorm = genreLabel(g).toLowerCase().replace(/[\s_-]+/g, "");
      return locNorm === q;
    })
  );
}
