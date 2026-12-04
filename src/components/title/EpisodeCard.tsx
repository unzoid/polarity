import { memo, useCallback, useRef, type MouseEvent } from "react";
import { useCardIntent } from "../../lib/ui";
import { episodeState, watchedFraction } from "../../lib/library";
import { airLabel, formatRemaining, shortRuntime } from "../../lib/format";
import { prefetchStreams } from "../../lib/net";
import type { EpisodeLayout, MetaPreview, Progress, Video } from "../../lib/types";
import { DownloadButton } from "../DownloadButton";
import { Check, Play, Sources } from "../icons";
import { StillPlaceholder } from "../StillPlaceholder";
import { IconButton, buttonClass } from "../ui/Button";
import { Tip } from "../ui/Tooltip";
import { CardArt, ProgressBar } from "./Card";
import { OverviewMore } from "./OverviewMore";

/**
 * One episode of a season (docs/ui-components.md U8): the still with its runtime or time left, watched mark,
 * progress and filler tag, then the kicker, title, synopsis and airdate; the sources and download buttons
 * float on it. `layout="list"` adds the number column. Used by `EpisodeShelf`; TV draws its own row (TvDetail), from the same `episodeState`.
 */
export const EpisodeCard = memo(function EpisodeCard({
  layout,
  video: v,
  progress: p,
  runtime,
  stillFallback,
  upNext,
  onPlay,
  onSources,
  menu,
  onContextMenu,
  slotIndex,
  item,
  number = v.episode,
}: {
  item?: MetaPreview;
  /** The number shown: the episode's place in an episode order when one is chosen; its own number otherwise. */
  number?: number;
  layout: EpisodeLayout;
  video: Video;
  progress?: Progress;
  runtime?: string;
  /** Shown dimmed when the episode has no still, or it doesn't load; the placeholder without it. */
  stillFallback?: string;
  upNext: boolean;
  onPlay: (v: Video) => void;
  onSources: (v: Video) => void;
  menu?: { onContextMenu: (e: MouseEvent<HTMLElement>) => void };
  /** Referentially stable context-menu callback taking `v`, avoiding per-card `{ onContextMenu }` allocations. */
  onContextMenu?: (v: Video, e: MouseEvent<HTMLElement>) => void;
  /** Position in the shelf for O(1) focus-window growth without DOM `querySelectorAll`. */
  slotIndex?: number;
}) {
  const { released, openable, fraction, watched, inProgress } = episodeState(v, p, watchedFraction());
  // Resting on an episode is intent to watch it — warm its sources.
  const intent = useCardIntent(() => openable && prefetchStreams("series", v.id), 150);

  const label = inProgress && p ? formatRemaining(p.position, p.duration) : shortRuntime(runtime);
  const episodeTitle = v.title?.trim() || `Episode ${number}`;
  // The check pops in when an episode becomes watched while you're looking (marked, or finished), never on mount.
  const wasWatched = useRef(watched);
  const checkIn = useRef(false);
  if (wasWatched.current !== watched) {
    checkIn.current = watched;
    wasWatched.current = watched;
  }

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
      // Settings → Browsing can hide stills and synopses of these (spoilers).
      data-unwatched={!watched}
      onContextMenu={hasContextMenu ? handleContextMenu : undefined}
    >
      <button className="card card-landscape episode-card-main" disabled={!openable} onClick={handlePlay} {...intent}>
        <div className="card-frame">
          <CardArt
            src={v.thumbnail}
            fallback={
              stillFallback ? (
                <span className="episode-still-fallback">
                  <CardArt src={stillFallback} fallback={<StillPlaceholder />} />
                </span>
              ) : (
                <StillPlaceholder />
              )
            }
          />
          <div className="card-art-scrim" />
          {layout === "list" && openable && (
            <span className="episode-still-play" aria-hidden>
              <Play size={18} fill="currentColor" />
            </span>
          )}
          {released && label && (
            <span className="episode-runtime t-callout">
              <Play size={13} fill="currentColor" /> {label}
            </span>
          )}
          {watched && (
            <span className="episode-watched" aria-label="Watched" data-animate={checkIn.current}>
              <Check size={12} strokeWidth={3} />
            </span>
          )}
          {inProgress && <ProgressBar fraction={fraction} />}
          {/* Filler / Recap: on the art, so it's the first thing you see when deciding to skip. */}
          {v.tag && <span className="episode-tag t-micro">{v.tag}</span>}
        </div>
        {layout === "list" && <span className="episode-number tabular">{number}</span>}
        <div className="episode-card-text">
          {layout === "list" ? (
            // The number column already says which episode it is.
            upNext && released ? <span className="t-micro episode-kicker">Up Next</span> : null
          ) : (
            <span className="t-micro episode-kicker">
              {upNext && released ? `Up Next · Episode ${number}` : `Episode ${number}`}
            </span>
          )}
          <span className="t-headline episode-card-title">
            {/* A phone's list has no number column: the number leads the title instead (detail.css). */}
            {layout === "list" && <span className="episode-title-num tabular">{number}. </span>}
            {episodeTitle}
          </span>
          {v.overview && <p className="t-callout episode-card-overview">{v.overview}</p>}
          <span className="t-caption faint tabular">
            {airLabel(v)}
            {Number(v.rating) > 0 && <span className="episode-rating">★ {v.rating}</span>}
          </span>
        </div>
      </button>
      {v.overview && <OverviewMore video={v} />}
      {openable && (
        <Tip content="Choose source" side="top">
          <IconButton
            variant="glass"
            className="episode-sources pressable"
            onClick={handleSources}
            label={`Sources for episode ${number}`}
          >
            <Sources size={15} />
          </IconButton>
        </Tip>
      )}
      {openable && item && <DownloadButton item={item} video={v} className={buttonClass("glass", true, "episode-download pressable")} size={16} />}
    </div>
  );
});
