import { useCallback, useEffect, useRef, useState } from "react";

export const STEP_SLOW_MS = 500;
const STEP_TAIL_MS = 300;

export function useStepping(paused: boolean, buffering: boolean) {
  const [stepping, setStepping] = useState(false);
  const [quiet, setQuiet] = useState(false);
  const [slow, setSlow] = useState(false);
  const tail = useRef<number | undefined>(undefined);
  useEffect(() => { if (!paused) setStepping(false); }, [paused]);
  useEffect(() => {
    setSlow(false);
    if (!buffering) return;
    const t = window.setTimeout(() => setSlow(true), STEP_SLOW_MS);
    return () => window.clearTimeout(t);
  }, [buffering]);
  useEffect(() => () => window.clearTimeout(tail.current), []);
  const begin = useCallback(() => { window.clearTimeout(tail.current); setStepping(true); setQuiet(true); }, []);
  const end = useCallback(() => { window.clearTimeout(tail.current); tail.current = window.setTimeout(() => setQuiet(false), STEP_TAIL_MS); }, []);
  const leave = useCallback(() => setStepping(false), []);
  return { stepping, begin, end, leave, spinner: buffering && (!quiet || slow) };
}
