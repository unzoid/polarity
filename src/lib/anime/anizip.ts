import { useQuery } from "@tanstack/react-query";
import { useMemo } from "react";
import { call } from "../platform/bridge";
import type { Video } from "../types";
import { keys } from "../net/queryKeys";
import { queryClient } from "../net/queryClient";
import { aniZipLimiter, limitedFetch, type Priority } from "../net/limiter";
import type { Anime, AnimeCard } from "./anilist";
import { readAniZip } from "./responses";
import { borrowsFrom, playedZip } from "./splitParts";

export interface AniZipEpisode {
  episode: string; seasonNumber?: number; episodeNumber?: number; absoluteEpisodeNumber?: number;
  title?: Record<string, string | undefined>; airDate?: string; airdate?: string; airDateUtc?: string;
  runtime?: number; length?: number; overview?: string; summary?: string; image?: string; rating?: string;
}

export interface AniZip {
  titles?: Record<string, string>; episodeCount?: number; specialCount?: number;
  images?: { coverType: "Banner" | "Poster" | "Fanart" | "Clearlogo"; url: string }[];
  mappings: {
    anilist_id?: number; mal_id?: number; kitsu_id?: number; imdb_id?: string | null;
    themoviedb_id?: string | number | null; thetvdb_id?: number | null; anidb_id?: number | null;
    type?: string; season?: { tvdb?: number; tmdb?: number }; episode_offset?: { tvdb?: number; tmdb?: number };
  };
  episodes: Record<string, AniZipEpisode>;
}

type AniZipParams = { anilist_id: number } | { imdb_id: string } | { kitsu_id: number } | { mal_id: number };

async function fallback(key: string, value: string, error: unknown): Promise<AniZip | null> {
  const mappings = await call<AniZip["mappings"] | null>("anime_ids", { key, value }).catch(() => null);
  if (!mappings) throw error;
  return { mappings, episodes: {} };
}

async function fetchAniZip(params: AniZipParams, signal?: AbortSignal, priority?: Priority): Promise<AniZip | null> {
  const [k, raw] = Object.entries(params)[0];
  const val = String(raw);
  try {
    const res = await limitedFetch(aniZipLimiter, `https://api.ani.zip/mappings?${k}=${encodeURIComponent(val)}`, { signal }, { priority });
    if (res.status === 404) return null;
    if (!res.ok) return fallback(k, val, new Error(`ani.zip answered ${res.status}`));
    const json: unknown = await res.json().catch(() => undefined);
    return json === undefined ? fallback(k, val, new Error("ani.zip answered with something that isn't JSON")) : readAniZip(json);
  } catch (e) { if (signal?.aborted) throw e; return fallback(k, val, e); }
}

const aniZipKey = (p: AniZipParams) =>
  "anilist_id" in p ? keys.aniZip(p.anilist_id) : "imdb_id" in p ? keys.aniZipImdb(p.imdb_id) : "mal_id" in p ? keys.aniZipMal(p.mal_id) : keys.aniZipKitsu(p.kitsu_id);

export const aniZipLookup = (params: AniZipParams, priority?: Priority) => ({
  queryKey: aniZipKey(params), queryFn: ({ signal }: { signal?: AbortSignal }) => fetchAniZip(params, signal, priority),
  staleTime: 6 * 60 * 60_000, gcTime: 24 * 60 * 60_000, retry: 1,
});
export const aniZipQuery = (anilistId: number, priority?: Priority) => aniZipLookup({ anilist_id: anilistId }, priority);
export const cachedAniZip = (params: AniZipParams) => queryClient.fetchQuery(aniZipLookup(params));
export const useAniZip = (anilistId: number, enabled = true) => useQuery({ ...aniZipQuery(anilistId), enabled });

export function usePlayedZip(anime: AnimeCard | Anime | undefined, enabled = true) {
  const { data: own } = useAniZip(anime?.id ?? 0, enabled && !!anime);
  const prequel = anime && borrowsFrom(anime, own);
  const { data, isError: failed } = useAniZip(prequel ?? 0, enabled && prequel !== undefined);
  return { zip: useMemo(() => anime && playedZip(anime, own, { data, failed }), [anime, own, data, failed]), borrow: prequel !== undefined };
}

export const anizipImage = (z: AniZip | null | undefined, type: "Fanart" | "Clearlogo" | "Banner" | "Poster") =>
  z?.images?.find((i) => i.coverType === type)?.url;

export function animeArt(a: { format?: string | null; bannerImage?: string | null; coverImage: { extraLarge?: string | null } }, z: AniZip | null | undefined) {
  const season = regularEpisodes(z)[0]?.seasonNumber;
  const franchise = a.format !== "MOVIE" && (season == null || season <= 1);
  return {
    background: (franchise ? anizipImage(z, "Fanart") : undefined) ?? a.bannerImage ?? a.coverImage.extraLarge ?? anizipImage(z, "Fanart"),
    logo: franchise ? anizipImage(z, "Clearlogo") : undefined,
  };
}

export function franchiseArt({ imdb, meta, metaLoading, first, firstLoading = false }: {
  imdb: string | null | undefined; meta: { background?: string | null; logo?: string | null; logos?: string[] } | undefined;
  metaLoading: boolean; first: { background?: string; logo?: string }; firstLoading?: boolean;
}): { background: string | undefined; logo: string | undefined; logos: string[]; pending: boolean } {
  const linked = imdb?.startsWith("tt");
  if (imdb === undefined || (linked && metaLoading) || firstLoading) return { background: undefined, logo: undefined, logos: [], pending: true };
  const general = linked ? meta : undefined;
  const logos = [...new Set([general?.logo, ...(general?.logos ?? []), first.logo].filter((l): l is string => !!l))];
  return { background: general?.background ?? first.background, logo: logos[0], logos, pending: false };
}

const REGULAR_KEY_RE = /^\d+$/;
const MIDNIGHT_RE = /T00:00(?::00(?:\.0+)?)?Z$/;
const regularEpisodesCache = new WeakMap<AniZip, AniZipEpisode[]>();

/** The regular episodes (not specials), in order. */
export function regularEpisodes(z: AniZip | null | undefined): AniZipEpisode[] {
  if (!z) return [];
  const cached = regularEpisodesCache.get(z);
  if (cached) return cached;
  const out: AniZipEpisode[] = [];
  const eps = z.episodes;
  for (const k in eps) {
    if (REGULAR_KEY_RE.test(k)) out.push(eps[k]);
  }
  out.sort((a, b) => Number(a.episode) - Number(b.episode));
  regularEpisodesCache.set(z, out);
  return out;
}

const DAY = 86_400_000;
/** Parses an ISO date or timestamp; bare dates / midnight UTC count from midday UTC. */
export const time = (iso?: string) => {
  if (!iso) return NaN;
  const day = iso.length === 10 || MIDNIGHT_RE.test(iso);
  return Date.parse(day ? `${iso.slice(0, 10)}T12:00:00Z` : iso);
};
export const airDateOf = (e: Pick<AniZipEpisode, "airDateUtc" | "airDate" | "airdate">) => e.airDateUtc ?? e.airDate ?? e.airdate;
const airTime = (e: AniZipEpisode) => time(airDateOf(e));

type Dated = { v: Video; t: number; at: number };
const indexes = new WeakMap<Video[], ReturnType<typeof buildIndex>>();
export const videoIndex = (videos: Video[]) => { let i = indexes.get(videos); if (!i) indexes.set(videos, (i = buildIndex(videos))); return i; };

function buildIndex(videos: Video[]) {
  const regular = videos.filter((v) => v.season > 0);
  const byTime: Dated[] = regular.map((v, at) => ({ v, t: time(v.released), at })).filter((d) => Number.isFinite(d.t)).sort((a, b) => a.t - b.t);
  const bySeason = new Map<string, Video>();
  for (const v of regular) if (!bySeason.has(`${v.season}:${v.episode}`)) bySeason.set(`${v.season}:${v.episode}`, v);
  let [sorted, idIndex]: [Video[] | undefined, Map<string, number> | undefined] = [undefined, undefined];
  const near = (aired: number): Dated[] => {
    let [lo, hi] = [0, byTime.length];
    while (lo < hi) { const mid = (lo + hi) >> 1; byTime[mid].t < aired - 1.5 * DAY ? (lo = mid + 1) : (hi = mid); }
    const out: Dated[] = [];
    for (let i = lo; i < byTime.length && byTime[i].t <= aired + 1.5 * DAY; i++) out.push(byTime[i]);
    return out.sort((a, b) => a.at - b.at);
  };
  const ordered = () => (sorted ??= [...regular].sort((a, b) => a.season - b.season || a.episode - b.episode));
  const idPos = () => (idIndex ??= new Map(ordered().map((v, i) => [v.id, i])));
  return { near, bySeason, ordered, idPos };
}

export function matchVideo(ep: AniZipEpisode, videos: Video[]): Video | undefined {
  const { near, bySeason, ordered } = videoIndex(videos);
  const aired = airTime(ep);
  if (Number.isFinite(aired)) {
    const close = near(aired);
    if (close.length === 1) return close[0].v;
    if (close.length > 1) {
      const byNumber = close.find(({ v }) => v.season === ep.seasonNumber && v.episode === ep.episodeNumber);
      if (byNumber) return byNumber.v;
      const sameDay = close.filter(({ t }) => Math.abs(t - aired) < DAY);
      return (sameDay.length ? sameDay : close).sort((a, b) => a.v.season - b.v.season || a.v.episode - b.v.episode)[0].v;
    }
  }
  const exact = ep.seasonNumber && ep.episodeNumber ? bySeason.get(`${ep.seasonNumber}:${ep.episodeNumber}`) : undefined;
  if (exact) {
    if (!Number.isFinite(aired)) return exact;
    const vt = time(exact.released);
    if (!Number.isFinite(vt) || Math.abs(vt - aired) <= 30 * DAY) return exact;
  }
  const byAbs = ep.absoluteEpisodeNumber ? ordered()[ep.absoluteEpisodeNumber - 1] : undefined;
  if (!byAbs) return undefined;
  if (!Number.isFinite(aired)) return byAbs;
  const vt = time(byAbs.released);
  return !Number.isFinite(vt) || Math.abs(vt - aired) <= 5 * DAY ? byAbs : undefined;
}

export const airedEpisodes = (z: AniZip | null | undefined, now = Date.now()): AniZipEpisode[] => regularEpisodes(z).filter((e) => airTime(e) <= now);
export const videoAiredWith = (ep: AniZipEpisode, videos: Video[]): Video | undefined =>
  matchVideo({ episode: ep.episode, airDateUtc: ep.airDateUtc, airDate: ep.airDate, airdate: ep.airdate }, videos);
export const airsWith = (ep: AniZipEpisode, videos: Video[]) => !!videoAiredWith(ep, videos);

const nearest = <T extends { n: number }>(anchors: T[], n: number) =>
  anchors.reduce((best, a) => (Math.abs(a.n - n) < Math.abs(best.n - n) ? a : best));

function lineUp(eps: AniZipEpisode[], videos: Video[], now: number) {
  const idx = videoIndex(videos);
  const [ordered, pos] = [idx.ordered(), idx.idPos()];
  const offsetOf = (ep: AniZipEpisode) => { const v = videoAiredWith(ep, ordered); return v ? pos.get(v.id)! - Number(ep.episode) : undefined; };
  const dated = eps.flatMap((e) => { const off = offsetOf(e); return off === undefined ? [] : [{ n: Number(e.episode), off, aired: airTime(e) <= now }]; });
  const seen = new Map<number, number>();
  for (const d of dated) seen.set(d.off, (seen.get(d.off) ?? 0) + 1);
  const agreed = (off: number | undefined) => off !== undefined && (seen.get(off) ?? 0) >= 2;
  const anchors = dated.filter((d) => agreed(d.off)).sort((a, b) => a.n - b.n);
  const airedOffsets = new Set(dated.filter((d) => d.aired).map((d) => d.off));
  const aired = dated.filter((d) => d.aired && (agreed(d.off) || airedOffsets.size === 1));
  const upcoming = (ep: AniZipEpisode): Video | undefined | null =>
    !aired.length || !(airTime(ep) > now) ? null : ordered[Number(ep.episode) + nearest(aired, Number(ep.episode)).off];
  return { ordered, offsetOf, agreed, anchors, upcoming };
}

export function alignByAirDate(eps: AniZipEpisode[], videos: Video[], now = Date.now()): (ep: AniZipEpisode) => Video | undefined {
  const { ordered, offsetOf, agreed, anchors, upcoming } = lineUp(eps, videos, now);
  return (ep) => {
    const later = upcoming(ep);
    if (later !== null) return later;
    const [n, off] = [Number(ep.episode), offsetOf(ep)];
    return !anchors.length || agreed(off) ? (off === undefined ? undefined : ordered[n + off]) : ordered[n + nearest(anchors, n).off];
  };
}

export function episodeMatcher(zip: AniZip | null | undefined, videos: Video[], imdb: string | undefined, now = Date.now()): (ep: AniZipEpisode) => Video | undefined {
  if (imdb !== zip?.mappings.imdb_id) return alignByAirDate(regularEpisodes(zip), videos, now);
  const { upcoming } = lineUp(regularEpisodes(zip), videos, now);
  return (ep) => { const v = upcoming(ep); return v !== null ? v : matchVideo(ep, videos); };
}

export function orderedVideos(videos: Video[]) {
  const idx = videoIndex(videos);
  return { ordered: idx.ordered(), index: idx.idPos() };
}
export function episodeTitle(ep: AniZipEpisode, lang: "romaji" | "english" | "native") {
  const { en, "x-jat": romaji, ja } = ep.title ?? {};
  return lang === "native" ? (ja ?? romaji ?? en) : lang === "romaji" ? (romaji ?? en ?? ja) : (en ?? romaji ?? ja);
}
