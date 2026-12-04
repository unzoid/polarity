import { useCallback, useEffect, useRef, useState } from "react";

export const HOLD_MS = 450;
const HOLD_SLOP = 12;

export function useHoldSpeed(enabled: boolean, playing: boolean, onActivate?: () => void) {
  const [held, setHeld] = useState(false);
  const heldNow = useRef(false);
  const press = useRef<{ id: number; x: number; y: number } | null>(null);
  const timer = useRef<number>(undefined);
  const justHeld = useRef(false);
  const live = useRef({ enabled, playing, onActivate });
  live.current = { enabled, playing, onActivate };

  const hold = useCallback((on: boolean) => {
    heldNow.current = on;
    setHeld(on);
    if (on) live.current.onActivate?.();
  }, []);
  const release = useCallback(() => {
    window.clearTimeout(timer.current);
    press.current = null;
    if (!heldNow.current) return;
    justHeld.current = true;
    hold(false);
  }, [hold]);

  useEffect(() => { if (!enabled || !playing) release(); }, [enabled, playing, release]);
  useEffect(() => () => window.clearTimeout(timer.current), []);

  return {
    held,
    handlers: {
      onPointerDown: (e: React.PointerEvent) => {
        justHeld.current = false;
        if (press.current || (e.pointerType === "mouse" && e.button !== 0)) return release();
        if (!live.current.enabled || !live.current.playing) return;
        press.current = { id: e.pointerId, x: e.clientX, y: e.clientY };
        timer.current = window.setTimeout(() => { if (press.current && live.current.enabled && live.current.playing) hold(true); }, HOLD_MS);
      },
      onPointerMove: (e: React.PointerEvent) => {
        const p = press.current;
        if (heldNow.current || p?.id !== e.pointerId || Math.hypot(e.clientX - p.x, e.clientY - p.y) <= HOLD_SLOP) return;
        window.clearTimeout(timer.current);
        press.current = null;
      },
      onPointerUp: release,
      onPointerCancel: release,
      onPointerLeave: release,
    },
    swallowClick: () => { const was = justHeld.current; justHeld.current = false; return was; },
  };
}
