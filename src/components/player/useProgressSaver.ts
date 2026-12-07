import { useCallback, useEffect, useRef, type RefObject } from "react";
import { api } from "../../lib/api";
import { sync } from "../../lib/account";
import { isLocalFile, isWatched, keepNextDownloaded, watchedEpisodeClosed } from "../../lib/library";
import { noteWatched } from "../../lib/lists";
import { isFileId, noteFile } from "../../lib/localFiles";
import { keys, queryClient } from "../../lib/net";
import type { ContentType, Meta, Progress, Video } from "../../lib/types";
import type { MediaLike } from "./mpvMedia";
import type { useSource } from "./useSource";

const SAVE_EVERY = 5000;

export function useProgressSaver({
  media, meta, type, metaId, videoId, current, state, keep = true,
}: {
  media: RefObject<MediaLike | null>;
  meta?: Meta;
  type: ContentType;
  metaId: string;
  videoId: string;
  current?: Video;
  state: ReturnType<typeof useSource>["state"];
  keep?: boolean;
}) {
  const lastSave = useRef(0);
  const told = useRef<string | undefined>(undefined);
  const local = isFileId(metaId);

  const save = useCallback((): Promise<void> => {
    const v = media.current;
    if (!keep || !v || !v.duration || !Number.isFinite(v.duration) || !meta || state.status !== "ready") return Promise.resolve();
    lastSave.current = Date.now();
    if (local) return Promise.resolve(noteFile(state.url, v.currentTime, v.duration)).then(() => {}, () => {});
    const p: Progress = {
      metaId, videoId, type, name: meta.name, background: meta.background, poster: meta.poster,
      season: current?.season, episode: current?.episode, episodeTitle: current?.title,
      stream: isLocalFile(state.stream?.url) ? undefined : state.stream,
      position: v.currentTime, duration: v.duration, updatedAt: 0,
    };
    const saved = api.saveProgress(p).then(sync.schedule, () => {});
    if (told.current !== videoId && isWatched(v.currentTime, v.duration)) {
      told.current = videoId;
      void noteWatched([videoId]);
      if (type === "series") keepNextDownloaded({ id: metaId, type, name: meta.name, poster: meta.poster, background: meta.background, logo: meta.logo }, meta.videos, videoId);
    }
    return saved;
  }, [media, meta, metaId, videoId, type, current, state, local, keep]);

  const openedPath = local && state.status === "ready" ? state.url : undefined;
  useEffect(() => { if (openedPath) void noteFile(openedPath, -1, 0, true); }, [openedPath]);

  const saveIfDue = useCallback(() => {
    if (Date.now() - lastSave.current > SAVE_EVERY && media.current && !media.current.paused) void save();
  }, [media, save]);

  const saveRef = useRef(save);
  saveRef.current = save;
  useEffect(() => () => {
    void saveRef.current().finally(() => {
      for (const queryKey of [keys.progress(metaId), keys.continue, keys.history]) queryClient.invalidateQueries({ queryKey });
    });
  }, [metaId]);
  useEffect(() => () => watchedEpisodeClosed(videoId), [videoId]);

  return { save, saveIfDue };
}
