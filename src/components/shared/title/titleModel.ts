import { useQuery, useQueryClient } from "@tanstack/react-query";
import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, type RefObject } from "react";
import {
  animeArt, animeEntries, animeImdbQuery, animeQuery, continuePart, distinctLabels, FORMAT_LABEL, franchiseArt,
  isSeason, LIKED_THIS_FILL, likedThis, noSeasonBefore, nothingKnownYet, pageArtSource, PENDING_EPISODE,
  playContext, relatedRows, SEASON_LABEL, shelfEpisodes, SOURCE_LABEL, STATUS_LABEL, useAnime, useAnimeSeasons,
  useAnimeTitle, useAniZip, useEpisodeFlags, useLinkedImdbs, useMoreRecommendations, usePlayedZip,
  type Anime, type AnimeCard, type EpisodeFlags, type FranchisePart, type HeroImdb, type MediaFormat,
  type MediaSeason, type MediaStatus,
} from "../../../lib/anime";
import type { useAnimePlayback } from "../../anime/useAnimePlayback";
import { useTitleVerdict } from "../../../lib/catalog";
import { episodeCode, formatRemaining, isOpenable, isReleased } from "../../../lib/format";
import { t, useT, type TranslateFn } from "../../../lib/i18n";
import { formatDate as formatI18nDate, formatNumber, formatShortDate as formatI18nShortDate } from "../../../lib/i18n/format";
import { progressMap, seasonsOf, shelfGroupOf, shelfGroups, upNext, useEpisodeOrders, watchedFraction } from "../../../lib/library";
import { useMeta, useProgress, useProgressOf } from "../../../lib/net";
import { isResumable, type PlayRequest } from "../../../lib/playback";
import { usePref } from "../../../lib/settings";
import type { AnimeRichDetails, Meta, Progress, Video } from "../../../lib/types";
import { detailBackdropUrl } from "../../../lib/ui";

export const ANIME_EPISODE_PAGE = 100, WINDOW_WHOLE = 40, WINDOW_FIRST = 24, WINDOW_AHEAD = 12;
export const NO_VIDEOS: Video[] = [];
export type EpisodeFlagGetter = (v: Video) => EpisodeFlags | undefined;

export const formatShortDate = (iso?: string, locale?: string): string | undefined =>
  formatI18nShortDate(iso, locale) || undefined;
export const formatFullDate = (iso?: string, locale?: string): string | undefined =>
  formatI18nDate(iso, { day: "numeric", month: "short", year: "numeric", timeZone: "UTC" }, locale) || undefined;
export const compactRuntime = (raw?: string) => raw?.replace(/\s*min\b/i, "m").replace(/\s*hr\b/i, "h");
export const shortCode = (v: Video, translate: TranslateFn = t) =>
  v.season === 0
    ? translate("detail.episode.specialNumber", { episode: v.episode })
    : translate("detail.episode.shortCode", { season: v.season, episode: v.episode });

export function dateLine(v: Video, unreleased = !isOpenable(v), translate: TranslateFn = t, locale?: string) {
  const date = formatFullDate(v.released, locale);
  if (!date) return unreleased ? translate("detail.notYetReleased") : undefined;
  return isReleased(v) ? date : unreleased ? translate("detail.comingDate", { date }) : translate("detail.airsDate", { date });
}

export function formatIsoDate(iso?: string, locale?: string): string | undefined {
  if (!iso) return undefined;
  const [y, m, d] = iso.split("-").map(Number);
  if (!y) return undefined;
  if (!m) return String(y);
  const dt = new Date(Date.UTC(y, m - 1, d || 1));
  if (Number.isNaN(dt.getTime())) return iso;
  return (
    formatI18nDate(
      dt,
      d ? { day: "numeric", month: "short", year: "numeric", timeZone: "UTC" } : { month: "short", year: "numeric", timeZone: "UTC" },
      locale,
    ) || iso
  );
}

export type AnimeFactInput = {
  format?: string | null; episodes?: number | null; duration?: number | null; status?: string | null;
  aired: (string | undefined)[]; season?: string | null; seasonYear?: number | null;
  studios?: string[]; source?: string | null; producers?: string[]; averageScore?: number | null; favourites?: number | null; aka?: string;
};

export function buildAnimeFactRows(f: AnimeFactInput, includeExtra = true, translate: TranslateFn = t, locale?: string): [string, string][] {
  const aired = f.aired.filter((v): v is string => !!v);
  const airedText = aired.length === 2 ? translate("detail.animeFactAiredRange", { start: aired[0], end: aired[1] }) : aired[0];
  const rows: [string, string | undefined][] = [
    [translate("detail.animeFactFormat"), f.format ? (FORMAT_LABEL[f.format as MediaFormat] ?? f.format) : undefined],
    [translate("detail.episodes"), f.episodes ? String(f.episodes) : undefined],
    [translate("detail.animeFactEpisodeLength"), f.duration ? translate("media.runtimeMinutes", { minutes: f.duration }) : undefined],
    [translate("detail.status"), f.status ? (STATUS_LABEL[f.status as MediaStatus] ?? f.status) : undefined],
    [translate("detail.animeFactAired"), airedText],
    [translate("detail.animeFactSeason"), f.season && f.seasonYear ? `${SEASON_LABEL[f.season as MediaSeason] ?? f.season} ${f.seasonYear}` : undefined],
    [translate("detail.animeFactStudio"), f.studios?.length ? f.studios.join(", ") : undefined],
    [translate("detail.animeFactSource"), f.source ? (SOURCE_LABEL[f.source] ?? f.source) : undefined],
    [translate("detail.animeFactProducers"), includeExtra && f.producers?.length ? f.producers.join(", ") : undefined],
    [translate("detail.animeFactAverageScore"), f.averageScore ? `${f.averageScore}%` : undefined],
    [translate("detail.animeFactFavourites"), includeExtra && f.favourites ? formatNumber(f.favourites, undefined, locale) : undefined],
    [translate("detail.alsoKnownAs"), f.aka || undefined],
  ];
  return rows.filter((r): r is [string, string] => !!r[1]);
}

export function buildAnimeRichFacts(data: AnimeRichDetails, titleName: string, opts?: { maxAka?: number; includeExtra?: boolean }, translate: TranslateFn = t, locale?: string): [string, string][] {
  const aka = (data.synonyms ?? []).filter((s) => s.toLowerCase() !== titleName.toLowerCase()).slice(0, opts?.maxAka ?? 4).join(" · ");
  return buildAnimeFactRows(
    { ...data, aired: [formatIsoDate(data.startDate, locale), data.status === "RELEASING" ? translate("detail.animeFactNow") : formatIsoDate(data.endDate, locale)], aka },
    opts?.includeExtra ?? false,
    translate,
    locale,
  );
}

export function formatRankingText(r: { context?: string; allTime?: boolean; year?: number | null; season?: string | null }) {
  const ctx = r.context ? r.context[0].toUpperCase() + r.context.slice(1) : "";
  const when = !r.allTime && r.year ? ` ${r.season ? `${SEASON_LABEL[r.season as MediaSeason] ?? r.season} ` : ""}${r.year}` : "";
  return `${ctx}${when}`;
}

export function episodeTiming(v: Video, p: Progress | undefined, opts: { meta?: Meta; runtime?: string; pendingCheck?: boolean; isPlayable?: (v: Video) => boolean } = {}) {
  const unreleased = opts.isPlayable ? !opts.isPlayable(v) : (opts.pendingCheck && v.id.startsWith(PENDING_EPISODE)) || !isOpenable(v);
  const soon = !unreleased && !isReleased(v), playable = !unreleased && (opts.meta !== undefined ? !!opts.meta : true);
  const fraction = p && p.duration > 0 ? p.position / p.duration : 0, watched = fraction >= watchedFraction(), inProgress = fraction > 0 && !watched;
  return { unreleased, soon, playable, fraction, watched, inProgress, timeLabel: inProgress && p ? formatRemaining(p.position, p.duration) : opts.runtime, shortDate: formatShortDate(v.released), fullDate: formatFullDate(v.released) };
}

export function seriesEpisodeRequest(metaId: string, v: Video, resumable: boolean, opts?: { displayNumber?: number; continuous?: boolean }, translate: TranslateFn = t): PlayRequest {
  const code = opts?.continuous && opts.displayNumber !== undefined && v.season > 0 ? translate("media.episodeNumber", { episode: opts.displayNumber }) : episodeCode(v.season, v.episode);
  const title = v.title?.trim();
  return { type: "series", metaId, videoId: v.id, resumable, subtitle: title ? `${code} · ${title}` : code };
}

export const animeEpisodeRequest = (metaId: string | undefined, v: Video, resumable: boolean, translate: TranslateFn = t): PlayRequest | undefined =>
  v.id.startsWith(PENDING_EPISODE) || !metaId ? undefined : { type: "series", metaId, videoId: v.id, resumable, subtitle: `${translate("media.episodeNumber", { episode: v.episode })}${v.title ? ` · ${v.title}` : ""}` };

export function animeHeroPlayRequest(pb: ReturnType<typeof useAnimePlayback>, displayName: string, translate: TranslateFn = t): PlayRequest | null {
  const target = pb.isMovie ? pb.metaId : pb.next.ep?.video?.id;
  if (!target || !pb.metaId) return null;
  return { type: pb.isMovie ? "movie" : "series", metaId: pb.metaId, videoId: target, resumable: isResumable(pb.byVideo.get(target), watchedFraction()), subtitle: pb.next.ep ? `${translate("media.episodeNumber", { episode: pb.next.ep.number })}${pb.next.ep.title ? ` · ${pb.next.ep.title}` : ""}` : displayName };
}

export const animeUnavailableText = (pb: Pick<ReturnType<typeof useAnimePlayback>, "loading" | "metaLoading" | "metaId" | "isMovie">, target?: string, translate: TranslateFn = t) =>
  !pb.loading && !pb.metaId ? translate("detail.animeNotLinked") : !pb.metaLoading && pb.metaId && !target && !pb.isMovie ? translate("detail.animeNoEpisodes") : undefined;

export function countWatched(episodes: readonly Video[], map: Map<string, Progress>) {
  const threshold = watchedFraction();
  let count = 0;
  for (const v of episodes) { const p = map.get(v.id); if (p && p.duration > 0 && p.position / p.duration >= threshold) count++; }
  return count;
}

export function useSheetCount() {
  const [sheets, setSheets] = useState(0);
  return [sheets, useCallback((open: boolean) => setSheets((n) => Math.max(0, n + (open ? 1 : -1))), [])] as const;
}

export function useSurfaceTabs<T extends string>(tabs: readonly { id: T }[], initial: T) {
  const [tab, setTab] = useState<T>(initial), [tabDir, setTabDir] = useState(1);
  const shownTab = tabs.some((t) => t.id === tab) ? tab : tabs[0].id;
  const pickTab = (nextTab: T) => { setTabDir(tabs.findIndex((t) => t.id === nextTab) >= tabs.findIndex((t) => t.id === shownTab) ? 1 : -1); setTab(nextTab); };
  return { shownTab, tabDir, pickTab };
}

/** Shared growing index window for incremental episode lists (`EpisodeShelf` and `TvDetail`). */
export function useWindowRange(key: string, count: number, initial: () => [number, number]) {
  const [state, setState] = useState(() => ({ key, range: initial() }));
  const range = state.key === key ? state.range : initial();
  if (state.key !== key) setState({ key, range });
  const grow = (i: number) => setState((s) => {
    const [a, b] = s.key === key ? s.range : range;
    const next: [number, number] = [Math.min(a, Math.max(0, i - WINDOW_AHEAD)), Math.max(b, Math.min(count, i + WINDOW_AHEAD + 1))];
    return next[0] === a && next[1] === b && s.key === key ? s : { key, range: next };
  });
  return { from: range[0], to: range[1], grow };
}

/** Shared season-order, progress, and active-season state for Classic `Detail` and `TvDetail`. */
export function useMetaSeasonState(meta: Meta, opts?: { initialSeason?: number; episode?: string }) {
  const { data: progress } = useProgress(meta.id), orders = useEpisodeOrders(meta), view = orders.view;
  const seasons = useMemo(() => seasonsOf(meta), [meta]);
  const groups = useMemo(() => shelfGroups(meta.videos, seasons, view), [meta.videos, seasons, view]);
  const next = useMemo(() => upNext(meta, progress ?? [], view), [meta, progress, view]);
  const linked = opts?.episode ? meta.videos.find((v) => v.id === opts.episode) : undefined;
  const [season, setSeason] = useState<number | undefined>(() => linked ? shelfGroupOf(linked, view) : opts?.initialSeason !== undefined ? opts.initialSeason : (next.video && shelfGroupOf(next.video, view)) ?? seasons[0]);
  const shownOrder = useRef(view?.id);
  useEffect(() => { if (shownOrder.current !== view?.id) { shownOrder.current = view?.id; setSeason(undefined); } }, [view]);
  useEffect(() => { if (season === undefined && opts?.initialSeason === undefined && progress !== undefined && next.video) setSeason(shelfGroupOf(next.video, view)); }, [next.video, season, opts?.initialSeason, progress, view]);
  const current = groups.some((g) => g.id === season) ? season! : (groups[0]?.id ?? seasons[0]);
  const episodes = groups.find((g) => g.id === current)?.videos ?? [];
  const map = useMemo(() => progressMap(progress), [progress]);
  return { progress, orders, view, seasons, groups, next, current, setSeason, episodes, map };
}

export function useOfferedEpisode(episode: string | undefined, list: readonly Video[], ready: boolean, makeRequest: (v: Video) => PlayRequest | undefined, choose: (req: PlayRequest) => void) {
  const offered = useRef(false);
  useEffect(() => {
    if (!episode || offered.current || !ready) return;
    const linked = list.find((v) => v.id === episode), req = linked ? makeRequest(linked) : undefined;
    if (!req) return;
    offered.current = true;
    choose(req);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [episode, list, ready]);
}

export function useMeasuredHeight(ref: RefObject<HTMLElement | null>) {
  const [height, setHeight] = useState<number | null>(null);
  useLayoutEffect(() => {
    const el = ref.current;
    if (!el || typeof ResizeObserver === "undefined") return;
    const ro = new ResizeObserver(([e]) => {
      const next = e.borderBoxSize?.[0]?.blockSize ?? e.contentRect.height;
      setHeight((prev) => (prev !== null && Math.abs(prev - next) < 0.5 ? prev : next));
    });
    ro.observe(el);
    return () => ro.disconnect();
  }, [ref]);
  return height;
}

/** Shared franchise, art, IMDb resolution, and viewing-limit controller for Desk, Phone, and Classic anime pages. */
export function useAnimeFranchise(id: number, preview: AnimeCard | undefined, phone: boolean) {
  const separate = usePref("animeSeparateEntries"), animeTitles = usePref("animeTitles"), [activeId, setActiveId] = useState(id);
  useEffect(() => setActiveId(id), [id]);

  const { data: opened } = useAnime(id), { data: walk, isPending: walking } = useAnimeSeasons(separate ? undefined : opened);
  const chain = walk?.seasons, found = !separate && chain && chain.length > 1 && chain.some((s) => s.card.id === id) ? chain : undefined;
  const linked = !!opened?.relations.edges.some((e) => (e.relationType === "PREQUEL" || e.relationType === "SEQUEL") && e.node.type !== "MANGA");
  const seasonsLoading = !separate && linked && (walking || walk?.complete === false), title = useAnimeTitle();
  const seasons = found ?? (seasonsLoading && opened && isSeason(opened) && !nothingKnownYet(opened) ? [{ card: opened, label: title(opened.title) }] : undefined);

  const { data: loaded, isError } = useAnime(activeId, { keepPrevious: true });
  const anime = loaded?.id === activeId ? loaded : undefined;
  const shown: AnimeCard | undefined = anime ?? seasons?.find((s) => s.card.id === activeId)?.card ?? (activeId === id ? preview : loaded);

  const linkedOf = useLinkedImdbs(found ? found.map((s) => s.card.id) : shown ? [shown.id] : []);
  const separateFirst = separate && opened ? noSeasonBefore(opened) : undefined;
  const sourceOf = (played?: HeroImdb) => pageArtSource({ separate, seasonsLoading, found: found?.map((s) => s.card), shown, active: activeId, separateFirst, linked: linkedOf, played });
  const artEntry = sourceOf().first, asked = artEntry && "relations" in artEntry ? artEntry : undefined;
  const { data: plays, isError: noPlays } = useQuery(animeImdbQuery(useQueryClient(), asked, usePlayedZip(asked).zip));
  const source = sourceOf(artEntry && (noPlays || plays !== undefined) ? { of: artEntry.id, id: noPlays ? null : (plays?.id ?? null) } : undefined);
  const { base, first, firstEntry, known: firstKnown } = source;

  const { data: baseAnime } = useQuery({ ...animeQuery(base?.card.id ?? 0), enabled: !!base });
  const played = useProgressOf([...new Set(found ? found.map((s) => linkedOf(s.card.id)).filter((x): x is string => !!x?.startsWith("tt")) : [])]);
  const franchiseParts = useMemo((): { parts: FranchisePart[]; play: AnimeCard; following?: AnimeCard } | undefined => {
    if (!found || !base) return undefined;
    const labels = distinctLabels(found.map((s) => [title(s.card.title), s.card.title.romaji, s.card.title.english]), found.map((s) => s.label));
    const parts = found.map((s, i) => ({ card: s.card, label: labels[i] }));
    const play = continuePart(parts, played, (v) => animeEntries.entryAt(v)?.anilist, linkedOf) ?? base.card;
    return { parts, play, following: parts[parts.findIndex((p) => p.card.id === play.id) + 1]?.card };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [found, base?.card, played, animeTitles]);

  const { data: firstZip, isPending: firstZipPending } = useAniZip(first?.id ?? 0, !!first);
  const kept = useRef<{ first: number; imdb: string | null }>(undefined);
  if (first && source.imdb !== undefined) kept.current = { first: first.id, imdb: source.imdb };
  const franchiseImdb = source.imdb !== undefined ? source.imdb : (first && kept.current?.first === first.id ? kept.current.imdb : undefined);
  const { data: meta, isLoading: metaLoading } = useMeta(first?.format === "MOVIE" ? "movie" : "series", franchiseImdb ?? "", !!franchiseImdb?.startsWith("tt"));

  const limitSubject = useMemo(() => meta ?? (shown && {
    id: franchiseImdb ?? `anilist:${shown.id}`, type: shown.format === "MOVIE" ? ("movie" as const) : ("series" as const),
    name: title(shown.title), certification: shown.genres?.some((g) => /^hentai$/i.test(g)) ? "NC-17" : undefined,
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }), [meta, shown, franchiseImdb]);
  const verdict = useTitleVerdict(limitSubject, !!meta || (!metaLoading && franchiseImdb !== undefined) || isError);

  const rawArt = shown ? franchiseArt({ imdb: franchiseImdb, meta, metaLoading, first: animeArt(first ?? shown, firstZip), firstLoading: !!first && firstZipPending }) : undefined;
  const artBg = rawArt ? (detailBackdropUrl(rawArt.background, phone) ?? rawArt.background) : undefined;
  const coverFallbacks = shown ? [meta?.poster, first?.coverImage.extraLarge, first?.coverImage.large, shown.coverImage.extraLarge, shown.coverImage.large].filter((u): u is string => !!u) : [];
  const seasonChoices = seasons
    ? distinctLabels(seasons.map((s) => [title(s.card.title), s.card.title.romaji, s.card.title.english]), seasons.map((s) => s.label)).map((label, i) => ({ id: seasons[i].card.id, label, count: seasons[i].card.episodes ?? undefined }))
    : [];

  return { activeId, setActiveId, animeTitles, title, walk, found, seasonsLoading, seasons, loaded, isError, anime, shown, source, base, first, firstEntry, firstKnown, baseAnime, franchiseParts, franchiseImdb, meta, metaLoading, verdict, rawArt, artBg, coverFallbacks, seasonChoices };
}

/** Shared anime episode list state (flags, filler sync, 100-ep pagination, request, deep-link offer). */
export function useAnimeEpisodesCore(anime: Anime, pb: ReturnType<typeof useAnimePlayback>, episode: string | undefined, onChoose: (req: PlayRequest) => void) {
  const translate = useT();
  const animeHideRecaps = usePref("animeHideRecaps"), animeSkipFiller = usePref("animeSkipFiller");
  const prefs = useMemo(() => ({ animeHideRecaps, animeSkipFiller }), [animeHideRecaps, animeSkipFiller]);
  const { data: flags } = useEpisodeFlags(pb.malId, [anime.title.english, anime.title.romaji]);
  const hasFiller = !!flags && [...flags.values()].some((f) => f.filler);
  const hasRecaps = !!flags && [...flags.values()].some((f) => f.recap);
  const list = useMemo(() => shelfEpisodes(pb.episodes ?? NO_VIDEOS, flags, animeHideRecaps), [pb.episodes, flags, animeHideRecaps]);
  useEffect(() => {
    if (flags && pb.metaId) playContext.filler(pb.metaId, pb.episodes.flatMap((e) => (e.video ? [e.video.id] : [])), pb.episodes.flatMap((e) => (e.video && flags.get(e.number)?.filler ? [e.video.id] : [])));
  }, [flags, pb.episodes, pb.metaId]);

  const pages = Math.ceil(list.length / ANIME_EPISODE_PAGE), [page, setPage] = useState<number | null>(null);
  useEffect(() => setPage(null), [anime.id]);
  const upNextId = pb.next.kind !== "start" ? pb.next.ep?.video?.id : undefined;
  const upTo = Math.max(0, list.findIndex((v) => v.id === (pb.next.ep?.video?.id ?? "")));
  const currentPage = Math.min(Math.max(0, pages - 1), page ?? Math.floor(upTo / ANIME_EPISODE_PAGE));
  const request = (v: Video): PlayRequest | undefined => animeEpisodeRequest(pb.metaId, v, isResumable(pb.byVideo.get(v.id), watchedFraction()), translate);
  useOfferedEpisode(episode, list, !!pb.metaId, request, onChoose);
  const rangeOptions = Array.from({ length: pages }, (_, i) => ({
    id: i,
    label: translate("detail.episode.rangeSpan", {
      start: list[i * ANIME_EPISODE_PAGE]?.episode ?? 0,
      end: list[Math.min(list.length, (i + 1) * ANIME_EPISODE_PAGE) - 1]?.episode ?? 0,
    }),
  }));
  return { prefs, flags, hasFiller, hasRecaps, list, pages, page, setPage, upNextId, upTo, currentPage, request, rangeOptions };
}

/** Shared AniList recommendations + franchise-related entries. */
export function useAnimeRecommendations(anime: Anime, franchiseCards?: AnimeCard[]) {
  const separate = usePref("animeSeparateEntries"), title = useAnimeTitle(), own = franchiseCards ?? [];
  const first = likedThis(anime, anime.recommendations.nodes, own, separate);
  const { data: more } = useMoreRecommendations(anime.id, first.length < LIKED_THIS_FILL && !!anime.recommendations.hasNextPage);
  const recs = more ? likedThis(anime, [...anime.recommendations.nodes, ...more.nodes], own, separate) : first;
  const { watchOrder, also } = relatedRows(anime, franchiseCards ? { seasons: franchiseCards.map((c) => ({ card: c, label: title(c.title) })), active: anime.id, loading: false } : undefined);
  const related = [...watchOrder, ...also].filter((c) => c.card.type !== "MANGA").map((c) => c.card);
  const combined = [...related, ...recs].filter((c, i, all) => c.id !== anime.id && all.findIndex((x) => x.id === c.id) === i);
  return { title, recs, combined };
}
