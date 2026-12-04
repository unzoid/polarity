import { useEffect, useMemo, useState } from "react";
import {
  cleanDescription, countdown, FORMAT_LABEL, franchiseSummary, heroSubtitle, SEASON_LABEL, STATUS_LABEL,
  untilAiring, upNextLabel, useAnimeScore, type Anime, type AnimeCard, type FranchisePart,
} from "../../lib/anime";
import { joinFacts } from "../../lib/format";
import { usePref } from "../../lib/settings";
import { useArtGate, useReadyTogether } from "../../lib/ui";
import type { BackdropTrailerHandle } from "../BackdropTrailer";
import { Star } from "../icons";
import { TrailerMuteButton } from "../shared/title/ClassicDetailShell";
import { animeHeroPlayRequest, animeUnavailableText } from "../shared/title/titleModel";
import { HeroSkeleton } from "../title/HeroSkeleton";
import { HiddenTitleNote, HideTitleButton } from "../title/HiddenTitleControls";
import { SimklPanel } from "../title/SimklPanel";
import { SourcePicker, useSourcePicker } from "../title/SourcePicker";
import { TitleActions } from "../title/TitleActions";
import { FormatBadges } from "../title/TitleDetails";
import { TitleHeading, useHeadingReady } from "../title/TitleHeading";
import { TraktNotSent } from "../title/TraktRating";
import { openTrailer } from "../Trailer";
import { Skeleton } from "../ui/Skeleton";
import { AnimeSeriesPick } from "./AnimeSeriesPick";
import { useAnimePlayback } from "./useAnimePlayback";

export interface HeroFranchise { parts: FranchisePart[]; play: AnimeCard; following?: AnimeCard; }

/** Top of an anime's classic page: logo/name, facts, airing time, description, and Play actions. */
export function AnimeHero({
  item, facts = item, anime, logo, logos, logoPending, background, fallbacks, name, onImdb, onSheet, trailer, franchise, pickInTabs = !!franchise,
}: {
  item: AnimeCard; facts?: AnimeCard; anime?: Anime; logo?: string; logos?: string[]; logoPending?: boolean;
  background?: string; fallbacks?: string[]; name: string; onImdb?: (id: string | null | undefined) => void;
  onSheet?: (open: boolean) => void; trailer?: BackdropTrailerHandle; franchise?: HeroFranchise; pickInTabs?: boolean;
}) {
  const playing = franchise?.play ?? anime ?? item;
  const first = useAnimePlayback(playing), after = useAnimePlayback(franchise?.following ?? playing);
  const pb = franchise?.following && first.next.finished ? after : first;
  const summary = useMemo(() => franchise && franchiseSummary(franchise.parts), [franchise]);
  useEffect(() => onImdb?.(pb.loading ? undefined : (pb.metaId ?? null)), [onImdb, pb.loading, pb.metaId]);
  const picker = useSourcePicker(onSheet);
  const animeTitles = usePref("animeTitles");

  const target = pb.isMovie ? pb.metaId : pb.next.ep?.video?.id;
  const request = animeHeroPlayRequest(pb, name), unavailable = animeUnavailableText(pb, target);
  const [noLogo, setNoLogo] = useState<string>();
  const subtitle = heroSubtitle(item.title, animeTitles, !!logo && noLogo !== logo);
  const score = useAnimeScore()(item.averageScore);
  const studio = anime?.studios.edges.find((e) => e.isMain && e.node.isAnimationStudio)?.node.name;
  const next = summary ? summary.airing : item.nextAiringEpisode;
  const factsLine = summary
    ? [summary.years, summary.parts, summary.status, studio]
    : [facts.format && FORMAT_LABEL[facts.format], facts.season && facts.seasonYear ? `${SEASON_LABEL[facts.season]} ${facts.seasonYear}` : facts.seasonYear, facts.format === "MOVIE" ? facts.duration && `${facts.duration} min` : facts.episodes && `${facts.episodes} episodes`, facts.status && STATUS_LABEL[facts.status], studio];
  const paragraphs = cleanDescription(anime?.description);
  const gate = useArtGate(background, fallbacks);
  const heading = useHeadingReady({ logo, logos, backdrop: background, look: "detail", pending: logoPending });
  const ready = useReadyTogether(!!anime && !pb.loading && gate["data-art"] === "ready" && heading.ready, String(item.id));

  return (
    <section className="detail-hero anime-hero" {...gate} data-ready={ready}>
      <div className="detail-hero-main">
        {!ready && <HeroSkeleton />}
        <TitleHeading name={name} logo={logo} logos={logos} backdrop={background} look="detail" pending={logoPending} onLogoFail={() => setNoLogo(logo)} onSettled={heading.onSettled} />
        {subtitle && <p className="anime-native t-callout">{subtitle}</p>}
        <p className="detail-facts anime-meta-line t-callout tabular">
          {score && <span className="anime-score" title="AniList score"><Star size={13} /> {score}</span>}
          {joinFacts(factsLine)}
          {target && <FormatBadges type={pb.isMovie ? "movie" : "series"} videoId={target} />}
        </p>
        {next && (
          <p className="anime-next t-callout tabular" title={new Date(next.airingAt * 1000).toLocaleString()}>
            <span className="anime-next-ep">{summary?.airing ? `${summary.airing.label} · ` : ""}Episode {next.episode}</span>{" "}
            {new Date(next.airingAt * 1000).toLocaleDateString(undefined, { weekday: "long", hour: "numeric", minute: "2-digit" })} · in {countdown(untilAiring(next.airingAt))}
          </p>
        )}
        {item.genres?.length ? <p className="anime-genres t-caption">{item.genres.join("  ·  ")}</p> : null}
        {anime ? (
          paragraphs[0] && <p className="detail-description t-callout">{paragraphs[0]}</p>
        ) : (
          <div className="detail-description detail-description-loading" aria-label="Loading">
            <Skeleton shape="line" width="100%" /><Skeleton shape="line" width="92%" /><Skeleton shape="line" width="64%" />
          </div>
        )}
        <TitleActions
          request={request} picker={picker} label={upNextLabel(pb.next, pb.isMovie)} resume={!!pb.next.resumeAt}
          playTitle={unavailable} loading={!unavailable && (pb.loading || pb.metaLoading || !anime)}
          onTrailer={anime?.trailer?.site === "youtube" ? () => openTrailer({ name, imdbId: pb.metaId?.startsWith("tt") ? pb.metaId : undefined, ytId: anime.trailer!.id, ytFrom: "AniList" }) : undefined}
          item={pb.meta} playlist={!!pb.meta} download={!!pb.meta && pb.isMovie} more={pb.meta && <HideTitleButton item={pb.meta} />}
        >
          <TrailerMuteButton trailer={trailer} />
        </TitleActions>
        {pb.meta && <HiddenTitleNote item={pb.meta} />}
        {(unavailable || (pb.pickable && !pickInTabs)) && (
          <p className="anime-unavailable t-caption">{unavailable}{pb.pickable && !pickInTabs && <AnimeSeriesPick anime={item} isMovie={pb.isMovie} current={pb.metaId} mal={pb.malId} kitsu={pb.kitsu} />}</p>
        )}
        <TraktNotSent id={pb.metaId} />
        {pb.metaId && <SimklPanel item={{ id: pb.metaId, type: pb.isMovie ? "movie" : "series" }} />}
      </div>
      <SourcePicker picker={picker} />
    </section>
  );
}
