import { useEffect, useState } from "react";

export const TOGETHER_BUDGET = 2500;

export function useReadyTogether(settled: boolean, key: string, budget = TOGETHER_BUDGET) {
  const [shown, setShown] = useState<string>();
  const [late, setLate] = useState<string>();
  const ready = settled || late === key || shown === key;
  useEffect(() => {
    if (ready) return;
    const timer = setTimeout(() => setLate(key), budget);
    return () => clearTimeout(timer);
  }, [ready, key, budget]);
  useEffect(() => { if (ready && shown !== key) setShown(key); }, [ready, key, shown]);
  return ready;
}
