import { memo, useCallback, useRef, type MouseEvent } from "react";
import { airLabel, formatRemaining, shortRuntime } from "../../lib/format";
import { useT } from "../../lib/i18n";
import { episodeState, watchedFraction } from "../../lib/library";
import { prefetchStreams } from "../../lib/net";
import type { EpisodeLayout, MetaPreview, Progress, Video } from "../../lib/types";
import { useCardIntent } from "../../lib/ui";
import { DownloadButton } from "../DownloadButton";
import { Check, Play, Sources } from "../icons";
import { StillPlaceholder } from "../StillPlaceholder";
import { IconButton, buttonClass } from "../ui/Button";
import { Tip } from "../ui/Tooltip";
import { CardArt, ProgressBar } from "./Card";
import { OverviewMore } from "./OverviewMore";

/** One episode card/row in `EpisodeShelf`. */
export const EpisodeCard = memo(function EpisodeCard({
  layout, video: v, progress: p, runtime, stillFallback, upNext, onPlay, onSources, menu, onContextMenu, slotIndex, item, number = v.episode,
}: {
  item?: MetaPreview; number?: number; layout: EpisodeLayout; video: Video; progress?: Progress; runtime?: string;
  stillFallback?: string; upNext: boolean; onPlay: (v: Video) => void; onSources: (v: Video) => void;
  menu?: { onContextMenu: (e: MouseEvent<HTMLElement>) => void };
  onContextMenu?: (v: Video, e: MouseEvent<HTMLElement>) => void;
  slotIndex?: number;
}) {
  const t = useT();
  const { released, openable, fraction, watched, inProgress } = episodeState(v, p, watchedFraction());
  const intent = useCardIntent(() => openable && prefetchStreams("series", v.id), 150);
  const label = inProgress && p ? formatRemaining(p.position, p.duration) : shortRuntime(runtime);
  const wasWatched = useRef(watched), checkIn = useRef(false);
  if (wasWatched.current !== watched) { checkIn.current = watched; wasWatched.current = watched; }

  const handlePlay = useCallback(() => onPlay(v), [onPlay, v]);
  const handleSources = useCallback(() => onSources(v), [onSources, v]);
  const handleContextMenu = useCallback(
    (e: MouseEvent<HTMLElement>) => {
      if (onContextMenu) onContextMenu(v, e);
      else menu?.onContextMenu(e);
    },
    [onContextMenu, menu, v],
  );
  const hasContextMenu = !!onContextMenu || !!menu;

  return (
    <div
      className="episode-card"
      data-layout={layout}
      data-video={v.id}
      data-slot={slotIndex}
      data-up-next={upNext}
      data-unreleased={!released}
      data-unwatched={!watched}
      onContextMenu={hasContextMenu ? handleContextMenu : undefined}
    >
      <button className="card card-landscape episode-card-main" disabled={!openable} onClick={handlePlay} {...intent}>
        <div className="card-frame">
          <CardArt src={v.thumbnail} fallback={stillFallback ? <span className="episode-still-fallback"><CardArt src={stillFallback} fallback={<StillPlaceholder />} /></span> : <StillPlaceholder />} />
          <div className="card-art-scrim" />
          {layout === "list" && openable && <span className="episode-still-play" aria-hidden><Play size={18} fill="currentColor" /></span>}
          {released && label && <span className="episode-runtime t-callout"><Play size={13} fill="currentColor" /> {label}</span>}
          {watched && <span className="episode-watched" aria-label={t("detail.episode.watched")} data-animate={checkIn.current}><Check size={12} strokeWidth={3} /></span>}
          {inProgress && <ProgressBar fraction={fraction} />}
          {v.tag && <span className="episode-tag t-micro">{v.tag}</span>}
        </div>
        {layout === "list" && <span className="episode-number tabular">{number}</span>}
        <div className="episode-card-text">
          {layout === "list"
            ? (upNext && released ? <span className="t-micro episode-kicker">{t("browse.continue.upNext")}</span> : null)
            : <span className="t-micro episode-kicker">{upNext && released ? t("detail.episode.upNext", { episode: number }) : t("media.episodeNumber", { episode: number })}</span>}
          <span className="t-headline episode-card-title">{layout === "list" && <span className="episode-title-num tabular">{number}. </span>}{v.title?.trim() || t("media.episodeNumber", { episode: number })}</span>
          {v.overview && <p className="t-callout episode-card-overview">{v.overview}</p>}
          <span className="t-caption faint tabular">{airLabel(v)}{Number(v.rating) > 0 && <span className="episode-rating">★ {v.rating}</span>}</span>
        </div>
      </button>
      {v.overview && <OverviewMore video={v} />}
      {openable && <Tip content={t("detail.chooseSource")} side="top"><IconButton variant="glass" className="episode-sources pressable" onClick={handleSources} label={t("detail.episode.sourcesFor", { episode: number })}><Sources size={15} /></IconButton></Tip>}
      {openable && item && <DownloadButton item={item} video={v} className={buttonClass("glass", true, "episode-download pressable")} size={16} />}
    </div>
  );
});
