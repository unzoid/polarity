import { useEffect, useRef, useState } from "react";
import { api } from "../lib/api";
import { canEmbedOtherSites, keepScreenOn } from "../lib/platform";
import { trailerSourceLabel, useFileTrailer, type TrailerRequest as Open } from "../lib/playback";
import { createStore } from "../lib/store";
import { useLayer } from "../lib/ui";
import { Close, Trailer as TrailerIcon } from "./icons";
import { Button, IconButton } from "./ui/Button";
import { Tip } from "./ui/Tooltip";

const needsHttpEmbedBridge = () =>
  typeof window !== "undefined" && window.location.protocol !== "http:" && window.location.protocol !== "https:";

let bridgeOriginCache: string | null = null;
let bridgeOriginPromise: Promise<string | null> | null = null;

const resolveBridgeOrigin = (): Promise<string | null> =>
  bridgeOriginCache ? Promise.resolve(bridgeOriginCache) : (bridgeOriginPromise ??= api.youtubeEmbedOrigin().then((o) => (bridgeOriginCache = o)).catch(() => null));

export function useYouTubeEmbedBridge(enabled: boolean): { ready: boolean; origin: string | null } {
  const needed = enabled && needsHttpEmbedBridge();
  const [origin, setOrigin] = useState<string | null>(() => (needed ? bridgeOriginCache : null));
  const [done, setDone] = useState(() => !needed || bridgeOriginCache !== null);

  useEffect(() => {
    if (!needed || bridgeOriginCache) { setOrigin(needed ? bridgeOriginCache : null); setDone(true); return; }
    let alive = true;
    setDone(false);
    void resolveBridgeOrigin().then((o) => { if (alive) { setOrigin(o); setDone(true); } });
    return () => { alive = false; };
  }, [needed]);

  return { ready: done, origin };
}

export function youtubeEmbed(
  ytId: string,
  opts: { muted?: boolean; controls?: boolean; api?: boolean; captions?: string | null; autoplay?: boolean; bridgeOrigin?: string | null } = {},
) {
  const q = new URLSearchParams({
    autoplay: opts.autoplay === false ? "0" : "1", rel: "0", playsinline: "1", iv_load_policy: "3", modestbranding: "1",
    ...(opts.muted ? { mute: "1" } : {}),
    ...(opts.controls === false ? { controls: "0", disablekb: "1", fs: "0" } : {}),
    ...(opts.api ? { enablejsapi: "1", ...(opts.bridgeOrigin ? {} : { origin: window.location.origin }) } : {}),
    ...(opts.captions ? { cc_load_policy: "1", cc_lang_pref: opts.captions } : {}),
  });
  if (opts.bridgeOrigin) { q.set("v", ytId); return `${opts.bridgeOrigin}/yt?${q}`; }
  return `https://www.youtube-nocookie.com/embed/${encodeURIComponent(ytId)}?${q}`;
}

export const youtubeUrl = (ytId: string) => `https://www.youtube.com/watch?v=${encodeURIComponent(ytId)}`;

const trailerStore = createStore<Open | null>(null);
export const openTrailer = (open: Open) => trailerStore.set(open);
export const closeTrailer = () => trailerStore.set(null);
export const useTrailerOpen = trailerStore.use;

export function TrailerHost() {
  const open = useTrailerOpen();
  const layer = useRef<HTMLDivElement>(null);
  useLayer(layer, !!open, closeTrailer);
  const file = useFileTrailer(open?.imdbId, !!open && !open.ytFirst);
  const waiting = !!open && !open.ytFirst && file.isLoading;
  const url = open && !open.ytFirst ? file.data?.url : undefined;
  const ytId = open && !waiting && !url ? open.ytId : undefined;
  const ytBridge = useYouTubeEmbedBridge(!!ytId && canEmbedOtherSites());
  const [videoStopped, setVideoStopped] = useState(false);
  useEffect(() => {
    setVideoStopped(false);
  }, [url, open]);
  const trailerAwake = !!open && ((!!url && !videoStopped) || (!!ytId && canEmbedOtherSites() && ytBridge.ready));
  useEffect(() => {
    if (!trailerAwake) return;
    keepScreenOn(true);
    return () => keepScreenOn(false);
  }, [trailerAwake]);
  if (!open) return null;
  return (
    <div
      ref={layer} className="trailer-layer" role="dialog" aria-modal tabIndex={-1} data-layer="" data-nav-scope=""
      aria-label={`${open.name} trailer`} onClick={(e) => e.target === e.currentTarget && closeTrailer()}
    >
      <div className="trailer-box">
        {url ? (
          <video
            className="trailer-video"
            src={url}
            autoPlay
            controls
            playsInline
            title={`${open.name} trailer`}
            onPlay={() => setVideoStopped(false)}
            onPlaying={() => setVideoStopped(false)}
            onPause={() => setVideoStopped(true)}
            onEnded={() => setVideoStopped(true)}
            onError={() => setVideoStopped(true)}
          />
        ) : ytId && !canEmbedOtherSites() ? (
          <div className="trailer-video trailer-empty t-body muted">This trailer plays on YouTube.</div>
        ) : ytId && ytBridge.ready ? (
          <iframe
            className="trailer-video" src={youtubeEmbed(ytId, { bridgeOrigin: ytBridge.origin })} title={`${open.name} trailer`}
            allow="autoplay; encrypted-media; picture-in-picture; fullscreen" allowFullScreen referrerPolicy="strict-origin-when-cross-origin"
            sandbox="allow-scripts allow-same-origin allow-presentation allow-popups allow-popups-to-escape-sandbox"
          />
        ) : (
          <div className="trailer-video trailer-empty t-body muted">{waiting ? "" : "No trailer for this title."}</div>
        )}
        <div className="trailer-bar">
          <span className="trailer-name t-headline">{open.name}</span>
          {(url || ytId) && <span className="trailer-source t-caption">{trailerSourceLabel(open, url ? "file" : "youtube")}</span>}
          {ytId && (
            <Button variant="glass" className="trailer-yt" onClick={() => void api.openExternal(youtubeUrl(ytId))}>
              <TrailerIcon size={16} /> <span className="trailer-yt-label">Open in YouTube</span>
            </Button>
          )}
          <Tip content="Close trailer" shortcut="Esc" side="bottom">
            <IconButton variant="glass" className="trailer-close" onClick={closeTrailer} label="Close trailer"><Close size={18} /></IconButton>
          </Tip>
        </div>
      </div>
    </div>
  );
}
