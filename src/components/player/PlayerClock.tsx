import { formatTime } from "../../lib/format";
import { Tip } from "../ui/Tooltip";
import { frameAt } from "./frameStep";
import type { MediaLike } from "./mpvMedia";
import { useMediaTime } from "./useMediaTime";

export const TIME_DISPLAYS = ["remaining", "elapsed", "endsAt"] as const;
export type TimeDisplay = (typeof TIME_DISPLAYS)[number];

const clock = new Intl.DateTimeFormat(undefined, { hour: "numeric", minute: "2-digit" });
/** Clamp bogus/corrupt container durations so Date math can never throw RangeError during render. */
const MAX_ENDS_AT_SEC = 86_400 * 30;

function formatEndsAt(secondsLeft: number): string {
  if (!Number.isFinite(secondsLeft) || secondsLeft > MAX_ENDS_AT_SEC || secondsLeft < -MAX_ENDS_AT_SEC) return "Live";
  const target = Date.now() + Math.max(0, secondsLeft) * 1000;
  if (!Number.isFinite(target)) return "Live";
  try {
    return `Ends at ${clock.format(target)}`;
  } catch {
    return "Live";
  }
}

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
  const safeRate = Number.isFinite(rate) && rate > 0 ? rate : 1;
  const shown = useMediaTime(active ? media : null, (t) =>
    fps ? `${formatTime(t.current)} · Frame ${frameAt(t.current, fps)}`
    : display === "elapsed" ? `${formatTime(t.current)} / ${formatTime(t.duration)}`
    : display === "endsAt" ? Math.round((t.duration - t.current) / safeRate)
    : formatTime(t.duration - t.current),
  );
  const text = typeof shown !== "number" ? shown : formatEndsAt(shown);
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
