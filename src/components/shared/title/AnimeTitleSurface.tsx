import "../../../styles/anime.css";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { AnimeCharacters } from "../../anime/AnimeCharacters";
import { AnimeDetails } from "../../anime/AnimeDetails";
import { AnimeSeriesPick } from "../../anime/AnimeSeriesPick";
import { useAnimePlayback } from "../../anime/useAnimePlayback";
import { DownloadButton } from "../../DownloadButton";
import { preloadSourcesOverlay, useSourcePicker } from "../../title/SourcePicker";
import { ScoreRow } from "../../title/TitleDetails";
import { openTrailer } from "../../Trailer";
import { Tip } from "../../ui/Tooltip";
import {
  cleanDescription, heroSubtitle, partDownloads,
  PENDING_EPISODE, shelfEpisodes, untilAiring, useAnimeScore, useEpisodeFlags,
  type Anime, type AnimeCard,
} from "../../../lib/anime";
import { limitNotice } from "../../../lib/catalog";
import { formatRemaining, isOpenable } from "../../../lib/format";
import { useLocale, useT } from "../../../lib/i18n";
import { formatDate } from "../../../lib/i18n/format";
import { LONG_ANIME_EPISODE_THRESHOLD, watchedFraction } from "../../../lib/library";
import { cachedStreams, loadCoordinator, prefetchStreams, TIER, useRatings } from "../../../lib/net";
import { isResumable, warmLinks, type PlayRequest } from "../../../lib/playback";
import { setPrefs, usePrefs } from "../../../lib/settings";
import type { Meta, RankedStream } from "../../../lib/types";
import { sizedArt, useCardIntent } from "../../../lib/ui";
import { filterEpisodes } from "../../../desk/EpisodeTools";
import { ListDialog } from "../../../desk/ListDialog";
import type { SeasonOption } from "../../../desk/SeasonChooser";
import { IconSources, IconTrailer } from "../../../phone/icons";
import { ListOverlay } from "../../../phone/ListOverlay";
import {
  animeComesOutText, animeFormatLabel, animeFranchiseSummary, animeGenreLabel, animeStatusLabel,
  animeUpNextLabel, formatAnimeCountdown,
} from "../browseAnime";
import {
  ANIME_EPISODE_PAGE, animeHeroPlayRequest, animeUnavailableText, countWatched,
  useAnimeEpisodesCore, useAnimeFranchise, useSurfaceTabs,
} from "./titleModel";
import {
  PhoneChevron, SurfaceAction, SurfaceAnimeMore, SurfaceCreditRow, SurfaceEpisodesFrame, SurfaceListAction,
  SurfaceMoviePartRow, SurfaceNote, SurfaceSeasonDownload, SurfaceSkeleton, SurfaceTrailers,
  TitleSurfaceShell, useSurfaceShell, type SurfaceMode,
} from "./TitleSurfaceParts";

type AnimeTab = "episodes" | "more" | "details" | "trailers";

export interface AnimeTitleSurfaceProps {
  mode: SurfaceMode; id: number; preview?: AnimeCard; episode?: string; top?: boolean; fallbackArt?: string;
  onClose?: () => void; onBack?: () => void;
}

/** Unified anime title view for Desk's dialog (`mode="desk"`) and Phone's sheet (`mode="phone"`). */
export function AnimeTitleSurface({ mode, id, preview, episode, top = true, fallbackArt, onClose, onBack }: AnimeTitleSurfaceProps) {
  const t = useT();
  const { locale } = useLocale();
  const desk = mode === "desk";
  const f = useAnimeFranchise(id, preview, !desk);
  const trailerId = f.firstKnown && f.franchiseImdb?.startsWith("tt") ? f.franchiseImdb : undefined;
  const { onSheet, trailer, picker } = useSurfaceShell(trailerId, top && f.verdict === "show");

  const headItem = f.franchiseParts && f.base ? f.base.card : f.shown;
  const headAnime = f.franchiseParts && f.base ? f.baseAnime : f.anime;
  const playingEntry = f.franchiseParts?.play ?? headAnime ?? headItem;
  const dummyCard = f.shown ?? ({ id, title: { romaji: "" }, coverImage: {} } as AnimeCard);
  const firstPb = useAnimePlayback(playingEntry ?? dummyCard);
  const afterPb = useAnimePlayback(f.franchiseParts?.following ?? playingEntry ?? dummyCard);
  const pb = f.franchiseParts?.following && firstPb.next.finished ? afterPb : firstPb;
  const activePb = useAnimePlayback(f.loaded ?? f.shown ?? dummyCard);
  const { data: extRatings } = useRatings(pb.isMovie ? "movie" : "series", pb.metaId ?? "");
  const heroTarget = pb.isMovie ? pb.metaId : pb.next.ep?.video?.id;
  const heroType = pb.isMovie ? "movie" : "series";
  useEffect(() => {
    if (f.verdict !== "show" || pb.loading || !heroTarget || loadCoordinator.shouldShed(TIER.bestEffort)) return;
    let live = true;
    let releaseWarm: (() => void) | undefined;
    void prefetchStreams(heroType, heroTarget)
      .then(() => {
        if (!live) return;
        const list = cachedStreams(heroType, heroTarget);
        const top2: RankedStream[] = [];
        if (list) {
          for (let i = 0; i < list.length && top2.length < 2; i++) {
            const s = list[i];
            if (!s.otherEpisode && !s.quality.lowQualitySource && s.stream.url && /^https?:\/\//i.test(s.stream.url)) top2.push(s);
          }
        }
        if (top2.length) releaseWarm = warmLinks(top2);
      })
      .catch(() => {});
    return () => {
      live = false;
      releaseWarm?.();
    };
  }, [f.verdict, pb.loading, heroType, heroTarget]);

  const releaseHeroWarmRef = useRef<(() => void) | undefined>(undefined);
  useEffect(() => () => { releaseHeroWarmRef.current?.(); releaseHeroWarmRef.current = undefined; }, [heroType, heroTarget]);
  const warmHero = useCallback(() => {
    if (!heroTarget) return;
    const list = cachedStreams(heroType, heroTarget);
    const top2: RankedStream[] = [];
    if (list) {
      for (let i = 0; i < list.length && top2.length < 2; i++) {
        const s = list[i];
        if (!s.otherEpisode && !s.quality.lowQualitySource && s.stream.url && /^https?:\/\//i.test(s.stream.url)) top2.push(s);
      }
    }
    if (top2.length) {
      releaseHeroWarmRef.current?.();
      releaseHeroWarmRef.current = warmLinks(top2);
    } else if (!loadCoordinator.shouldShed(TIER.bestEffort)) {
      void prefetchStreams(heroType, heroTarget).catch(() => {});
    }
  }, [heroType, heroTarget]);

  const summary = useMemo(() => (f.franchiseParts ? animeFranchiseSummary(f.franchiseParts.parts, t) : undefined), [f.franchiseParts, t]);
  const formatScore = useAnimeScore();
  const isMovieOnly = !f.seasons && f.shown?.format === "MOVIE";
  const ytTrailerId = (headAnime ?? f.anime)?.trailer?.site === "youtube" ? (headAnime ?? f.anime)!.trailer!.id : f.meta?.trailerYtId;
  const tabs = useMemo((): { id: AnimeTab; label: string }[] => [
    ...(!isMovieOnly ? [{ id: "episodes" as const, label: t("detail.episodes") }] : []),
    { id: "more" as const, label: t("detail.moreLikeThis") },
    { id: "details" as const, label: t("detail.details") },
    ...(ytTrailerId ? [{ id: "trailers" as const, label: t("anime.surface.trailers") }] : []),
  ], [isMovieOnly, ytTrailerId, t]);
  const { shownTab, tabDir, pickTab } = useSurfaceTabs(tabs, isMovieOnly ? "more" : "episodes");

  if (f.verdict === "hide") return <SurfaceNote mode={mode} text={limitNotice(t)} onClose={onClose} onBack={onBack} />;
  if (f.isError && !f.shown) return <SurfaceNote mode={mode} text={t("anime.surface.loadError")} onClose={onClose} onBack={onBack} />;
  if (!f.shown || f.verdict === "wait" || (f.seasonsLoading && !f.found)) {
    const skArt = preview?.bannerImage ?? preview?.coverImage.extraLarge ?? preview?.coverImage.large ?? fallbackArt;
    return <SurfaceSkeleton mode={mode} art={skArt} lines={desk ? 5 : 6} onClose={onClose} onBack={onBack} />;
  }

  const fallbackBg = f.artBg ?? f.coverFallbacks[0], head = headItem ?? f.shown, displayName = f.title(head.title);
  const score = formatScore(head.averageScore);
  const studios = (headAnime ?? f.anime)?.studios.edges.filter((e) => e.node.isAnimationStudio).map((e) => e.node.name) ?? [];
  const mainStudio = (headAnime ?? f.anime)?.studios.edges.find((e) => e.isMain && e.node.isAnimationStudio)?.node.name ?? studios[0];
  const factsSource = f.base?.card ?? f.shown, nextAiring = summary ? summary.airing : head.nextAiringEpisode;
  const facts = (summary
    ? [summary.years, summary.parts, summary.status, desk ? mainStudio : undefined]
    : [
        factsSource.seasonYear ? String(factsSource.seasonYear) : undefined,
        factsSource.format && animeFormatLabel(t, factsSource.format),
        factsSource.format === "MOVIE"
          ? (factsSource.duration ? t("media.runtimeMinutes", { minutes: factsSource.duration }) : undefined)
          : (factsSource.episodes ? t("media.episodes", { count: factsSource.episodes }) : undefined),
        factsSource.status && animeStatusLabel(t, factsSource.status),
        desk ? mainStudio : undefined,
      ]
  ).filter((x): x is string => !!x);

  const target = pb.isMovie ? pb.metaId : pb.next.ep?.video?.id;
  const request = animeHeroPlayRequest(pb, displayName, t), playVideo = pb.next.ep?.video;
  const watched = target ? pb.byVideo.get(target) : undefined, resuming = !!pb.next.resumeAt && !!watched?.duration;
  const nextEp = !pb.isMovie && (resuming || pb.next.kind === "next") ? pb.next.ep : undefined;
  const nextLine = nextEp ? `${t("media.episodeNumber", { episode: nextEp.number })}${nextEp.title ? ` · ${nextEp.title}` : ""}` : undefined;
  const synopsis = cleanDescription((headAnime ?? f.anime)?.description).join(" ");
  const unavailable = animeUnavailableText(pb, target, t), imdbId = pb.metaId?.startsWith("tt") ? pb.metaId : undefined;
  const epLabel = nextAiring ? t("media.episodeNumber", { episode: nextAiring.episode }) : "";
  const airingPrefix = summary?.airing ? `${summary.airing.label} · ${epLabel}` : epLabel;
  const airingCountdown = nextAiring ? formatAnimeCountdown(untilAiring(nextAiring.airingAt), t) : "";

  const airingNode = nextAiring && (desk ? (
    <Tip content={formatDate(nextAiring.airingAt * 1000, { dateStyle: "medium", timeStyle: "short" }, locale)} side="top" align="start">
      <p className="dk-t-airing tabular">
        <strong>{airingPrefix}</strong> {formatDate(nextAiring.airingAt * 1000, { weekday: "long", hour: "numeric", minute: "2-digit" }, locale)} · {t("anime.sched.inCountdown", { time: airingCountdown })}
      </p>
    </Tip>
  ) : <p className="ps-airing tabular">{t("anime.surface.airingIn", { episode: airingPrefix, time: airingCountdown })}</p>);

  const creditsNode = (
    <div className={desk ? "dk-t-credits" : "ps-credits"}>
      {studios.length > 0 && <SurfaceCreditRow desk={desk} label={t("detail.studio")}>{studios.slice(0, 3).join(", ")}</SurfaceCreditRow>}
      {!!head.genres?.length && <SurfaceCreditRow desk={desk} label={t("browse.genres")}>{head.genres.slice(0, 5).map((g) => animeGenreLabel(t, g)).join(", ")}</SurfaceCreditRow>}
      {(unavailable || pb.pickable) && (
        <p className={desk ? "dk-t-anime-link" : "ps-anime-link"}>
          {unavailable && <span>{unavailable}</span>}
          {pb.pickable && <AnimeSeriesPick anime={playingEntry ?? f.shown} isMovie={pb.isMovie} current={pb.metaId} mal={pb.malId} kitsu={pb.kitsu} />}
        </p>
      )}
    </div>
  );

  return (
    <TitleSurfaceShell
      mode={mode} name={displayName} subtitle={heroSubtitle(head.title, f.animeTitles, false) ?? undefined}
      art={fallbackBg} artFallbacks={f.coverFallbacks}
      logoSrc={pb.meta?.logo ? sizedArt(pb.meta.logo, "w500") : undefined} logos={pb.meta?.logos?.map((u) => sizedArt(u, "w500") ?? u)}
      trailer={trailer}
      facts={<p className={desk ? "dk-t-facts" : "ps-facts"}>{score && <span className={desk ? "dk-t-score" : "ps-fact-badge"}>★ {score}</span>}{facts.map((x, i) => <span key={`${x}-${i}`}>{x}</span>)}</p>}
      scores={extRatings && <div className={desk ? "dk-t-scores" : "ps-scores"}><ScoreRow ratings={extRatings} /></div>}
      airing={airingNode} playLabel={animeUpNextLabel(pb.next, pb.isMovie, t)} canPlay={!!request} onPlay={() => request && picker.play(request)} onPlayIntent={warmHero}
      downloadBtn={pb.meta && (pb.isMovie || playVideo) && <DownloadButton item={pb.meta} video={pb.isMovie ? undefined : playVideo} className={desk ? "dk-t-btn dk-t-btn-grey" : "ps-btn ps-btn-grey"} size={22} text={pb.isMovie ? t("detail.download") : t("anime.surface.downloadEp", { episode: pb.next.ep?.number ?? playVideo?.episode ?? 1 })} />}
      actions={<AnimeActionBar mode={mode} meta={pb.meta} name={displayName} imdbId={imdbId} ytTrailerId={ytTrailerId} request={request} onSources={() => request && picker.choose(request)} activeAnime={f.loaded} activePb={activePb} />}
      synopsis={synopsis || undefined} phoneSynopsis={nextEp?.overview || synopsis}
      resume={resuming && watched ? { fraction: watched.position / watched.duration, remaining: formatRemaining(watched.position, watched.duration), line: nextLine, overview: nextEp?.overview } : undefined}
      upNext={!resuming && nextEp ? { line: nextLine, overview: nextEp.overview } : undefined}
      credits={creditsNode} tabs={tabs} shownTab={shownTab} tabDir={tabDir} onPickTab={pickTab} picker={picker} onClose={onClose} onBack={onBack}
      tabBody={
        <>
          {shownTab === "episodes" && f.loaded && <AnimeEpisodesPanel mode={mode} anime={f.loaded} pb={activePb} seasonChoices={f.seasonChoices} activeSeasonId={f.activeId} onSelectSeason={f.setActiveId} seasonsLoading={f.seasonsLoading} episode={episode} onSheet={onSheet} fallbackBg={fallbackBg} />}
          {shownTab === "more" && f.loaded && <SurfaceAnimeMore mode={mode} anime={f.loaded} franchiseCards={f.seasons?.map((s) => s.card)} />}
          {shownTab === "details" && f.loaded && (
            <div className={desk ? "dk-t-anime-details" : "ps-anime-details"}>
              {(f.loaded.characters.edges.length > 0 || f.loaded.staff.edges.length > 0) && <AnimeCharacters anime={f.loaded} />}
              <AnimeDetails anime={f.loaded} />
            </div>
          )}
          {shownTab === "trailers" && ytTrailerId && <SurfaceTrailers mode={mode} animeTrailer={{ name: displayName, imdbId, ytId: ytTrailerId, art: fallbackBg }} />}
        </>
      }
    />
  );
}

function AnimeActionBar({ mode, meta, name, imdbId, ytTrailerId, request, onSources, activeAnime, activePb }: { mode: SurfaceMode; meta?: Meta; name: string; imdbId?: string; ytTrailerId?: string; request: PlayRequest | null; onSources: () => void; activeAnime?: Anime; activePb: ReturnType<typeof useAnimePlayback> }) {
  const t = useT();
  const { animeHideRecaps } = usePrefs();
  const { data: flags } = useEpisodeFlags(activePb.malId, activeAnime ? [activeAnime.title.english, activeAnime.title.romaji] : []);
  const downloads = useMemo(() => partDownloads(shelfEpisodes(activePb.episodes, flags, animeHideRecaps)), [activePb.episodes, flags, animeHideRecaps]);
  const releaseSourcesWarmRef = useRef<(() => void) | undefined>(undefined);
  useEffect(() => () => { releaseSourcesWarmRef.current?.(); releaseSourcesWarmRef.current = undefined; }, [request?.type, request?.videoId]);
  const sourcesIntent = useCardIntent(() => {
    preloadSourcesOverlay();
    if (!request) return;
    const list = cachedStreams(request.type, request.videoId);
    const top2: RankedStream[] = [];
    if (list) {
      for (let i = 0; i < list.length && top2.length < 2; i++) {
        const s = list[i];
        if (!s.otherEpisode && !s.quality.lowQualitySource && s.stream.url && /^https?:\/\//i.test(s.stream.url)) top2.push(s);
      }
    }
    if (top2.length) {
      releaseSourcesWarmRef.current?.();
      releaseSourcesWarmRef.current = warmLinks(top2);
    } else if (!loadCoordinator.shouldShed(TIER.bestEffort)) {
      void prefetchStreams(request.type, request.videoId).catch(() => {});
    }
  }, 90);
  return (
    <div className={mode === "desk" ? "dk-t-actions" : "ps-actions"}>
      {meta && <SurfaceListAction mode={mode} item={meta} />}
      {ytTrailerId && <SurfaceAction mode={mode} label={t("detail.trailer")} onClick={() => openTrailer({ name, imdbId, ytId: ytTrailerId, ytFrom: "AniList" })}><IconTrailer size={27} /></SurfaceAction>}
      <SurfaceAction mode={mode} label={t("player.sources")} disabled={!request} intent={sourcesIntent} onClick={onSources}><IconSources size={27} /></SurfaceAction>
      {meta && activeAnime && !activePb.isMovie && downloads.length > 0 && <SurfaceSeasonDownload mode={mode} item={meta} videos={downloads} part={activeAnime.id} label={t("detail.season")} />}
    </div>
  );
}

function AnimeEpisodesPanel({
  mode, anime, pb, seasonChoices, activeSeasonId, onSelectSeason, seasonsLoading, episode, onSheet, fallbackBg,
}: {
  mode: SurfaceMode; anime: Anime; pb: ReturnType<typeof useAnimePlayback>; seasonChoices: SeasonOption[];
  activeSeasonId: number; onSelectSeason: (id: number) => void; seasonsLoading: boolean; episode?: string; onSheet: (open: boolean) => void; fallbackBg?: string;
}) {
  const t = useT();
  const { locale } = useLocale();
  const desk = mode === "desk", [epDir, setEpDir] = useState(1), [choosing, setChoosing] = useState<"season" | "range" | null>(null), [query, setQuery] = useState("");
  const picker = useSourcePicker(onSheet), core = useAnimeEpisodesCore(anime, pb, episode, picker.choose);
  const searching = desk && query.trim().length > 0;
  const visible = useMemo(
    () => searching ? filterEpisodes(core.list, query) : core.pages > 1 ? core.list.slice(core.currentPage * ANIME_EPISODE_PAGE, core.currentPage * ANIME_EPISODE_PAGE + ANIME_EPISODE_PAGE) : core.list,
    [searching, core.list, query, core.pages, core.currentPage],
  );
  const seasonLabel = seasonChoices.find((s) => s.id === activeSeasonId)?.label ?? anime.title.english ?? anime.title.romaji ?? t("detail.episodes");
  const isMoviePart = anime.format === "MOVIE";
  const movieReq: PlayRequest | undefined = isMoviePart && pb.metaId ? { type: "movie", metaId: pb.metaId, videoId: pb.metaId, resumable: isResumable(pb.byVideo.get(pb.metaId), watchedFraction()), subtitle: seasonLabel } : undefined;
  const runtime = anime.duration ? t("anime.surface.runtimeShort", { minutes: anime.duration }) : undefined;
  const watchedTotal = useMemo(() => (desk ? countWatched(core.list, pb.byVideo) : 0), [desk, core.list, pb.byVideo]);
  const upNextEp = core.upNextId ? core.list.find((v) => v.id === core.upNextId) : undefined;
  const upNextPage = core.upNextId ? Math.floor(core.upTo / ANIME_EPISODE_PAGE) : undefined;
  const pickSeason = (nextId: number) => { setEpDir(seasonChoices.findIndex((s) => s.id === nextId) >= seasonChoices.findIndex((s) => s.id === activeSeasonId) ? 1 : -1); onSelectSeason(nextId); };
  const recapLabel = core.prefs.animeHideRecaps ? t("detail.episode.recapsHidden") : t("detail.episode.hideRecaps"), toggleRecaps = () => setPrefs({ animeHideRecaps: !core.prefs.animeHideRecaps });
  const coming = animeComesOutText(anime, t, locale);
  const emptyText = pb.loading ? t("anime.episodes.loading") : !visible.length ? (coming ?? (pb.metaLoading ? t("anime.episodes.loading") : t("anime.episodes.noneYet"))) : undefined;

  return (
    <SurfaceEpisodesFrame
      picker={picker} query={query} onQueryChange={setQuery} swapKeyPrefix={`${anime.id}:${core.currentPage}`} stripKey={!desk ? `${anime.id}:${core.currentPage}` : undefined}
      epDir={epDir} setEpDir={setEpDir} hideTools={isMoviePart} phoneLayoutOverride={isMoviePart ? "list" : undefined} emptyText={emptyText}
      collection={{ mode, meta: pb.meta, episodes: visible, progress: pb.byVideo, upNextId: core.upNextId, flagFor: (v) => core.flags?.get(v.episode), runtime, fallbackBg, pendingCheck: true, onPlay: (v) => { const r = core.request(v); if (r) picker.play(r); }, onSources: (v) => { const r = core.request(v); if (r) picker.choose(r); } }}
      season={{
        options: seasonChoices, value: activeSeasonId, label: seasonLabel, singleText: seasonsLoading ? `${seasonLabel}…` : seasonLabel, singleCount: !seasonsLoading ? core.list.length : 0, onPick: pickSeason, resetKey: anime.id,
        phoneControl: seasonChoices.length > 1 ? <button type="button" className="ps-season-btn" onClick={() => setChoosing("season")}><span>{seasonLabel}</span><PhoneChevron /></button> : <span className="ps-season-name">{seasonsLoading ? `${seasonLabel}…` : seasonLabel}</span>,
      }}
      grid={{
        allow: desk && !isMoviePart && core.list.length > LONG_ANIME_EPISODE_THRESHOLD, totalCount: core.list.length, watchedTotal, upNextNumber: upNextEp?.episode,
        onJumpUpNext: upNextPage != null && upNextPage !== core.currentPage && !searching ? () => { setEpDir(upNextPage >= core.currentPage ? 1 : -1); core.setPage(upNextPage); } : undefined,
        isPlayable: (v) => !v.id.startsWith(PENDING_EPISODE) && isOpenable(v) && !!pb.metaId,
      }}
      ratings={{
        videos: pb.meta?.videos, title: seasonLabel,
        onOpen: (v) => { const r = core.request(v) ?? (pb.metaId ? { type: "series" as const, metaId: pb.metaId, videoId: v.id, resumable: isResumable(pb.byVideo.get(v.id), watchedFraction()), subtitle: `${t("media.episodeNumber", { episode: v.episode })}${v.title ? ` · ${v.title}` : ""}` } : undefined); if (r) picker.choose(r); },
      }}
      deskBarExtra={<>{core.pages > 1 && !searching && <button type="button" className="dk-season dk-season-range" onClick={() => setChoosing("range")}>{core.rangeOptions[core.currentPage]?.label}<PhoneChevron /></button>}{core.hasRecaps && <button type="button" className="dk-season dk-season-range" aria-pressed={core.prefs.animeHideRecaps} onClick={toggleRecaps}>{recapLabel}</button>}</>}
      phoneTools={!isMoviePart && (core.pages > 1 || core.hasRecaps) && <div className="ps-ep-tools">{core.pages > 1 && <button type="button" className="ps-chip" onClick={() => setChoosing("range")}>{core.rangeOptions[core.currentPage]?.label}<PhoneChevron /></button>}{core.hasRecaps && <button type="button" className="ps-chip" aria-pressed={core.prefs.animeHideRecaps} onClick={toggleRecaps}>{recapLabel}</button>}</div>}
      customBody={isMoviePart ? <SurfaceMoviePartRow mode={mode} anime={anime} meta={pb.meta} label={seasonLabel} runtime={runtime} fallbackBg={fallbackBg} playable={!!movieReq} onPlay={() => movieReq && picker.play(movieReq)} onSources={desk ? () => movieReq && picker.choose(movieReq) : undefined} /> : undefined}
      overlays={desk
        ? (core.pages > 1 && <ListDialog open={choosing === "range"} label={t("detail.episode.range")} options={core.rangeOptions} value={core.currentPage} onPick={(idx) => { core.setPage(idx); setChoosing(null); }} onClose={() => setChoosing(null)} />)
        : (<><ListOverlay open={choosing === "season"} label={t("detail.seasons")} options={seasonChoices} value={activeSeasonId} onPick={(nextId) => { onSelectSeason(nextId); setChoosing(null); }} onClose={() => setChoosing(null)} /><ListOverlay open={choosing === "range"} label={t("detail.episodes")} options={core.rangeOptions} value={core.currentPage} onPick={(i) => { core.setPage(i); setChoosing(null); }} onClose={() => setChoosing(null)} /></>)}
    />
  );
}
