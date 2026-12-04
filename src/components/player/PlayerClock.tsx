import { formatTime } from "../../lib/format";
import { Tip } from "../ui/Tooltip";
import { frameAt } from "./frameStep";
import type { MediaLike } from "./mpvMedia";
import { useMediaTime } from "./useMediaTime";

export const TIME_DISPLAYS = ["remaining", "elapsed", "endsAt"] as const;
export type TimeDisplay = (typeof TIME_DISPLAYS)[number];

const clock = new Intl.DateTimeFormat(undefined, { hour: "numeric", minute: "2-digit" });

export function PlayerClock({
  media, display, rate, onCycle, fps = null, active = true,
}: {
  media: MediaLike | null;
  display: TimeDisplay;
  rate: number;
  onCycle: () => void;
  fps?: number | null;
  active?: boolean;
}) {
  const shown = useMediaTime(active ? media : null, (t) =>
    fps ? `${formatTime(t.current)} · Frame ${frameAt(t.current, fps)}`
    : display === "elapsed" ? `${formatTime(t.current)} / ${formatTime(t.duration)}`
    : display === "endsAt" ? Math.round((t.duration - t.current) / (rate || 1))
    : formatTime(t.duration - t.current),
  );
  const text = typeof shown !== "number" ? shown : Number.isFinite(shown) ? `Ends at ${clock.format(Date.now() + shown * 1000)}` : "Live";
  return (
    <Tip content="Change what the clock shows" side="top">
      <button className="player-remaining tabular" onClick={onCycle} aria-label={`${text}. Change what the clock shows`}>{text}</button>
    </Tip>
  );
}

export function FrameLabel({ media, fps }: { media: MediaLike | null; fps: number }) {
  const frame = useMediaTime(media, (t) => frameAt(t.current, fps));
  return <div className="player-frame-label tabular" aria-hidden="true">Frame {frame}</div>;
}
