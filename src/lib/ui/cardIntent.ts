import { useEffect, useMemo, useRef } from "react";

/**
 * Warms what a card opens once the pointer or focus has rested on it for `delay` ms (docs/ui-components.md
 * U1), or immediately on pointer-down so quick clicks without hovering still get a head start.
 * Leaving first cancels it, and so does unmounting.
 */
export function useCardIntent(warm: () => void, delay: number) {
  const timer = useRef<number>(undefined);
  const warmed = useRef(false);
  const warmRef = useRef(warm);
  warmRef.current = warm;
  const delayRef = useRef(delay);
  delayRef.current = delay;
  useEffect(() => () => window.clearTimeout(timer.current), []);
  return useMemo(() => {
    const fire = () => {
      window.clearTimeout(timer.current);
      if (warmed.current) return;
      warmed.current = true;
      warmRef.current();
    };
    const start = () => {
      warmed.current = false;
      window.clearTimeout(timer.current);
      timer.current = window.setTimeout(fire, delayRef.current);
    };
    const cancel = () => {
      warmed.current = false;
      window.clearTimeout(timer.current);
    };
    const onPointerDown = (e: { pointerType?: string }) => {
      // Touch pointerdowns often start a scroll/fling; only pre-warm immediately for mouse/pen clicks.
      if (e.pointerType !== "touch") fire();
    };
    return { onPointerEnter: start, onPointerLeave: cancel, onPointerDown, onFocus: start, onBlur: cancel };
  }, []);
}
