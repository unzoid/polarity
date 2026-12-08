import { memo, useRef, useState } from "react";
import { episodeCode } from "../../lib/format";
import { useT } from "../../lib/i18n";
import { useClamped } from "../../lib/ui";
import type { Video } from "../../lib/types";
import { Sheet } from "../Sheet";

/** Synopses shorter than this can never wrap past 3 lines on an episode card; skip DOM scrollHeight probes. */
const MIN_CLAMP_CHARS = 90;

/**
 * Under an episode card (EpisodeCard): "More" when its synopsis (`.episode-card-overview` in the same card) is cut
 * off, opening the whole text in a sheet. Hidden otherwise, and while Settings → Browsing hides the synopsis of an
 * episode not watched yet. The sheet is only built once asked for.
 */
export const OverviewMore = memo(function OverviewMore({ video: v }: { video: Video }) {
  if (!v.overview || v.overview.length <= MIN_CLAMP_CHARS) return null;
  return <OverviewMoreMeasured video={v} />;
});

function OverviewMoreMeasured({ video: v }: { video: Video }) {
  const t = useT();
  const ref = useRef<HTMLButtonElement>(null);
  const clamped = useClamped(
    () => ref.current?.closest(".episode-card")?.querySelector<HTMLElement>(".episode-card-overview") ?? null,
    v.overview,
  );
  const [open, setOpen] = useState(false);
  const [asked, setAsked] = useState(false);
  return (
    <>
      <button
        ref={ref}
        type="button"
        className="overview-more t-callout"
        hidden={!clamped}
        onClick={() => {
          setAsked(true);
          setOpen(true);
        }}
        aria-label={t("detail.episode.moreAbout", { episode: v.episode })}
      >
        {t("detail.more")}
      </button>
      {asked && (
        // The sheet sits in the card's React tree: a right-click in it isn't the card's.
        <div className="overview-more-layer" onContextMenu={(e) => e.stopPropagation()}>
          <Sheet open={open} onClose={() => setOpen(false)} title={v.title || t("media.episodeNumber", { episode: v.episode })} subtitle={episodeCode(v.season, v.episode)}>
            <p className="overview-more-text">{v.overview}</p>
          </Sheet>
        </div>
      )}
    </>
  );
}
