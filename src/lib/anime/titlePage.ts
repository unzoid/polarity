import type { AnimeLink } from "../library/identity";
import { storeLocal } from "../errors";
import { isRecord, storedJson } from "../parse";
import type { ContentType, MetaPreview } from "../types";

export type TitlePage = { kind: "anime"; anilist: number } | { kind: "title" };
export interface PageLookup {
  animeEnabled: boolean;
  links: () => Promise<AnimeLink[]>;
  meta: (type: ContentType, id: string) => Promise<MetaPreview | null>;
  anilistForImdb: (id: string, title: { type: string; name: string; year?: number }) => Promise<number | null>;
  anilistForKitsu: (kitsu: number) => Promise<number | null>;
  storage: Pick<Storage, "getItem" | "setItem"> | undefined;
  now: () => number;
}

const STORAGE = "polar.titlePages";
const NOT_ANIME_FOR = 7 * 86_400_000;
const TITLE: TitlePage = { kind: "title" };
const anime = (anilist: number): TitlePage => ({ kind: "anime", anilist });
const isAnimated = (item: Pick<MetaPreview, "genres">) => !!item.genres?.some((g) => /^anim(e|ation)$/i.test(g));

type Remembered = Record<string, [number, number]>;
let mem: { storage: PageLookup["storage"]; raw: string | null | undefined; parsed: Remembered } | undefined;

function remembered(storage: PageLookup["storage"]): Remembered {
  if (!storage) return {};
  try {
    const raw = storage.getItem(STORAGE);
    if (mem && mem.storage === storage && mem.raw === raw) return mem.parsed;
    const v = storedJson(storage, STORAGE);
    return (mem = { storage, raw, parsed: isRecord(v) ? (v as Remembered) : {} }).parsed;
  } catch {
    const v = storedJson(storage, STORAGE);
    return isRecord(v) ? (v as Remembered) : {};
  }
}

function parseTarget(id: string, animeEnabled: boolean): { page?: TitlePage; kitsu?: number } {
  if (!animeEnabled) return { page: TITLE };
  const al = id.match(/^anilist:(\d+)$/);
  if (al) return { page: anime(Number(al[1])) };
  const kitsu = Number(id.match(/^kitsu:(\d+)$/)?.[1]) || undefined;
  return !kitsu && !id.startsWith("tt") ? { page: TITLE } : { kitsu };
}

function lookupKnown(id: string, kitsu: number | undefined, links: readonly AnimeLink[] | undefined, storage: PageLookup["storage"], now: number): TitlePage | undefined {
  let linked: AnimeLink | undefined;
  for (const k of links ?? []) if ((k.canonical === id || (kitsu !== undefined && k.kitsu === kitsu)) && (!linked || k.anilist < linked.anilist)) linked = k;
  if (linked) return anime(linked.anilist);
  const known = remembered(storage)[id];
  return known && (known[0] > 0 || now - known[1] < NOT_ANIME_FOR) ? (known[0] > 0 ? anime(known[0]) : TITLE) : undefined;
}

export function syncTitlePage(
  id: string,
  preview: MetaPreview | undefined,
  opts: { animeEnabled: boolean; links: readonly AnimeLink[] | undefined; storage: PageLookup["storage"]; now: number },
): TitlePage | undefined {
  const { page, kitsu } = parseTarget(id, opts.animeEnabled);
  return page ?? lookupKnown(id, kitsu, opts.links, opts.storage, opts.now) ?? (opts.links && !kitsu && preview?.genres?.length && !isAnimated(preview) ? TITLE : undefined);
}

export async function titlePage(type: ContentType, id: string, preview: MetaPreview | undefined, l: PageLookup): Promise<TitlePage> {
  const { page, kitsu } = parseTarget(id, l.animeEnabled);
  if (page) return page;
  const known = lookupKnown(id, kitsu, await l.links().catch(() => [] as AnimeLink[]), l.storage, l.now());
  if (known) return known;
  try {
    let found: number | null;
    if (kitsu) found = await l.anilistForKitsu(kitsu);
    else {
      const item = preview?.genres?.length ? preview : ((await l.meta(type, id)) ?? preview);
      if (!item || !isAnimated(item)) return TITLE;
      found = await l.anilistForImdb(id, { type: item.type, name: item.name, year: Number(item.releaseInfo?.match(/\d{4}/)?.[0]) || undefined });
    }
    const next = { ...remembered(l.storage), [id]: [found ?? 0, l.now()] as [number, number] };
    const serialized = JSON.stringify(next);
    storeLocal(STORAGE, serialized, l.storage);
    if (mem && l.storage === mem.storage) mem = { storage: l.storage, raw: serialized, parsed: next };
    return found ? anime(found) : TITLE;
  } catch {
    return TITLE;
  }
}
