import type { LetterboxdListFilm } from "../types";
import { normaliseTitle, type LetterboxdFilm } from "./letterboxdImport";

export function isLetterboxdListLink(text: string): boolean {
  const s = text.trim().replace(/^https?:\/\//i, "");
  return /^(www\.)?letterboxd\.com\/[\w-]+\/list\/[\w-]+(\/|$|[?#])/i.test(s) || /^boxd\.it\/[A-Za-z0-9]+\/?$/.test(s);
}

export const listFilms = (films: LetterboxdListFilm[]): LetterboxdFilm[] =>
  films.map((f, i) => ({ key: `${i}|${normaliseTitle(f.name)}|${f.year ?? ""}`, name: f.name, year: f.year }));
