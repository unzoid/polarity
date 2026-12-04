import "../styles/detail.css";
import "../styles/title/episode-ratings.css";
import { useEffect, useMemo } from "react";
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
import { detailBackdropUrl, sizedArt, useArtGate, useReadyTogether } from "../lib/ui";

/** Classic title page in the Apple TV layout. */
export function Detail({ type, id, preview, episode, season }: { type: ContentType; id: string; preview?: MetaPreview; episode?: string; season?: number }) {
  useEffect(() => preloadPlayerNow(), []);
  const { data: meta, isError, error } = useMeta(type, id);
  const verdict = useTitleVerdict(meta ?? preview, !!meta || isError);
  const shell = useClassicDetail(id, verdict === "show", !!meta || isError);
  const rawShown: MetaPreview | undefined = verdict === "show" ? (meta ?? preview) : undefined;
  const shown = useMemo(
    () => (rawShown ? { ...rawShown, background: detailBackdropUrl(rawShown.background, shell.phone), poster: sizedArt(rawShown.poster, "w342") } : undefined),
    [rawShown, shell.phone],
  );

  if (verdict === "hide") return <EmptyState>{LIMIT_NOTICE}</EmptyState>;
  if (isError && !shown) return <EmptyState>Couldn't load this title: {errorMessage(error)}</EmptyState>;
  if (!shown) return <ClassicDetailLoading shell={shell} className="detail" />;

  const about = (cls: string) => meta && <section className={cls}><h2 className="t-title2">About</h2><TitleDetails meta={meta} /></section>;
  return (
    <ClassicDetailShell
      shell={shell} className="detail" dataAttrs={{ "data-type": type }}
      background={shown.background} blurFallbacks={[shown.poster]}
      hero={<DetailHero item={shown} meta={meta} metaPending={!meta && !isError} onSheet={shell.onSheet} trailer={shell.trailer} />}
    >
      {type === "series" && meta && <><Seasons meta={meta} onSheet={shell.onSheet} episode={episode} initialSeason={season} />{about("about about-series")}</>}
      {meta && <ExtrasShelf meta={meta} />}
      {meta?.details?.collection && <CollectionShelf collection={meta.details.collection} currentId={meta.id} />}
      {meta && <MoreLikeThisShelf type={type} id={meta.id} />}
      {type === "movie" && about("about")}
    </ClassicDetailShell>
  );
}

function DetailHero({ item, meta, metaPending, onSheet, trailer }: { item: MetaPreview; meta?: Meta; metaPending: boolean; onSheet: (open: boolean) => void; trailer: BackdropTrailerHandle }) {
  const picker = useSourcePicker(onSheet), isSeries = item.type === "series";
  const { next, videoId, resumeAt, label: primaryLabel } = usePlayTarget(item, meta);
  const { data: fileTrailer } = useFileTrailer(item.id);
  const { data: ratings } = useRatings(item.type, item.id);
  const { data: progress } = useProgress(item.id);
  useStreams(item.type, videoId);

  const nextTitle = next?.video?.title?.trim();
  const request = videoId && {
    type: item.type, metaId: item.id, videoId, resumable: !!resumeAt,
    subtitle: isSeries && next?.video ? (nextTitle ? `${episodeCode(next.video.season, next.video.episode)} · ${nextTitle}` : episodeCode(next.video.season, next.video.episode)) : item.name,
  };
  const facts = joinFacts([item.releaseInfo, formatRuntime(meta?.runtime)]);
  const gate = useArtGate(item.background, [item.poster]);
  const heading = useHeadingReady({ logo: item.logo, logos: item.logos, backdrop: item.background, look: "detail", pending: metaPending });
  const ready = useReadyTogether(!metaPending && gate["data-art"] === "ready" && heading.ready && (!isSeries || progress !== undefined), item.id);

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
          <FormatBadges type={item.type} videoId={videoId} />
        </p>
        <ScoreRow ratings={ratings} />
        <TitleActions
          request={request} picker={picker} label={primaryLabel} resume={!!resumeAt}
          onWarm={() => videoId && prefetchStreams(item.type, videoId)}
          onTrailer={meta?.trailerYtId || fileTrailer ? () => openTrailer(trailerFor(item.name, item.id, meta)) : undefined}
          item={item} playlist download={item.type === "movie"} more={<HideTitleButton item={item} />}
        >
          <TrailerMuteButton trailer={trailer} />
        </TitleActions>
        <HiddenTitleNote item={item} />
        <SimklPanel item={item} />
      </div>
      {(meta?.cast?.length || meta?.director?.length) ? (
        <dl className="detail-credits t-callout">
          {meta.cast?.length ? <div><dt>Starring</dt> <dd><NameList names={meta.cast.slice(0, 3)} ids={personIds(meta)} /></dd></div> : null}
          {meta.director?.length ? <div><dt>{isSeries ? "Created by" : "Director"}</dt> <dd><NameList names={meta.director.slice(0, 2)} ids={personIds(meta)} /></dd></div> : null}
        </dl>
      ) : null}
      <SourcePicker picker={picker} />
    </section>
  );
}

function Seasons({ meta, onSheet, episode, initialSeason }: { meta: Meta; onSheet: (open: boolean) => void; episode?: string; initialSeason?: number }) {
  const { progress, orders, view, groups, next, current, setSeason, episodes, map } = useMetaSeasonState(meta, { initialSeason, episode });
  const picker = useSourcePicker(onSheet);
  const [layout, setLayout] = useEpisodeLayout();
  const request = (v: Video) => seriesEpisodeRequest(meta.id, v, map.has(v.id));
  useOfferedEpisode(episode, meta.videos, progress !== undefined, request, picker.choose);

  return (
    <section className="seasons">
      <div className="seasons-bar">
        <div className="seasons-picker"><SeasonPicker value={current} onChange={setSeason} options={groups.map((g) => ({ id: g.id, label: g.label }))} /></div>
        <EpisodeOrderPicker orders={orders} />
        <SeasonActions
          meta={meta} episodes={downloadableEpisodes(episodes)} season={view ? undefined : current} part={view ? current : undefined}
          onShuffle={() => { const v = randomEpisode(meta); if (v) { startShuffle(meta.id, v.id); picker.play({ ...request(v), resumable: false, shuffle: true }); } }}
          onOpenEpisode={(v) => { setSeason(shelfGroupOf(v, view)); picker.choose(request(v)); }}
        />
        <Segmented label="Episode layout" value={layout} onChange={setLayout} options={[{ id: "row", label: "Row", icon: <LayoutRow size={18} /> }, { id: "list", label: "List", icon: <LayoutList size={18} /> }]} />
      </div>
      <EpisodeShelf
        item={meta} layout={layout} episodes={episodes} numbers={view?.number} progress={map} runtime={meta.runtime}
        upNextId={next.kind !== "start" ? next.video?.id : undefined}
        onPlay={(v) => picker.play(request(v))} onSources={(v) => picker.choose(request(v))}
        menu={(v) => cardMenu(meta, episodeEntry(meta, v, map.get(v.id)), { episode: true })}
      />
      <SourcePicker picker={picker} />
    </section>
  );
}

function CollectionShelf({ collection, currentId }: { collection: { id: number; name: string }; currentId: string }) {
  const { data, isError } = useCollection(collection.id), items = useListable(data);
  if (isError || !items || items.length < 2) return null;
  return (
    <div className="detail-shelf">
      <Shelf title={collection.name} items={items} card={(item) => <div key={item.id} className="detail-collection-card" data-current={item.id === currentId || undefined}><PosterCard item={item} /></div>} />
    </div>
  );
}

function MoreLikeThisShelf({ type, id }: { type: ContentType; id: string }) {
  const { data, isError } = useRecommend(type, id), visible = useBrowseVisible(useListable(data));
  const items = useMemo(() => (visible ?? []).filter((m) => m.id !== id), [visible, id]);
  if (isError || !data || !items.length) return null;
  return <div className="detail-shelf"><Shelf title="More Like This" items={items} card={(item) => <PosterCard key={item.id} item={item} />} /></div>;
}
