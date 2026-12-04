import { isOpenable, isReleased } from "../format";
import type { Progress, Video } from "../types";

export type EpisodeState = { released: boolean; openable: boolean; fraction: number; watched: boolean; inProgress: boolean };

export function episodeState(video: Video, progress: Progress | undefined, threshold: number): EpisodeState {
  const fraction = progress?.duration ? progress.position / progress.duration : 0;
  const watched = fraction >= threshold;
  return { released: isReleased(video), openable: isOpenable(video), fraction, watched, inProgress: fraction > 0 && !watched };
}
