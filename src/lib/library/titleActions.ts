import { episodeCode } from "../format";
import { useLibrary, useMeta, useProgress, useToggleLibrary } from "../net/queries";
import { forgetTracks } from "../playback/trackMemory";
import type { MetaPreview, Progress } from "../types";
import { hideTitle, unhideTitle, useIsHidden } from "./hiddenTitles";
import { inAnyPlaylist } from "./playlistChecklist";
import { usePlaylists } from "./playlists";
import { isWatched, markWatched, movieEntry, showEntries } from "./watched";

export const removeFromContinueWatching = (entries: Progress[]) => markWatched(entries, false);

export function useTitleActions(item: MetaPreview, entry?: Progress) {
  const { data: meta, isPending: metaPending } = useMeta(item.type, item.id);
  const { data: progress, isPending: progressPending } = useProgress(item.id);
  const { data: library, isPending: libraryPending } = useLibrary();
  const toggleLibrary = useToggleLibrary();
  const inPlaylist = inAnyPlaylist(usePlaylists(), item.id);
  const inLibrary = !!library?.some((l) => l.id === item.id);
  const isSeries = item.type === "series";
  const entries = isSeries ? (meta ? showEntries(meta, progress) : undefined) : [movieEntry(item, progress, meta)];
  const allWatched = !!entries?.length && entries.every((p) => isWatched(p.position, p.duration));
  const played = (progress ?? []).filter((p) => p.position > 0);
  const episode = isSeries && entry?.season != null ? entry : undefined;
  const episodeUnwatched = !!episode && !isWatched(episode.position, episode.duration);
  const hidden = useIsHidden(item.id);

  return {
    meta,
    settled: !metaPending && !progressPending && !libraryPending,
    isSeries,
    trailerYtId: meta?.trailerYtId,
    trailerSource: meta?.trailerSource,
    inLibrary,
    inPlaylist,
    toggleLibrary: () => toggleLibrary.mutate(item),
    episodeLabel: episode ? episodeCode(episode.season, episode.episode) : undefined,
    episodeUnwatched,
    episodeWatched: !!episode && !episodeUnwatched,
    markEpisodeWatched: () => episode && void markWatched([episode], true),
    markEpisodeUnwatched: () => episode && void markWatched([episode], false),
    allWatched,
    canToggleWatched: !!entries?.length,
    toggleWatched: () => {
      if (entries) void markWatched(allWatched ? entries.filter((p, i) => p.updatedAt > 0 || i === entries.length - 1) : entries, !allWatched);
    },
    hasProgress: played.length > 0,
    entryInProgress: !!entry && entry.position > 0 && !isWatched(entry.position, entry.duration),
    resetEntry: () => entry && void removeFromContinueWatching([entry]),
    hidden,
    toggleHidden: () => (hidden ? unhideTitle(item.id) : hideTitle(item)),
    resetAll: () => {
      if (!played.length) return;
      const rows = [...played].sort((a, b) => a.updatedAt - b.updatedAt);
      const last = isSeries ? entries?.at(-1) : undefined;
      if (last) rows.splice(0, rows.length, ...rows.filter((p) => p.videoId !== last.videoId), last);
      void markWatched(rows, false);
      forgetTracks(played.map((p) => p.videoId));
    },
  };
}
