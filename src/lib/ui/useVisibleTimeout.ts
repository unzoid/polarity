import { useEffect, useRef } from "react";

export function useVisibleTimeout(active: boolean, ms: number, onExpire: () => void, { paused = false, resetKey }: { paused?: boolean; resetKey?: unknown } = {}) {
  const cbRef = useRef(onExpire);
  cbRef.current = onExpire;
  const remainingRef = useRef(ms);
  const startedAtRef = useRef<number | null>(null);
  const keyRef = useRef(resetKey);

  if (keyRef.current !== resetKey) {
    keyRef.current = resetKey;
    remainingRef.current = ms;
    startedAtRef.current = null;
  }

  useEffect(() => {
    if (!active) {
      remainingRef.current = ms;
      startedAtRef.current = null;
      return;
    }
    let timer: ReturnType<typeof setTimeout> | null = null;
    const clear = () => {
      if (timer !== null) { clearTimeout(timer); timer = null; }
      if (startedAtRef.current !== null) {
        remainingRef.current = Math.max(0, remainingRef.current - (Date.now() - startedAtRef.current));
        startedAtRef.current = null;
      }
    };
    const start = () => {
      if (paused || (typeof document !== "undefined" && document.hidden) || timer !== null) return;
      if (remainingRef.current <= 0) return cbRef.current();
      startedAtRef.current = Date.now();
      timer = setTimeout(() => {
        timer = null;
        startedAtRef.current = null;
        remainingRef.current = 0;
        cbRef.current();
      }, remainingRef.current);
    };
    const onVisibility = () => (document.hidden ? clear() : start());
    start();
    document.addEventListener("visibilitychange", onVisibility);
    return () => { clear(); document.removeEventListener("visibilitychange", onVisibility); };
  }, [active, ms, paused, resetKey]);
}
