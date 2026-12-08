import "../../../styles/anime.css";
import "../../../styles/title/episode-ratings.css";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { DownloadButton } from "../../DownloadButton";
import { EdgeBlur } from "../../EdgeBlur";
import { Download } from "../../icons";
import { Img } from "../../Img";
import { imdbUrl } from "../../RatingRing";
import { TitleLogo } from "../../TitleLogo";
import { SeasonPicker } from "../../title/SeasonPicker";
import { preloadSourcesOverlay, useSourcePicker } from "../../title/SourcePicker";
import { ScoreRow } from "../../title/TitleDetails";
import { openTrailer } from "../../Trailer";
import { episodeFlagsSource, playContext, useAnimeShowInfo, useEpisodeFlags, type EpisodeFlags } from "../../../lib/anime";
import { limitNotice, useTitleVerdict } from "../../../lib/catalog";
import { errorMessage } from "../../../lib/errors";
import { episodeCode, formatRemaining, formatRuntime } from "../../../lib/format";
import { useT, type TranslateFn } from "../../../lib/i18n";
import {
  LONG_ANIME_EPISODE_THRESHOLD, absoluteEpisodeNumbers, animeChunkGroups, animeSeasonSlices, downloadableEpisodes,
  isContinuousLongAnime, nextVideo, progressMap, resolveAnimeSeasonContext, seasonsOf, shelfGroupOf, shelfGroups, upNext,
  useEpisodeOrders, watchedFraction,
} from "../../../lib/library";
import { cachedStreams, loadCoordinator, prefetchStreams, TIER, useMeta, useProgress, useRatings } from "../../../lib/net";
import { isResumable, trailerFor, useFileTrailer, usePlayTarget, warmLinks, type PlayRequest } from "../../../lib/playback";
import { setPrefs, usePrefs } from "../../../lib/settings";
import type { AnimeSeasonMapping, ContentType, ExternalRatings, Meta, MetaPreview, Progress, RankedStream, Video } from "../../../lib/types";
import { detailBackdropUrl, sizedArt, useCardIntent } from "../../../lib/ui";
import { filterEpisodes } from "../../../desk/EpisodeTools";
import { IconPlay, IconPlus, IconSources, IconTrailer } from "../../../phone/icons";
import { compactRuntime, countWatched, seriesEpisodeRequest, shortCode, useOfferedEpisode, useSurfaceTabs } from "./titleModel";
import {
  AnimeRichDetails, SeasonDownloadGlyph, SurfaceAction, SurfaceCollectionGrid, SurfaceCredits, SurfaceEpisodesFrame,
  SurfaceFacts, SurfaceListAction, SurfaceMoreLikeThis, SurfaceNote, SurfaceSeasonDownload, SurfaceSkeleton,
  SurfaceSynopsis, SurfaceTrailers, TitleSurfaceShell, useSurfaceShell, type SurfaceMode,
} from "./TitleSurfaceParts";

type ShowTab = "episodes" | "collection" | "more" | "details" | "trailers";
type Shelf = { id: number; label: string; videos: Video[] };

export interface ShowTitleSurfaceProps {
  mode: SurfaceMode; type: ContentType; id: string; preview?: MetaPreview; episode?: string; season?: number; top: boolean;
  onClose?: () => void; onBack?: () => void;
}

const WaitDownload = () => {
  const t = useT();
  return (
    <button type="button" className="dk-t-btn dk-t-btn-grey" disabled data-wait><span className="btn-glyph-static"><Download size={22} /></span>{t("detail.download")}</button>
  );
};
const WaitSeasonDownload = () => {
  const t = useT();
  return (
    <SurfaceAction mode="desk" label={<>{t("detail.download")}<br />{t("detail.season")}</>} disabled wait onClick={() => {}}><SeasonDownloadGlyph /></SurfaceAction>
  );
};

export function DeskTitleOutline({ preview, art: directArt }: { preview?: MetaPreview; art?: string }) {
  const t = useT();
  const art = directArt ?? detailBackdropUrl(preview?.background ?? preview?.poster);
  if (!preview) return <SurfaceSkeleton mode="desk" art={art} />;
  const logo = preview.logo ? sizedArt(preview.logo, "w500") : undefined;
  return (
    <div className="dk-t" aria-busy>
      <div className="dk-t-media scheme-dark">
        {art && <Img className="dk-t-art" src={art} fallbacks={[sizedArt(preview.poster, "w780")]} alt="" loading="eager" fetchPriority="high" />}
        <EdgeBlur className="dk-t-media-blur" edge="bottom" layers={5} step={1.2} curve={1.65} />
        {logo && <TitleLogo key={logo} className="dk-t-logo" src={logo} logos={preview.logos?.map((u) => sizedArt(u, "w500") ?? u)} backdrop={art} alt="" loading="eager" draggable={false} />}
      </div>
      <div className="dk-t-info">
        <h1 className={logo ? "dk-sr" : "dk-t-name"}>{preview.name}</h1>
        <SurfaceFacts mode="desk" item={preview} />
        <div className="dk-t-action-row">
          <div className="dk-t-buttons"><button type="button" className="dk-t-btn dk-t-btn-white" disabled data-wait><IconPlay size={24} />{t("detail.play")}</button><WaitDownload /></div>
          <div className="dk-t-actions">
            <SurfaceAction mode="desk" label={t("detail.addToList")} disabled wait onClick={() => {}}><IconPlus size={28} stroke={1.5} /></SurfaceAction>
            <SurfaceAction mode="desk" label={t("detail.trailer")} disabled wait onClick={() => {}}><IconTrailer size={27} /></SurfaceAction>
            <SurfaceAction mode="desk" label={t("player.sources")} disabled wait onClick={() => {}}><IconSources size={27} /></SurfaceAction>
            {preview.type === "series" && <WaitSeasonDownload />}
          </div>
        </div>
        {preview.description && <div className="dk-t-meta-grid"><div className="dk-t-meta-main"><SurfaceSynopsis mode="desk" text={preview.description} /></div></div>}
      </div>
    </div>
  );
}

const HTTP_URL_RE = /^https?:\/\//i;

/** Computes episode count upper bound for a season slice so trailing episodes on gapped seasons aren't dropped by `playContext`. */
export function sliceEpisodeCount(episodes: readonly [videoId: string, n: number, absolute?: number][]): number {
  let max = episodes.length;
  for (let i = 0; i < episodes.length; i++) {
    const n = episodes[i][1];
    if (n > max) max = n;
  }
  return max;
}

function topWarmCandidates(streams: readonly RankedStream[] | undefined): RankedStream[] {
  if (!streams?.length) return [];
  const out: RankedStream[] = [];
  for (let i = 0; i < streams.length && out.length < 2; i++) {
    const s = streams[i];
    if (!s.otherEpisode && !s.quality.lowQualitySource && s.stream.url && HTTP_URL_RE.test(s.stream.url)) out.push(s);
  }
  return out;
}

function defaultShelf(meta: Meta, translate: TranslateFn, video?: Video): Shelf | undefined {
  const id = video?.season ?? seasonsOf(meta).find((s) => s > 0);
  return id === undefined ? undefined : { id, label: id === 0 ? translate("media.specials") : translate("media.seasonNumber", { season: id }), videos: meta.videos.filter((v) => v.season === id) };
}

/** Unified show-first title view for Desk's dialog (`mode="desk"`) and Phone's sheet (`mode="phone"`). */
export function ShowTitleSurface({ mode, type, id, preview, episode, season, top, onClose, onBack }: ShowTitleSurfaceProps) {
  const t = useT();
  const desk = mode === "desk", series = type === "series";
  const { data: meta, isError, error } = useMeta(type, id);
  const { data: animeInfo, isLoading: animeInfoLoading } = useAnimeShowInfo(id, series);
  const verdict = useTitleVerdict(meta ?? preview, !!meta || isError);
  const item: MetaPreview | undefined = verdict === "show" ? (meta ?? preview) : undefined;

  const { onSheet, trailer, picker } = useSurfaceShell(id, top && verdict === "show");
  const { next, videoId, resumeAt } = usePlayTarget(item ?? { id, type, name: "" }, meta);
  const { data: progress, isPending: progressPending } = useProgress(id);
  const { data: fileTrailer, isFetching: trailerFetching } = useFileTrailer(id);
  const { data: ratings, isLoading: ratingsLoading } = useRatings(type, id);

  const regularEpisodes = useMemo(() => (series && meta ? meta.videos.filter((v) => v.season > 0) : []), [series, meta]);
  const seasonSlices = useMemo(
    () => (series && animeInfo?.isAnime && regularEpisodes.length ? animeSeasonSlices(regularEpisodes, animeInfo.seasons, animeInfo.malId) : []),
    [series, animeInfo, regularEpisodes],
  );

  // Remember anime season context in one batched write before prefetching streams for the settled target episode.
  const canPrefetch = verdict === "show" && !!videoId && !progressPending && (!series || (!!meta && !animeInfoLoading));
  useEffect(() => {
    if (meta && seasonSlices.length) {
      playContext.rememberMany(
        meta.id,
        seasonSlices.map((s) => ({
          ids: {
            mal: s.malId,
            kitsu: s.kitsuId,
            anilist: s.anilistId,
            count: sliceEpisodeCount(s.episodes) || undefined,
            names: s.episodes.length ? playContext.seasonNames(s.episodes[0][0]) : undefined,
          },
          episodes: s.episodes,
        })),
      );
    }
    if (!canPrefetch || !videoId || loadCoordinator.shouldShed(TIER.bestEffort)) return;
    let live = true;
    let releaseWarm: (() => void) | undefined;
    void prefetchStreams(type, videoId)
      .then(() => {
        if (!live) return;
        const top2 = topWarmCandidates(cachedStreams(type, videoId));
        if (top2.length) releaseWarm = warmLinks(top2);
        if (series && meta && !loadCoordinator.shouldShed(TIER.bestEffort)) {
          const following = nextVideo(meta, videoId);
          if (following) void prefetchStreams("series", following.id).catch(() => {});
        }
      })
      .catch(() => {});
    return () => {
      live = false;
      releaseWarm?.();
    };
  }, [canPrefetch, type, videoId, series, meta, seasonSlices]);

  const targetVideoId = series && progressPending ? undefined : videoId;
  const releaseIntentWarmRef = useRef<(() => void) | undefined>(undefined);
  useEffect(() => () => { releaseIntentWarmRef.current?.(); releaseIntentWarmRef.current = undefined; }, [type, targetVideoId]);
  const warmTarget = useCallback(() => {
    if (!targetVideoId) return;
    const top2 = topWarmCandidates(cachedStreams(type, targetVideoId));
    if (top2.length) {
      releaseIntentWarmRef.current?.();
      releaseIntentWarmRef.current = warmLinks(top2);
    } else if (!loadCoordinator.shouldShed(TIER.bestEffort)) {
      void prefetchStreams(type, targetVideoId).catch(() => {});
    }
  }, [type, targetVideoId]);
  const sourcesIntent = useCardIntent(() => {
    preloadSourcesOverlay();
    warmTarget();
  }, 90);

  const tabs = useMemo((): { id: ShowTab; label: string }[] => [
    ...(series ? [{ id: "episodes" as const, label: t("detail.episodes") }] : []),
    ...(meta?.details?.collection ? [{ id: "collection" as const, label: t("detail.collection") }] : []),
    { id: "more" as const, label: t("detail.moreLikeThis") },
    ...(desk && animeInfo?.isAnime && (animeInfo.anilistId || animeInfo.malId) ? [{ id: "details" as const, label: t("detail.details") }] : []),
    ...(meta?.trailerYtId || fileTrailer || meta?.extras?.length ? [{ id: "trailers" as const, label: t("detail.trailersAndMore") }] : []),
  ], [series, meta, fileTrailer, desk, animeInfo, t]);
  const { shownTab, tabDir, pickTab } = useSurfaceTabs(tabs, series ? "episodes" : "more");
  const [shelf, setShelf] = useState<Shelf>();

  if (verdict === "hide") return <SurfaceNote mode={mode} text={limitNotice(t)} onClose={onClose} onBack={onBack} />;
  if (!item) {
    if (isError) return <SurfaceNote mode={mode} text={t("detail.loadFailedReason", { error: errorMessage(error) })} onClose={onClose} onBack={onBack} />;
    return desk ? <DeskTitleOutline preview={preview} /> : <SurfaceSkeleton mode="phone" art={detailBackdropUrl(preview?.background ?? preview?.poster)} lines={7} onClose={onClose} onBack={onBack} />;
  }

  const video = series ? next?.video : undefined;
  const watched = series ? (video ? progress?.find((p) => p.videoId === video.id) : undefined) : progress?.find((p) => p.videoId === id);
  const request: PlayRequest | null = targetVideoId
    ? { type, metaId: id, videoId: targetVideoId, resumable: isResumable(watched, watchedFraction()), subtitle: video ? (video.title?.trim() ? `${episodeCode(video.season, video.episode)} · ${video.title.trim()}` : episodeCode(video.season, video.episode)) : item.name }
    : null;
  const resuming = !!resumeAt && !!watched?.duration;
  const isUpNext = series && next?.kind === "next" && !!video;
  const playLabel = resumeAt ? t("detail.resume") : isUpNext && video ? t("detail.playCode", { code: shortCode(video, t) }) : t("detail.play");
  const videoLine = video ? `${shortCode(video, t)}${desk ? " · " : " "}${video.title?.trim() || t("media.episodeNumber", { episode: video.episode })}` : undefined;
  const seasonShelf = shelf ?? (meta && series ? defaultShelf(meta, t, video) : undefined);
  const waiting = !meta || progress === undefined, hasTrailer = !!(meta?.trailerYtId || fileTrailer);

  const actionsNode = (
    <div className={desk ? "dk-t-actions" : "ps-actions"}>
      <SurfaceListAction mode={mode} item={item} />
      {(desk || hasTrailer) && (
        <SurfaceAction mode={mode} label={t("detail.trailer")} disabled={!hasTrailer} wait={!hasTrailer && (!meta || trailerFetching)} onClick={() => openTrailer(trailerFor(item.name, item.id, meta))}>
          <IconTrailer size={27} />
        </SurfaceAction>
      )}
      <SurfaceAction mode={mode} label={t("player.sources")} disabled={!request} wait={!request && waiting} intent={sourcesIntent} onClick={() => request && picker.choose(request)}><IconSources size={27} /></SurfaceAction>
      {seasonShelf ? (
        <SurfaceSeasonDownload mode={mode} item={item} videos={downloadableEpisodes(seasonShelf.videos)} season={seasonShelf.id} label={seasonShelf.label} />
      ) : (
        desk && series && waiting && <WaitSeasonDownload />
      )}
    </div>
  );

  return (
    <TitleSurfaceShell
      mode={mode} name={item.name} art={detailBackdropUrl(item.background ?? item.poster)}
      artFallbacks={[sizedArt(item.poster, "w780")].filter((u): u is string => !!u)}
      logoSrc={item.logo ? sizedArt(item.logo, "w500") : undefined} logos={item.logos?.map((u) => sizedArt(u, "w500") ?? u)}
      trailer={trailer}
      facts={<SurfaceFacts mode={mode} item={item} meta={meta} continuousAnime={desk && !!meta && isContinuousLongAnime(meta.videos, !!animeInfo?.isAnime, animeInfo?.seasons)} scored={ratings?.imdb != null} />}
      scores={desk ? <TitleScores item={item} ratings={ratings} loading={ratingsLoading} /> : <div className="ps-scores"><ScoreRow ratings={ratings} /></div>}
      playLabel={playLabel} canPlay={!!request} playWait={!request && waiting} onPlay={() => request && picker.play(request)} onPlayIntent={warmTarget}
      downloadBtn={!series || video ? <DownloadButton item={item} video={video} className={desk ? "dk-t-btn dk-t-btn-grey" : "ps-btn ps-btn-grey"} size={22} text={video ? t("detail.downloadEpisode", { code: shortCode(video, t) }) : t("detail.download")} /> : desk && waiting && <WaitDownload />}
      actions={actionsNode} synopsis={item.description} phoneSynopsis={(resuming || isUpNext) && video?.overview ? video.overview : item.description}
      resume={resuming && watched ? { fraction: watched.position / watched.duration, remaining: formatRemaining(watched.position, watched.duration), line: videoLine, overview: video?.overview } : undefined}
      upNext={!resuming && isUpNext ? { line: videoLine, overview: video?.overview } : undefined}
      credits={<SurfaceCredits mode={mode} meta={meta} series={series} genres={item.genres} />}
      tabs={tabs} shownTab={shownTab} tabDir={tabDir} onPickTab={pickTab} picker={picker} onClose={onClose} onBack={onBack}
      tabBody={
        <>
          {shownTab === "episodes" && meta && (
            <ShowEpisodesPanel mode={mode} meta={meta} progress={progress} episode={episode} initialSeason={season} isAnime={!!animeInfo?.isAnime} animeSeasons={animeInfo?.isAnime ? animeInfo.seasons : undefined} animeMalId={animeInfo?.isAnime ? animeInfo.malId : undefined} onSheet={onSheet} onShelf={setShelf} />
          )}
          {shownTab === "collection" && meta?.details?.collection && <SurfaceCollectionGrid mode={mode} id={meta.details.collection.id} current={meta.id} />}
          {shownTab === "more" && <SurfaceMoreLikeThis mode={mode} type={type} id={id} />}
          {desk && shownTab === "details" && animeInfo && (animeInfo.anilistId || animeInfo.malId) && <AnimeRichDetails variant="desk" anilistId={animeInfo.anilistId} malId={animeInfo.malId} titleName={item.name} />}
          {shownTab === "trailers" && <SurfaceTrailers mode={mode} item={item} meta={meta} />}
        </>
      }
    />
  );
}

function TitleScores({ item, ratings, loading = false }: { item: MetaPreview; ratings?: ExternalRatings | null; loading?: boolean }) {
  const imdbNum = item.imdbRating?.trim() ? Number(item.imdbRating.trim()) || undefined : undefined;
  const merged: ExternalRatings | undefined = ratings
    ? (ratings.imdb == null && imdbNum ? { ...ratings, imdb: imdbNum, links: { ...ratings.links, imdb: imdbUrl(item.id) } } : ratings)
    : imdbNum ? { imdb: imdbNum, links: { imdb: imdbUrl(item.id) } } : undefined;
  const hasAny = merged && (merged.imdb ?? merged.tmdb ?? merged.trakt ?? merged.letterboxd ?? merged.rottenTomatoes ?? merged.audience ?? merged.metacritic ?? merged.mal) != null;
  if (hasAny) return <div className="dk-t-scores"><ScoreRow ratings={merged} /></div>;
  if (!loading) return null;
  return <div className="dk-t-scores" aria-hidden><ul className="score-row t-callout tabular" style={{ visibility: "hidden" }}><li className="score-row-item"><span className="score-row-value">0.0</span></li></ul></div>;
}

function ShowEpisodesPanel({
  mode, meta, progress, episode, initialSeason, isAnime = false, animeSeasons, animeMalId, onSheet, onShelf,
}: {
  mode: SurfaceMode; meta: Meta; progress?: Progress[]; episode?: string; initialSeason?: number;
  isAnime?: boolean; animeSeasons?: AnimeSeasonMapping[]; animeMalId?: number; onSheet: (open: boolean) => void; onShelf?: (shelf: Shelf) => void;
}) {
  const t = useT();
  const desk = mode === "desk", prefs = usePrefs(), view = useEpisodeOrders(meta).view;
  const seasons = useMemo(() => seasonsOf(meta), [meta]);
  const regularEpisodes = useMemo(() => meta.videos.filter((v) => v.season > 0), [meta.videos]);
  const allowGrid = desk && isAnime && regularEpisodes.length > LONG_ANIME_EPISODE_THRESHOLD;
  const continuous = desk && !view && isContinuousLongAnime(meta.videos, isAnime, animeSeasons);
  const absNumbers = useMemo(() => (isAnime ? absoluteEpisodeNumbers(meta.videos) : new Map<string, number>()), [isAnime, meta.videos]);
  const chunked = useMemo(() => (continuous ? animeChunkGroups(meta.videos) : undefined), [continuous, meta.videos]);
  const groups = useMemo(() => (view ? view.groups : chunked ? chunked.groups : shelfGroups(meta.videos, seasons)), [meta.videos, seasons, view, chunked]);
  const displayNumbers = view?.number ?? chunked?.number;
  const groupIdOf = useCallback((v: Video) => (view ? view.groupOf.get(v.id) : chunked ? chunked.groupOf.get(v.id) : shelfGroupOf(v)), [view, chunked]);
  const next = useMemo(() => upNext(meta, progress ?? [], view), [meta, progress, view]);
  const linked = episode ? meta.videos.find((v) => v.id === episode) : undefined;
  const [season, setSeason] = useState<number | undefined>(() => (linked ? groupIdOf(linked) : initialSeason !== undefined && !continuous ? initialSeason : undefined));
  const [query, setQuery] = useState(""), [epDir, setEpDir] = useState(1);
  const picker = useSourcePicker(onSheet);
  const groupingMode = continuous ? "chunks" : (view?.id ?? "seasons");
  const prevGroupingMode = useRef(groupingMode);

  useEffect(() => {
    if (prevGroupingMode.current !== groupingMode) {
      prevGroupingMode.current = groupingMode;
      setSeason(linked ? groupIdOf(linked) : undefined);
    }
  }, [groupingMode, linked, groupIdOf]);

  useEffect(() => {
    if (season === undefined && (initialSeason === undefined || continuous) && progress !== undefined && next.video) setSeason(groupIdOf(next.video));
  }, [next.video, season, initialSeason, continuous, progress, groupIdOf]);

  const current = groups.some((g) => g.id === season) ? season! : (groups[0]?.id ?? seasons[0]);
  const group = groups.find((g) => g.id === current), episodes = group?.videos ?? [];

  const { mapping: seasonMapping, malId: activeMalId, useAbsolute: useAbsoluteFlags } = useMemo(
    () => (desk ? resolveAnimeSeasonContext(animeSeasons, animeMalId, current, continuous) : { mapping: undefined, malId: undefined, useAbsolute: false }),
    [desk, animeSeasons, animeMalId, current, continuous],
  );
  const { data: flags } = useEpisodeFlags(activeMalId, activeMalId ? [meta.name] : []);
  const flagsUseAbsolute = useAbsoluteFlags || episodeFlagsSource(flags) === "animefillerlist";
  const flagFor = useCallback((v: Video): EpisodeFlags | undefined => {
    if (!flags || v.season === 0) return undefined;
    if (flagsUseAbsolute) { const abs = absNumbers.get(v.id); return abs !== undefined ? flags.get(abs) : undefined; }
    const offset = seasonMapping?.episode_offset?.tmdb ?? seasonMapping?.episode_offset?.tvdb ?? 0;
    return v.episode > offset ? flags.get(v.episode - offset) : undefined;
  }, [flags, flagsUseAbsolute, absNumbers, seasonMapping]);
  const hasRecaps = useMemo(() => !!flags && [...flags.values()].some((f) => f.recap), [flags]);

  useEffect(() => {
    if (!desk || !flags) return;
    const scope = flagsUseAbsolute ? regularEpisodes : episodes;
    playContext.filler(meta.id, scope.map((v) => v.id), scope.filter((v) => flagFor(v)?.filler).map((v) => v.id));
  }, [desk, meta.id, flags, flagsUseAbsolute, regularEpisodes, episodes, flagFor]);

  const searching = desk && query.trim().length > 0;
  const searchPool = searching && continuous && current !== 0 ? regularEpisodes : episodes;
  const filteredByRecap = useMemo(() => (!desk || !flags || !prefs.animeHideRecaps ? searchPool : searchPool.filter((v) => !flagFor(v)?.recap)), [desk, searchPool, flags, prefs.animeHideRecaps, flagFor]);
  const shownEpisodes = useMemo(() => (searching ? filterEpisodes(filteredByRecap, query, (v) => displayNumbers?.get(v.id) ?? v.episode) : filteredByRecap), [filteredByRecap, searching, query, displayNumbers]);
  const map = useMemo(() => progressMap(progress), [progress]);
  const watchedTotal = useMemo(() => (desk ? countWatched(regularEpisodes, map) : 0), [desk, regularEpisodes, map]);

  useEffect(() => { if (group && onShelf) onShelf({ id: group.id, label: group.label, videos: group.videos }); }, [group, onShelf]);
  const request = (v: Video): PlayRequest => seriesEpisodeRequest(meta.id, v, isResumable(map.get(v.id), watchedFraction()), { displayNumber: displayNumbers?.get(v.id), continuous }, t);
  useOfferedEpisode(episode, meta.videos, progress !== undefined, request, picker.choose);

  const upNextVideo = next.kind !== "start" ? next.video : undefined;
  const upNextGroupId = upNextVideo ? groupIdOf(upNextVideo) : undefined;
  const seasonOptions = useMemo(() => groups.map((g) => ({ id: g.id, label: g.label, count: g.videos.length })), [groups]);
  const pickSeason = (nextSeason: number) => { setEpDir(groups.findIndex((g) => g.id === nextSeason) >= groups.findIndex((g) => g.id === current) ? 1 : -1); setSeason(nextSeason); };

  return (
    <SurfaceEpisodesFrame
      picker={picker} query={query} onQueryChange={setQuery} swapKeyPrefix={String(current)} stripKey={current} epDir={epDir} setEpDir={setEpDir}
      collection={{ mode, meta, episodes: shownEpisodes, numbers: desk ? displayNumbers : view?.number, progress: map, upNextId: upNextVideo?.id, flagFor: desk ? flagFor : undefined, runtime: desk ? compactRuntime(formatRuntime(meta.runtime)) : formatRuntime(meta.runtime), onPlay: (v) => picker.play(request(v)), onSources: (v) => picker.choose(request(v)) }}
      season={{
        chooserLabel: continuous ? t("detail.episode.range") : t("detail.seasons"), options: seasonOptions, value: current, label: group?.label ?? t("media.seasonNumber", { season: current }),
        singleText: group?.label ?? meta.name, singleCount: episodes.length, onPick: pickSeason, resetKey: meta.id, searchResetKey: continuous ? meta.id : `${meta.id}:${current}`,
        phoneControl: groups.length > 1 ? <div className="ps-season-dropdown"><SeasonPicker value={current} onChange={setSeason} options={groups.map((g) => ({ id: g.id, label: g.label }))} /></div> : <span className="ps-season-name">{group?.label ?? meta.name}</span>,
      }}
      grid={{ allow: allowGrid, totalCount: current === 0 ? episodes.length : regularEpisodes.length, watchedTotal, upNextNumber: upNextVideo ? (displayNumbers?.get(upNextVideo.id) ?? upNextVideo.episode) : undefined, onJumpUpNext: upNextGroupId !== undefined && upNextGroupId !== current ? () => pickSeason(upNextGroupId) : undefined }}
      ratings={{ videos: meta.videos, title: meta.name, onOpen: (v) => picker.choose(request(v)) }}
      deskBarExtra={hasRecaps && <button type="button" className="dk-season dk-season-range" aria-pressed={prefs.animeHideRecaps} onClick={() => setPrefs({ animeHideRecaps: !prefs.animeHideRecaps })}>{prefs.animeHideRecaps ? t("detail.episode.recapsHidden") : t("detail.episode.hideRecaps")}</button>}
    />
  );
}
