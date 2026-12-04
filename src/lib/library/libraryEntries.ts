import { useMemo } from "react";
import { useLibrary, useWatchHistory } from "../net/queries";
import type { ContentType, LibraryItem, Progress } from "../types";
import type { LibraryEntry, TitleFacts } from "./libraryView";
import { useTitleFacts } from "./titleFacts";
import { isWatched } from "./watched";

const toEntry = <T>(
  item: T,
  meta: { id: string; type: ContentType; name: string; addedAt?: number },
  progress: Progress | undefined,
  known: ReadonlyMap<string, TitleFacts>,
): LibraryEntry<T> => ({
  item,
  ...meta,
  progress,
  finished: progress ? isWatched(progress.position, progress.duration) : undefined,
  facts: known.get(meta.id),
});

export function useSavedEntries(facts = true): LibraryEntry<LibraryItem>[] | undefined {
  const { data } = useLibrary();
  const { data: history } = useWatchHistory();
  const known = useTitleFacts(data ?? [], facts);
  return useMemo(() => {
    if (!data) return undefined;
    const latest = new Map((history ?? []).map((p) => [p.metaId, p]));
    return data.map((item) => toEntry(item, { id: item.id, type: item.type, name: item.name, addedAt: item.addedAt }, latest.get(item.id), known));
  }, [data, history, known]);
}

export function useWatchedEntries(facts = true): LibraryEntry<Progress>[] | undefined {
  const { data } = useWatchHistory();
  const refs = useMemo(() => (data ?? []).map((p) => ({ id: p.metaId, type: p.type })), [data]);
  const known = useTitleFacts(refs, facts);
  return useMemo(() => data?.map((p) => toEntry(p, { id: p.metaId, type: p.type, name: p.name }, p, known)), [data, known]);
}
