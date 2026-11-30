import { useRef, useSyncExternalStore } from "react";
import { api } from "../lib/api";
import { canEmbedOtherSites } from "../lib/platform";
import { useLayer } from "../lib/ui";
import { trailerSourceLabel, useFileTrailer, type TrailerRequest as Open } from "../lib/playback";
import { Close, Trailer as TrailerIcon } from "./icons";
import { Button, IconButton } from "./ui/Button";
import { Tip } from "./ui/Tooltip";

/**
 * YouTube's privacy-enhanced player for a trailer, with YouTube's clutter turned down.
 * `captions`: a language code to show captions in from the start (the player parameters `cc_load_policy` and
 * `cc_lang_pref`); YouTube's player picks another where the video has none in it. Without it, its own default.
 * `autoplay: false` loads it paused (it starts by itself otherwise).
 */
export function youtubeEmbed(
  ytId: string,
  opts: { muted?: boolean; controls?: boolean; api?: boolean; captions?: string | null; autoplay?: boolean } = {},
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
    ...(opts.api ? { enablejsapi: "1", origin: window.location.origin } : {}),
    ...(opts.captions ? { cc_load_policy: "1", cc_lang_pref: opts.captions } : {}),
  });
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
  if (!open) return null;
  // TMDB's trailer when it comes first; else IMDb's file, and YouTube once it's clear IMDb has nothing.
  const waiting = !open.ytFirst && file.isLoading;
  const url = open.ytFirst ? undefined : file.data?.url;
  const ytId = !waiting && !url ? open.ytId : undefined;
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
        ) : ytId ? (
          <iframe
            className="trailer-video"
            src={youtubeEmbed(ytId)}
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
