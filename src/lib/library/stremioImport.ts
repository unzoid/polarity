import { runtimeSeconds } from "../format";
import { isRecord, num as finiteNum, str as rawStr } from "../parse";
import type { ContentType, LibraryItem, Meta, Progress, Video } from "../types";
import { bySeasonEpisode, parseJson, uniqueBy } from "./_shared";

export interface StremioItem {
  id: string; type: ContentType; name: string; poster?: string;
  inLibrary: boolean; addedAt: number; lastWatched: number;
  resume?: { videoId: string; position: number; duration: number };
  watchedMovie: boolean; watched?: string;
}
export interface StremioAddon { id: string; name: string; description?: string; url: string; }
export interface Skipped { ids: number; types: number; unreadable: number; }
export interface StremioExport { items: StremioItem[]; addons: StremioAddon[]; skipped: Skipped; }
export interface ImportChoice { library: boolean; resume: boolean; watched: boolean; }
export interface ImportPlan { library: LibraryItem[]; progress: Progress[]; unmatched: number; }

type Json = Record<string, unknown>;
const str = (v: unknown) => rawStr(v) || undefined;
const num = (v: unknown) => finiteNum(v) ?? 0;
const time = (v: unknown) => {
  const t = typeof v === "string" ? Date.parse(v) : typeof v === "number" ? v : NaN;
  return Number.isFinite(t) && t > 0 ? Math.floor(t) : 0;
};

function readItem(raw: Json): StremioItem | keyof Skipped {
  const item = isRecord(raw.d) ? raw.d : raw;
  const given = str(item._id) ?? str(raw.__id);
  if (!given) return "unreadable";
  const state = isRecord(item.state) ? item.state : {};
  const video = str(state.video_id);
  const type = str(item.type)?.toLowerCase() ?? (video === given ? "movie" : video?.startsWith(`${given}:`) ? "series" : undefined);
  if (type !== "movie" && type !== "series") return "types";
  const match = /^(tt|kitsu:)(\d+)$/i.exec(given);
  if (!match) return "ids";
  const id = `${match[1].toLowerCase()}${match[2]}`;
  const changed = time(item._mtime) || time(raw._mtime) || time(raw._mtimestamp);
  const removed = item.removed === true;
  const offset = num(state.timeOffset);
  const videoId = video ?? (type === "movie" ? given : undefined);
  return {
    id, type, name: str(item.name) ?? id, poster: str(item.poster), inLibrary: !removed,
    addedAt: time(item._ctime) || changed, lastWatched: time(state.lastWatched) || changed,
    resume: (!removed || item.temp === true) && offset > 0 && videoId
      ? { videoId: videoId.replace(given, id), position: offset / 1000, duration: num(state.duration) / 1000 }
      : undefined,
    watchedMovie: type === "movie" && (num(state.timesWatched) > 0 || num(state.flaggedWatched) > 0),
    watched: type === "series" ? str(state.watched)?.replace(given, id) : undefined,
  };
}

const isEntry = (v: Json) => isRecord(v.d) || (typeof v._id === "string" && ("type" in v || isRecord(v.state) || "removed" in v));
const LIBRARY_KEYS = ["library", "library_recent", "libraryRecent", "items"];

function libraryEntries(data: unknown): Json[] | undefined {
  if (Array.isArray(data)) return data.filter(isRecord);
  if (!isRecord(data)) return undefined;
  const roots = LIBRARY_KEYS.map((k) => data[k]).filter((v) => Array.isArray(v) || isRecord(v));
  if (!roots.length) return undefined;
  const found: Json[] = [];
  const walk = (v: unknown, depth: number) => {
    if (depth > 3) return;
    for (const x of Array.isArray(v) ? v : isRecord(v) ? Object.values(v) : []) {
      if (isRecord(x)) isEntry(x) ? found.push(x) : walk(x, depth + 1);
    }
  };
  roots.forEach((v) => walk(v, 0));
  return found;
}

export function parseStremioExport(text: string, installed: Iterable<string> = []): StremioExport {
  const data = parseJson(text, "This file isn't JSON.");
  const library = libraryEntries(data);
  const rawAddons = isRecord(data) ? (isRecord(data.addons) ? data.addons.addons : data.addons) : undefined;
  if (!library && !Array.isArray(rawAddons)) throw new Error("This file isn't a Stremio export: it has no library or add-ons.");

  const byId = new Map<string, StremioItem>();
  const skipped: Skipped = { ids: 0, types: 0, unreadable: 0 };
  for (const raw of library ?? []) {
    const item = readItem(raw);
    if (typeof item === "string") skipped[item]++;
    else if ((byId.get(item.id)?.lastWatched ?? -1) <= item.lastWatched) byId.set(item.id, item);
  }
  const have = new Set(installed);
  const addons = uniqueBy(
    (Array.isArray(rawAddons) ? rawAddons : []).flatMap((raw): StremioAddon[] => {
      if (!isRecord(raw) || !isRecord(raw.manifest)) return [];
      const [url, id] = [str(raw.transportUrl), str(raw.manifest.id)];
      if (!url || !id || !/^https?:\/\//i.test(url) || (isRecord(raw.flags) && raw.flags.protected === true) || have.has(id) || have.has(url)) return [];
      return [{ id, name: str(raw.manifest.name) ?? id, description: str(raw.manifest.description), url }];
    }),
    (a) => a.id,
  );
  return { items: [...byId.values()], addons, skipped };
}

export const MAX_WATCHED_BITS_BYTES = 64 * 1024;

async function readWatchedBits(field: string) {
  const parts = field.split(":");
  if (parts.length < 3) return null;
  const [bits, length] = [parts.pop()!, Number(parts.pop())];
  if (!Number.isInteger(length) || length < 0) return null;
  try {
    const compressed = Uint8Array.from(atob(bits), (c) => c.charCodeAt(0));
    const reader = new Blob([compressed]).stream().pipeThrough(new DecompressionStream("deflate")).getReader();
    const chunks: Uint8Array[] = [];
    let total = 0;
    try {
      for (;;) {
        const { done, value } = await reader.read();
        if (done) break;
        total += value.length;
        if (total > MAX_WATCHED_BITS_BYTES) {
          await reader.cancel().catch(() => {});
          return null;
        }
        chunks.push(value);
      }
    } finally {
      reader.releaseLock();
    }
    const bytes = new Uint8Array(total);
    let at = 0;
    for (const c of chunks) {
      bytes.set(c, at);
      at += c.length;
    }
    return { anchor: parts.join(":"), length, bytes };
  } catch {
    return null;
  }
}

const bit = (bytes: Uint8Array, i: number) => i >= 0 && i >> 3 < bytes.length && ((bytes[i >> 3] >> (i & 7)) & 1) === 1;

export async function watchedCount(field: string): Promise<number> {
  const w = await readWatchedBits(field);
  if (!w) return 0;
  let n = 0;
  for (let i = 0; i < w.bytes.length * 8; i++) if (bit(w.bytes, i)) n++;
  return n;
}

export function bitOrder(videos: Video[]): string[] {
  const released = (v: Video) => (v.released ? Date.parse(v.released) || -Infinity : -Infinity);
  return uniqueBy([...videos].sort((a, b) => bySeasonEpisode(a, b) || released(a) - released(b)).map((v) => v.id), (id) => id);
}

export async function watchedVideoIds(field: string, videos: Video[]): Promise<string[]> {
  const w = await readWatchedBits(field);
  if (!w) return [];
  const ids = bitOrder(videos);
  const anchor = ids.indexOf(w.anchor);
  return anchor < 0 ? [] : ids.filter((_, i) => bit(w.bytes, i + w.length - anchor - 1));
}

export const needsMeta = (items: StremioItem[], choice: ImportChoice): StremioItem[] =>
  items.filter((i) => i.type === "series" && ((choice.watched && i.watched) || (choice.resume && i.resume)));

const EPISODE = /:(\d+):(\d+)$/;

export async function planImport(exp: StremioExport, metas: Map<string, Meta | null>, choice: ImportChoice): Promise<ImportPlan> {
  const library: LibraryItem[] = [];
  const progress: Progress[] = [];
  let unmatched = 0;
  for (const item of exp.items) {
    if (choice.library && item.inLibrary) library.push({ id: item.id, type: item.type, name: item.name, poster: item.poster, addedAt: item.addedAt });
    const meta = metas.get(item.id) ?? undefined;
    const base = { metaId: item.id, type: item.type, name: meta?.name || item.name, poster: meta?.poster ?? item.poster, background: meta?.background };
    const rows = new Map<string, Progress>();
    if (choice.watched && item.watchedMovie) rows.set(item.id, { ...base, videoId: item.id, position: 1, duration: 1, updatedAt: item.lastWatched });
    if (choice.watched && item.watched) {
      const ids = meta ? await watchedVideoIds(item.watched, meta.videos) : [];
      if (!ids.length) unmatched++;
      const videos = new Map(meta?.videos.map((v) => [v.id, v]));
      const length = runtimeSeconds(meta?.runtime) || 1;
      ids.forEach((id, i) => {
        const v = videos.get(id)!;
        rows.set(id, { ...base, videoId: id, season: v.season, episode: v.episode, episodeTitle: v.title, position: length, duration: length, updatedAt: Math.max(0, item.lastWatched - (ids.length - i)) });
      });
    }
    if (choice.resume && item.resume && item.resume.duration > 0) {
      const { videoId, position, duration } = item.resume;
      const v = meta?.videos.find((x) => x.id === videoId);
      const numbers = videoId.match(EPISODE);
      const ep = item.type === "series" ? { season: v?.season ?? Number(numbers?.[1]), episode: v?.episode ?? Number(numbers?.[2]), episodeTitle: v?.title } : {};
      if (item.type === "movie" || Number.isFinite(ep.season)) rows.set(videoId, { ...base, ...ep, videoId, position, duration, updatedAt: item.lastWatched });
    }
    progress.push(...rows.values());
  }
  return { library, progress, unmatched };
}
