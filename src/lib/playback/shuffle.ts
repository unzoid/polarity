import { isReleased } from "../format";
import type { Meta, Video } from "../types";

/** In-memory per-show episode shuffle runs (never touches progress, Continue Watching or scrobbles). */
const played = new Map<string, Set<string>>();

export const startShuffle = (metaId: string, first?: string) => void played.set(metaId, new Set(first ? [first] : []));

export function noteShuffled(metaId: string, videoId: string) {
  (played.get(metaId) ?? played.set(metaId, new Set()).get(metaId)!).add(videoId);
}

const pool = (meta: Meta) => meta.videos.filter((v) => v.season !== 0 && isReleased(v));
const pick = <T,>(xs: T[], random: () => number) => xs[Math.floor(random() * xs.length)];

export const randomEpisode = (meta: Meta, random = Math.random): Video | undefined => pick(pool(meta), random);

export function shuffledNext(meta: Meta, current: string, random = Math.random): Video | undefined {
  const others = pool(meta).filter((v) => v.id !== current);
  if (!others.length) return undefined;
  const seen = played.get(meta.id);
  let fresh = seen ? others.filter((v) => !seen.has(v.id)) : others;
  if (!fresh.length) {
    played.set(meta.id, new Set([current]));
    fresh = others;
  }
  return pick(fresh, random);
}
