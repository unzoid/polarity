/** Pushes local library, progress, and anime link changes for one or more profile spaces. */
import type { LocalChanges, Pushed } from "../types";
import type { AccountError, PushResult, SyncChanges } from "./backend";

export interface PushDeps {
  changes(space: string): Promise<LocalChanges>;
  push(space: string, changes: SyncChanges): Promise<PushResult>;
  markPushed(space: string, pushed: Pushed): Promise<void>;
}

export async function pushSpace(space: string, deps: PushDeps): Promise<LocalChanges & { full?: AccountError }> {
  const local = await deps.changes(space);
  const { library, progress, links } = local;
  if (!library.length && !progress.length && !links.length) return local;
  const stored = await deps.push(space, { library, progress, links });
  const refused = new Set(stored.full?.kinds);
  const unsent = new Set(stored.unsent);
  const keep = <T>(kind: keyof SyncChanges, rows: T[]) => (refused.has(kind) ? [] : rows);
  await deps.markPushed(space, {
    library: keep("library", library).map((i) => [i.id, i.updatedAt]),
    progress: keep("progress", progress).filter((p) => !unsent.has(p.metaId)).map((p) => [p.videoId, p.updatedAt]),
    links: (stored.links ? keep("links", links) : []).map((l) => [l.anilist, l.updatedAt]),
  });
  return stored.full ? { ...local, full: stored.full.error } : local;
}

export const unpushedCount = async (spaces: string[], changes: PushDeps["changes"]): Promise<number> =>
  (await Promise.all(spaces.map((s) => changes(s).then((c) => c.library.length + c.progress.length + c.links.length, () => 0)))).reduce((a, b) => a + b, 0);

export async function pushEach(spaces: string[], push: (space: string) => Promise<unknown>): Promise<void> {
  for (const s of spaces) await push(s).catch((e) => console.warn("sync: could not push profile", s, e));
}
