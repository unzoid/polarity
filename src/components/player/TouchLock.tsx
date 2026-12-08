import { useCallback, useEffect, useRef, useState } from "react";
import { useT } from "../../lib/i18n";
import { useDismiss } from "../../lib/ui/dismiss";
import { Unlock } from "../icons";
import { Button } from "../ui/Button";

export const LOCK_CHIP_MS = 3000;

export function useTouchLock(available: boolean) {
  const [locked, setLocked] = useState(false);
  useEffect(() => { if (!available) setLocked(false); }, [available]);
  return {
    available,
    locked: available && locked,
    lock: useCallback(() => setLocked(true), []),
    unlock: useCallback(() => setLocked(false), []),
  };
}

const swallow = (e: React.SyntheticEvent) => e.stopPropagation();

export function TouchLockLayer({ onUnlock }: { onUnlock: () => void }) {
  const t = useT();
  const [chip, setChip] = useState(false);
  const timer = useRef<number>(undefined);
  const show = useCallback(() => {
    setChip(true);
    window.clearTimeout(timer.current);
    timer.current = window.setTimeout(() => setChip(false), LOCK_CHIP_MS);
  }, []);
  useEffect(() => () => window.clearTimeout(timer.current), []);
  useDismiss(true, show);

  return (
    <div
      className="player-lock"
      aria-label={t("player.touchLock.screenLockedAria")}
      role="group"
      onPointerDown={swallow} onPointerMove={swallow} onPointerUp={swallow} onDoubleClick={swallow} onWheel={swallow}
      onContextMenu={(e) => { e.preventDefault(); e.stopPropagation(); }}
      onClick={(e) => { e.stopPropagation(); show(); }}
    >
      {chip && (
        <Button variant="glass" size="sm" className="player-lock-chip" onClick={(e: React.MouseEvent) => { e.stopPropagation(); onUnlock(); }}>
          <Unlock size={18} aria-hidden /> {t("profile.lock.unlock")}
        </Button>
      )}
    </div>
  );
}
