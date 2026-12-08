import { AnimatePresence, animate, motion, useReducedMotion } from "motion/react";
import { useEffect, useRef, useState, type ReactNode, type Ref } from "react";
import { useT } from "../../lib/i18n";
import { Volume, VolumeMuted } from "../icons";
import type { MediaLike } from "./mpvMedia";
import { VideoBackdrop } from "./VideoBackdrop";

const LINGER_MS = 1500;
const LEVEL = { type: "spring", duration: 0.35, bounce: 0 } as const;
const PRESENCE = { type: "spring", duration: 0.4, bounce: 0.15 } as const;

export type VolumePing = { n: number; dir: "up" | "down" | "mute" };

export function useHoldLinger(held: boolean) {
  const [shown, setShown] = useState(false);
  const wasHeld = useRef(held);
  useEffect(() => {
    const was = wasHeld.current;
    wasHeld.current = held;
    if (!was || held) return;
    setShown(true);
    const t = setTimeout(() => setShown(false), LINGER_MS);
    return () => clearTimeout(t);
  }, [held]);
  return [shown || held, setShown] as const;
}

export function LevelHud({
  visible, side, label, fill, media, icon, pillRef,
}: {
  visible: boolean; side: "left" | "right"; label: string; fill: number; media: MediaLike | null; icon: ReactNode; pillRef?: Ref<HTMLDivElement>;
}) {
  const reduce = useReducedMotion();
  const fromX = side === "left" ? -24 : 24;
  return (
    <AnimatePresence>
      {visible && (
        <motion.div
          className="volume-hud" data-side={side} role="status" aria-label={label}
          initial={reduce ? { opacity: 0 } : { opacity: 0, x: fromX, scale: 0.94 }}
          animate={reduce ? { opacity: 1 } : { opacity: 1, x: 0, scale: 1 }}
          exit={reduce ? { opacity: 0 } : { opacity: 0, x: fromX, scale: 0.94, transition: { duration: 0.2, ease: [0.23, 1, 0.32, 1] } }}
          transition={PRESENCE}
        >
          <div ref={pillRef} className="volume-hud-pill">
            <VideoBackdrop media={media} className="volume-hud-backdrop" crop />
            <motion.div className="volume-hud-fill" initial={false} animate={{ scaleY: fill }} transition={reduce ? { duration: 0 } : LEVEL} />
            {icon}
          </div>
        </motion.div>
      )}
    </AnimatePresence>
  );
}

export function VolumeHud({
  volume, max = 1, muted, ping, media, side = "left", held = false,
}: {
  volume: number; max?: number; muted: boolean; ping: VolumePing; media: MediaLike | null; side?: "left" | "right"; held?: boolean;
}) {
  const t = useT();
  const reduce = useReducedMotion();
  const [visible, setVisible] = useHoldLinger(held);
  const pill = useRef<HTMLDivElement | null>(null);
  const last = useRef({ n: ping.n, volume });
  const current = useRef({ volume, reduce, max });
  current.current = { volume, reduce, max };

  useEffect(() => {
    if (ping.n === last.current.n) return;
    const { volume, reduce, max } = current.current;
    const before = last.current.volume;
    last.current = { n: ping.n, volume };
    setVisible(true);
    const t = setTimeout(() => setVisible(false), LINGER_MS);
    const pinned = (ping.dir === "up" && before >= max && volume >= max) || (ping.dir === "down" && before <= 0 && volume <= 0);
    let frame = 0;
    if (pinned && !reduce) {
      const stretch = () => {
        const el = pill.current;
        if (!el) return;
        el.style.transformOrigin = ping.dir === "up" ? "bottom" : "top";
        void animate(el, { scaleY: [1, 1.06, 1], scaleX: [1, 0.94, 1] }, { duration: 0.45, ease: [0.23, 1, 0.32, 1], times: [0, 0.3, 1] });
      };
      if (pill.current) stretch();
      else frame = requestAnimationFrame(stretch);
    }
    return () => { clearTimeout(t); cancelAnimationFrame(frame); };
  }, [ping, setVisible]);

  const level = muted ? 0 : volume, fill = level / max, Icon = level === 0 ? VolumeMuted : Volume;
  return (
    <LevelHud
      visible={visible} side={side} label={muted ? t("player.hud.muted") : t("player.hud.volumePercent", { percent: Math.round(volume * 100) })}
      fill={fill} media={media} pillRef={pill}
      icon={<Icon className="volume-hud-icon" data-covered={fill > 0.2} size="1.5rem" />}
    />
  );
}
