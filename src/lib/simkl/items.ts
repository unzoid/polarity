import { parseVideoId } from "../library/identity";
import { isRecord, str } from "../parse";
import { buildSyncBody, IMDB_RE, positiveInt, sameMediaRef } from "../syncCore/sync";
import type { ContentType } from "../types";

export type SimklIds = { imdb: string } | { kitsu: number };
export type SimklRef = { kind: "movie"; ids: SimklIds } | { kind: "show"; ids: SimklIds } | { kind: "episode"; ids: SimklIds; season?: number; number: number };
export interface SimklSyncItem { ref: SimklRef; extra?: Record<string, string | number> }
export type SimklKind = "shows" | "movies" | "anime";
export type SimklStatus = "watching" | "plantowatch" | "hold" | "completed" | "dropped";
export const SIMKL_KINDS: readonly SimklKind[] = ["shows", "movies", "anime"];
export const SIMKL_STATUSES: readonly SimklStatus[] = ["watching", "plantowatch", "hold", "completed", "dropped"];
export const positiveId = positiveInt;
export const simklKindOf = (ref: SimklRef): SimklKind => (ref.kind === "movie" ? "movies" : "kitsu" in ref.ids ? "anime" : "shows");
export const simklTitleOf = (v: unknown) => (isRecord(v) ? (isRecord(v.movie) ? v.movie : isRecord(v.show) ? v.show : isRecord(v.anime) ? v.anime : undefined) : undefined);

export function simklRefOf(videoId: string, type: ContentType): SimklRef | undefined {
  const v = parseVideoId(videoId);
  if (!v) return undefined;
  const ids: SimklIds = v.title.kind === "imdb" ? { imdb: v.title.value } : { kitsu: Number(v.title.value) };
  if (v.episode === undefined) return { kind: type === "movie" ? "movie" : "show", ids };
  return "kitsu" in ids ? { kind: "episode", ids, number: v.episode } : { kind: "episode", ids, season: v.season ?? 1, number: v.episode };
}

export const sameSimklRef = (a: SimklRef, b: SimklRef): boolean => sameMediaRef(a, b, (x, y) => JSON.stringify(x.ids) === JSON.stringify(y.ids));
export const simklScrobbleBody = (ref: SimklRef): Record<string, unknown> =>
  ref.kind !== "episode" ? { [ref.kind]: { ids: ref.ids } } : ref.season === undefined ? { anime: { ids: ref.ids }, episode: { number: ref.number } } : { show: { ids: ref.ids }, episode: { season: ref.season, number: ref.number } };
export const simklSyncBody = (items: SimklSyncItem[]) => buildSyncBody(items, (r) => r.ids);
export const polarityIdOf = (kind: SimklKind, ids: unknown): string | undefined => polarityIdsOf(kind, ids)[0];

export function polarityIdsOf(kind: SimklKind, ids: unknown): string[] {
  if (!isRecord(ids)) return [];
  const imdb = str(ids.imdb), kitsu = kind === "anime" ? positiveId(ids.kitsu) : undefined;
  return [...(kitsu ? [`kitsu:${kitsu}`] : []), ...(imdb && IMDB_RE.test(imdb) ? [imdb] : [])];
}
