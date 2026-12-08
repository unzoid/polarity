import { formatTime } from "../../lib/format";
import { t, useT } from "../../lib/i18n";
import { formatDate } from "../../lib/i18n/format";
import { Tip } from "../ui/Tooltip";
import { frameAt } from "./frameStep";
import type { MediaLike } from "./mpvMedia";
import { useMediaTime } from "./useMediaTime";

export const TIME_DISPLAYS = ["remaining", "elapsed", "endsAt"] as const;
export type TimeDisplay = (typeof TIME_DISPLAYS)[number];

/** Clamp bogus/corrupt container durations so Date math can never throw RangeError during render. */
const MAX_ENDS_AT_SEC = 86_400 * 30;

function formatEndsAt(secondsLeft: number): string {
  if (!Number.isFinite(secondsLeft) || secondsLeft > MAX_ENDS_AT_SEC || secondsLeft < -MAX_ENDS_AT_SEC) return t("player.live");
  const target = Date.now() + Math.max(0, secondsLeft) * 1000;
  if (!Number.isFinite(target)) return t("player.live");
  try {
    return t("player.endsAt", { time: formatDate(target, { hour: "numeric", minute: "2-digit" }) });
  } catch {
    return t("player.live");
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
  const tr = useT();
  const safeRate = Number.isFinite(rate) && rate > 0 ? rate : 1;
  const shown = useMediaTime(active ? media : null, (m) =>
    fps ? tr("player.clock.timeWithFrame", { frame: frameAt(m.current, fps), time: formatTime(m.current) })
    : display === "elapsed" ? `${formatTime(m.current)} / ${formatTime(m.duration)}`
    : display === "endsAt" ? Math.round((m.duration - m.current) / safeRate)
    : formatTime(m.duration - m.current),
  );
  const text = typeof shown !== "number" ? shown : formatEndsAt(shown);
  const tip = tr("player.clock.cycleTip");
  return (
    <Tip content={tip} side="top">
      <button className="player-remaining tabular" onClick={onCycle} aria-label={tr("player.clock.cycleAria", { text })}>{text}</button>
    </Tip>
  );
}

export function FrameLabel({ media, fps }: { media: MediaLike | null; fps: number }) {
  const tr = useT();
  const frame = useMediaTime(media, (m) => frameAt(m.current, fps));
  return <div className="player-frame-label tabular" aria-hidden="true">{tr("player.clock.frameLabel", { frame })}</div>;
}
