import { useQueries } from "@tanstack/react-query";
import { useMemo } from "react";
import { api } from "../api";
import { runtimeSeconds } from "../format";
import { keys, useContinueWatching, useWatchHistory } from "../net/queries";
import { isRecord } from "../parse";
import { createStoredState } from "../store";
import type { Meta, Progress } from "../types";
import { nextVideo } from "./episodes";
import { removeFromContinueWatching } from "./titleActions";
import { isWatched } from "./watched";

export const UP_NEXT_SERIES_LIMIT = 12;
export const CONTINUE_ROW_LIMIT = 20;
export interface ContinueEntry { progress: Progress; upNext?: boolean; afterVideoId?: string; }

type DismissedMap = Record<string, string>;

const dismissedStore = createStoredState<DismissedMap>("polar.upNextDismissed", {
  parse: (raw) =>
    isRecord(raw) ? Object.fromEntries(Object.entries(raw).filter((e): e is [string, string] => typeof e[1] === "string")) : {},
  fallback: () => ({}),
  silent: true,
  lazy: true,
});

export function dismissUpNext(entries: readonly ContinueEntry[]) {
  const upNext = entries.filter((e) => e.upNext && e.afterVideoId);
  if (upNext.length) {
    dismissedStore.set((prev) => ({ ...prev, ...Object.fromEntries(upNext.map((e) => [e.progress.metaId, e.afterVideoId!])) }));
  }
}

export const resetDismissedUpNext = dismissedStore.reset;

export async function removeContinueEntries(entries: readonly ContinueEntry[]) {
  const inProgress = entries.filter((e) => !e.upNext).map((e) => e.progress);
  dismissUpNext(entries);
  if (inProgress.length) await removeFromContinueWatching(inProgress);
}

export function upNextSeriesCandidates(
  inProgress: readonly Progress[],
  history: readonly Progress[],
  dismissed: Readonly<DismissedMap> = {},
): Progress[] {
  const active = new Set(inProgress.map((p) => p.metaId));
  return history
    .filter((p) => p.type === "series" && !active.has(p.metaId) && isWatched(p.position, p.duration) && dismissed[p.metaId] !== p.videoId)
    .slice(0, UP_NEXT_SERIES_LIMIT);
}

export function buildContinueEntries(
  inProgress: readonly Progress[],
  history: readonly Progress[],
  metas: ReadonlyMap<string, Meta>,
  dismissed: Readonly<DismissedMap> = {},
): ContinueEntry[] {
  const upNext = upNextSeriesCandidates(inProgress, history, dismissed).flatMap((p): ContinueEntry[] => {
    const meta = metas.get(p.metaId);
    const next = meta && nextVideo(meta, p.videoId);
    if (!meta || !next) return [];
    return [{
      upNext: true, afterVideoId: p.videoId,
      progress: {
        metaId: p.metaId, type: "series", videoId: next.id, name: meta.name || p.name,
        poster: meta.poster ?? p.poster, background: next.thumbnail ?? meta.background ?? p.background,
        position: 0, duration: runtimeSeconds(meta.runtime) ?? 0,
        season: next.season, episode: next.episode, episodeTitle: next.title, updatedAt: p.updatedAt,
      },
    }];
  });
  return [...inProgress.map((progress): ContinueEntry => ({ progress })), ...upNext]
    .sort((a, b) => b.progress.updatedAt - a.progress.updatedAt || a.progress.videoId.localeCompare(b.progress.videoId))
    .slice(0, CONTINUE_ROW_LIMIT);
}

export function useUpNextContinueWatching(): ContinueEntry[] {
  const { data: inProgress } = useContinueWatching();
  const { data: history } = useWatchHistory();
  const dismissed = dismissedStore.use();
  const candidates = useMemo(() => upNextSeriesCandidates(inProgress ?? [], history ?? [], dismissed), [inProgress, history, dismissed]);
  const metaResults = useQueries({
    queries: candidates.map((p) => ({ queryKey: keys.meta("series", p.metaId), queryFn: () => api.meta("series", p.metaId), staleTime: 60 * 60_000 })),
  });
  const metaStamp = metaResults.map((r) => r.dataUpdatedAt).join(",");
  const metas = useMemo(
    () => new Map(candidates.flatMap((p, i) => (metaResults[i]?.data ? [[p.metaId, metaResults[i].data]] : []))),
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [candidates, metaStamp],
  );
  return useMemo(() => buildContinueEntries(inProgress ?? [], history ?? [], metas, dismissed), [inProgress, history, metas, dismissed]);
}
