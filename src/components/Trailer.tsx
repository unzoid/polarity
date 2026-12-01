import { useEffect, useRef, useState, useSyncExternalStore } from "react";
import { api } from "../lib/api";
import { canEmbedOtherSites } from "../lib/platform";
import { useLayer } from "../lib/ui";
import { trailerSourceLabel, useFileTrailer, type TrailerRequest as Open } from "../lib/playback";
import { Close, Trailer as TrailerIcon } from "./icons";
import { Button, IconButton } from "./ui/Button";
import { Tip } from "./ui/Tooltip";

const needsHttpEmbedBridge = () =>
  typeof window !== "undefined" && window.location.protocol !== "http:" && window.location.protocol !== "https:";

let bridgeOriginCache: string | null = null;
let bridgeOriginPromise: Promise<string | null> | null = null;

function resolveBridgeOrigin(): Promise<string | null> {
  if (bridgeOriginCache) return Promise.resolve(bridgeOriginCache);
  if (!bridgeOriginPromise) {
    bridgeOriginPromise = api
      .youtubeEmbedOrigin()
      .then((origin) => {
        bridgeOriginCache = origin;
        return origin;
      })
      .catch(() => null);
  }
  return bridgeOriginPromise;
}

/**
 * Returns the local loopback HTTP origin (`http://127.0.0.1:<port>`) when the webview runs on a
 * non-HTTP(S) custom scheme (`tauri://localhost` on macOS/Linux) so WKWebView sends a valid HTTP
 * `Referer` header and avoids YouTube Error 153. Returns `{ ready: true, origin: null }` immediately
 * on standard HTTP(S) origins (dev server, Windows `http://tauri.localhost`, web).
 */
export function useYouTubeEmbedBridge(enabled: boolean): { ready: boolean; origin: string | null } {
  const needed = enabled && needsHttpEmbedBridge();
  const [origin, setOrigin] = useState<string | null>(() => (needed ? bridgeOriginCache : null));
  const [done, setDone] = useState(() => !needed || bridgeOriginCache !== null);

  useEffect(() => {
    if (!needed) {
      setOrigin(null);
      setDone(true);
      return;
    }
    if (bridgeOriginCache) {
      setOrigin(bridgeOriginCache);
      setDone(true);
      return;
    }
    let alive = true;
    setDone(false);
    void resolveBridgeOrigin().then((o) => {
      if (!alive) return;
      setOrigin(o);
      setDone(true);
    });
    return () => {
      alive = false;
    };
  }, [needed]);

  return { ready: done, origin };
}

/**
 * YouTube's privacy-enhanced player for a trailer or Watch Party, with YouTube's clutter turned down.
 * `captions`: a language code to show captions in from the start (the player parameters `cc_load_policy` and
 * `cc_lang_pref`); YouTube's player picks another where the video has none in it. Without it, its own default.
 * `autoplay: false` loads it paused (it starts by itself otherwise).
 * `bridgeOrigin`: when set (macOS/Linux `tauri://localhost` builds), routes through the local HTTP loopback
 * wrapper so WKWebView sends a valid `http://127.0.0.1:<port>/` Referer header and avoids Error 153.
 */
export function youtubeEmbed(
  ytId: string,
  opts: {
    muted?: boolean;
    controls?: boolean;
    api?: boolean;
    captions?: string | null;
    autoplay?: boolean;
    bridgeOrigin?: string | null;
  } = {},
) {
  const id = encodeURIComponent(ytId);
  const q = new URLSearchParams({
    autoplay: opts.autoplay === false ? "0" : "1",
    rel: "0",
    playsinline: "1",
    iv_load_policy: "3",
    modestbranding: "1",
    ...(opts.muted ? { mute: "1" } : {}),
    ...(opts.controls === false ? { controls: "0", disablekb: "1", fs: "0" } : {}),
    ...(opts.api
      ? { enablejsapi: "1", ...(opts.bridgeOrigin ? {} : { origin: window.location.origin }) }
      : {}),
    ...(opts.captions ? { cc_load_policy: "1", cc_lang_pref: opts.captions } : {}),
  });
  if (opts.bridgeOrigin) {
    q.set("v", ytId);
    return `${opts.bridgeOrigin}/yt?${q}`;
  }
  return `https://www.youtube-nocookie.com/embed/${id}?${q}`;
}

export const youtubeUrl = (ytId: string) => `https://www.youtube.com/watch?v=${encodeURIComponent(ytId)}`;

let current: Open | null = null;
const listeners = new Set<() => void>();
const set = (next: Open | null) => {
  current = next;
  listeners.forEach((l) => l());
};

/** Play a title's trailer over the app (desktop mode; TV mode has its own panel). */
export const openTrailer = (open: Open) => set(open);
export const closeTrailer = () => set(null);
export const useTrailerOpen = () =>
  useSyncExternalStore(
    (l) => {
      listeners.add(l);
      return () => listeners.delete(l);
    },
    () => current,
  );

/** The trailer, big and centred over a dimmed app. Esc or a click outside closes it. */
export function TrailerHost() {
  const open = useTrailerOpen();
  const layer = useRef<HTMLDivElement>(null);
  useLayer(layer, !!open, closeTrailer);
  const file = useFileTrailer(open?.imdbId, !!open && !open.ytFirst);
  // TMDB's trailer when it comes first; else IMDb's file, and YouTube once it's clear IMDb has nothing.
  const waiting = !!open && !open.ytFirst && file.isLoading;
  const url = open && !open.ytFirst ? file.data?.url : undefined;
  const ytId = open && !waiting && !url ? open.ytId : undefined;
  const ytBridge = useYouTubeEmbedBridge(!!ytId && canEmbedOtherSites());
  if (!open) return null;
  return (
    <div
      ref={layer}
      className="trailer-layer"
      role="dialog"
      aria-modal
      tabIndex={-1}
      data-layer=""
      // TV mode's arrows stay inside it (tv/spatial.ts).
      data-nav-scope=""
      aria-label={`${open.name} trailer`}
      onClick={(e) => e.target === e.currentTarget && closeTrailer()}
    >
      <div className="trailer-box">
        {url ? (
          <video className="trailer-video" src={url} autoPlay controls playsInline title={`${open.name} trailer`} />
        ) : ytId && !canEmbedOtherSites() ? (
          <div className="trailer-video trailer-empty t-body muted">This trailer plays on YouTube.</div>
        ) : ytId && ytBridge.ready ? (
          <iframe
            className="trailer-video"
            src={youtubeEmbed(ytId, { bridgeOrigin: ytBridge.origin })}
            title={`${open.name} trailer`}
            allow="autoplay; encrypted-media; picture-in-picture; fullscreen"
            allowFullScreen
            referrerPolicy="strict-origin-when-cross-origin"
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
            <IconButton variant="glass" className="trailer-close" onClick={closeTrailer} label="Close trailer">
              <Close size={18} />
            </IconButton>
          </Tip>
        </div>
      </div>
    </div>
  );
}
