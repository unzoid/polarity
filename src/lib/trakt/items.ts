import { parseVideoId } from "../library/identity";
import { isRecord, num, str } from "../parse";
import { buildSyncBody, IMDB_RE } from "../syncCore/sync";
import type { ContentType } from "../types";

export type TraktRef = { kind: "movie"; imdb: string } | { kind: "show"; imdb: string } | { kind: "episode"; imdb: string; season: number; number: number };
export interface SyncItem { ref: TraktRef; extra?: Record<string, string | number> }

export function traktRefOf(videoId: string, type: ContentType): TraktRef | undefined {
  const v = parseVideoId(videoId);
  if (!v || v.title.kind !== "imdb") return undefined;
  const imdb = v.title.value;
  return v.episode === undefined ? { kind: type === "movie" ? "movie" : "show", imdb } : { kind: "episode", imdb, season: v.season ?? 1, number: v.episode };
}

export const videoIdOf = (ref: TraktRef) => (ref.kind === "episode" ? `${ref.imdb}:${ref.season}:${ref.number}` : ref.imdb);

export const scrobbleBody = (ref: TraktRef): Record<string, unknown> =>
  ref.kind === "episode" ? { show: { ids: { imdb: ref.imdb } }, episode: { season: ref.season, number: ref.number } } : { [ref.kind]: { ids: { imdb: ref.imdb } } };

export const syncBody = (items: SyncItem[]) => buildSyncBody(items, (r) => ({ imdb: r.imdb }));

export function readTraktItem(v: unknown): TraktRef | undefined {
  if (!isRecord(v)) return undefined;
  const imdbOf = (o: unknown) => { const id = isRecord(o) && isRecord(o.ids) ? str(o.ids.imdb) : undefined; return id && IMDB_RE.test(id) ? id : undefined; };
  const type = str(v.type);
  if (type === "movie") { const imdb = imdbOf(v.movie); return imdb ? { kind: "movie", imdb } : undefined; }
  const imdb = imdbOf(v.show);
  if (!imdb) return undefined;
  if (type === "show") return { kind: "show", imdb };
  if (type === "episode" && isRecord(v.episode)) {
    const [season, number] = [num(v.episode.season), num(v.episode.number)];
    if (season !== undefined && number !== undefined && season >= 0 && number >= 1) return { kind: "episode", imdb, season, number };
  }
  return undefined;
}
