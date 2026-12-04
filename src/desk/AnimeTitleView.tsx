import "../styles/anime.css";
import "../styles/title/episode-ratings.css";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { Tabs, TabsIndicator, TabsList, TabsPanel, TabsTab } from "@ui-sdk/react/tabs";
import { memo, startTransition, useCallback, useDeferredValue, useEffect, useLayoutEffect, useMemo, useRef, useState, type ReactNode } from "react";

const shortDateFmt = new Intl.DateTimeFormat(undefined, { month: "short", day: "numeric" });
const fullDateFmt = new Intl.DateTimeFormat(undefined, { day: "numeric", month: "short", year: "numeric" });
const airingFullFmt = new Intl.DateTimeFormat(undefined, { dateStyle: "medium", timeStyle: "short" });
const airingWeekdayFmt = new Intl.DateTimeFormat(undefined, { weekday: "long", hour: "numeric", minute: "2-digit" });
const formatShortDate = (iso?: string) => (iso ? shortDateFmt.format(new Date(iso)) : undefined);
const formatFullDate = (iso?: string) => (iso ? fullDateFmt.format(new Date(iso)) : undefined);
import { AnimeCharacters } from "../components/anime/AnimeCharacters";
import { AnimeDetails } from "../components/anime/AnimeDetails";
import { AnimeSeriesPick } from "../components/anime/AnimeSeriesPick";
import { useAnimePlayback } from "../components/anime/useAnimePlayback";
import { useBackdropTrailer } from "../components/BackdropTrailer";
import { useBatchDownload } from "../components/BatchDownload";
import { cardMenu } from "../components/CardMenu";
import { DownloadButton } from "../components/DownloadButton";
import { Img } from "../components/Img";
import { preloadPlayerNow } from "../components/PlayerLayer";
import { TitleLogo } from "../components/TitleLogo";
import { useEpisodeRatings } from "../components/title/EpisodeRatings";
import { SourcePicker, useSourcePicker } from "../components/title/SourcePicker";
import { ScoreRow } from "../components/title/TitleDetails";
import { openTrailer, useTrailerOpen } from "../components/Trailer";
import { Tip } from "../components/ui/Tooltip";
import {
  type Anime,
  type AnimeCard,
  animeArt,
  animeEntries,
  animeImdbQuery,
  animeQuery,
  cleanDescription,
  comesOut,
  continuePart,
  countdown,
  distinctLabels,
  FORMAT_LABEL,
  franchiseArt,
  franchiseSummary,
  heroSubtitle,
  isSeason,
  LIKED_THIS_FILL,
  likedThis,
  noSeasonBefore,
  nothingKnownYet,
  pageArtSource,
  partDownloads,
  PENDING_EPISODE,
  playContext,
  relatedRows,
  shelfEpisodes,
  STATUS_LABEL,
  untilAiring,
  upNextLabel,
  useAnime,
  useAnimeScore,
  useAnimeSeasons,
  useAnimeTitle,
  useAniZip,
  useEpisodeFlags,
  useLinkedImdbs,
  useMoreRecommendations,
  usePlayedZip,
  type HeroImdb,
} from "../lib/anime";
import { LIMIT_NOTICE, useTitleVerdict } from "../lib/catalog";
import { formatRemaining, isOpenable, isReleased } from "../lib/format";
import { LONG_ANIME_EPISODE_THRESHOLD, episodeEntry, watchedFraction } from "../lib/library";
import { useMeta, useProgressOf, useRatings } from "../lib/net";
import type { PlayRequest } from "../lib/playback";
import { useNavigation } from "../lib/router";
import { setPrefs, useEpisodeLayout, usePref } from "../lib/settings";
import type { EpisodeLayout, Meta, Progress, Video } from "../lib/types";
import { cardArtUrl, detailBackdropUrl, sizedArt } from "../lib/ui";
import { useHorizontalWindow, useVerticalWindow } from "../lib/ui/windowing";
import { IconCheck, IconChevronRight, IconMuted, IconPlay, IconPlayRing, IconSound, IconSources, IconTrailer } from "../phone/icons";
import { EpisodeGrid, EpisodeLayoutSwitch } from "./EpisodeGrid";
import { AnimatedSwap, EpisodeSearch, filterEpisodes } from "./EpisodeTools";
import { ListDialog } from "./ListDialog";
import { DeskRatingsOverlay } from "./RatingsOverlay";
import { ProgressLine as ProgressBar } from "./Rows";
import { SeasonChooser, type SeasonOption } from "./SeasonChooser";
import { CompactPlay, IconRatingsGrid, ListAction, NextUp, PinnedBar, useCardStrip } from "./TitleParts";

type AnimeTab = "episodes" | "more" | "details" | "trailers";

const PAGE = 100;

/**
 * Anime title inside the desk Netflix dialog: shares the exact same 16:9 media header, title + facts,
 * white Play + grey Download buttons, synopsis, credits, 4-icon action bar, and underlined tabs
 * (Episodes / More Like This / Characters & Details / Trailers) as NetflixTitle, while keeping full
 * AniList franchise seasons, ani.zip episode matching, filler indicators, and series picker support.
 */
export function AnimeTitleView({
  id,
  preview,
  episode,
  top = true,
  fallbackArt,
}: {
  id: number;
  preview?: AnimeCard;
  episode?: string;
  top?: boolean;
  fallbackArt?: string;
}) {
  const separate = usePref("animeSeparateEntries");
  const animeTitles = usePref("animeTitles");
  const [activeId, setActiveId] = useState(id);
  useEffect(() => setActiveId(id), [id]);

  // Defer mounting below-the-fold tab body by 1 frame so clicking a poster paints frame 0 cleanly.
  const [bodyReady, setBodyReady] = useState(false);
  useEffect(() => {
    let cancelled = false;
    const raf = requestAnimationFrame(() => {
      if (!cancelled) startTransition(() => setBodyReady(true));
    });
    return () => {
      cancelled = true;
      cancelAnimationFrame(raf);
    };
  }, []);

  const { data: opened } = useAnime(id);
  const { data: walk, isPending: walking } = useAnimeSeasons(separate ? undefined : opened);
  const chain = walk?.seasons;
  const found = !separate && chain && chain.length > 1 && chain.some((s) => s.card.id === id) ? chain : undefined;
  const linked = !!opened?.relations.edges.some((e) => (e.relationType === "PREQUEL" || e.relationType === "SEQUEL") && e.node.type !== "MANGA");
  const seasonsLoading = !separate && linked && (walking || walk?.complete === false);
  const title = useAnimeTitle();
  const ownTab = !!opened && isSeason(opened) && !nothingKnownYet(opened);
  const seasons = found ?? (seasonsLoading && opened && ownTab ? [{ card: opened, label: title(opened.title) }] : undefined);

  const { data: loaded, isError } = useAnime(activeId, { keepPrevious: true });
  const anime = loaded?.id === activeId ? loaded : undefined;
  const shown: AnimeCard | undefined = anime ?? seasons?.find((s) => s.card.id === activeId)?.card ?? (activeId === id ? preview : loaded);

  const linkedOf = useLinkedImdbs(found ? found.map((s) => s.card.id) : shown ? [shown.id] : []);
  const separateFirst = separate && opened ? noSeasonBefore(opened) : undefined;
  const sourceOf = (played: HeroImdb | undefined) =>
    pageArtSource({ separate, seasonsLoading, found: found?.map((s) => s.card), shown, active: activeId, separateFirst, linked: linkedOf, played });
  const artEntry = sourceOf(undefined).first;
  const asked = artEntry && "relations" in artEntry ? artEntry : undefined;
  const qc = useQueryClient();
  const { zip: artZip } = usePlayedZip(asked);
  const { data: plays, isError: noPlays } = useQuery(animeImdbQuery(qc, asked, artZip));
  const artPlays = artEntry && (noPlays || plays !== undefined) ? { of: artEntry.id, id: noPlays ? null : (plays?.id ?? null) } : undefined;
  const source = sourceOf(artPlays);
  const { base, first, known: firstKnown } = source;

  const { data: baseAnime } = useQuery({ ...animeQuery(base?.card.id ?? 0), enabled: !!base });
  const linkedIds = found ? found.map((s) => linkedOf(s.card.id)).filter((x): x is string => !!x?.startsWith("tt")) : [];
  const played = useProgressOf([...new Set(linkedIds)]);
  const franchiseParts = useMemo(() => {
    if (!found || !base) return undefined;
    const labels = distinctLabels(
      found.map((s) => [title(s.card.title), s.card.title.romaji, s.card.title.english]),
      found.map((s) => s.label),
    );
    const parts = found.map((s, i) => ({ card: s.card, label: labels[i] }));
    const play = continuePart(parts, played, (v) => animeEntries.entryAt(v)?.anilist, linkedOf) ?? base.card;
    const at = parts.findIndex((p) => p.card.id === play.id);
    return { parts, play, following: parts[at + 1]?.card };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [found, base?.card, played, animeTitles]);

  const { data: firstZip, isPending: firstZipPending } = useAniZip(first?.id ?? 0, !!first);
  const resolved = source.imdb;
  const kept = useRef<{ first: number; imdb: string | null }>(undefined);
  if (first && resolved !== undefined && kept.current?.first !== first.id) kept.current = { first: first.id, imdb: resolved };
  const franchiseImdb = first && kept.current?.first === first.id ? kept.current.imdb : resolved;
  const { data: meta, isLoading: metaLoading } = useMeta(
    first?.format === "MOVIE" ? "movie" : "series",
    franchiseImdb ?? "",
    !!franchiseImdb?.startsWith("tt"),
  );

  const limitSubject = useMemo(
    () =>
      meta ??
      (shown
        ? {
            id: franchiseImdb ?? `anilist:${shown.id}`,
            type: shown.format === "MOVIE" ? ("movie" as const) : ("series" as const),
            name: title(shown.title),
            certification: shown.genres?.some((g) => /^hentai$/i.test(g)) ? "NC-17" : undefined,
          }
        : undefined),
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [meta, shown, franchiseImdb],
  );
  const verdict = useTitleVerdict(limitSubject, !!meta || (!metaLoading && franchiseImdb !== undefined) || isError);

  const [sheets, setSheets] = useState(0);
  const onSheet = useCallback((open: boolean) => setSheets((n) => Math.max(0, n + (open ? 1 : -1))), []);
  const bigTrailer = !!useTrailerOpen();
  const trailerId = firstKnown && franchiseImdb?.startsWith("tt") ? franchiseImdb : undefined;
  const trailer = useBackdropTrailer(trailerId, { active: top && verdict === "show", paused: sheets > 0 || bigTrailer });
  const picker = useSourcePicker(onSheet);

  // Playback target for the main Play/Resume button (franchise-wide when grouped).
  const headItem = franchiseParts && base ? base.card : shown;
  const headAnime = franchiseParts && base ? baseAnime : anime;
  const playingEntry = franchiseParts?.play ?? headAnime ?? headItem;
  const dummyCard = shown ?? ({ id, title: { romaji: "" }, coverImage: {} } as AnimeCard);
  const firstPb = useAnimePlayback(playingEntry ?? dummyCard);
  const afterPb = useAnimePlayback(franchiseParts?.following ?? playingEntry ?? dummyCard);
  const pb = franchiseParts?.following && firstPb.next.finished ? afterPb : firstPb;

  // Active season playback (for Episodes tab & season download).
  const activeEntry = loaded ?? shown ?? dummyCard;
  const activePb = useAnimePlayback(activeEntry);
  const { data: extRatings } = useRatings(pb.isMovie ? "movie" : "series", pb.metaId ?? "");

  const summary = useMemo(() => (franchiseParts ? franchiseSummary(franchiseParts.parts) : undefined), [franchiseParts]);
  const formatScore = useAnimeScore();

  const isMovieOnly = !seasons && shown?.format === "MOVIE";
  const hasTrailer = !!(headAnime?.trailer?.site === "youtube" || anime?.trailer?.site === "youtube" || meta?.trailerYtId);
  const tabs = useMemo((): { id: AnimeTab; label: string }[] => {
    const list: { id: AnimeTab; label: string }[] = [];
    if (!isMovieOnly) list.push({ id: "episodes", label: "Episodes" });
    list.push({ id: "more", label: "More Like This" });
    list.push({ id: "details", label: "Details" });
    if (hasTrailer) list.push({ id: "trailers", label: "Trailers" });
    return list;
  }, [isMovieOnly, hasTrailer]);
  const [tab, setTab] = useState<AnimeTab>(isMovieOnly ? "more" : "episodes");
  const [tabDir, setTabDir] = useState(1);
  const shownTab = tabs.some((t) => t.id === tab) ? tab : tabs[0].id;
  const pickTab = (nextTab: AnimeTab) => {
    const prevIdx = tabs.findIndex((t) => t.id === shownTab);
    const nextIdx = tabs.findIndex((t) => t.id === nextTab);
    setTabDir(nextIdx >= prevIdx ? 1 : -1);
    setTab(nextTab);
  };
  const [logoFailed, setLogoFailed] = useState(false);
  const logoSrc = pb.meta?.logo ? sizedArt(pb.meta.logo, "w500") : undefined;
  useEffect(() => setLogoFailed(false), [logoSrc]);
  const actionRow = useRef<HTMLDivElement>(null);

  if (verdict === "hide") return <p className="dk-t-note">{LIMIT_NOTICE}</p>;
  if (isError && !shown) return <p className="dk-t-note">Couldn't load this anime from AniList. Try again in a minute.</p>;
  if (!shown || verdict === "wait" || (seasonsLoading && !found)) {
    const skArt = preview?.bannerImage ?? preview?.coverImage.extraLarge ?? preview?.coverImage.large ?? fallbackArt;
    return (
      <div className="dk-t" aria-busy>
        <div className="dk-t-media scheme-dark">
          {skArt && <Img className="dk-t-art" src={skArt} alt="" loading="eager" />}
        </div>
        <div className="dk-t-info">
          <span className="dk-sk dk-sk-title" />
          <span className="dk-sk dk-sk-line" />
          <span className="dk-sk dk-sk-btn" />
          <span className="dk-sk dk-sk-text" />
          <span className="dk-sk dk-sk-text dk-sk-short" />
        </div>
      </div>
    );
  }

  const rawArt = franchiseArt({
    imdb: franchiseImdb,
    meta,
    metaLoading,
    first: animeArt(first ?? shown, firstZip),
    firstLoading: !!first && firstZipPending,
  });
  const artBg = detailBackdropUrl(rawArt.background) ?? rawArt.background;
  const coverFallbacks = [
    meta?.poster,
    first?.coverImage.extraLarge,
    first?.coverImage.large,
    shown.coverImage.extraLarge,
    shown.coverImage.large,
  ].filter((u): u is string => !!u);

  const displayName = title((headItem ?? shown).title);
  const subTitle = heroSubtitle((headItem ?? shown).title, animeTitles, false);
  const score = formatScore((headItem ?? shown).averageScore);
  const studios = (headAnime ?? anime)?.studios.edges.filter((e) => e.node.isAnimationStudio).map((e) => e.node.name) ?? [];
  const mainStudio = (headAnime ?? anime)?.studios.edges.find((e) => e.isMain && e.node.isAnimationStudio)?.node.name ?? studios[0];
  const factsSource = base?.card ?? shown;
  const nextAiring = summary ? summary.airing : (headItem ?? shown).nextAiringEpisode;
  const facts: string[] = summary
    ? [summary.years, summary.parts, summary.status, mainStudio].filter((x): x is string => !!x)
    : [
        factsSource.seasonYear ? String(factsSource.seasonYear) : undefined,
        factsSource.format && FORMAT_LABEL[factsSource.format],
        factsSource.format === "MOVIE"
          ? factsSource.duration
            ? `${factsSource.duration} min`
            : undefined
          : factsSource.episodes
            ? `${factsSource.episodes} Episode${factsSource.episodes === 1 ? "" : "s"}`
            : undefined,
        factsSource.status && STATUS_LABEL[factsSource.status],
        mainStudio,
      ].filter((x): x is string => !!x);

  const target = pb.isMovie ? pb.metaId : pb.next.ep?.video?.id;
  const request: PlayRequest | null =
    target && pb.metaId
      ? {
          type: pb.isMovie ? "movie" : "series",
          metaId: pb.metaId,
          videoId: target,
          resumable: !!pb.next.resumeAt,
          subtitle: pb.next.ep ? `Episode ${pb.next.ep.number}${pb.next.ep.title ? ` · ${pb.next.ep.title}` : ""}` : displayName,
        }
      : null;

  const playLabel = upNextLabel(pb.next, pb.isMovie);
  const playVideo = pb.next.ep?.video;
  const watched = target ? pb.byVideo.get(target) : undefined;
  const resuming = !!pb.next.resumeAt && !!watched?.duration;
  const paragraphs = cleanDescription((headAnime ?? anime)?.description);
  const synopsis = paragraphs.join(" ");
  const play = () => request && picker.play(request);
  const nextEp = !pb.isMovie && (resuming || pb.next.kind === "next") ? pb.next.ep : undefined;
  const logoShown = !!logoSrc && !logoFailed;
  const ytTrailerId = (headAnime ?? anime)?.trailer?.site === "youtube" ? (headAnime ?? anime)!.trailer!.id : meta?.trailerYtId;

  const seasonChoices: SeasonOption[] = seasons
    ? distinctLabels(
        seasons.map((s) => [title(s.card.title), s.card.title.romaji, s.card.title.english]),
        seasons.map((s) => s.label),
      ).map((label, i) => ({ id: seasons[i].card.id, label, count: seasons[i].card.episodes ?? undefined }))
    : [];

  const unavailable =
    !pb.loading && !pb.metaId
      ? "Not linked to any sources yet"
      : !pb.metaLoading && pb.metaId && !target && !pb.isMovie
        ? "No episodes to play yet"
        : undefined;

  return (
    <div className="dk-t">
      <PinnedBar anchor={actionRow} name={displayName}>
        <CompactPlay label={playLabel} disabled={!request} onPlay={play} onPreload={preloadPlayerNow} />
      </PinnedBar>
      <div className="dk-t-media scheme-dark">
        {(artBg || coverFallbacks[0]) && (
          <Img className="dk-t-art" src={artBg ?? coverFallbacks[0]} fallbacks={coverFallbacks} alt="" loading="eager" fetchPriority="high" />
        )}
        {trailer.node}
        {logoShown && (
          <TitleLogo
            key={logoSrc}
            className="dk-t-logo"
            src={logoSrc}
            logos={pb.meta?.logos?.map((u) => sizedArt(u, "w500") ?? u)}
            backdrop={artBg ?? coverFallbacks[0]}
            alt=""
            loading="eager"
            draggable={false}
            onFail={() => setLogoFailed(true)}
          />
        )}
        {trailer.state !== "idle" && (
          <Tip content={trailer.state === "ended" ? "Replay trailer" : trailer.muted ? "Turn trailer sound on" : "Mute trailer"} side="left">
            <button
              type="button"
              className="dk-round dk-t-mute"
              aria-label={trailer.state === "ended" ? "Replay trailer" : trailer.muted ? "Turn trailer sound on" : "Mute trailer"}
              onClick={trailer.state === "ended" ? trailer.replay : trailer.toggleMute}
            >
              {trailer.muted || trailer.state === "ended" ? <IconMuted size={18} /> : <IconSound size={18} />}
            </button>
          </Tip>
        )}
      </div>

      <div className="dk-t-info">
        <h1 className={logoShown ? "dk-sr" : "dk-t-name"}>{displayName}</h1>
        {subTitle && <p className="dk-t-subname">{subTitle}</p>}
        <p className="dk-t-facts">
          {score && <span className="dk-t-score">★ {score}</span>}
          {facts.map((f, i) => (
            <span key={`${f}-${i}`}>{f}</span>
          ))}
        </p>
        {extRatings && (
          <div className="dk-t-scores">
            <ScoreRow ratings={extRatings} />
          </div>
        )}
        {nextAiring && (
          <Tip content={airingFullFmt.format(new Date(nextAiring.airingAt * 1000))} side="top" align="start">
            <p className="dk-t-airing tabular">
              <strong>{summary?.airing ? `${summary.airing.label} · ` : ""}Episode {nextAiring.episode}</strong>{" "}
              {airingWeekdayFmt.format(new Date(nextAiring.airingAt * 1000))}
              {" · in "}
              {countdown(untilAiring(nextAiring.airingAt))}
            </p>
          </Tip>
        )}

        <div className="dk-t-action-row" ref={actionRow}>
          <div className="dk-t-buttons">
            <button type="button" className="dk-t-btn dk-t-btn-white" disabled={!request} onPointerEnter={preloadPlayerNow} onPointerDown={preloadPlayerNow} onClick={play}>
              <IconPlay size={24} />
              {playLabel}
            </button>
            {pb.meta && (pb.isMovie || playVideo) && (
              <DownloadButton
                item={pb.meta}
                video={pb.isMovie ? undefined : playVideo}
                className="dk-t-btn dk-t-btn-grey"
                size={22}
                text={pb.isMovie ? "Download" : `Download Ep ${pb.next.ep?.number ?? playVideo?.episode ?? 1}`}
              />
            )}
          </div>
          <AnimeActionBar
            meta={pb.meta}
            name={displayName}
            imdbId={pb.metaId?.startsWith("tt") ? pb.metaId : undefined}
            ytTrailerId={ytTrailerId}
            request={request}
            onSources={() => request && picker.choose(request)}
            activeAnime={loaded}
            activePb={activePb}
          />
        </div>

        <div className="dk-t-meta-grid">
          <div className="dk-t-meta-main">
            {synopsis && <AnimeSynopsis text={synopsis} />}
            {(nextEp || resuming) && (
              <NextUp
                kicker={resuming ? "Continue watching" : "Up next"}
                line={nextEp ? `Episode ${nextEp.number}${nextEp.title ? ` · ${nextEp.title}` : ""}` : undefined}
                overview={nextEp?.overview}
              >
                {resuming && watched && (
                  <div className="dk-t-resume-bar">
                    <ProgressBar fraction={watched.position / watched.duration} />
                    <span>{formatRemaining(watched.position, watched.duration)}</span>
                  </div>
                )}
              </NextUp>
            )}
          </div>
          <div className="dk-t-meta-side">
            <div className="dk-t-credits">
              {studios.length > 0 && (
                <p>
                  <span className="dk-t-credit-label">Studio</span>
                  <span>{studios.slice(0, 3).join(", ")}</span>
                </p>
              )}
              {!!(headItem ?? shown).genres?.length && (
                <p>
                  <span className="dk-t-credit-label">Genres</span>
                  <span>{(headItem ?? shown).genres!.slice(0, 5).join(", ")}</span>
                </p>
              )}
              {(unavailable || pb.pickable) && (
                <p className="dk-t-anime-link">
                  {unavailable && <span>{unavailable}</span>}
                  {pb.pickable && (
                    <AnimeSeriesPick
                      anime={playingEntry ?? shown}
                      isMovie={pb.isMovie}
                      current={pb.metaId}
                      mal={pb.malId}
                      kitsu={pb.kitsu}
                    />
                  )}
                </p>
              )}
            </div>
          </div>
        </div>
      </div>

      <Tabs className="dk-t-tabs" value={shownTab} onValueChange={(v) => v && pickTab(v as AnimeTab)}>
        <TabsList className="dk-t-tablist" aria-label="More about this title">
          <TabsIndicator className="dk-t-tab-mark" />
          {tabs.map((t) => (
            <TabsTab key={t.id} value={t.id} className="dk-t-tab">
              {t.label}
            </TabsTab>
          ))}
        </TabsList>

        <TabsPanel value={shownTab} className="dk-t-panel">
          {bodyReady && (
            <AnimatedSwap activeKey={shownTab} dir={tabDir}>
              {shownTab === "episodes" && loaded && (
                <DeskAnimeEpisodes
                  anime={loaded}
                  pb={activePb}
                  seasonChoices={seasonChoices}
                  activeSeasonId={activeId}
                  onSelectSeason={setActiveId}
                  seasonsLoading={seasonsLoading}
                  episode={episode}
                  onSheet={onSheet}
                  fallbackBg={artBg ?? coverFallbacks[0]}
                />
              )}
              {shownTab === "more" && loaded && (
                <DeskAnimeMore anime={loaded} franchiseCards={seasons?.map((s) => s.card)} />
              )}
              {shownTab === "details" && loaded && (
                <div className="dk-t-anime-details">
                  {(loaded.characters.edges.length > 0 || loaded.staff.edges.length > 0) && <AnimeCharacters anime={loaded} />}
                  <AnimeDetails anime={loaded} />
                </div>
              )}
              {shownTab === "trailers" && ytTrailerId && (
                <div className="dk-t-trailers">
                  <button
                    type="button"
                    className="dk-t-trailer"
                    onClick={() => openTrailer({ name: displayName, imdbId: pb.metaId?.startsWith("tt") ? pb.metaId : undefined, ytId: ytTrailerId, ytFrom: "AniList" })}
                  >
                    <span className="dk-t-trailer-still scheme-dark">
                      <Img src={artBg ?? coverFallbacks[0]} alt="" loading="lazy" />
                      <span className="dk-ep-play" aria-hidden>
                        <IconPlayRing size={44} />
                      </span>
                    </span>
                    <span className="dk-t-trailer-name">Trailer: {displayName}</span>
                  </button>
                </div>
              )}
            </AnimatedSwap>
          )}
        </TabsPanel>
      </Tabs>

      <SourcePicker picker={picker} />
    </div>
  );
}

function AnimeSynopsis({ text }: { text: string }) {
  const [open, setOpen] = useState(false);
  return (
    <p className="dk-t-synopsis" data-open={open || undefined} onClick={() => setOpen(true)}>
      {text}
    </p>
  );
}

function AnimeActionBar({
  meta,
  name,
  imdbId,
  ytTrailerId,
  request,
  onSources,
  activeAnime,
  activePb,
}: {
  meta?: Meta;
  name: string;
  imdbId?: string;
  ytTrailerId?: string;
  request: PlayRequest | null;
  onSources: () => void;
  activeAnime?: Anime;
  activePb: ReturnType<typeof useAnimePlayback>;
}) {
  const animeHideRecaps = usePref("animeHideRecaps");
  const { data: flags } = useEpisodeFlags(activePb.malId, activeAnime ? [activeAnime.title.english, activeAnime.title.romaji] : []);
  const list = useMemo(() => shelfEpisodes(activePb.episodes, flags, animeHideRecaps), [activePb.episodes, flags, animeHideRecaps]);
  const downloads = useMemo(() => partDownloads(list), [list]);

  return (
    <div className="dk-t-actions">
      {meta && <ListAction item={meta} />}
      {ytTrailerId && (
        <DeskActionBtn label="Trailer" onClick={() => openTrailer({ name, imdbId, ytId: ytTrailerId, ytFrom: "AniList" })}>
          <IconTrailer size={27} />
        </DeskActionBtn>
      )}
      <DeskActionBtn label="Sources" disabled={!request} onClick={onSources}>
        <IconSources size={27} />
      </DeskActionBtn>
      {meta && activeAnime && !activePb.isMovie && downloads.length > 0 && <AnimeSeasonDownload item={meta} videos={downloads} part={activeAnime.id} />}
    </div>
  );
}

/** Download Season: downloads the open season tab, and turns into a live Stop button while any episode in it is downloading. */
function AnimeSeasonDownload({ item, videos, part }: { item: Meta; videos: Video[]; part: number }) {
  const d = useBatchDownload({ item, videos, part });
  const r = 9;
  const c = 2 * Math.PI * r;
  return (
    <DeskActionBtn
      label={
        d.active ? (
          <>
            Stop
            <br />
            <span className="tabular">{d.have}/{d.total}</span>
          </>
        ) : d.all ? (
          "Downloaded"
        ) : d.failed > 0 ? (
          <>
            Retry
            <br />
            <span className="tabular">{d.failed} failed</span>
          </>
        ) : (
          <>
            Download
            <br />
            Season
          </>
        )
      }
      pressed={d.active || d.all}
      disabled={d.disabled && !d.active}
      title={d.title}
      onClick={d.toggle}
    >
      {d.active ? (
        <svg className="download-ring" data-state="downloading" width="24" height="24" viewBox="0 0 24 24" aria-hidden>
          <circle cx="12" cy="12" r={r} fill="none" stroke="currentColor" strokeOpacity="0.25" strokeWidth="2" />
          <circle
            className="download-ring-fill"
            cx="12"
            cy="12"
            r={r}
            fill="none"
            stroke="currentColor"
            strokeWidth="2"
            strokeLinecap="round"
            strokeDasharray={c}
            strokeDashoffset={c * (1 - d.fraction)}
            transform="rotate(-90 12 12)"
          />
          <rect x="9.25" y="9.25" width="5.5" height="5.5" rx="1" fill="currentColor" />
        </svg>
      ) : d.all ? (
        <IconCheck size={24} stroke={2.2} />
      ) : (
        <svg width="27" height="27" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" strokeLinejoin="round" aria-hidden>
          <path d="M12 3.5v10.5M7.5 9.5l4.5 4.5 4.5-4.5M4 17.5h16M6.5 20.5h11" />
        </svg>
      )}
    </DeskActionBtn>
  );
}

function DeskActionBtn({ label, onClick, pressed, disabled, title, children }: { label: ReactNode; onClick: () => void; pressed?: boolean; disabled?: boolean; title?: string; children: ReactNode }) {
  return (
    <Tip content={title} multiline side="top" disabled={disabled}>
      <button type="button" className="dk-t-action" aria-pressed={pressed} disabled={disabled} onClick={onClick}>
        <span className="dk-t-action-glyph">{children}</span>
        <span className="dk-t-action-label">{label}</span>
      </button>
    </Tip>
  );
}

const NO_VIDEOS: Video[] = [];

const DeskAnimeEpisodes = memo(function DeskAnimeEpisodes({
  anime,
  pb,
  seasonChoices,
  activeSeasonId,
  onSelectSeason,
  seasonsLoading,
  episode,
  onSheet,
  fallbackBg,
}: {
  anime: Anime;
  pb: ReturnType<typeof useAnimePlayback>;
  seasonChoices: SeasonOption[];
  activeSeasonId: number;
  onSelectSeason: (id: number) => void;
  seasonsLoading: boolean;
  episode?: string;
  onSheet: (open: boolean) => void;
  fallbackBg?: string;
}) {
  const animeHideRecaps = usePref("animeHideRecaps");
  const [layout, setLayout] = useEpisodeLayout();
  const [epDir, setEpDir] = useState(1);
  const [choosingRange, setChoosingRange] = useState(false);
  const [ratingsOpen, setRatingsOpen] = useState(false);
  const [query, setQuery] = useState("");
  const deferredQuery = useDeferredValue(query);
  const ratingsGrid = useEpisodeRatings(pb.meta?.videos ?? NO_VIDEOS);
  const picker = useSourcePicker(onSheet);
  const { data: flags } = useEpisodeFlags(pb.malId, [anime.title.english, anime.title.romaji]);
  const hasFiller = !!flags && [...flags.values()].some((f) => f.filler);
  const list = useMemo(() => shelfEpisodes(pb.episodes, flags, animeHideRecaps), [pb.episodes, flags, animeHideRecaps]);

  useEffect(() => {
    if (flags && pb.metaId)
      playContext.filler(
        pb.metaId,
        pb.episodes.flatMap((e) => (e.video ? [e.video.id] : [])),
        pb.episodes.flatMap((e) => (e.video && flags.get(e.number)?.filler ? [e.video.id] : [])),
      );
  }, [flags, pb.episodes, pb.metaId]);

  const pages = Math.ceil(list.length / PAGE);
  const [page, setPage] = useState<number | null>(null);
  useEffect(() => setPage(null), [anime.id]);
  const upNextId = pb.next.kind !== "start" ? pb.next.ep?.video?.id : undefined;
  const upTo = Math.max(0, list.findIndex((v) => v.id === (pb.next.ep?.video?.id ?? "")));
  const currentPage = Math.min(Math.max(0, pages - 1), page ?? Math.floor(upTo / PAGE));
  const searching = deferredQuery.trim().length > 0;
  // When searching, scan across ALL episodes of the season (e.g. One Piece ep 1015) rather than only the current 100-ep slice.
  const visible = useMemo(
    () => (searching ? filterEpisodes(list, deferredQuery) : pages > 1 ? list.slice(currentPage * PAGE, currentPage * PAGE + PAGE) : list),
    [searching, list, deferredQuery, pages, currentPage],
  );

  const request = (v: Video): PlayRequest | undefined =>
    v.id.startsWith(PENDING_EPISODE) || !pb.metaId
      ? undefined
      : {
          type: "series",
          metaId: pb.metaId,
          videoId: v.id,
          resumable: pb.byVideo.has(v.id),
          subtitle: `Episode ${v.episode}${v.title ? ` · ${v.title}` : ""}`,
        };

  const requestRef = useRef(request);
  requestRef.current = request;
  const pickerRef = useRef(picker);
  pickerRef.current = picker;
  const pbRef = useRef(pb);
  pbRef.current = pb;

  const handlePlay = useCallback((v: Video) => {
    const req = requestRef.current(v);
    if (req) pickerRef.current.play(req);
  }, []);
  const handleSources = useCallback((v: Video) => {
    const req = requestRef.current(v);
    if (req) pickerRef.current.choose(req);
  }, []);
  const flagFor = useCallback((v: Video) => flags?.get(v.episode), [flags]);
  const isPlayable = useCallback((v: Video) => !v.id.startsWith(PENDING_EPISODE) && isOpenable(v) && !!pbRef.current.metaId, []);
  const handleCloseRatings = useCallback(() => setRatingsOpen(false), []);
  const handleOpenRating = useCallback((v: Video) => {
    const curPb = pbRef.current;
    const req =
      requestRef.current(v) ??
      (curPb.metaId
        ? { type: "series" as const, metaId: curPb.metaId, videoId: v.id, resumable: curPb.byVideo.has(v.id), subtitle: `Episode ${v.episode}${v.title ? ` · ${v.title}` : ""}` }
        : undefined);
    if (req) pickerRef.current.choose(req);
  }, []);
  const handlePickRange = useCallback((idx: number) => {
    setPage(idx);
    setChoosingRange(false);
  }, []);
  const handleCloseRange = useCallback(() => setChoosingRange(false), []);

  const offered = useRef(false);
  useEffect(() => {
    if (!episode || offered.current || !pb.metaId) return;
    const linked = list.find((v) => v.id === episode);
    const req = linked ? requestRef.current(linked) : undefined;
    if (!req) return;
    offered.current = true;
    pickerRef.current.choose(req);
  }, [episode, list, pb.metaId]);

  const currentSeasonLabel = seasonChoices.find((s) => s.id === activeSeasonId)?.label ?? anime.title.english ?? anime.title.romaji ?? "Episodes";
  const rangeOptions = useMemo(
    () =>
      Array.from({ length: pages }, (_, i) => ({
        id: i,
        label: `Episodes ${list[i * PAGE]?.episode}–${list[Math.min(list.length, (i + 1) * PAGE) - 1]?.episode}`,
      })),
    [pages, list],
  );

  const isMoviePart = anime.format === "MOVIE";
  const allowGrid = !isMoviePart && list.length > LONG_ANIME_EPISODE_THRESHOLD;
  const effectiveLayout: EpisodeLayout = layout === "grid" && !allowGrid ? "row" : layout;
  const movieReq: PlayRequest | undefined =
    isMoviePart && pb.metaId
      ? { type: "movie", metaId: pb.metaId, videoId: pb.metaId, resumable: !!pb.next.resumeAt, subtitle: currentSeasonLabel }
      : undefined;

  const watchedTotal = useMemo(() => {
    const threshold = watchedFraction();
    let count = 0;
    for (const v of list) {
      const p = pb.byVideo.get(v.id);
      if (p && p.duration > 0 && p.position / p.duration >= threshold) count++;
    }
    return count;
  }, [list, pb.byVideo]);
  const upNextEp = upNextId ? list.find((v) => v.id === upNextId) : undefined;
  const upNextPage = upNextId ? Math.floor(upTo / PAGE) : undefined;

  const pickSeason = useCallback(
    (nextId: number) => {
      const prevIdx = seasonChoices.findIndex((s) => s.id === activeSeasonId);
      const nextIdx = seasonChoices.findIndex((s) => s.id === nextId);
      setEpDir(nextIdx >= prevIdx ? 1 : -1);
      onSelectSeason(nextId);
    },
    [seasonChoices, activeSeasonId, onSelectSeason],
  );
  const pickLayout = useCallback(
    (nextLayout: EpisodeLayout) => {
      if (nextLayout === effectiveLayout) return;
      const rank = { row: 0, list: 1, grid: 2 } as const;
      setEpDir(rank[nextLayout] >= rank[effectiveLayout] ? 1 : -1);
      setLayout(nextLayout);
    },
    [effectiveLayout, setLayout],
  );
  const handleJumpUpNext = useMemo(
    () =>
      upNextPage != null && upNextPage !== currentPage && !searching
        ? () => {
            setEpDir(upNextPage >= currentPage ? 1 : -1);
            setPage(upNextPage);
          }
        : undefined,
    [upNextPage, currentPage, searching],
  );
  const runtime = anime.duration ? `${anime.duration}m` : undefined;

  return (
    <section className="dk-eps" data-layout={effectiveLayout}>
      <div className="dk-eps-bar">
        {seasonChoices.length > 1 ? (
          <SeasonChooser
            options={seasonChoices}
            value={activeSeasonId}
            currentLabel={currentSeasonLabel}
            onPick={pickSeason}
            resetKey={anime.id}
          />
        ) : (
          <span className="dk-season-name">
            {seasonsLoading ? `${currentSeasonLabel}…` : currentSeasonLabel}
            {!seasonsLoading && list.length > 0 && <span className="dk-season-inline-count tabular"> ({list.length} {list.length === 1 ? "Episode" : "Episodes"})</span>}
          </span>
        )}
        {pages > 1 && !searching && (
          <button type="button" className="dk-season dk-season-range" onClick={() => setChoosingRange(true)}>
            {rangeOptions[currentPage]?.label}
            <svg width="14" height="14" viewBox="0 0 14 14" aria-hidden>
              <path d="M2.5 5l4.5 4.5L11.5 5" fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" strokeLinejoin="round" />
            </svg>
          </button>
        )}
        {hasFiller && (
          <button
            type="button"
            className="dk-season dk-season-range"
            aria-pressed={animeHideRecaps}
            onClick={() => setPrefs({ animeHideRecaps: !animeHideRecaps })}
          >
            {animeHideRecaps ? "Recaps hidden" : "Hide recaps"}
          </button>
        )}
        <span className="dk-flex" />
        {!isMoviePart && ratingsGrid && (
          <button type="button" className="dk-eps-ratings-btn" onClick={() => setRatingsOpen(true)}>
            <IconRatingsGrid />
            <span>Episode ratings</span>
          </button>
        )}
        {!isMoviePart && (
          <div className="dk-eps-layout" role="group" aria-label="Episode tools">
            <EpisodeSearch value={query} onChange={setQuery} resetKey={anime.id} />
            <span className="dk-eps-layout-sep" aria-hidden />
            <EpisodeLayoutSwitch value={effectiveLayout} allowGrid={allowGrid} onChange={pickLayout} />
          </div>
        )}
      </div>

      <AnimatedSwap activeKey={`${anime.id}:${isMoviePart ? "movie" : effectiveLayout}:${currentPage}`} dir={epDir} slide={44}>
        {isMoviePart ? (
          <ol className="dk-ep-list">
            <li className="dk-ep">
              <button
                type="button"
                className="dk-ep-main"
                aria-label={`Play ${currentSeasonLabel}`}
                disabled={!movieReq}
                onClick={() => movieReq && picker.play(movieReq)}
              >
                <span className="dk-ep-row-num tabular">1</span>
                <span className="dk-ep-row-still scheme-dark">
                  <Img src={anime.bannerImage ?? fallbackBg} fallbacks={[anime.coverImage.extraLarge ?? ""].filter(Boolean)} alt="" loading="lazy" />
                  {movieReq && (
                    <>
                      <span className="dk-ep-play dk-ep-play-hover" aria-hidden>
                        <IconPlayRing size={34} />
                      </span>
                      {anime.duration && (
                        <span className="dk-ep-runtime tabular" aria-hidden>
                          <IconPlay size={9} />
                          {anime.duration}m
                        </span>
                      )}
                    </>
                  )}
                </span>
                <span className="dk-ep-body">
                  <span className="dk-ep-name">
                    <strong>{currentSeasonLabel}</strong>
                  </span>
                  {anime.description && <span className="dk-ep-text">{cleanDescription(anime.description)[0]}</span>}
                  {anime.seasonYear && <span className="dk-ep-date tabular">{anime.seasonYear}</span>}
                </span>
              </button>
              {movieReq && pb.meta && (
                <span className="dk-ep-dl-slot">
                  <DownloadButton item={pb.meta} className="dk-ep-dl" size={18} />
                  <Tip content="Choose source" side="top">
                    <button type="button" className="dk-ep-src" aria-label={`Sources for ${currentSeasonLabel}`} onClick={() => picker.choose(movieReq)}>
                      <IconSources size={18} />
                    </button>
                  </Tip>
                </span>
              )}
            </li>
          </ol>
        ) : pb.loading ? (
          <p className="dk-t-empty">Loading episodes…</p>
        ) : searching && !visible.length ? (
          <p className="dk-t-empty">No episodes match “{deferredQuery.trim()}”.</p>
        ) : !visible.length ? (
          <p className="dk-t-empty">{comesOut(anime) ? `${comesOut(anime)}.` : pb.metaLoading ? "Loading episodes…" : "No episodes to play yet."}</p>
        ) : effectiveLayout === "grid" ? (
          <EpisodeGrid
            meta={pb.meta}
            episodes={visible}
            totalCount={list.length}
            watchedTotal={watchedTotal}
            progress={pb.byVideo}
            upNextId={upNextId}
            upNextNumber={upNextEp?.episode}
            onJumpUpNext={handleJumpUpNext}
            flagFor={flagFor}
            fallbackBg={fallbackBg}
            runtime={runtime}
            isPlayable={isPlayable}
            onPlay={handlePlay}
          />
        ) : effectiveLayout === "row" ? (
          <AnimeEpStrip
            meta={pb.meta}
            episodes={visible}
            progress={pb.byVideo}
            flags={flags}
            upNextId={upNextId}
            fallbackBg={fallbackBg}
            runtime={runtime}
            onPlay={handlePlay}
            onSources={handleSources}
          />
        ) : (
          <AnimeEpList
            meta={pb.meta}
            metaId={pb.metaId}
            episodes={visible}
            progress={pb.byVideo}
            flags={flags}
            upNextId={upNextId}
            fallbackBg={fallbackBg}
            runtime={runtime}
            onPlay={handlePlay}
            onSources={handleSources}
          />
        )}
      </AnimatedSwap>

      {pages > 1 && (
        <ListDialog
          open={choosingRange}
          label="Episode range"
          options={rangeOptions}
          value={currentPage}
          onPick={handlePickRange}
          onClose={handleCloseRange}
        />
      )}
      {ratingsGrid && (
        <DeskRatingsOverlay
          grid={ratingsGrid}
          title={currentSeasonLabel}
          open={ratingsOpen}
          onClose={handleCloseRatings}
          onOpen={handleOpenRating}
        />
      )}
      <SourcePicker picker={picker} />
    </section>
  );
});

const AnimeEpList = memo(function AnimeEpList({
  meta,
  metaId,
  episodes,
  progress,
  flags,
  upNextId,
  fallbackBg,
  runtime,
  onPlay,
  onSources,
}: {
  meta?: Meta;
  metaId?: string;
  episodes: Video[];
  progress: Map<string, Progress>;
  flags?: Map<number, { filler?: boolean; recap?: boolean }>;
  upNextId?: string;
  fallbackBg?: string;
  runtime?: string;
  onPlay: (v: Video) => void;
  onSources: (v: Video) => void;
}) {
  const listRef = useRef<HTMLOListElement>(null);
  const win = useVerticalWindow(listRef, episodes.length, { estimateRowHeight: 132 });
  const visible = win.active ? episodes.slice(win.start, win.end) : episodes;
  return (
    <ol className="dk-ep-list" ref={listRef}>
      {win.topPx > 0 && <li data-spacer aria-hidden style={{ height: win.topPx }} />}
      {visible.map((v) => (
        <AnimeEpisodeRow
          key={v.id}
          meta={meta}
          hasMetaId={!!metaId}
          video={v}
          progress={progress.get(v.id)}
          flag={flags?.get(v.episode)}
          isUpNext={v.id === upNextId}
          fallbackBg={fallbackBg}
          runtime={runtime}
          onPlay={onPlay}
          onSources={onSources}
        />
      ))}
      {win.bottomPx > 0 && <li data-spacer aria-hidden style={{ height: win.bottomPx }} />}
    </ol>
  );
});

const AnimeEpisodeRow = memo(function AnimeEpisodeRow({
  meta,
  hasMetaId,
  video: v,
  progress: p,
  flag,
  isUpNext,
  fallbackBg,
  runtime,
  onPlay,
  onSources,
}: {
  meta?: Meta;
  hasMetaId: boolean;
  video: Video;
  progress?: Progress;
  flag?: { filler?: boolean; recap?: boolean };
  isUpNext: boolean;
  fallbackBg?: string;
  runtime?: string;
  onPlay: (v: Video) => void;
  onSources: (v: Video) => void;
}) {
  const pending = v.id.startsWith(PENDING_EPISODE);
  // Listed for the coming week: it may be out already (#143), so it plays; "Airs …" says when it's listed.
  const unreleased = pending || !isOpenable(v);
  const soon = !unreleased && !isReleased(v);
  const playable = hasMetaId && !unreleased;
  const fraction = p && p.duration > 0 ? p.position / p.duration : 0;
  const watched = fraction >= watchedFraction();
  const inProgress = fraction > 0 && !watched;
  const timeLabel = inProgress && p ? formatRemaining(p.position, p.duration) : runtime;
  const shortDate = formatShortDate(v.released);
  const fullDate = formatFullDate(v.released);
  const menuProps = meta && playable ? cardMenu(meta, episodeEntry(meta, v, p), { episode: true }) : {};
  return (
    <li className="dk-ep" data-up-next={isUpNext || undefined} data-unreleased={unreleased || undefined} {...menuProps}>
      <button
        type="button"
        className="dk-ep-main"
        aria-label={`Play episode ${v.episode}: ${v.title?.trim() || `Episode ${v.episode}`}`}
        disabled={!playable}
        onClick={() => playable && onPlay(v)}
      >
        <span className="dk-ep-row-num tabular">{v.episode}</span>
        <span className="dk-ep-row-still scheme-dark" data-progress={inProgress || undefined}>
          <Img
            src={v.thumbnail ? sizedArt(v.thumbnail, "w300") : fallbackBg}
            fallbacks={fallbackBg ? [fallbackBg] : undefined}
            alt=""
            loading="lazy"
          />
          {playable ? (
            <>
              <span className="dk-ep-play dk-ep-play-hover" aria-hidden>
                <IconPlayRing size={34} />
              </span>
              {soon && shortDate ? (
                <span className="dk-ep-soon">{shortDate}</span>
              ) : timeLabel && (
                <span className="dk-ep-runtime tabular" aria-hidden>
                  <IconPlay size={9} />
                  {timeLabel}
                </span>
              )}
            </>
          ) : (
            <span className="dk-ep-soon">{shortDate ?? "TBA"}</span>
          )}
          {watched && (
            <span className="dk-ep-watched" aria-label="Watched">
              <IconCheck size={12} stroke={3} />
            </span>
          )}
          {inProgress && <ProgressBar fraction={fraction} />}
        </span>
        <span className="dk-ep-body">
          <span className="dk-ep-name">
            <strong>
              {v.title?.trim() || `Episode ${v.episode}`}
              {unreleased && <span className="dk-ep-upcoming-pill">Upcoming</span>}
              {flag?.filler && <span className="dk-ep-badge" data-kind="filler">Filler</span>}
              {flag?.recap && <span className="dk-ep-badge" data-kind="recap">Recap</span>}
            </strong>
          </span>
          {v.overview && <span className="dk-ep-text">{v.overview}</span>}
          <span className="dk-ep-date tabular">
            {unreleased ? (shortDate ? `Coming ${shortDate}` : "Not yet released") : soon && fullDate ? `Airs ${fullDate}` : fullDate}
          </span>
        </span>
      </button>
      {playable && meta && (
        <span className="dk-ep-dl-slot">
          <DownloadButton item={meta} video={v} className="dk-ep-dl" size={18} />
          <Tip content="Choose source" side="top">
            <button type="button" className="dk-ep-src" aria-label={`Sources for episode ${v.episode}`} onClick={() => onSources(v)}>
              <IconSources size={18} />
            </button>
          </Tip>
        </span>
      )}
    </li>
  );
});

const AnimeEpStrip = memo(function AnimeEpStrip({
  meta,
  episodes,
  progress,
  flags,
  upNextId,
  fallbackBg,
  runtime,
  onPlay,
  onSources,
}: {
  meta?: Meta;
  episodes: Video[];
  progress: Map<string, Progress>;
  flags?: Map<number, { filler?: boolean; recap?: boolean }>;
  upNextId?: string;
  fallbackBg?: string;
  runtime?: string;
  onPlay: (v: Video) => void;
  onSources: (v: Video) => void;
}) {
  const strip = useRef<HTMLOListElement>(null);
  const upNextIndex = useMemo(() => (upNextId ? Math.max(0, episodes.findIndex((v) => v.id === upNextId)) : 0), [episodes, upNextId]);
  const win = useHorizontalWindow(strip, episodes.length, { initialIndex: upNextIndex, estimateWidth: 264, estimateGap: 14 });
  const [ends, setEnds] = useState({ start: true, end: true });
  const measureRaf = useRef(0);
  const measure = useCallback(() => {
    const s = strip.current;
    if (!s) return;
    const start = s.scrollLeft <= 2;
    const end = s.scrollLeft + s.clientWidth >= s.scrollWidth - 2;
    setEnds((e) => (e.start === start && e.end === end ? e : { start, end }));
  }, []);
  const handleScroll = useCallback(() => {
    win.onScroll();
    if (!measureRaf.current) {
      measureRaf.current = requestAnimationFrame(() => {
        measureRaf.current = 0;
        measure();
      });
    }
  }, [measure, win.onScroll]);
  useEffect(() => () => cancelAnimationFrame(measureRaf.current), []);
  const { alignTo, page } = useCardStrip(strip);
  useLayoutEffect(() => {
    const el = strip.current?.querySelector<HTMLElement>("[data-up-next]");
    if (el) alignTo(el);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);
  useEffect(() => {
    const s = strip.current;
    if (!s) return;
    const ro = new ResizeObserver(measure);
    ro.observe(s);
    return () => ro.disconnect();
  }, [measure, episodes]);

  const visible = win.active ? episodes.slice(win.start, win.end) : episodes;

  return (
    <div className="dk-strip-wrap dk-ep-strip-wrap">
      <ol className="dk-ep-strip" ref={strip} onScroll={handleScroll}>
        {win.leadPx > 0 && <li data-spacer aria-hidden style={{ flex: "none", width: win.leadPx }} />}
        {visible.map((v) => (
          <AnimeEpisodeCard
            key={v.id}
            meta={meta}
            video={v}
            progress={progress.get(v.id)}
            flag={flags?.get(v.episode)}
            isUpNext={v.id === upNextId}
            fallbackBg={fallbackBg}
            runtime={runtime}
            onPlay={onPlay}
            onSources={onSources}
          />
        ))}
        {win.trailPx > 0 && <li data-spacer aria-hidden style={{ flex: "none", width: win.trailPx }} />}
      </ol>
      {!ends.start && (
        <button
          type="button"
          className="dk-pager dk-pager-back"
          aria-label="Scroll episodes back"
          tabIndex={-1}
          onClick={(e) => {
            e.stopPropagation();
            page(-1);
          }}
        >
          <IconChevronRight size={22} stroke={2.4} />
        </button>
      )}
      {!ends.end && (
        <button
          type="button"
          className="dk-pager"
          aria-label="Scroll episodes forward"
          tabIndex={-1}
          onClick={(e) => {
            e.stopPropagation();
            page(1);
          }}
        >
          <IconChevronRight size={22} stroke={2.4} />
        </button>
      )}
    </div>
  );
});

const AnimeEpisodeCard = memo(function AnimeEpisodeCard({
  meta,
  video: v,
  progress: p,
  flag,
  isUpNext,
  fallbackBg,
  runtime,
  onPlay,
  onSources,
}: {
  meta?: Meta;
  video: Video;
  progress?: Progress;
  flag?: { filler?: boolean; recap?: boolean };
  isUpNext: boolean;
  fallbackBg?: string;
  runtime?: string;
  onPlay: (v: Video) => void;
  onSources: (v: Video) => void;
}) {
  const pending = v.id.startsWith(PENDING_EPISODE);
  // Listed for the coming week: it may be out already (#143), so it plays; "Airs …" says when it's listed.
  const unreleased = pending || !isOpenable(v);
  const soon = !unreleased && !isReleased(v);
  const on = !unreleased && !!meta;
  const fraction = p && p.duration > 0 ? p.position / p.duration : 0;
  const watched = fraction >= watchedFraction();
  const inProgress = fraction > 0 && !watched;
  const timeLabel = inProgress && p ? formatRemaining(p.position, p.duration) : runtime;
  const shortDate = formatShortDate(v.released);
  const fullDate = formatFullDate(v.released);
  const menuProps = meta && on ? cardMenu(meta, episodeEntry(meta, v, p), { episode: true }) : {};
  return (
    <li className="dk-ep-card" data-up-next={isUpNext || undefined} data-unreleased={unreleased || undefined} {...menuProps}>
      <button type="button" className="dk-ep-still scheme-dark" data-progress={inProgress || undefined} aria-label={`Play episode ${v.episode}`} disabled={!on} onClick={() => onPlay(v)}>
        <Img
          src={v.thumbnail ? sizedArt(v.thumbnail, "w500") : fallbackBg}
          fallbacks={fallbackBg ? [fallbackBg] : undefined}
          alt=""
          loading="lazy"
        />
        {on ? (
          <>
            <span className="dk-ep-play dk-ep-play-hover" aria-hidden>
              <IconPlayRing size={40} />
            </span>
            {soon && shortDate ? (
              <span className="dk-ep-soon">Airs {shortDate}</span>
            ) : timeLabel && (
              <span className="dk-ep-runtime tabular" aria-hidden>
                <IconPlay size={10} />
                {timeLabel}
              </span>
            )}
          </>
        ) : (
          <span className="dk-ep-soon">{shortDate ? `Coming ${shortDate}` : "Upcoming"}</span>
        )}
        {watched && (
          <span className="dk-ep-watched" aria-label="Watched">
            <IconCheck size={12} stroke={3} />
          </span>
        )}
        {inProgress && <ProgressBar fraction={fraction} />}
      </button>
      {on && meta && (
        <span className="dk-ep-dl-slot dk-ep-card-tools">
          <DownloadButton item={meta} video={v} className="dk-ep-dl" size={16} />
          <Tip content="Choose source" side="top">
            <button type="button" className="dk-ep-src" aria-label={`Sources for episode ${v.episode}`} onClick={() => onSources(v)}>
              <IconSources size={16} />
            </button>
          </Tip>
        </span>
      )}
      <span className="dk-ep-kicker tabular">EPISODE {v.episode}</span>
      <strong className="dk-ep-card-title">
        {v.title?.trim() || `Episode ${v.episode}`}
        {flag?.filler && <span className="dk-ep-badge" data-kind="filler">Filler</span>}
        {flag?.recap && <span className="dk-ep-badge" data-kind="recap">Recap</span>}
      </strong>
      {v.overview && <p className="dk-ep-text">{v.overview}</p>}
      <span className="dk-ep-date tabular">
        {unreleased ? (shortDate ? `Coming ${shortDate}` : "Not yet released") : soon && fullDate ? `Airs ${fullDate}` : fullDate}
      </span>
    </li>
  );
});

function DeskAnimeMore({ anime, franchiseCards }: { anime: Anime; franchiseCards?: AnimeCard[] }) {
  const separate = usePref("animeSeparateEntries");
  const title = useAnimeTitle();
  const { navigate } = useNavigation();
  const own = franchiseCards ?? [];
  const first = likedThis(anime, anime.recommendations.nodes, own, separate);
  const { data: more } = useMoreRecommendations(anime.id, first.length < LIKED_THIS_FILL && !!anime.recommendations.hasNextPage);
  const recs = more ? likedThis(anime, [...anime.recommendations.nodes, ...more.nodes], own, separate) : first;
  const { watchOrder, also } = relatedRows(anime, franchiseCards ? { seasons: franchiseCards.map((c) => ({ card: c, label: title(c.title) })), active: anime.id, loading: false } : undefined);
  const related = [...watchOrder, ...also].filter((c) => c.card.type !== "MANGA").map((c) => c.card);
  const combined = [...related, ...recs].filter((c, i, all) => c.id !== anime.id && all.findIndex((x) => x.id === c.id) === i);

  if (!combined.length) return <p className="dk-t-empty">Nothing similar found yet.</p>;
  return (
    <div className="dk-t-grid">
      {combined.map((m) => {
        const name = title(m.title);
        const art = cardArtUrl(m.coverImage.extraLarge ?? m.coverImage.large, "poster");
        return (
          <button
            key={m.id}
            type="button"
            className="dk-poster scheme-dark"
            data-origin="4"
            aria-label={name}
            onClick={() => navigate({ name: "anime-detail", id: m.id, preview: m })}
          >
            {art ? <Img src={art} alt="" loading="lazy" decoding="async" draggable={false} /> : <span className="dk-poster-name">{name}</span>}
          </button>
        );
      })}
    </div>
  );
}
