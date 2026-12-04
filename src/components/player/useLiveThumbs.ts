import { useEffect, useMemo, useState } from "react";
import { api } from "../../lib/api";
import { createLiveThumbController, type LivePreviewProvider } from "../../lib/playback";

let availabilityPromise: Promise<boolean> | null = null;
let cachedAvailability: boolean | null = null;

export function useThumbsAvailable(): boolean {
  const [available, setAvailable] = useState<boolean>(cachedAvailability ?? false);
  useEffect(() => {
    if (cachedAvailability !== null) { setAvailable(cachedAvailability); return; }
    let alive = true;
    availabilityPromise ??= api.mpvThumbsAvailable().then((ok) => (cachedAvailability = ok));
    void availabilityPromise.then((ok) => { if (alive) setAvailable(ok); });
    return () => { alive = false; };
  }, []);
  return available;
}

export function useLiveThumbs({ enabled, durationS, sessionKey }: { enabled: boolean; durationS: number; sessionKey: string }): LivePreviewProvider | null {
  const available = useThumbsAvailable();
  const active = enabled && available && Number.isFinite(durationS) && durationS > 0;
  const controller = useMemo(
    () => (active ? createLiveThumbController({ durationS, fetchThumb: (t, d) => api.mpvThumb(t, d) }) : null),
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [active, durationS, sessionKey],
  );
  useEffect(() => () => controller?.dispose(), [controller]);
  return controller;
}
