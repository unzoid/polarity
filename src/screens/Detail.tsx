import "../styles/detail.css";
import "../styles/title/episode-ratings.css";
import { LayoutList, LayoutRow, Reset, Volume, VolumeMuted } from "../components/icons";
import { SwapIcon } from "../components/SwapIcon";
import { randomEpisode, startShuffle } from "../lib/playback/shuffle";
import { NameList } from "../components/title/NameList";
import { ExtrasShelf } from "../components/title/ExtrasShelf";
import { PosterCard } from "../components/PosterCard";
import { Shelf } from "../components/title/Shelf";
import { personIds, useBrowseVisible, useListable } from "../lib/catalog";
import { detailBackdropUrl, sizedArt, useArtGate, useFoldSnap, useFormFactor, useNearViewport, usePageTogether, useReadyTogether, whenIdle } from "../lib/ui";
import { DetailPending, HeroSkeleton } from "../components/title/HeroSkeleton";
import { DetailSkeleton } from "../components/title/DetailSkeleton";
import { useEpisodeLayout, usePref } from "../lib/settings";
import { type CSSProperties, memo, startTransition, useCallback, useEffect, useMemo, useRef, useState } from "react";
import { type BackdropTrailerHandle, useBackdropTrailer, usePageOnTop } from "../components/BackdropTrailer";
import { cardMenu } from "../components/CardMenu";
import { AgeRatingBadge, FormatBadges, ScoreRow, TitleDetails } from "../components/title/TitleDetails";
import { openTrailer, useTrailerOpen } from "../components/Trailer";
import { downloadableEpisodes, episodeEntry, progressMap, seasonsOf, shelfGroupOf, shelfGroups, upNext, useEpisodeOrders } from "../lib/library";
import { EpisodeOrderPicker } from "../components/title/EpisodeOrderPicker";
import { EpisodeShelf } from "../components/title/EpisodeShelf";
import { SeasonActions } from "../components/title/SeasonActions";
import { EdgeBlur } from "../components/EdgeBlur";
import { SeasonPicker } from "../components/title/SeasonPicker";
import { Img } from "../components/Img";
import { TitleHeading, useHeadingReady } from "../components/title/TitleHeading";
import { RatingRing } from "../components/RatingRing";
import { Segmented } from "../components/Segmented";
import { SourcePicker, useSourcePicker } from "../components/title/SourcePicker";
import { episodeCode, formatRuntime, joinFacts } from "../lib/format";
import { type PlayRequest, trailerFor, useFileTrailer, usePlayTarget } from "../lib/playback";
import { prefetchStreams, useCollection, useMeta, useProgress, useRatings, useRecommend, useStreams } from "../lib/net";
import type { ContentType, Meta, MetaPreview, Video } from "../lib/types";
import { IconButton } from "../components/ui/Button";
import { SimklPanel } from "../components/title/SimklPanel";
import { HiddenTitleNote, HideTitleButton } from "../components/title/HiddenTitleControls";
import { TitleActions } from "../components/title/TitleActions";
import { EmptyState } from "../components/ui/EmptyState";
import { preloadPlayerNow } from "../components/PlayerLayer";
import { DetailArt, DetailFade } from "../components/DetailArt";
import { useDarkHero, useShowDarkHero } from "../components/title/darkHero";
import { errorMessage } from "../lib/errors";
import { LIMIT_NOTICE, useTitleVerdict } from "../lib/catalog";

/**
 * Title page in the Apple TV layout: the art fills the window, the title
 * treatment and actions sit bottom-left, credits bottom-right, and the
 * seasons/episodes peek in below. Scrolling down blurs the art into an
 * ambient backdrop (scroll-driven CSS — no JS on scroll).
 */
const renderPosterCard = (item: MetaPreview) => <PosterCard key={item.id} item={item} />;
const EPISODE_LAYOUT_OPTIONS: { id: "row" | "list"; label: string; icon: React.ReactNode }[] = [
  { id: "row", label: "Row", icon: <LayoutRow size={18} /> },
  { id: "list", label: "List", icon: <LayoutList size={18} /> },
];

export function Detail({
  type,
  id,
  preview,
  episode,
  season,
}: {
  type: ContentType;
  id: string;
  preview?: MetaPreview;
  episode?: string;
  season?: number;
}) {
  const { data: meta, isError, error } = useMeta(type, id);
  // Over the profile's viewing limit: nothing of the title shows; with a limit, nothing until its rating is known.
  const verdict = useTitleVerdict(meta ?? preview, !!meta || isError);
  // A phone's page scrolls as one: the art sits at its top and leaves with it (detail.css), instead
  // of staying behind the page as on a big screen.
  const phone = useFormFactor().form === "phone";
  const pageBackdrop = usePref("pageBackdrop");
  const pageBackdropIntensity = usePref("pageBackdropIntensity");
  const bgIntensity = Math.min(1, Math.max(0.1, pageBackdropIntensity / 100));
  const pinnedBackdrop = !phone && pageBackdrop;
  const darkHero = useDarkHero();

  // Defer below-the-fold sections (Seasons/EpisodeShelf, Extras, Collection, MoreLikeThis, About, fold blur)
  // and non-critical layout observers (fold-snap, dark-hero IO) by 1 rAF + startTransition so clicking a card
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
  // Render instantly from the catalog preview; fill in when full meta arrives.
  const rawShown: MetaPreview | undefined = verdict === "show" ? (meta ?? preview) : undefined;
  const shown = useMemo(
    () =>
      rawShown
        ? {
            ...rawShown,
            background: detailBackdropUrl(rawShown.background, phone),
            poster: sizedArt(rawShown.poster, "w342"),
          }
        : undefined,
    [rawShown, phone],
  );
  // Blurred ambient/background copies use a small sized image: identical visually behind blur, 4-16x less GPU texture/decode cost.
  const blurBg = useMemo(
    () => (rawShown ? (sizedArt(rawShown.background, "w300") ?? shown?.background) : undefined),
    [rawShown, shown?.background],
  );
  const blurFallbacks = useMemo(() => (shown?.poster ? [shown.poster] : undefined), [shown?.poster]);

  // The trailer behind the page: only while it's the page on top, and paused
  // once you've scrolled down to read or a sheet or the big trailer is open.
  const root = useRef<HTMLDivElement>(null);
  const scroller = useRef<HTMLDivElement>(null);
  const onTop = usePageOnTop(root);
  // Defer Player chunk warmup to idle while this page is on top so it never competes with first paint, backdrop decode, or Frame 1 when mounted under Player.
  useEffect(() => (onTop ? whenIdle(preloadPlayerNow, 1200) : undefined), [onTop]);
  const [sheets, setSheets] = useState(0);
  const onSheet = useCallback((open: boolean) => setSheets((n) => Math.max(0, n + (open ? 1 : -1))), []);
  const bigTrailer = !!useTrailerOpen();
  const trailer = useBackdropTrailer(bodyReady ? id : undefined, {
    active: bodyReady && onTop && verdict === "show",
    paused: sheets > 0 || bigTrailer,
    scroller,
  });

  useFoldSnap(scroller, bodyReady && !!shown && pageBackdrop);
  // On a phone the page comes in whole: its outline until the preview/details, art and logo are ready (detail.css).
  const together = usePageTogether(!!shown || isError);
  const togetherRef = together.ref;
  const setRootRef = useCallback(
    (node: HTMLDivElement | null) => {
      root.current = node;
      togetherRef(node);
    },
    [togetherRef],
  );
  const top = useRef<HTMLDivElement>(null);
  useShowDarkHero(darkHero && bodyReady && onTop && !!shown, top);

  if (verdict === "hide") return <EmptyState>{LIMIT_NOTICE}</EmptyState>;
  if (isError && !shown) return <EmptyState>Couldn't load this title: {errorMessage(error)}</EmptyState>;
  if (!shown) return phone ? <div className="detail" ref={together.ref} data-ready={together.state}><DetailSkeleton /></div> : <DetailPending />;

  const art = (
    <DetailArt src={shown.background}>
      <Img src={shown.background} alt="" loading="eager" fetchPriority="high" className="detail-bg-sharp" />
      {trailer.node}
      {/* No backdrop (or it fails): the poster, blurred, rather than plain black. Defer mounting until after frame 0 paint. */}
      {(bodyReady || !shown.background) && <Img src={blurBg} fallbacks={blurFallbacks} alt="" loading="eager" className="detail-bg-blur" />}
      {!pinnedBackdrop && <DetailFade />}
      <div className="detail-bg-scrim" />
    </DetailArt>
  );
  const hero = (
    <DetailHero
      item={shown}
      meta={meta}
      metaPending={!meta && !isError}
      hasPreview={!!preview}
      onTop={onTop}
      bodyReady={bodyReady}
      onSheet={onSheet}
      trailer={trailer}
    />
  );

  return (
    <div
      className="detail"
      ref={setRootRef}
      data-trailer={trailer.visible}
      data-type={type}
      data-page-backdrop={pageBackdrop ? "on" : "off"}
      data-ready={phone ? together.state : undefined}
      style={{ "--detail-bg-intensity": String(bgIntensity) } as CSSProperties}
    >
      {phone && <DetailSkeleton />}
      {phone && pageBackdrop && bodyReady && (
        <div className="detail-bg-ambient" aria-hidden>
          <Img src={blurBg} fallbacks={blurFallbacks} alt="" loading="eager" className="detail-bg-blur" />
        </div>
      )}
      {pinnedBackdrop && art}
      <div
        className="scroll detail-scroll"
        ref={scroller}
      >
        {/* The art and the hero share one box, so the art is always as tall as the hero (detail.css). */}
        {darkHero ? (
          <div className="detail-top scheme-dark" ref={top}>
            {art}
            {hero}
          </div>
        ) : (
          <>
            {!pinnedBackdrop && art}
            {hero}
          </>
        )}
        {bodyReady && (
          <>
            {type === "series" && meta && <SeriesBody meta={meta} onSheet={onSheet} episode={episode} initialSeason={season} />}
            {meta && <ExtrasShelf meta={meta} />}
            {meta?.details?.collection && <CollectionShelf collection={meta.details.collection} currentId={meta.id} />}
            {/* Recommendations only need type + id: don't serialize behind useMeta. */}
            <MoreLikeThisShelf type={type} id={id} />
            {type === "movie" && meta && (
              <section className="about">
                <h2 className="t-title2">About</h2>
                <TitleDetails meta={meta} />
              </section>
            )}
          </>
        )}
      </div>
      {/* Teases what's below the fold in ambient backdrop mode; clears as you scroll. */}
      {pinnedBackdrop && bodyReady && <EdgeBlur className="detail-fold" />}
    </div>
  );
}

function DetailHero({
  item,
  meta,
  metaPending,
  hasPreview,
  onTop,
  bodyReady,
  onSheet,
  trailer,
}: {
  item: MetaPreview;
  meta?: Meta;
  /** The full metadata hasn't answered yet: the preview's missing logo may still come (#343). */
  metaPending: boolean;
  hasPreview: boolean;
  onTop: boolean;
  bodyReady: boolean;
  onSheet: (open: boolean) => void;
  trailer: BackdropTrailerHandle;
}) {
  const picker = useSourcePicker(onSheet);

  const isSeries = item.type === "series";
  const { next, videoId, resumeAt, label: primaryLabel } = usePlayTarget(item, meta);
  const { data: fileTrailer } = useFileTrailer(item.id, bodyReady);
  const { data: ratings } = useRatings(item.type, item.id, bodyReady && onTop);
  // Which season a show opens on waits for this too (Seasons): the page below the fold comes in with the rest.
  const { data: progress } = useProgress(item.id);

  // Sources for the primary action warm after frame 0 paint while this page is on top (never while mounted hidden under Player).
  useStreams(item.type, bodyReady && onTop ? videoId : undefined);
  const nextTitle = next?.video?.title?.trim();
  const request = videoId && {
    type: item.type,
    metaId: item.id,
    videoId,
    resumable: !!resumeAt,
    subtitle:
      isSeries && next?.video
        ? nextTitle
          ? `${episodeCode(next.video.season, next.video.episode)} · ${nextTitle}`
          : episodeCode(next.video.season, next.video.episode)
        : item.name,
  };

  const facts = joinFacts([item.releaseInfo, formatRuntime(meta?.runtime)]);
  // The logo or name waits for the backdrop (or the poster blurred in its place, as the page draws it; #173).
  const gateFallbacks = useMemo(() => (item.poster ? [item.poster] : undefined), [item.poster]);
  const gate = useArtGate(item.background, gateFallbacks);
  // With a preview present, paint immediately once art + heading settle instead of holding the hero behind a skeleton until full meta arrives.
  const heading = useHeadingReady({ logo: item.logo, logos: item.logos, backdrop: item.background, look: "detail", pending: metaPending });
  const ready = useReadyTogether(
    (!metaPending || hasPreview) && gate["data-art"] === "ready" && heading.ready && (!isSeries || progress !== undefined),
    item.id,
  );

  return (
    <section className="detail-hero" {...gate} data-ready={ready}>
      <div className="detail-hero-main">
        {!ready && <HeroSkeleton />}
        <TitleHeading
          name={item.name}
          logo={item.logo}
          logos={item.logos}
          backdrop={item.background}
          look="detail"
          pending={metaPending}
          onSettled={heading.onSettled}
        />
        {item.description && <p className="detail-description t-callout">{item.description}</p>}
        <p className="detail-facts t-callout tabular">
          {/* The score row carries IMDb's when a ratings key found it. */}
          {item.imdbRating && ratings?.imdb == null && <RatingRing value={item.imdbRating} imdbId={item.id} />}
          {facts && <span>{facts}</span>}
          <AgeRatingBadge certification={meta?.certification ?? item.certification} />
          {bodyReady && <FormatBadges type={item.type} videoId={onTop ? videoId : undefined} />}
        </p>
        {bodyReady && <ScoreRow ratings={ratings} />}

        <TitleActions
          request={request}
          picker={picker}
          label={primaryLabel}
          resume={!!resumeAt}
          onWarm={() => videoId && prefetchStreams(item.type, videoId)}
          onTrailer={meta?.trailerYtId || fileTrailer ? () => openTrailer(trailerFor(item.name, item.id, meta)) : undefined}
          item={item}
          playlist
          download={item.type === "movie"}
          more={<HideTitleButton item={item} />}
        >
          {trailer.state !== "idle" && (
            <IconButton
              variant="glass"
              className="detail-mute"
              onClick={trailer.state === "ended" ? trailer.replay : trailer.toggleMute}
              label={
                trailer.state === "ended"
                  ? "Replay trailer"
                  : trailer.muted
                    ? "Turn trailer sound on"
                    : "Mute trailer"
              }
              title={trailer.state === "ended" ? "Replay trailer" : trailer.muted ? "Sound on" : "Mute"}
            >
              <SwapIcon state={trailer.state === "ended" ? "ended" : trailer.muted ? "muted" : "sound"}>
                {trailer.state === "ended" ? <Reset size={20} /> : trailer.muted ? <VolumeMuted size={20} /> : <Volume size={20} />}
              </SwapIcon>
            </IconButton>
          )}
        </TitleActions>
        <HiddenTitleNote item={item} />
        {bodyReady && <SimklPanel item={item} />}
      </div>

      {(meta?.cast?.length || meta?.director?.length) ? (
        <dl className="detail-credits t-callout">
          {meta.cast?.length ? (
            <div>
              <dt>Starring</dt> <dd><NameList names={meta.cast.slice(0, 3)} ids={personIds(meta)} /></dd>
            </div>
          ) : null}
          {meta.director?.length ? (
            <div>
              <dt>{isSeries ? "Created by" : "Director"}</dt> <dd><NameList names={meta.director.slice(0, 2)} ids={personIds(meta)} /></dd>
            </div>
          ) : null}
        </dl>
      ) : null}

      {(picker.open || !!picker.request) && <SourcePicker picker={picker} />}
    </section>
  );
}

/** A show below the fold: its episodes, then everything else about it, as a movie's About. */
function SeriesBody({ meta, onSheet, episode, initialSeason }: { meta: Meta; onSheet: (open: boolean) => void; episode?: string; initialSeason?: number }) {
  return (
    <>
      <Seasons meta={meta} onSheet={onSheet} episode={episode} initialSeason={initialSeason} />
      <section className="about about-series">
        <h2 className="t-title2">About</h2>
        <TitleDetails meta={meta} />
      </section>
    </>
  );
}

function Seasons({ meta, onSheet, episode, initialSeason }: { meta: Meta; onSheet: (open: boolean) => void; episode?: string; initialSeason?: number }) {
  const { data: progress } = useProgress(meta.id);
  const orders = useEpisodeOrders(meta);
  const view = orders.view;
  const seasons = useMemo(() => seasonsOf(meta), [meta]);
  const groups = useMemo(() => shelfGroups(meta.videos, seasons, view), [meta.videos, seasons, view]);
  const next = useMemo(() => upNext(meta, progress ?? [], view), [meta, progress, view]);
  // A link to one episode (#163) opens on its season; a seasonal anime card opens directly on that season.
  const linked = useMemo(() => (episode ? meta.videos.find((v) => v.id === episode) : undefined), [episode, meta.videos]);
  const [season, setSeason] = useState<number | undefined>(() => (linked ? shelfGroupOf(linked, view) : initialSeason));
  const picker = useSourcePicker(onSheet);

  // Another episode order lists other groups: open on the one up next is in.
  const shownOrder = useRef(view?.id);
  useEffect(() => {
    if (shownOrder.current === view?.id) return;
    shownOrder.current = view?.id;
    setSeason(undefined);
  }, [view]);

  // Open on the season you're actually in, not always season 1 — unless a specific season was requested.
  useEffect(() => {
    if (season === undefined && initialSeason === undefined && progress !== undefined && next.video) setSeason(shelfGroupOf(next.video, view));
  }, [next.video, season, initialSeason, progress, view]);

  const current = groups.some((g) => g.id === season) ? season! : (groups[0]?.id ?? seasons[0]);
  const episodes = useMemo(() => groups.find((g) => g.id === current)?.videos ?? [], [groups, current]);
  const seasonOptions = useMemo(() => groups.map((g) => ({ id: g.id, label: g.label })), [groups]);
  const downloadable = useMemo(() => downloadableEpisodes(episodes), [episodes]);
  const map = useMemo(() => progressMap(progress), [progress]);

  const [layout, setLayout] = useEpisodeLayout();
  // A started episode keeps its file.
  const request = useCallback(
    (v: Video): PlayRequest => {
      const epTitle = v.title?.trim();
      return {
        type: "series",
        metaId: meta.id,
        videoId: v.id,
        resumable: map.has(v.id),
        subtitle: epTitle ? `${episodeCode(v.season, v.episode)} · ${epTitle}` : episodeCode(v.season, v.episode),
      };
    },
    [meta.id, map],
  );
  const offered = useRef(false);
  useEffect(() => {
    if (!linked || offered.current || progress === undefined) return;
    offered.current = true;
    picker.choose(request(linked));
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [linked, progress]);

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
        <div className="seasons-picker">
          <SeasonPicker value={current} onChange={setSeason} options={seasonOptions} />
        </div>
        <EpisodeOrderPicker orders={orders} />
        {/* Download Season, Shuffle and Episode Ratings, in one menu. An order's group downloads as its own
            batch, apart from the seasons'. Shuffle plays the show in random order, from any season, progress left
            where it is (lib/playback/shuffle.ts). A ratings cell opens its episode as a link to it does (#163):
            its season, its sources listed. */}
        <SeasonActions
          meta={meta}
          episodes={downloadable}
          season={view ? undefined : current}
          part={view ? current : undefined}
          onShuffle={onShuffle}
          onOpenEpisode={onOpenEpisode}
        />
        <Segmented
          label="Episode layout"
          value={layout}
          onChange={setLayout}
          options={EPISODE_LAYOUT_OPTIONS}
        />
      </div>
      <EpisodeShelf
        item={meta}
        layout={layout}
        episodes={episodes}
        numbers={view?.number}
        progress={map}
        runtime={meta.runtime}
        upNextId={next.kind !== "start" ? next.video?.id : undefined}
        onPlay={onPlay}
        onSources={onSources}
        menu={menu}
      />
      {(picker.open || !!picker.request) && <SourcePicker picker={picker} />}
    </section>
  );
}

/** Films in the same TMDB franchise / collection, in chronological release order. */
const CollectionShelf = memo(function CollectionShelf({ collection, currentId }: { collection: { id: number; name: string }; currentId: string }) {
  const { data, isError } = useCollection(collection.id);
  const items = useListable(data);
  const renderCard = useCallback(
    (item: MetaPreview) => (
      <div key={item.id} className="detail-collection-card" data-current={item.id === currentId || undefined}>
        <PosterCard item={item} />
      </div>
    ),
    [currentId],
  );
  if (isError || !items || items.length < 2) return null;
  return (
    <div className="detail-shelf">
      <Shelf title={collection.name} items={items} card={renderCard} />
    </div>
  );
});

/** "More Like This" recommendations so no title page is a dead end. */
const MoreLikeThisShelf = memo(function MoreLikeThisShelf({ type, id }: { type: ContentType; id: string }) {
  const [ref, near] = useNearViewport<HTMLDivElement>(false);
  const { data, isError } = useRecommend(type, id, near);
  const visible = useBrowseVisible(useListable(data));
  const items = useMemo(() => (visible ?? []).filter((m) => m.id !== id), [visible, id]);
  if (near && (isError || (data && items.length === 0))) return null;
  return (
    <div ref={ref} className="detail-shelf">
      {!isError && !!data && items.length > 0 && <Shelf title="More Like This" items={items} card={renderPosterCard} />}
    </div>
  );
});
