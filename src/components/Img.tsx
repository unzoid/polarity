import { memo, useCallback, useEffect, useRef, useState, type ImgHTMLAttributes, type Ref, type SyntheticEvent } from "react";
import { imageBroken, imageLoaded, markImageBroken, markImageLoaded } from "../lib/ui";

export type ImgProps = ImgHTMLAttributes<HTMLImageElement> & {
  ref?: Ref<HTMLImageElement>;
  /** Pictures to try in turn when `src` doesn't load (a 404 still for an unaired episode: the show's art). */
  fallbacks?: (string | null | undefined)[];
  /** Nothing in the chain loaded (or there was nothing): the caller shows something else. */
  onFail?: () => void;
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
export const Img = memo(function Img({ ref, className = "", onLoad, onError, fallbacks, onFail, src, ...props }: ImgProps) {
  const [, setFailures] = useState(0);
  const [loaded, setLoaded] = useState<string | null>(null);
  const current = pickCurrent(src, fallbacks);
  const callbacks = useRef({ onLoad, onError, onFail });
  callbacks.current = { onLoad, onError, onFail };

  useEffect(() => {
    if (!current) callbacks.current.onFail?.();
  }, [current]);

  const handleLoad = useCallback(
    (e: SyntheticEvent<HTMLImageElement>) => {
      if (current) {
        setLoaded(current);
        markImageLoaded(current);
      }
      callbacks.current.onLoad?.(e);
    },
    [current],
  );

  const handleError = useCallback(
    (e: SyntheticEvent<HTMLImageElement>) => {
      if (current) markImageBroken(current);
      setFailures((n) => n + 1);
      callbacks.current.onError?.(e);
    },
    [current],
  );

  if (!current) return null;
  return (
    <img
      ref={ref}
      key={current}
      decoding="async"
      loading="lazy"
      draggable={false}
      {...props}
      src={current}
      className={className ? `img-fade ${className}` : "img-fade"}
      data-loaded={loaded === current || imageLoaded(current)}
      onLoad={handleLoad}
      onError={handleError}
    />
  );
});
