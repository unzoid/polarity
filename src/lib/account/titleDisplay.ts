/** Backfills missing display titles and artwork for synced items without stored metadata. */
import type { ContentType, MetaPreview, TitleDisplay, TitleRef } from "../types";

export function builtPictures(id: string): { poster?: string; background?: string } {
  if (/^tt\d{1,10}$/.test(id)) {
    return { poster: `https://images.metahub.space/poster/medium/${id}/img`, background: `https://images.metahub.space/background/large/${id}/img` };
  }
  const kitsu = /^kitsu:(\d{1,10})$/.exec(id);
  return kitsu ? { poster: `https://media.kitsu.app/anime/poster_images/${kitsu[1]}/medium.jpg` } : {};
}

export interface DisplayDeps {
  untitled(space: string): Promise<TitleRef[]>;
  fill(space: string, found: TitleDisplay[]): Promise<boolean>;
  meta(type: ContentType, id: string): Promise<Pick<MetaPreview, "name" | "poster" | "background">>;
}

const AT_ONCE = 4;

export async function fillUntitled(space: string, deps: DisplayDeps, failed: Set<string>, isActive: () => boolean, onFilled?: () => void): Promise<boolean> {
  const todo = (await deps.untitled(space)).filter((t) => !failed.has(t.id));
  let any = false;
  for (let i = 0; i < todo.length && isActive(); i += AT_ONCE) {
    const batch = todo.slice(i, i + AT_ONCE);
    const metas = await Promise.all(batch.map((t) => deps.meta(t.type, t.id).catch(() => null)));
    const found: TitleDisplay[] = [];
    batch.forEach((t, j) => {
      const m = metas[j];
      if (!m?.name) return void failed.add(t.id);
      const built = builtPictures(t.id);
      found.push({ id: t.id, name: m.name, poster: m.poster ?? built.poster, background: m.background ?? built.background });
    });
    if (found.length && isActive() && (await deps.fill(space, found))) {
      any = true;
      onFilled?.();
    }
  }
  return any;
}
