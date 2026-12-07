import { useEffect, useRef, type RefObject } from "react";
import { isWatched } from "../../lib/library";
import type { ContentType } from "../../lib/types";
import type { MediaLike } from "./mpvMedia";

export type ScrobbleEvent = "start" | "pause" | "stop";

export interface Scrobbler<R> {
  refOf: (videoId: string, type: ContentType) => R | undefined;
  send: (ref: R, event: ScrobbleEvent, progress: number) => Promise<"watched" | "sent" | "none">;
  missed: (videoId: string, type: ContentType) => void;
}

export function useScrobble<R>(
  scrobbler: Scrobbler<R>,
  { media, videoId, type, playing, enabled }: {
    media: RefObject<MediaLike | null>;
    videoId: string;
    type: ContentType;
    playing: boolean;
    enabled: boolean;
  },
) {
  const ref = enabled ? scrobbler.refOf(videoId, type) : undefined;
  const key = ref ? JSON.stringify(ref) : undefined;
  const started = useRef(false);
  const played = useRef(false);

  const progress = () => {
    const v = media.current;
    if (!v || !v.duration || !Number.isFinite(v.duration) || v.duration <= 0) return null;
    const position = v.ended ? v.duration : v.currentTime;
    return { position, duration: v.duration, percent: (position / v.duration) * 100 };
  };

  useEffect(() => {
    played.current = false;
    if (!ref) return;
    const of = ref;
    return () => {
      const p = progress();
      started.current = false;
      if (!p || !played.current) return;
      const watched = isWatched(p.position, p.duration);
      void scrobbler.send(of, "stop", p.percent).then((result) => {
        if (watched && result !== "watched") scrobbler.missed(videoId, type);
      });
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [key]);

  useEffect(() => {
    if (!ref) return;
    const sendStart = (p: NonNullable<ReturnType<typeof progress>>) => {
      started.current = true;
      played.current = true;
      void scrobbler.send(ref, "start", p.percent);
    };
    const p = progress();
    if (playing) {
      if (p) {
        sendStart(p);
        return;
      }
      const v = media.current;
      if (!v || typeof v.addEventListener !== "function") return;
      let active = true;
      const onReady = () => {
        if (!active || started.current) return;
        const ready = progress();
        if (!ready) return;
        cleanup();
        sendStart(ready);
      };
      const cleanup = () => {
        active = false;
        v.removeEventListener("loadedmetadata", onReady);
        v.removeEventListener("durationchange", onReady);
      };
      v.addEventListener("loadedmetadata", onReady);
      v.addEventListener("durationchange", onReady);
      return cleanup;
    }
    if (p && started.current) {
      started.current = false;
      void scrobbler.send(ref, "pause", p.percent);
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [playing, key]);
}
