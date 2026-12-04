import { useEffect, useRef } from "react";

export function useCardIntent(warm: () => void, delay: number) {
  const timer = useRef<number>(undefined);
  const warmed = useRef(false);
  const warmRef = useRef(warm);
  warmRef.current = warm;
  useEffect(() => () => window.clearTimeout(timer.current), []);
  const fire = () => {
    window.clearTimeout(timer.current);
    if (warmed.current) return;
    warmed.current = true;
    warmRef.current();
  };
  const start = () => { warmed.current = false; window.clearTimeout(timer.current); timer.current = window.setTimeout(fire, delay); };
  const cancel = () => { warmed.current = false; window.clearTimeout(timer.current); };
  const onPointerDown = (e: { pointerType?: string }) => { if (e.pointerType !== "touch") fire(); };
  return { onPointerEnter: start, onPointerLeave: cancel, onPointerDown, onFocus: start, onBlur: cancel };
}
