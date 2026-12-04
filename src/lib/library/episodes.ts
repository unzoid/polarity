import { isReleased } from "../format";
import type { Meta, Progress, Video } from "../types";
import { adjacentVideo } from "./_shared";
import { firstInOrder, nextInOrder, type OrderView } from "./episodeOrder";
import { watchedFraction } from "./watched";

export const seasonsOf = (meta: Meta): number[] =>
  [...new Set(meta.videos.map((v) => v.season))].sort((a, b) => (a === 0 ? 1 : b === 0 ? -1 : a - b));

const sameBucket = (a: Video, b: Video) => (a.season === 0) === (b.season === 0);
export const nextVideo = (meta: Meta, videoId: string) => adjacentVideo(meta.videos, videoId, 1, sameBucket);
export const previousVideo = (meta: Meta, videoId: string) => adjacentVideo(meta.videos, videoId, -1, sameBucket);

export interface UpNext { video?: Video; resumeAt?: number; kind: "start" | "resume" | "next"; }

export function upNext(meta: Meta, progress: Progress[], order?: OrderView): UpNext {
  let latest: Progress | undefined;
  for (let i = 0; i < progress.length; i++) {
    const p = progress[i];
    if (!latest || p.updatedAt > latest.updatedAt) latest = p;
  }
  const firstRegular = order ? firstInOrder(order) : (meta.videos.find((v) => v.season > 0 && isReleased(v)) ?? meta.videos[0]);
  const video = latest && meta.videos.find((v) => v.id === latest.videoId);
  if (!latest || !video) return { video: firstRegular, kind: "start" };
  if ((latest.duration ? latest.position / latest.duration : 0) < watchedFraction()) {
    return latest.position > 30 ? { video, resumeAt: latest.position, kind: "resume" } : { video, kind: "next" };
  }
  const next = order ? nextInOrder(order, video.id) : nextVideo(meta, video.id);
  return next ? { video: next, kind: "next" } : { video: firstRegular, kind: "start" };
}

export const progressMap = (progress: Progress[] | undefined) => new Map((progress ?? []).map((p) => [p.videoId, p]));
