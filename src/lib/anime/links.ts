import { useQueries, useQuery, type QueryClient } from "@tanstack/react-query";
import { useMemo } from "react";
import { sync } from "../account/sync";
import { api } from "../api";
import { inShell } from "../platform/bridge";
import type { AnimeLink } from "../library/identity";
import { cachedLookup, keys, queryClient } from "../net";
import { getPrefs } from "../settings/prefs";
import { createListeners } from "../store";
import type { ContentType, MetaPreview } from "../types";
import { animeQuery } from "./anilist";
import { aniZipQuery, cachedAniZip } from "./anizip";
import { linkedImdb, listedImdbQuery, useListedImdb } from "./landscapeArt";
import { anilistForImdb } from "./search";
import { syncTitlePage, titlePage, type PageLookup } from "./titlePage";

export const animeLinks = (): Promise<AnimeLink[]> => (inShell ? api.animeLinks().catch(() => []) : Promise.resolve([]));
const linksQuery = { queryKey: keys.animeLinks, queryFn: animeLinks, staleTime: Infinity };

function refresh(qc: QueryClient, changed: boolean) {
  void qc.invalidateQueries({ queryKey: keys.animeLinks });
  if (!changed) return;
  for (const k of [keys.library, keys.progressAll, keys.continue, keys.history]) void qc.invalidateQueries({ queryKey: k });
  sync.schedule();
}

export async function linkAnime(qc: QueryClient, link: Omit<AnimeLink, "updatedAt">) {
  if (inShell) refresh(qc, await api.linkAnime(link).catch(() => false));
}

export type SeriesChange = { anilist: number; name?: string; undo: () => void };
const changeListeners = createListeners<[SeriesChange]>();
export const onSeriesChange = changeListeners.subscribe;

async function restoreLink(qc: QueryClient, anilist: number, before: AnimeLink | undefined) {
  if (before) await linkAnime(qc, { canonical: before.canonical, anilist, mal: before.mal, kitsu: before.kitsu });
  else if (inShell) refresh(qc, await api.unlinkAnime(anilist).catch(() => false));
  await qc.invalidateQueries({ queryKey: keys.anime.imdb(anilist) });
}

async function changeSeriesLink(qc: QueryClient, anilist: number, apply: () => Promise<void>, name?: string) {
  const before = (await animeLinks()).find((l) => l.anilist === anilist);
  await apply();
  changeListeners.emit({ anilist, name, undo: () => void restoreLink(qc, anilist, before) });
}

export const pickAnimeImdb = (qc: QueryClient, link: Omit<AnimeLink, "updatedAt">, name?: string) =>
  changeSeriesLink(qc, link.anilist, async () => { await linkAnime(qc, link); await qc.invalidateQueries({ queryKey: keys.anime.imdb(link.anilist) }); }, name);

export const unpickAnime = (qc: QueryClient, anilist: number) =>
  changeSeriesLink(qc, anilist, () => restoreLink(qc, anilist, undefined));

export const useLinkedImdb = (anilistId: number) => linkedImdb(anilistId, useListedImdb(anilistId), useQuery(linksQuery).data);

export function useLinkedImdbs(anilistIds: number[]): (anilistId: number) => string | null | undefined {
  const [listed, { data: links }] = [useQueries({ queries: anilistIds.map(listedImdbQuery) }), useQuery(linksQuery)];
  const sig = anilistIds.map((id, i) => `${id}:${listed[i]?.data === undefined ? "?" : listed[i]?.data ?? ""}`).join(",");
  return useMemo(() => {
    const byId = new Map<number, string | null | undefined>();
    for (let i = 0; i < anilistIds.length; i++) byId.set(anilistIds[i], linkedImdb(anilistIds[i], listed[i]?.data, links));
    return (id: number) => byId.get(id);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [sig, links]);
}

const pageLookup = (): PageLookup => ({
  animeEnabled: getPrefs().animeEnabled,
  links: () => queryClient.fetchQuery(linksQuery),
  meta: (type, id) => cachedLookup(queryClient).meta(type, id),
  anilistForImdb,
  anilistForKitsu: async (kitsu) => (await cachedAniZip({ kitsu_id: kitsu }).catch(() => null))?.mappings.anilist_id ?? null,
  storage: globalThis.localStorage,
  now: Date.now,
});

export const titlePageQuery = (type: ContentType, id: string, preview?: MetaPreview) => ({
  queryKey: keys.titlePage(type, id),
  queryFn: () => titlePage(type, id, preview, pageLookup()),
  initialData: () => syncTitlePage(id, preview, { animeEnabled: getPrefs().animeEnabled, links: queryClient.getQueryData<AnimeLink[]>(keys.animeLinks), storage: globalThis.localStorage, now: Date.now() }),
  staleTime: Infinity,
});

export const prefetchTitlePage = (type: ContentType, id: string, preview?: MetaPreview) =>
  void queryClient.fetchQuery(titlePageQuery(type, id, preview)).then(
    (page) => { if (page?.kind === "anime") { void queryClient.prefetchQuery(animeQuery(page.anilist)); void queryClient.prefetchQuery(aniZipQuery(page.anilist)); } },
    () => {},
  );
