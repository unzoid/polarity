import type { LibraryItem, MetaPreview, Progress } from "../types";
import { IMDB_RE, uniqueBy, yearOf } from "./_shared";
import { zipText } from "./zipText";

export { yearOf };
export interface LetterboxdFilm { key: string; name: string; year?: number; imdb?: string; watchlistAt?: number; watchedAt?: number; rating?: number; }
export interface LetterboxdExport { films: LetterboxdFilm[]; unreadable: number; }
export type FilmMatch = { found: MetaPreview } | { choose: MetaPreview[] };
export interface LetterboxdChoice { watchlist: boolean; watched: boolean; }
export interface LetterboxdPlan { library: LibraryItem[]; progress: Progress[]; }

const FILES = ["watched.csv", "diary.csv", "ratings.csv", "watchlist.csv"] as const;
type FileName = (typeof FILES)[number];

export function parseCsv(text: string): string[][] {
  const rows: string[][] = [];
  let [row, field, quoted] = [[] as string[], "", false];
  const s = text.charCodeAt(0) === 0xfeff ? text.slice(1) : text;
  for (let i = 0; i < s.length; i++) {
    const c = s[i];
    if (quoted) {
      if (c !== '"') field += c;
      else if (s[i + 1] === '"') {
        field += '"';
        i++;
      } else quoted = false;
    } else if (c === '"') quoted = true;
    else if (c === ",") {
      row.push(field);
      field = "";
    } else if (c === "\n" || c === "\r") {
      if (c === "\r" && s[i + 1] === "\n") i++;
      rows.push([...row, field]);
      row = [];
      field = "";
    } else field += c;
  }
  if (field || row.length) rows.push([...row, field]);
  return rows.filter((r) => r.some((f) => f.trim()));
}

export const normaliseTitle = (title: string): string =>
  title.normalize("NFKD").replace(/\p{M}/gu, "").toLowerCase().replace(/&/g, " and ").replace(/[^\p{L}\p{N}]+/gu, " ").trim();

function day(value: string | undefined): number | undefined {
  const m = value?.trim().match(/^(\d{4})-(\d{2})-(\d{2})/);
  const t = m ? new Date(Number(m[1]), Number(m[2]) - 1, Number(m[3]), 12).getTime() : NaN;
  return Number.isFinite(t) ? t : undefined;
}

const later = (a: number | undefined, b: number | undefined) => (a === undefined ? b : b === undefined ? a : Math.max(a, b));
const SKIP_DIRS = new Set(["deleted", "orphaned", "lists", "likes"]);

function exportFile(path: string): FileName | undefined {
  const parts = path.toLowerCase().split("/");
  return parts.slice(0, -1).some((p) => SKIP_DIRS.has(p)) ? undefined : FILES.find((f) => f === parts.at(-1));
}

export function pickExportFiles(files: { path: string; text: string }[]): Map<FileName, string> {
  const picked = new Map<FileName, { depth: number; text: string }>();
  for (const f of files) {
    const name = exportFile(f.path);
    const depth = f.path.split("/").length;
    if (name && (picked.get(name)?.depth ?? Infinity) > depth) picked.set(name, { depth, text: f.text });
  }
  return new Map([...picked].map(([k, v]) => [k, v.text]));
}

export function parseLetterboxdExport(files: Map<string, string>): LetterboxdExport {
  const films = new Map<string, LetterboxdFilm>();
  let [unreadable, read] = [0, 0];
  for (const name of FILES) {
    const text = files.get(name);
    if (text === undefined) continue;
    const [head, ...rows] = parseCsv(text);
    const col = new Map((head ?? []).map((h, i) => [h.trim().toLowerCase(), i]));
    const at = (row: string[], key: string) => row[col.get(key) ?? -1]?.trim() || undefined;
    if (!col.has("name")) { unreadable++; continue; }
    read++;
    for (const row of rows) {
      const title = at(row, "name");
      if (!title) { unreadable++; continue; }
      const y = Number(at(row, "year"));
      const year = Number.isInteger(y) && y > 1800 ? y : undefined;
      const key = `${normaliseTitle(title)}|${year ?? ""}`;
      const film = films.get(key) ?? { key, name: title, year };
      const imdb = at(row, "imdbid")?.match(IMDB_RE)?.[0];
      if (imdb) film.imdb = imdb;
      const date = day(at(row, "date"));
      if (name === "watchlist.csv") film.watchlistAt = later(film.watchlistAt, date ?? 0);
      else film.watchedAt = later(film.watchedAt, day(at(row, "watched date")) ?? date ?? 0);
      if (name === "ratings.csv") {
        const stars = Number(at(row, "rating"));
        if (stars > 0 && stars <= 5) film.rating = stars;
      }
      films.set(key, film);
    }
  }
  if (!read) throw new Error("This isn't a Letterboxd export: it has no watched, diary, ratings or watchlist file.");
  return { films: [...films.values()], unreadable };
}

export const MAX_PICKED_BYTES = 200 * 1024 * 1024;

export async function readLetterboxdFiles(files: { name: string; size: number; bytes: () => Promise<Uint8Array<ArrayBuffer>> }[]): Promise<LetterboxdExport> {
  const texts: { path: string; text: string }[] = [];
  for (const f of files) {
    if (f.size > MAX_PICKED_BYTES) throw new Error(`${f.name} is too large for a Letterboxd export.`);
    const bytes = await f.bytes();
    if (bytes.length > MAX_PICKED_BYTES) throw new Error(`${f.name} is too large for a Letterboxd export.`);
    if (/\.zip$/i.test(f.name) || (bytes[0] === 0x50 && bytes[1] === 0x4b)) {
      for (const [path, text] of await zipText(bytes, (p) => !!exportFile(p))) texts.push({ path, text });
    } else texts.push({ path: f.name, text: new TextDecoder().decode(bytes) });
  }
  return parseLetterboxdExport(pickExportFiles(texts));
}

const CHOICES = 5;

export function pickMatch(film: LetterboxdFilm, results: MetaPreview[]): FilmMatch {
  const title = normaliseTitle(film.name);
  const movies = results.filter((r) => r.type === "movie" && IMDB_RE.test(r.id));
  const same = movies.filter((r) => normaliseTitle(r.name) === title);
  if (film.year === undefined) return same.length === 1 ? { found: same[0] } : { choose: (same.length ? same : movies).slice(0, CHOICES) };
  const off = (r: MetaPreview) => Math.abs((yearOf(r.releaseInfo) ?? -9) - film.year!);
  const exact = same.filter((r) => off(r) === 0);
  if (exact.length === 1) return { found: exact[0] };
  if (exact.length > 1) return { choose: exact.slice(0, CHOICES) };
  const near = same.filter((r) => off(r) === 1);
  if (near.length === 1) return { found: near[0] };
  return { choose: [...same, ...movies.filter((r) => off(r) <= 1 && !same.includes(r))].slice(0, CHOICES) };
}

export async function matchFilm(film: LetterboxdFilm, search: (query: string, year?: number) => Promise<MetaPreview[]>): Promise<FilmMatch> {
  if (film.imdb) return { found: { id: film.imdb, type: "movie", name: film.name, releaseInfo: film.year ? String(film.year) : undefined } };
  const first = film.year !== undefined ? pickMatch(film, await search(film.name, film.year)) : undefined;
  if (first && "found" in first) return first;
  const second = pickMatch(film, await search(film.name));
  if ("found" in second || !first) return second;
  return { choose: uniqueBy([...first.choose, ...second.choose], (m) => m.id).slice(0, CHOICES) };
}

export function planLetterboxdImport(films: LetterboxdFilm[], matched: Map<string, MetaPreview>, choice: LetterboxdChoice): LetterboxdPlan {
  const library = new Map<string, LibraryItem>();
  const progress = new Map<string, Progress>();
  for (const film of films) {
    const m = matched.get(film.key);
    if (!m) continue;
    const name = m.name || film.name;
    if (choice.watchlist && film.watchlistAt !== undefined && (library.get(m.id)?.addedAt ?? -1) < film.watchlistAt) {
      library.set(m.id, { id: m.id, type: "movie", name, poster: m.poster, addedAt: film.watchlistAt });
    }
    if (choice.watched && film.watchedAt !== undefined && (progress.get(m.id)?.updatedAt ?? -1) < film.watchedAt) {
      progress.set(m.id, { metaId: m.id, videoId: m.id, type: "movie", name, poster: m.poster, background: m.background, position: 1, duration: 1, updatedAt: film.watchedAt });
    }
  }
  return { library: [...library.values()], progress: [...progress.values()] };
}
