import { parseVideoId, titleOfVideo } from "../library/identity";
import { count, isRecord, listOf, str } from "../parse";
import type { Video } from "../types";
import type { AnimeTitle } from "./anilist";
import { lruStore, sameWithinDay, type KeyValue } from "./playContext";

export type EpisodeRun = [season: number, first: number, last: number, number: number];
export interface EntryRecord { title: AnimeTitle; cover?: string; banner?: string; runs: EpisodeRun[]; at: number }
export interface EntryAt { anilist: number; title: AnimeTitle; cover?: string; number: number }
type Saved = Record<string, Record<string, EntryRecord>>;

const [STORAGE, MAX_TITLES] = ["polar.animeEntries.v1", 300];
const matchRun = (runs: EpisodeRun[], season: number, episode: number) =>
  runs.find(([s, first, last]) => s === season && first <= episode && episode <= last);

export function runsOf(titleId: string, episodes: [string, number][]): EpisodeRun[] {
  const eps = episodes
    .filter(([id]) => titleOfVideo(id) === titleId)
    .flatMap(([id, number]) => { const v = parseVideoId(id); return v?.episode === undefined ? [] : [{ season: v.season ?? 0, episode: v.episode, number }]; })
    .sort((a, b) => a.season - b.season || a.episode - b.episode);
  const runs: EpisodeRun[] = [];
  for (const e of eps) {
    const run = runs.at(-1);
    if (run && run[0] === e.season && run[2] === e.episode) continue;
    if (run && run[0] === e.season && run[2] + 1 === e.episode && run[3] + (e.episode - run[1]) === e.number) run[2] = e.episode;
    else runs.push([e.season, e.episode, e.episode, e.number]);
  }
  return runs;
}

function readSaved(v: unknown): Saved {
  const out: Saved = {};
  if (!isRecord(v)) return out;
  for (const [titleId, entries] of Object.entries(v)) {
    if (!isRecord(entries)) continue;
    for (const [anilist, e] of Object.entries(entries)) {
      if (!isRecord(e) || !isRecord(e.title) || count(anilist) === undefined) continue;
      const runs = listOf(e.runs, (r) => (Array.isArray(r) && r.length === 4 && r.every((n) => count(n) !== undefined) ? (r as EpisodeRun) : undefined));
      const title: AnimeTitle = { romaji: str(e.title.romaji), english: str(e.title.english), native: str(e.title.native) };
      (out[titleId] ??= {})[anilist] = { title, cover: str(e.cover), banner: str(e.banner), runs, at: count(e.at) ?? 0 };
    }
  }
  return out;
}

export function entryStore(storage: KeyValue | undefined, now: () => number = Date.now) {
  const { load, save } = lruStore(storage, STORAGE, MAX_TITLES, readSaved, (entries) => Math.max(0, ...Object.values(entries).map((e) => e.at)));
  return {
    remember(titleId: string, anilist: number, show: { title: AnimeTitle; cover?: string | null; banner?: string | null }, episodes: [string, number][]) {
      const runs = runsOf(titleId, episodes);
      if (!runs.length) return;
      const entries = (load()[titleId] ??= {});
      const next: EntryRecord = { title: show.title, cover: show.cover ?? undefined, banner: show.banner ?? undefined, runs, at: now() };
      if (sameWithinDay(entries[anilist], next, now())) return;
      entries[anilist] = next;
      save();
    },
    entryAt(videoId: string): EntryAt | undefined {
      const v = parseVideoId(videoId);
      const entries = v?.episode !== undefined ? load()[titleOfVideo(videoId)] : undefined;
      if (!entries || v?.episode === undefined) return undefined;
      let found: (EntryAt & { at: number }) | undefined;
      for (const [anilist, e] of Object.entries(entries)) {
        const run = matchRun(e.runs, v.season ?? 0, v.episode);
        if (run && (!found || e.at > found.at)) found = { anilist: Number(anilist), title: e.title, cover: e.cover, number: run[3] + v.episode - run[1], at: e.at };
      }
      if (!found) return undefined;
      const { at: _at, ...entry } = found;
      return entry;
    },
    entry: (titleId: string, anilist: number): EntryRecord | undefined => load()[titleId]?.[anilist],
  };
}

export function entryMeta<M extends { name: string; poster?: string; background?: string; logo?: string; videos: Video[] }>(meta: M, entry: EntryRecord, name: string): M {
  const videos = meta.videos.flatMap((v) => {
    const ref = parseVideoId(v.id);
    const run = ref?.episode !== undefined ? matchRun(entry.runs, ref.season ?? 0, ref.episode) : undefined;
    return run ? [{ ...v, season: v.season || 1, episode: run[3] + ref!.episode! - run[1] }] : [];
  });
  return { ...meta, name, poster: entry.cover ?? meta.poster, background: entry.banner ?? meta.background, logo: undefined, videos };
}

export const animeEntries = entryStore(typeof localStorage === "undefined" ? undefined : localStorage);
