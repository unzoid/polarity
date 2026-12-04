import "../styles/detail.css";
import "../styles/title/episode-ratings.css";
import { memo, startTransition, useCallback, useEffect, useMemo, useState, type ReactNode } from "react";
import type { BackdropTrailerHandle } from "../components/BackdropTrailer";
import { cardMenu } from "../components/CardMenu";
import { LayoutList, LayoutRow } from "../components/icons";
import { preloadPlayerNow } from "../components/PlayerLayer";
import { PosterCard } from "../components/PosterCard";
import { RatingRing } from "../components/RatingRing";
import { Segmented } from "../components/Segmented";
import { ClassicDetailLoading, ClassicDetailShell, TrailerMuteButton, useClassicDetail } from "../components/shared/title/ClassicDetailShell";
import { seriesEpisodeRequest, useMetaSeasonState, useOfferedEpisode } from "../components/shared/title/titleModel";
import { EpisodeOrderPicker } from "../components/title/EpisodeOrderPicker";
import { EpisodeShelf } from "../components/title/EpisodeShelf";
import { ExtrasShelf } from "../components/title/ExtrasShelf";
import { HeroSkeleton } from "../components/title/HeroSkeleton";
import { HiddenTitleNote, HideTitleButton } from "../components/title/HiddenTitleControls";
import { NameList } from "../components/title/NameList";
import { SeasonActions } from "../components/title/SeasonActions";
import { SeasonPicker } from "../components/title/SeasonPicker";
import { Shelf } from "../components/title/Shelf";
import { SimklPanel } from "../components/title/SimklPanel";
import { SourcePicker, useSourcePicker } from "../components/title/SourcePicker";
import { TitleActions } from "../components/title/TitleActions";
import { AgeRatingBadge, FormatBadges, ScoreRow, TitleDetails } from "../components/title/TitleDetails";
import { TitleHeading, useHeadingReady } from "../components/title/TitleHeading";
import { openTrailer } from "../components/Trailer";
import { EmptyState } from "../components/ui/EmptyState";
import { LIMIT_NOTICE, personIds, useBrowseVisible, useListable, useTitleVerdict } from "../lib/catalog";
import { errorMessage } from "../lib/errors";
import { episodeCode, formatRuntime, joinFacts } from "../lib/format";
import { downloadableEpisodes, episodeEntry, shelfGroupOf } from "../lib/library";
import { prefetchStreams, useCollection, useMeta, useProgress, useRatings, useRecommend, useStreams } from "../lib/net";
import { trailerFor, useFileTrailer, usePlayTarget } from "../lib/playback";
import { randomEpisode, startShuffle } from "../lib/playback/shuffle";
import { useEpisodeLayout } from "../lib/settings";
import type { ContentType, Meta, MetaPreview, Video } from "../lib/types";
import { detailBackdropUrl, sizedArt, useArtGate, useNearViewport, useReadyTogether, whenIdle } from "../lib/ui";

const renderPosterCard = (item: MetaPreview) => <PosterCard key={item.id} item={item} />;
const EPISODE_LAYOUT_OPTIONS: { id: "row" | "list"; label: string; icon: ReactNode }[] = [
  { id: "row", label: "Row", icon: <LayoutRow size={18} /> },
  { id: "list", label: "List", icon: <LayoutList size={18} /> },
];
const NO_FALLBACKS: (string | undefined)[] = [];

/** Classic title page in the Apple TV layout. */
export function Detail({ type, id, preview, episode, season }: { type: ContentType; id: string; preview?: MetaPreview; episode?: string; season?: number }) {
  const { data: meta, isError, error } = useMeta(type, id);
  const verdict = useTitleVerdict(meta ?? preview, !!meta || isError);

  // Defer below-the-fold sections and backdrop trailer by 1 rAF + startTransition so clicking a card
  // paints DetailArt + DetailHero on frame 0 with zero long-task stall.
  const [bodyReady, setBodyReady] = useState(false);
  useEffect(() => {
    setBodyReady(false);
    let cancelled = false;
    const raf = requestAnimationFrame(() => {
      if (!cancelled) startTransition(() => setBodyReady(true));
    });
    return () => {
      cancelled = true;
      cancelAnimationFrame(raf);
    };
  }, [type, id]);

  const rawShown: MetaPreview | undefined = verdict === "show" ? (meta ?? preview) : undefined;
  const shell = useClassicDetail(bodyReady ? id : undefined, bodyReady && verdict === "show", !!rawShown || isError);
  // Defer Player chunk warmup to idle while this page is on top so it never competes with first paint.
  useEffect(() => (shell.onTop ? whenIdle(preloadPlayerNow, 1200) : undefined), [shell.onTop]);

  const shown = useMemo(
    () => (rawShown ? { ...rawShown, background: detailBackdropUrl(rawShown.background, shell.phone), poster: sizedArt(rawShown.poster, "w342") } : undefined),
    [rawShown, shell.phone],
  );
  const blurFallbacks = useMemo(() => (shown?.poster ? [shown.poster] : NO_FALLBACKS), [shown?.poster]);

  if (verdict === "hide") return <EmptyState>{LIMIT_NOTICE}</EmptyState>;
  if (isError && !shown) return <EmptyState>Couldn't load this title: {errorMessage(error)}</EmptyState>;
  if (!shown) return <ClassicDetailLoading shell={shell} className="detail" />;

  const about = (cls: string) => meta && <section className={cls}><h2 className="t-title2">About</h2><TitleDetails meta={meta} /></section>;
  return (
    <ClassicDetailShell
      shell={shell} className="detail" dataAttrs={{ "data-type": type }}
      background={shown.background} blurFallbacks={blurFallbacks}
      hero={
        <DetailHero
          item={shown} meta={meta} metaPending={!meta && !isError} hasPreview={!!preview}
          onTop={shell.onTop} bodyReady={bodyReady} onSheet={shell.onSheet} trailer={shell.trailer}
        />
      }
    >
      {bodyReady && (
        <>
          {type === "series" && meta && <><Seasons meta={meta} onSheet={shell.onSheet} episode={episode} initialSeason={season} />{about("about about-series")}</>}
          {meta && <ExtrasShelf meta={meta} />}
          {meta?.details?.collection && <CollectionShelf collection={meta.details.collection} currentId={meta.id} />}
          <MoreLikeThisShelf type={type} id={id} />
          {type === "movie" && about("about")}
        </>
      )}
    </ClassicDetailShell>
  );
}

function DetailHero({
  item, meta, metaPending, hasPreview, onTop, bodyReady, onSheet, trailer,
}: {
  item: MetaPreview; meta?: Meta; metaPending: boolean; hasPreview: boolean;
  onTop: boolean; bodyReady: boolean; onSheet: (open: boolean) => void; trailer: BackdropTrailerHandle;
}) {
  const picker = useSourcePicker(onSheet), isSeries = item.type === "series";
  const { next, videoId, resumeAt, label: primaryLabel } = usePlayTarget(item, meta);
  const { data: fileTrailer } = useFileTrailer(item.id, bodyReady);
  const { data: ratings } = useRatings(item.type, item.id, bodyReady && onTop);
  const { data: progress } = useProgress(item.id);
  useStreams(item.type, bodyReady && onTop ? videoId : undefined);
  const nextTitle = next?.video?.title?.trim();
  const request = videoId && {
    type: item.type, metaId: item.id, videoId, resumable: !!resumeAt,
    subtitle: isSeries && next?.video ? (nextTitle ? `${episodeCode(next.video.season, next.video.episode)} · ${nextTitle}` : episodeCode(next.video.season, next.video.episode)) : item.name,
  };
  const facts = joinFacts([item.releaseInfo, formatRuntime(meta?.runtime)]);
  const gateFallbacks = useMemo(() => (item.poster ? [item.poster] : undefined), [item.poster]);
  const gate = useArtGate(item.background, gateFallbacks);
  const heading = useHeadingReady({ logo: item.logo, logos: item.logos, backdrop: item.background, look: "detail", pending: metaPending });
  const ready = useReadyTogether(
    (!metaPending || hasPreview) && gate["data-art"] === "ready" && heading.ready && (!isSeries || progress !== undefined),
    item.id,
  );

  return (
    <section className="detail-hero" {...gate} data-ready={ready}>
      <div className="detail-hero-main">
        {!ready && <HeroSkeleton />}
        <TitleHeading name={item.name} logo={item.logo} logos={item.logos} backdrop={item.background} look="detail" pending={metaPending} onSettled={heading.onSettled} />
        {item.description && <p className="detail-description t-callout">{item.description}</p>}
        <p className="detail-facts t-callout tabular">
          {item.imdbRating && ratings?.imdb == null && <RatingRing value={item.imdbRating} imdbId={item.id} />}
          {facts && <span>{facts}</span>}
          <AgeRatingBadge certification={meta?.certification ?? item.certification} />
          {bodyReady && <FormatBadges type={item.type} videoId={onTop ? videoId : undefined} />}
        </p>
        {bodyReady && <ScoreRow ratings={ratings} />}
        <TitleActions
          request={request} picker={picker} label={primaryLabel} resume={!!resumeAt}
          onWarm={() => videoId && prefetchStreams(item.type, videoId)}
          onTrailer={meta?.trailerYtId || fileTrailer ? () => openTrailer(trailerFor(item.name, item.id, meta)) : undefined}
          item={item} playlist download={item.type === "movie"} more={<HideTitleButton item={item} />}
        >
          <TrailerMuteButton trailer={trailer} />
        </TitleActions>
        <HiddenTitleNote item={item} />
        {bodyReady && <SimklPanel item={item} />}
      </div>
      {(meta?.cast?.length || meta?.director?.length) ? (
        <dl className="detail-credits t-callout">
          {meta.cast?.length ? <div><dt>Starring</dt> <dd><NameList names={meta.cast.slice(0, 3)} ids={personIds(meta)} /></dd></div> : null}
          {meta.director?.length ? <div><dt>{isSeries ? "Created by" : "Director"}</dt> <dd><NameList names={meta.director.slice(0, 2)} ids={personIds(meta)} /></dd></div> : null}
        </dl>
      ) : null}
      {(picker.open || !!picker.request) && <SourcePicker picker={picker} />}
    </section>
  );
}

function Seasons({ meta, onSheet, episode, initialSeason }: { meta: Meta; onSheet: (open: boolean) => void; episode?: string; initialSeason?: number }) {
  const { progress, orders, view, groups, next, current, setSeason, episodes, map } = useMetaSeasonState(meta, { initialSeason, episode });
  const seasonOptions = useMemo(() => groups.map((g) => ({ id: g.id, label: g.label })), [groups]);
  const downloadable = useMemo(() => downloadableEpisodes(episodes), [episodes]);
  const picker = useSourcePicker(onSheet);
  const [layout, setLayout] = useEpisodeLayout();
  const request = useCallback((v: Video) => seriesEpisodeRequest(meta.id, v, map.has(v.id)), [meta.id, map]);
  useOfferedEpisode(episode, meta.videos, progress !== undefined, request, picker.choose);

  const onPlay = useCallback((v: Video) => picker.play(request(v)), [picker, request]);
  const onSources = useCallback((v: Video) => picker.choose(request(v)), [picker, request]);
  const menu = useCallback((v: Video) => cardMenu(meta, episodeEntry(meta, v, map.get(v.id)), { episode: true }), [meta, map]);
  const onShuffle = useCallback(() => {
    const v = randomEpisode(meta);
    if (!v) return;
    startShuffle(meta.id, v.id);
    picker.play({ ...request(v), resumable: false, shuffle: true });
  }, [meta, picker, request]);
  const onOpenEpisode = useCallback(
    (v: Video) => {
      setSeason(shelfGroupOf(v, view));
      picker.choose(request(v));
    },
    [view, picker, request],
  );

  return (
    <section className="seasons">
      <div className="seasons-bar">
        <div className="seasons-picker"><SeasonPicker value={current} onChange={setSeason} options={seasonOptions} /></div>
        <EpisodeOrderPicker orders={orders} />
        <SeasonActions
          meta={meta} episodes={downloadable} season={view ? undefined : current} part={view ? current : undefined}
          onShuffle={onShuffle} onOpenEpisode={onOpenEpisode}
        />
        <Segmented label="Episode layout" value={layout} onChange={setLayout} options={EPISODE_LAYOUT_OPTIONS} />
      </div>
      <EpisodeShelf
        item={meta} layout={layout} episodes={episodes} numbers={view?.number} progress={map} runtime={meta.runtime}
        upNextId={next.kind !== "start" ? next.video?.id : undefined}
        onPlay={onPlay} onSources={onSources} menu={menu}
      />
      {(picker.open || !!picker.request) && <SourcePicker picker={picker} />}
    </section>
  );
}

const CollectionShelf = memo(function CollectionShelf({ collection, currentId }: { collection: { id: number; name: string }; currentId: string }) {
  const { data, isError } = useCollection(collection.id), items = useListable(data);
  const renderCard = useCallback(
    (item: MetaPreview) => <div key={item.id} className="detail-collection-card" data-current={item.id === currentId || undefined}><PosterCard item={item} /></div>,
    [currentId],
  );
  if (isError || !items || items.length < 2) return null;
  return (
    <div className="detail-shelf">
      <Shelf title={collection.name} items={items} card={renderCard} />
    </div>
  );
});

const MoreLikeThisShelf = memo(function MoreLikeThisShelf({ type, id }: { type: ContentType; id: string }) {
  const [ref, near] = useNearViewport<HTMLDivElement>(false);
  const { data, isError } = useRecommend(type, id, near), visible = useBrowseVisible(useListable(data));
  const items = useMemo(() => (visible ?? []).filter((m) => m.id !== id), [visible, id]);
  if (near && (isError || (data && !items.length))) return null;
  return (
    <div ref={ref} className="detail-shelf">
      {!isError && !!data && items.length > 0 && <Shelf title="More Like This" items={items} card={renderPosterCard} />}
    </div>
  );
});
