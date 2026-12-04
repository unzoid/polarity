import { useEffect, useRef } from "react";
import { call, inShell, on, os } from "../../lib/platform";
import { warnFailed } from "../../lib/errors";
import { isMpv, type MediaLike } from "./mpvMedia";

export type MediaKey = "play" | "pause" | "toggle" | "next" | "previous" | "seek";

export interface NowPlayingInfo {
  title: string;
  subtitle?: string;
  artwork?: string;
  canNext: boolean;
  canPrevious: boolean;
}

const REFRESH_MS = 5000;
const NATIVE_EVENTS = ["play", "pause", "playing", "seeked", "loadedmetadata", "ratechange", "durationchange"];

export function useMediaSession(media: MediaLike | null, info: NowPlayingInfo | null, onKey: (key: MediaKey, position?: number) => void) {
  const latest = useRef({ info, onKey });
  latest.current = { info, onKey };
  const native = !!media && isMpv(media) && inShell && (os === "windows" || os === "macos" || os === "ios");
  const infoKey = info ? JSON.stringify(info) : "";

  useEffect(() => {
    if (!native || !media || !infoKey) return;
    let last = "";
    const send = () => {
      const i = latest.current.info;
      if (!i) return;
      const now = {
        ...i, subtitle: i.subtitle ?? "", playing: !media.paused,
        position: media.currentTime || 0, duration: Number.isFinite(media.duration) ? media.duration : 0, rate: media.playbackRate || 1,
      };
      const key = JSON.stringify({ ...now, position: Math.round(now.position) });
      if (key === last) return;
      last = key;
      void call("media_session", { now }).catch(warnFailed("media_session"));
    };
    for (const e of NATIVE_EVENTS) media.addEventListener(e, send);
    send();
    const timer = window.setInterval(() => !media.paused && send(), REFRESH_MS);
    return () => {
      for (const e of NATIVE_EVENTS) media.removeEventListener(e, send);
      window.clearInterval(timer);
    };
  }, [native, media, infoKey]);

  useEffect(() => {
    if (!native) return;
    const off = on<{ action: MediaKey; position?: number | null }>("media://key", (p) => latest.current.onKey(p.action, p.position ?? undefined));
    return () => {
      void off.then((f) => f());
      void call("media_session", { now: null }).catch(warnFailed("media_session"));
    };
  }, [native]);

  useEffect(() => {
    const session = typeof navigator === "undefined" ? undefined : navigator.mediaSession;
    if (native || !media || !info || !session || typeof MediaMetadata === "undefined") return;
    session.metadata = new MediaMetadata({
      title: info.title,
      artist: info.subtitle ?? "",
      artwork: info.artwork && /^https?:\/\//i.test(info.artwork) ? [{ src: info.artwork }] : [],
    });
    const handlers: [MediaSessionAction, MediaSessionActionHandler | null][] = [
      ["play", () => latest.current.onKey("play")],
      ["pause", () => latest.current.onKey("pause")],
      ["nexttrack", info.canNext ? () => latest.current.onKey("next") : null],
      ["previoustrack", info.canPrevious ? () => latest.current.onKey("previous") : null],
      ["seekto", (d) => d.seekTime != null && latest.current.onKey("seek", d.seekTime)],
    ];
    for (const [action, handler] of handlers) { try { session.setActionHandler(action, handler); } catch {} }
    return () => {
      session.metadata = null;
      for (const [action] of handlers) { try { session.setActionHandler(action, null); } catch {} }
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [native, media, infoKey]);
}
