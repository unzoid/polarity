import { useRef, type KeyboardEvent } from "react";
import { useEpisodeRatings } from "../components/title/EpisodeRatings";
import { EpisodeRatingsViews } from "../components/title/EpisodeRatingsViews";
import { useClamped } from "../lib/ui";
import type { Video } from "../lib/types";
import { glideScroll, glideTarget } from "./follow";
import { useFocusTrap } from "./shell";

/** Short synopses can never overflow 2 lines at TV episode-row width; skip DOM clamping & ResizeObserver for them. */
const MIN_CLAMP_CHARS = 95;
export function TvOverviewMore({ episode, text, onMore }: { episode: number; text?: string; onMore: () => void }) {
  if (!text || text.length < MIN_CLAMP_CHARS) return null;
  return <TvOverviewMoreMeasured episode={episode} text={text} onMore={onMore} />;
}

function TvOverviewMoreMeasured({ episode, text, onMore }: { episode: number; text: string; onMore: () => void }) {
  const ref = useRef<HTMLButtonElement>(null);
  const clamped = useClamped(() => ref.current?.closest(".tv-episode")?.querySelector<HTMLElement>(".tv-episode-overview") ?? null, text);
  return (
    <button ref={ref} className="tv-episode-more" hidden={!clamped} onClick={onMore} aria-label={`More about episode ${episode}`}>
      More
    </button>
  );
}

export function readOn(e: KeyboardEvent<HTMLElement>) {
  if (e.target !== e.currentTarget || (e.key !== "ArrowDown" && e.key !== "ArrowUp")) return;
  const el = e.currentTarget;
  const down = e.key === "ArrowDown";
  if (down ? el.scrollTop + el.clientHeight >= el.scrollHeight - 4 : el.scrollTop <= 0) return;
  e.preventDefault();
  glideScroll(el, "y", (glideTarget(el, "y") ?? el.scrollTop) + (down ? 1 : -1) * el.clientHeight * 0.4);
}

export function TvTextPanel({ heading, sub, text }: { heading: string; sub?: string; text: string }) {
  const ref = useRef<HTMLDivElement>(null);
  useFocusTrap(ref);
  return (
    <div className="tv-panel tv-sources tv-text" ref={ref} tabIndex={-1} data-nav-scope role="dialog" aria-label={heading}>
      <header className="tv-sources-head">
        <h2 className="tv-heading">{heading}</h2>
        {sub && <p className="tv-sources-sub">{sub}</p>}
      </header>
      <div className="tv-scroll tv-sources-list tv-text-body" data-nav-scroll tabIndex={0} data-nav-default onKeyDown={readOn}>
        <p>{text}</p>
      </div>
    </div>
  );
}

export const useHasEpisodeRatings = (videos: readonly Video[]) => useEpisodeRatings(videos) !== null;

export function TvRatingsPanel({ title, videos, onOpen }: { title: string; videos: readonly Video[]; onOpen: (v: Video) => void }) {
  const ref = useRef<HTMLDivElement>(null);
  useFocusTrap(ref);
  const grid = useEpisodeRatings(videos);
  return (
    <div className="tv-panel tv-sources tv-ratings" ref={ref} tabIndex={-1} data-nav-scope role="dialog" aria-label="Episode Ratings">
      <header className="tv-sources-head">
        <h2 className="tv-heading">Episode Ratings</h2>
        <p className="tv-sources-sub">{title}</p>
      </header>
      <div className="tv-ratings-body">{grid && <EpisodeRatingsViews grid={grid} onOpen={onOpen} tv />}</div>
    </div>
  );
}
