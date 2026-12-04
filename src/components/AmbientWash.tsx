import { memo, useEffect, useRef, useState } from "react";
import { sizedArt } from "../lib/ui";

/** How many pixels across the wash is drawn when its blur is baked in: plenty for a gradient. */
const BAKED_WIDTH = 160;

/** Reused offscreen downsampling canvases so hero transitions never allocate new canvases per slide. */
let midCanvas: HTMLCanvasElement | null = null;
let midCtx: CanvasRenderingContext2D | null = null;
let tinyCanvas: HTMLCanvasElement | null = null;
let tinyCtx: CanvasRenderingContext2D | null = null;

function downsampleToWash(img: HTMLImageElement): HTMLCanvasElement | null {
  if (!midCanvas) {
    midCanvas = document.createElement("canvas");
    midCanvas.width = 48;
    midCanvas.height = 27;
    midCtx = midCanvas.getContext("2d");
  }
  if (!tinyCanvas) {
    tinyCanvas = document.createElement("canvas");
    tinyCanvas.width = 4;
    tinyCanvas.height = 3;
    tinyCtx = tinyCanvas.getContext("2d");
  }
  if (!midCtx || !tinyCtx) return null;
  midCtx.imageSmoothingQuality = "high";
  midCtx.drawImage(img, 0, 0, midCanvas.width, midCanvas.height);
  tinyCtx.imageSmoothingQuality = "high";
  tinyCtx.drawImage(midCanvas, 0, 0, tinyCanvas.width, tinyCanvas.height);
  // Copy the 4x3 result into an independent tiny buffer so another AmbientWash instance doesn't overwrite it on resize.
  const copy = document.createElement("canvas");
  copy.width = 4;
  copy.height = 3;
  copy.getContext("2d")?.drawImage(tinyCanvas, 0, 0);
  return copy;
}

/**
 * The CSS filter (`--wash`) for drawing once into a canvas `width` pixels across that shows
 * `shownWidth` CSS pixels wide: its blur scaled to the canvas's pixels. Null when there is nothing
 * to bake (no filter, or the canvas isn't laid out).
 */
export function bakedFilter(filter: string, shownWidth: number, width: number): string | null {
  const f = filter.trim();
  if (!shownWidth || !f || f === "none") return null;
  return f.replace(/blur\(([\d.]+)px\)/, (_, px: string) => `blur(${+((Number(px) * width) / shownWidth).toFixed(2)}px)`);
}

/**
 * The art shrunk to a few pixels: stretched back up, the browser's smoothing
 * turns it into one soft gradient of the image's main colours — no busy detail
 * showing through. Drawing a cross-origin image is fine; only reading its
 * pixels back would be blocked.
 *
 * The blur and tone (`--wash` in CSS) are drawn into the canvas once, where the
 * browser can filter a canvas (#36): as a CSS filter, a full-screen blur is
 * redone on every frame anything moves over it, and a held direction on TV
 * dropped to a few frames a second. Elsewhere the CSS filter applies as before.
 */
export const AmbientWash = memo(function AmbientWash({ src, current }: { src?: string; current: boolean }) {
  const canvas = useRef<HTMLCanvasElement>(null);
  const [ready, setReady] = useState(false);
  const [baked, setBaked] = useState(false);

  useEffect(() => {
    setReady(false);
    setBaked(false);
    if (!src) return;
    const cv = canvas.current;
    let wash: HTMLCanvasElement | null = null;
    let bakedWidth = 0;
    let resizeRaf = 0;

    const paint = () => {
      const el = canvas.current;
      const ctx = el?.getContext("2d");
      if (!el || !ctx || !wash) return;
      const shownWidth = el.clientWidth;
      const shownHeight = el.clientHeight;
      const filter = "filter" in ctx ? bakedFilter(getComputedStyle(el).getPropertyValue("--wash"), shownWidth, BAKED_WIDTH) : null;
      // Resizing resets the context, so the filter is set after.
      el.width = filter ? BAKED_WIDTH : wash.width;
      el.height = filter && shownWidth > 0 ? Math.max(1, Math.round((BAKED_WIDTH * shownHeight) / shownWidth)) : wash.height;
      if (filter) ctx.filter = filter;
      ctx.imageSmoothingQuality = "high";
      ctx.drawImage(wash, 0, 0, el.width, el.height);
      bakedWidth = filter ? shownWidth : 0;
      setBaked(!!filter);
      setReady(true);
    };

    // Fetch a small thumbnail (w300) for TMDB backdrops — plenty for a 4×3 colour wash.
    const img = new Image();
    img.decoding = "async";
    img.onload = () => {
      // Two steps so the tiny version averages the whole picture, not a few pixels of it.
      wash = downsampleToWash(img);
      if (wash) paint();
    };
    img.src = sizedArt(src, "w300") ?? src;

    // Re-bake if the image loaded before layout gave the canvas a non-zero width, or on major resizes.
    const ro =
      cv && typeof ResizeObserver !== "undefined"
        ? new ResizeObserver(() => {
            if (!wash || resizeRaf) return;
            resizeRaf = requestAnimationFrame(() => {
              resizeRaf = 0;
              if (!wash || cv.clientWidth <= 0) return;
              if (bakedWidth === 0 || Math.abs(cv.clientWidth - bakedWidth) > 64) paint();
            });
          })
        : null;
    if (cv && ro) ro.observe(cv);

    return () => {
      img.onload = null;
      if (resizeRaf) cancelAnimationFrame(resizeRaf);
      ro?.disconnect();
    };
  }, [src]);

  return <canvas ref={canvas} width={4} height={3} data-current={current && ready} data-baked={baked || undefined} />;
});
