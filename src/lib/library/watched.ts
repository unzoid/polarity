import { sync } from "../account/sync";
import { api } from "../api";
import { runtimeSeconds } from "../format";
import { noteWatched } from "../lists/listSync";
import { keys, queryClient } from "../net/queries";
import { noteSimklWatched } from "../simkl/simklSync";
import { noteTraktWatched } from "../trakt/traktSync";
import type { Meta, MetaPreview, Progress, Settings, Video } from "../types";
import { regularReleased } from "./_shared";

export const watchedFraction = () =>
  Math.min(100, Math.max(50, queryClient.getQueryData<Settings>(keys.settings)?.watchedThreshold ?? 92)) / 100;

export const isWatched = (position: number, duration: number) => duration > 0 && position / duration >= watchedFraction();

const blank = (item: MetaPreview, videoId: string, duration: number, extra: Partial<Progress> = {}): Progress => ({
  metaId: item.id, videoId, type: item.type, name: item.name, background: item.background, poster: item.poster,
  position: 0, duration, updatedAt: 0, ...extra,
});

export const movieEntry = (item: MetaPreview, progress: Progress[] | undefined, meta?: Meta): Progress =>
  progress?.find((p) => p.videoId === item.id) ?? blank(item, item.id, runtimeSeconds(meta?.runtime));

export const episodeEntry = (meta: Meta, video: Video, progress?: Progress): Progress =>
  progress ?? blank(meta, video.id, runtimeSeconds(meta.runtime), { season: video.season, episode: video.episode, episodeTitle: video.title });

export function showEntries(meta: Meta, progress: Progress[] | undefined): Progress[] {
  const played = new Map((progress ?? []).map((p) => [p.videoId, p]));
  return regularReleased(meta.videos).map((v) => episodeEntry(meta, v, played.get(v.id)));
}

export async function markWatched(entries: Progress[], watched: boolean) {
  if (!entries.length) return;
  const rows = entries.map((p) => {
    const duration = p.duration > 0 ? p.duration : 1;
    return { ...p, duration, position: watched ? duration : 0, updatedAt: 0 };
  });
  await api.saveProgressMany(rows);
  for (const id of new Set(rows.map((r) => r.metaId))) queryClient.invalidateQueries({ queryKey: keys.progress(id) });
  queryClient.invalidateQueries({ queryKey: keys.continue });
  queryClient.invalidateQueries({ queryKey: keys.history });
  sync.schedule();
  if (watched) void noteWatched(rows.map((r) => r.videoId));
  const videos = rows.map(({ videoId, type }) => ({ videoId, type }));
  void noteTraktWatched(videos, watched);
  void noteSimklWatched(videos, watched);
}
