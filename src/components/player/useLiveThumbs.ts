import { useEffect, useMemo, useState } from "react";
import { api } from "../../lib/api";
import { createLiveThumbController, type LivePreviewProvider } from "../../lib/playback";

let availabilityPromise: Promise<boolean> | null = null;
let cachedAvailability: boolean | null = null;

/** Cached probe of whether this device has an `mpv` executable for keyless scrub thumbnails. */
export function useThumbsAvailable(): boolean {
  const [available, setAvailable] = useState<boolean>(cachedAvailability ?? false);
  useEffect(() => {
    if (cachedAvailability !== null) {
      setAvailable(cachedAvailability);
      return;
    }
    let alive = true;
    availabilityPromise ??= api.mpvThumbsAvailable().then((ok) => {
      cachedAvailability = ok;
      return ok;
    });
    void availabilityPromise.then((ok) => {
      if (alive) setAvailable(ok);
    });
    return () => {
      alive = false;
    };
  }, []);
  return available;
}

/**
 * Keyless native scrub thumbnail provider (`thumbfast`-style fallback).
 * Active only when `enabled` (timeline previews on, mpv playing, finite duration,
 * and Seekr didn't provide a sprite track). Re-creates and clears its cache cleanly
 * whenever `sessionKey` (source/video) changes.
 */
export function useLiveThumbs({
  enabled,
  durationS,
  sessionKey,
}: {
  enabled: boolean;
  durationS: number;
  sessionKey: string;
}): LivePreviewProvider | null {
  const available = useThumbsAvailable();
  const active = enabled && available && Number.isFinite(durationS) && durationS > 0;

  const controller = useMemo(
    () =>
      active
        ? createLiveThumbController({
            durationS,
            fetchThumb: (t, d) => api.mpvThumb(t, d),
          })
        : null,
    // `sessionKey` forces a fresh cache + circuit breaker whenever the playing source changes.
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [active, durationS, sessionKey],
  );

  useEffect(() => () => controller?.dispose(), [controller]);

  return controller;
}
