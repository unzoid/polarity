import { useCallback, useRef, useSyncExternalStore } from "react";
import type { MediaLike } from "./mpvMedia";

export interface MediaTime { current: number; duration: number; }

const ZERO: MediaTime = { current: 0, duration: 0 };
const EVENTS = ["timeupdate", "seeking", "seeked", "loadedmetadata", "durationchange"] as const;
const read = (m: MediaLike): MediaTime => ({ current: m.currentTime, duration: m.duration || 0 });

export function useMediaTime<T>(media: MediaLike | null, select: (t: MediaTime) => T): T {
  const snap = useRef<MediaTime>(ZERO);
  const subscribe = useCallback((changed: () => void) => {
    if (!media) { snap.current = ZERO; return () => {}; }
    const update = () => { snap.current = read(media); changed(); };
    snap.current = read(media);
    for (const e of EVENTS) media.addEventListener(e, update);
    return () => { for (const e of EVENTS) media.removeEventListener(e, update); };
  }, [media]);
  return useSyncExternalStore(subscribe, () => select(snap.current));
}
