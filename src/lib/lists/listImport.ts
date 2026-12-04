import { cachedAniZip, episodeMatcher, regularEpisodes, type AniZip } from "../anime/anizip";
import { animeLinks } from "../anime/links";
import { api } from "../api";
import type { AnimeLink } from "../library/identity";
import { concurrency } from "../net/limiter";
import { call } from "../platform/bridge";
import { mergeLibraryItem, watchedProgress, type ImportChoice } from "../syncCore/sync";
import type { ContentType, LibraryItem, Meta, Progress, Video } from "../types";
import type { ListEntry } from "./entry";
import { listClient, type ListService } from "./services";

export interface ListedIds { imdb_id?: string | null; kitsu_id?: number | null }
export interface ListImportDeps {
  idKey: "anilist" | "mal"; links: () => Promise<AnimeLink[]>; listed: (id: number) => Promise<ListedIds | null>;
  aniZip: (id: number) => Promise<AniZip | null>; meta: (type: ContentType, id: string) => Promise<Meta | null>;
  run?: <T>(task: () => Promise<T>) => Promise<T>; step?: (done: number, of: number) => void;
}
export type ListChoice = ImportChoice;
export interface ListPreview { entries: ListEntry[]; films: number; shows: number; watched: number; adult: number }
export interface ListPlan { library: LibraryItem[]; progress: Progress[]; unlinked: number; unmatched: number }

export const listImportDeps = (service: ListService, step?: ListImportDeps["step"]): ListImportDeps => {
  const { idKey } = listClient(service);
  return {
    idKey, links: animeLinks, run: concurrency(4), step,
    listed: (id) => call<ListedIds | null>("anime_ids", { key: `${idKey}_id`, value: String(id) }),
    aniZip: (id) => cachedAniZip(idKey === "mal" ? { mal_id: id } : { anilist_id: id }),
    meta: (type, id) => api.meta(type, id),
  };
};

const isFilm = (e: ListEntry) => e.format === "MOVIE";
const pickId = (m?: ListedIds | null) => m?.imdb_id ?? (m?.kitsu_id ? `kitsu:${m.kitsu_id}` : undefined);
export const watchedOf = (e: ListEntry): number =>
  isFilm(e) ? (e.progress > 0 || e.status === "COMPLETED" || e.repeat > 0 ? 1 : 0) : Math.max(e.progress, e.status === "COMPLETED" ? (e.episodes ?? 0) : 0);

export function previewList(entries: ListEntry[], showAdult: boolean): ListPreview {
  const kept = entries.filter((e) => showAdult || !e.isAdult), films = kept.filter(isFilm).length;
  return { entries: kept, films, shows: kept.length - films, watched: kept.reduce((n, e) => n + watchedOf(e), 0), adult: entries.length - kept.length };
}

async function playId(e: ListEntry, links: AnimeLink[], deps: ListImportDeps): Promise<{ id: string; zip?: AniZip | null } | undefined> {
  const direct = links.find((l) => l[deps.idKey] === e.mediaId)?.canonical ?? pickId(await deps.listed(e.mediaId).catch(() => null));
  if (direct) return { id: direct };
  const zip = await deps.aniZip(e.mediaId).catch(() => null), id = pickId(zip?.mappings);
  return id ? { id, zip } : undefined;
}

async function watchedVideos(e: ListEntry, id: string, meta: Meta, n: number, zip: AniZip | null | undefined, deps: ListImportDeps): Promise<Video[]> {
  if (id.startsWith("kitsu:")) {
    const byNumber = new Map(meta.videos.map((v) => [v.episode, v]));
    return Array.from({ length: n }, (_, i) => byNumber.get(i + 1)).filter((v): v is Video => !!v);
  }
  const z = zip ?? (await deps.aniZip(e.mediaId).catch(() => null)), seen = new Set<string>();
  return regularEpisodes(z).slice(0, n).map(episodeMatcher(z, meta.videos, id)).filter((v): v is Video => !!v && !seen.has(v.id) && (seen.add(v.id), true));
}

export async function planListImport(entries: ListEntry[], choice: ListChoice, deps: ListImportDeps): Promise<ListPlan> {
  const run = deps.run ?? ((task) => task()), links = await deps.links().catch(() => []);
  const library = new Map<string, LibraryItem>(), progress = new Map<string, Progress>();
  let unlinked = 0, unmatched = 0, done = 0;
  await Promise.all(entries.map((e) => run(async () => {
    const n = choice.watched ? watchedOf(e) : 0;
    if (!choice.library && !n) return;
    const found = await playId(e, links, deps);
    if (!found) { unlinked++; return; }
    const { id } = found, type: ContentType = isFilm(e) ? "movie" : "series", name = e.title ?? id, at = e.updatedAt * 1000;
    if (choice.library) mergeLibraryItem(library, { id, type, name, poster: e.poster, addedAt: (e.createdAt || e.updatedAt) * 1000 }, true);
    if (n && type === "movie") progress.set(id, watchedProgress(id, id, type, name, at, { poster: e.poster }));
    else if (n) {
      const meta = await deps.meta(type, id).catch(() => null), videos = meta ? await watchedVideos(e, id, meta, n, found.zip, deps) : [];
      if (videos.length < n) unmatched++;
      videos.forEach((v, i) => {
        const row = watchedProgress(id, v.id, type, meta?.name || name, at - (videos.length - i), { poster: meta?.poster ?? e.poster, background: meta?.background, season: v.season, episode: v.episode, episodeTitle: v.title });
        if ((progress.get(v.id)?.updatedAt ?? -1) < row.updatedAt) progress.set(v.id, row);
      });
    }
  }).finally(() => deps.step?.(++done, entries.length))));
  return { library: [...library.values()], progress: [...progress.values()], unlinked, unmatched };
}
