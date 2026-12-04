import { useQuery } from "@tanstack/react-query";
import { call } from "../platform/bridge";
import { keys } from "../net/queryKeys";
import type { AnimeLink } from "../library/identity";
import type { MetaPreview } from "../types";

const distinct = (urls: (string | null | undefined)[]) => [...new Set(urls.filter((u): u is string => !!u))];
const metahub = (imdb: string | null | undefined, kind: "background/large" | "poster/medium") =>
  imdb?.startsWith("tt") ? `https://images.metahub.space/${kind}/${imdb}/img` : null;

export const landscapeArt = ({ imdb, bannerImage, cover, separate = false }: { imdb: string | null | undefined; bannerImage?: string | null; cover?: string | null; separate?: boolean }): string[] => {
  const backdrop = metahub(imdb, "background/large");
  return distinct(separate ? [bannerImage, cover, backdrop] : [backdrop, bannerImage, cover]);
};

export const posterArt = ({ imdb, cover, separate = false }: { imdb: string | null | undefined; cover?: string | null; separate?: boolean }): string[] => {
  const poster = metahub(imdb, "poster/medium");
  return distinct(separate ? [cover, poster] : [poster, cover]);
};

const listedIdQuery = <T>(queryKey: readonly unknown[], anilistId: number, field: string) => ({
  queryKey,
  queryFn: () => call<Record<string, T | null | undefined> | null>("anime_ids", { key: "anilist_id", value: String(anilistId) }).then((m) => m?.[field] ?? null).catch(() => null),
  staleTime: Infinity,
  gcTime: 60 * 60_000,
});

export const listedImdbQuery = (anilistId: number) => listedIdQuery<string>(keys.anime.listedImdb(anilistId), anilistId, "imdb_id");
export const listedKitsuQuery = (anilistId: number) => listedIdQuery<number>(keys.anime.listedKitsu(anilistId), anilistId, "kitsu_id");
export const useListedImdb = (anilistId: number) => useQuery(listedImdbQuery(anilistId)).data;

const linksByAnilistCache = new WeakMap<AnimeLink[], Map<number, string>>();

function storedImdbMap(links: AnimeLink[]): Map<number, string> {
  let map = linksByAnilistCache.get(links);
  if (!map) {
    map = new Map();
    for (let i = 0; i < links.length; i++) {
      const l = links[i];
      if (l.canonical.startsWith("tt") && !map.has(l.anilist)) map.set(l.anilist, l.canonical);
    }
    linksByAnilistCache.set(links, map);
  }
  return map;
}

export function linkedImdb(anilistId: number, listed: string | null | undefined, links: AnimeLink[] | undefined): string | null | undefined {
  if (listed === undefined || links === undefined) return undefined;
  return storedImdbMap(links).get(anilistId) ?? listed;
}

export function withLinkedArt(
  preview: MetaPreview,
  imdb: string | null | undefined,
  shape: "landscape" | "poster" = "landscape",
  separate = false,
): { item: MetaPreview; fallbacks: string[] } {
  const field = shape === "poster" ? "poster" : "background";
  if (imdb === undefined) return { item: { ...preview, [field]: undefined }, fallbacks: [] };
  const [primary, ...fallbacks] = shape === "poster"
    ? posterArt({ imdb, cover: preview.poster, separate })
    : landscapeArt({ imdb, bannerImage: preview.background, cover: preview.poster, separate });
  return { item: { ...preview, [field]: primary }, fallbacks };
}
