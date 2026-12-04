import { isReleased } from "../format";
import type { Video } from "../types";

export const IMDB_RE = /^tt\d+$/;
export const sleep = (ms: number) => new Promise<void>((r) => setTimeout(r, ms));
export const bySeasonEpisode = (a: { season: number; episode: number }, b: { season: number; episode: number }) =>
  a.season - b.season || a.episode - b.episode;
export const regularReleased = (videos: readonly Video[]) => videos.filter((v) => v.season > 0 && isReleased(v));

export function yearOf(releaseInfo: string | undefined): number | undefined {
  const m = releaseInfo?.match(/\b(\d{4})\b/);
  return m ? Number(m[1]) : undefined;
}

export function parseJson(text: string, message: string, Err: new (m: string) => Error = Error): unknown {
  try { return JSON.parse(text); } catch { throw new Err(message); }
}

export function uniqueBy<T, K>(items: readonly T[], key: (item: T) => K): T[] {
  const seen = new Set<K>();
  return items.filter((item) => {
    const k = key(item);
    return !seen.has(k) && !!seen.add(k);
  });
}

export function groupBy<T, K>(items: readonly T[], key: (item: T) => K): Map<K, T[]> {
  const out = new Map<K, T[]>();
  for (const item of items) {
    const k = key(item);
    (out.get(k) ?? out.set(k, []).get(k)!).push(item);
  }
  return out;
}

export function adjacentVideo(
  videos: readonly Video[],
  videoId: string,
  dir: 1 | -1,
  sameGroup: (a: Video, b: Video) => boolean,
): Video | undefined {
  const i = videos.findIndex((v) => v.id === videoId);
  if (i < 0) return undefined;
  const slice = dir === 1 ? videos.slice(i + 1) : videos.slice(0, i).reverse();
  return slice.find((v) => sameGroup(videos[i], v) && isReleased(v));
}
