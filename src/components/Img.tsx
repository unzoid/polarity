import { memo, useCallback, useEffect, useRef, useState, type ImgHTMLAttributes, type Ref, type SyntheticEvent } from "react";
import { imageBroken, imageLoaded, markImageBroken, markImageLoaded } from "../lib/ui";

export type ImgProps = ImgHTMLAttributes<HTMLImageElement> & {
  ref?: Ref<HTMLImageElement>;
  /** Pictures to try in turn when `src` doesn't load (a 404 still for an unaired episode: the show's art). */
  fallbacks?: (string | null | undefined)[];
  /** Nothing in the chain loaded (or there was nothing): the caller shows something else. */
  onFail?: () => void;
  /**
   * Stable entity identity (e.g. IMDb id). When `src` upgrades for the SAME entity
   * (e.g. Phase A Metahub poster -> Phase B hydrated TMDB poster), keep the already-loaded
   * picture visible at full opacity while preloading & decoding the upgrade offscreen so
   * the poster never flashes black.
   */
  keepPreviousKey?: string;
};

function pickCurrent(src: string | undefined, fallbacks: (string | null | undefined)[] | undefined): string | undefined {
  if (src && !imageBroken(src)) return src;
  if (!fallbacks?.length) return undefined;
  for (let i = 0; i < fallbacks.length; i++) {
    const u = fallbacks[i];
    if (u && u !== src && !imageBroken(u)) return u;
  }
  return undefined;
}

/**
 * An image that fades in once decoded instead of painting top-to-bottom. One that fails moves on to
 * the next of `fallbacks`, and when none loads it's gone (test report 1, items 10 and 31), so a
 * missing picture never leaves an invisible box behind. One that already loaded this session shows at once,
 * without the fade; pictures that answered with an error aren't asked for again (lib/ui/artGate.ts keeps both).
 */
export const Img = memo(function Img({
  ref,
  className = "",
  onLoad,
  onError,
  fallbacks,
  onFail,
  keepPreviousKey,
  src,
  ...props
}: ImgProps) {
  const [, setFailures] = useState(0);
  const [loaded, setLoaded] = useState<string | null>(null);
  const [shown, setShown] = useState<{ key: string; src: string } | null>(null);
  const current = pickCurrent(src, fallbacks);
  const callbacks = useRef({ onLoad, onError, onFail });
  callbacks.current = { onLoad, onError, onFail };

  const prevValid =
    keepPreviousKey && shown && shown.key === keepPreviousKey && !imageBroken(shown.src) ? shown.src : undefined;
  const holdingPrev = !!prevValid && !!current && prevValid !== current && !imageLoaded(current);
  const displaySrc = holdingPrev ? prevValid : current;

  useEffect(() => {
    if (!current) callbacks.current.onFail?.();
  }, [current]);

  // Background preload + decode when upgrading artwork for the same entity (`Metahub -> TMDB`)
  // so the visible poster swaps in a single frame with zero black flash.
  useEffect(() => {
    if (!holdingPrev || !current || !keepPreviousKey || typeof Image === "undefined") return;
    let cancelled = false;
    const pre = new Image();
    pre.decoding = "async";
    const commit = () => {
      if (cancelled) return;
      markImageLoaded(current);
      setLoaded(current);
      setShown({ key: keepPreviousKey, src: current });
    };
    pre.onload = () => {
      if (typeof pre.decode === "function") {
        pre.decode().then(commit, commit);
      } else {
        commit();
      }
    };
    pre.onerror = () => {
      if (cancelled) return;
      markImageBroken(current);
      setFailures((n) => n + 1);
    };
    pre.src = current;
    if (pre.complete && pre.naturalWidth > 0) commit();
    return () => {
      cancelled = true;
    };
  }, [holdingPrev, current, keepPreviousKey]);

  const handleLoad = useCallback(
    (e: SyntheticEvent<HTMLImageElement>) => {
      if (displaySrc) {
        setLoaded(displaySrc);
        markImageLoaded(displaySrc);
        if (keepPreviousKey) {
          setShown({ key: keepPreviousKey, src: displaySrc });
        }
      }
      callbacks.current.onLoad?.(e);
    },
    [displaySrc, keepPreviousKey],
  );

  const handleError = useCallback(
    (e: SyntheticEvent<HTMLImageElement>) => {
      if (displaySrc) markImageBroken(displaySrc);
      setFailures((n) => n + 1);
      callbacks.current.onError?.(e);
    },
    [displaySrc],
  );

  const attachRef = useCallback(
    (node: HTMLImageElement | null) => {
      if (typeof ref === "function") ref(node);
      else if (ref) (ref as { current: HTMLImageElement | null }).current = node;
      if (node && displaySrc && node.complete && node.naturalWidth > 0) {
        markImageLoaded(displaySrc);
        setLoaded((prev) => (prev === displaySrc ? prev : displaySrc));
        if (keepPreviousKey) {
          setShown((prev) =>
            prev && prev.key === keepPreviousKey && prev.src === displaySrc
              ? prev
              : { key: keepPreviousKey, src: displaySrc },
          );
        }
      }
    },
    [ref, displaySrc, keepPreviousKey],
  );

  if (!displaySrc) return null;
  const isLoaded = holdingPrev || loaded === displaySrc || imageLoaded(displaySrc);
  return (
    <img
      ref={attachRef}
      key={keepPreviousKey ?? displaySrc}
      decoding="async"
      loading="lazy"
      draggable={false}
      {...props}
      src={displaySrc}
      className={className ? `img-fade ${className}` : "img-fade"}
      data-loaded={isLoaded}
      onLoad={handleLoad}
      onError={handleError}
    />
  );
});
