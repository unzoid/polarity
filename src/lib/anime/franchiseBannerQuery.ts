import { useQueries, useQuery, useQueryClient, type UseQueryOptions, type UseQueryResult } from "@tanstack/react-query";
import { useMemo } from "react";
import { metaQuery } from "../net/queries";
import { PRIORITY, type Priority } from "../net/limiter";
import { usePrefs } from "../settings/prefs";
import { animeQuery, pageWhenOpened, seasonsQuery, type AnimeCard } from "./anilist";
import { animeArt, aniZipQuery, franchiseArt, useAniZip, usePlayedZip } from "./anizip";
import { artTitle, pageArtSource } from "./pageArt";
import { animeImdbQuery } from "./search";
import { borrowsFrom, playedZip } from "./splitParts";
import { bannerBase } from "./franchiseBanner";
import { pickTitle } from "./format";
import { useLinkedImdbs } from "./links";
import { noSeasonBefore } from "./seasons";

export interface BannerArt { name: string; background?: string; logo?: string; logos?: string[]; label?: string }
export interface PageArt { background?: string; logo?: string; logos: string[] }

function useStable<T>(value: T, key = JSON.stringify(value)): T {
  // eslint-disable-next-line react-hooks/exhaustive-deps
  return useMemo(() => value, [key]);
}

function useUniqueQueries<Q extends { queryKey: readonly unknown[]; queryFn: (...args: never[]) => Promise<unknown> }, K extends string | number>(
  entries: readonly ({ key: K; query: () => Q } | undefined)[],
): (UseQueryResult<Awaited<ReturnType<Q["queryFn"]>>> | undefined)[] {
  const [unique, indexByKey] = [[] as Q[], new Map<K, number>()];
  for (const entry of entries) {
    if (!entry || indexByKey.has(entry.key)) continue;
    indexByKey.set(entry.key, unique.length);
    unique.push(entry.query());
  }
  const results = useQueries({ queries: unique as unknown as UseQueryOptions<Awaited<ReturnType<Q["queryFn"]>>>[] });
  return entries.map((entry) => (entry ? results[indexByKey.get(entry.key)!] : undefined));
}

export function useFranchiseBanners(cards: AnimeCard[] | undefined, priority: Priority = PRIORITY.visible, first: Priority = priority): (BannerArt | null | undefined)[] | undefined {
  const client = useQueryClient();
  const { animeSeparateEntries: separate, animeTitles } = usePrefs();
  const list = separate ? [] : (cards ?? []);
  const at = (i: number) => (i === 0 ? first : priority);
  const media = useUniqueQueries(list.map((c, i) => ({ key: c.id, query: () => animeQuery(c.id, pageWhenOpened(c.id, at(i))) })));
  const walks = useUniqueQueries(list.map((c, i) => ({ key: c.id, query: () => seasonsQuery(client, media[i]?.data, pageWhenOpened(c.id, at(i)), c.id) })));
  const linked = useLinkedImdbs([...new Set([...list.map((c) => c.id), ...walks.flatMap((w) => w?.data?.seasons.map((s) => s.card.id) ?? [])])]);
  const title = (t: Parameters<typeof pickTitle>[0]) => pickTitle(t, animeTitles);
  const bases = list.map((c, i) => (walks[i]?.data?.seasons ? bannerBase(c, walks[i]!.data!.seasons, linked, title) : undefined));
  const zips = useUniqueQueries(bases.map((b, i) => b && { key: b.base.id, query: () => aniZipQuery(b.base.id, at(i)) }));
  const asks = bases.map((b) => (b?.linked === null ? b.base : undefined));
  const prequels = useUniqueQueries(asks.map((a, i) => { const p = a && borrowsFrom(a, zips[i]?.data); return p !== undefined ? { key: p, query: () => aniZipQuery(p, at(i)) } : undefined; }));
  const played = useUniqueQueries(asks.map((a, i) => a && { key: a.id, query: () => animeImdbQuery(client, a, playedZip(a, zips[i]?.data, { data: prequels[i]?.data, failed: !!prequels[i]?.isError })) }));
  const imdbs = bases.map((b, i) => b && artTitle(b.linked, played[i]?.isError ? null : played[i]?.data === undefined ? undefined : (played[i]?.data?.id ?? null)));
  const metas = useUniqueQueries(imdbs.map((imdb, i) => {
    if (!imdb?.startsWith("tt")) return undefined;
    const type = bases[i]?.base.format === "MOVIE" ? "movie" : "series";
    return { key: `${type}:${imdb}`, query: () => metaQuery(type, imdb) };
  }));

  const result = !cards ? undefined : separate ? cards.map(() => null) : list.map((_, i) => {
    if (media[i]?.isError || walks[i]?.isError) return null;
    const [b, imdb] = [bases[i], imdbs[i]];
    if (!b || imdb === undefined || zips[i]?.isLoading || metas[i]?.isLoading) return undefined;
    const { background, logo, logos } = franchiseArt({ imdb, meta: metas[i]?.data, metaLoading: false, first: animeArt(b.base, zips[i]?.data) });
    return { background, logo, logos, name: title(b.base.title), label: b.label };
  });
  return useStable(result, JSON.stringify(result?.map((b) => (b === undefined ? "coming" : b))));
}

export const slidesReady = (banners: readonly (BannerArt | null | undefined)[]): number => {
  const coming = banners.indexOf(undefined);
  return coming < 0 ? banners.length : coming;
};

export function useAnimePageArt(card: AnimeCard, enabled: boolean, priority: Priority = PRIORITY.visible): PageArt | null | undefined {
  const qc = useQueryClient();
  const { animeSeparateEntries: separate } = usePrefs();
  const [grouped, own] = [enabled && !separate, enabled && separate];
  const banners = useFranchiseBanners(useMemo(() => (grouped ? [card] : undefined), [grouped, card]), priority);
  const { data: anime, isError: noAnime } = useQuery({ ...animeQuery(card.id, pageWhenOpened(card.id, priority)), enabled: own });
  const first = anime ? noSeasonBefore(anime) : undefined;
  const { data: zip, isPending: zipPending } = useAniZip(card.id, own);
  const { zip: playedZipData } = usePlayedZip(first ? anime : undefined, own);
  const { data: plays, isError: noPlays } = useQuery(animeImdbQuery(qc, own && first ? anime : undefined, playedZipData));
  const played = anime && (noPlays || plays !== undefined) ? { of: anime.id, id: noPlays ? null : (plays?.id ?? null) } : undefined;
  const source = own && anime ? pageArtSource({ separate: true, seasonsLoading: false, found: undefined, shown: anime, active: anime.id, separateFirst: first, linked: () => undefined, played }) : undefined;
  const imdb = source?.imdb;
  const { data: meta, isLoading: metaLoading } = useQuery({ ...metaQuery(card.format === "MOVIE" ? "movie" : "series", imdb ?? ""), enabled: own && !!imdb?.startsWith("tt") });

  const result = ((): PageArt | null | undefined => {
    if (!enabled) return undefined;
    if (!separate) { const b = banners?.[0]; return b && { background: b.background, logo: b.logo, logos: b.logos ?? [] }; }
    if (noAnime) return null;
    if (!anime || !source?.known || imdb === undefined || zipPending || (imdb?.startsWith("tt") && metaLoading)) return undefined;
    const { background, logo, logos } = franchiseArt({ imdb, meta, metaLoading, first: animeArt(anime, zip) });
    return { background, logo, logos };
  })();
  return useStable(result);
}
