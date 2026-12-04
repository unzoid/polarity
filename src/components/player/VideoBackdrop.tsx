import { memo, useEffect, useRef } from "react";
import { call } from "../../lib/platform";
import { isMpv, type MediaLike } from "./mpvMedia";

const W = 160;
const H = 90;
/** The crop's canvas: a small, tall pill-shaped window onto the frame (see `crop`). */
const CROP_W = 64;
const CROP_H = 256;
const FPS = 6;
/** A faded copy (`fade`): new frames this often, each blended in over the last via CSS opacity transition. */
const FADE_FPS = 5;
/** mpv frames come from snapshots; refresh slowly — it's out of focus anyway. */
const SNAPSHOT_EVERY = 1500;

/**
 * A live, frosted copy of the video for overlays.
 *
 * `backdrop-filter` can't be trusted over video on Windows: Chromium hands
 * <video> to a hardware overlay plane, and mpv draws in a native window under
 * the page — either way the filter has nothing to sample. So we blur the
 * picture ourselves: draw it into a tiny thumbnail canvas with a canvas blur
 * and let the GPU scale it up. Blurring at thumbnail size is ~100× cheaper
 * than blurring the full frame, and the upscale makes it even softer.
 *
 *  - <video>: drawn directly at ~5-6 fps (paused when playback pauses).
 *  - mpv: a JPEG snapshot of the current frame every 1.5s while playing.
 */
export const VideoBackdrop = memo(function VideoBackdrop({
  media,
  className,
  crop = false,
  cropSize = [CROP_W, CROP_H],
  cropFilter = "blur(8px) saturate(140%)",
  fade = false,
}: {
  media: MediaLike | null;
  className?: string;
  crop?: boolean;
  /** The crop canvas's size: about the element's own shape, so the blur is even both ways (the HUD's is a tall pill). */
  cropSize?: readonly [number, number];
  /** Canvas filter used when `crop` is true. */
  cropFilter?: string;
  /**
   * Two canvases, each new frame painted into the hidden one and faded in over the last for as long as frames are
   * apart: the copy drifts with the picture instead of stepping from one frame to the next (a docked menu's frost,
   * which sits on the playing video for as long as the menu is open).
   */
  fade?: boolean;
}) {
  const canvas = useRef<HTMLCanvasElement>(null);
  const twin = useRef<HTMLCanvasElement>(null);
  const box = useRef<HTMLSpanElement>(null);
  const width = crop ? cropSize[0] : W;
  const height = crop ? cropSize[1] : H;

  useEffect(() => {
    const el = canvas.current;
    const layers = fade && twin.current ? [el, twin.current] : [el];
    const ctxs = layers.map((c) => c?.getContext("2d") ?? null);
    if (!media || !el || ctxs.some((c) => !c)) return;
    // The overlay's copy is blurred once, here: at 160 px wide, 2px reads as about 18px on a 1440px window. The
    // CSS adds only a light smoothing of the upscale (player.css), and no saturation: the picture's own colour.
    for (const c of ctxs) c!.filter = crop ? cropFilter : "blur(2px)";
    const mark = box.current ?? el;
    // Faded frames are blended into the last over the interval between paints using compositor opacity transitions.
    const fps = fade ? FADE_FPS : FPS;
    const every = isMpv(media) ? SNAPSHOT_EVERY : 1000 / fps;
    const fadeTransition = `opacity ${Math.round(every)}ms linear`;
    let front = 0;
    let painted = 0;
    let fadeRaf = 0;
    // Cache crop geometry across video frames and refresh only on resize so paints don't trigger forced layouts.
    let cachedCrop: CropBox | null = null;
    const invalidateCrop = () => {
      cachedCrop = null;
    };
    const ro = typeof ResizeObserver !== "undefined" ? new ResizeObserver(invalidateCrop) : null;
    if (crop && ro) {
      ro.observe(mark);
      const playerEl = el.closest<HTMLElement>(".player") ?? document.querySelector<HTMLElement>(".player");
      if (playerEl) ro.observe(playerEl);
    }

    // The first frame marks the canvas ready: the CSS fades it in over the live
    // video only then, so opening never shows an empty (black) backdrop.
    const paint = (src: CanvasImageSource, srcW: number, srcH: number) => {
      const i = layers.length > 1 && painted > 0 ? 1 - front : front;
      const target = layers[i]!;
      const ctx = ctxs[i]!;
      if (crop) {
        if (!cachedCrop) cachedCrop = measureCrop(target);
        if (cachedCrop) drawCrop(target, ctx, src, srcW, srcH, cachedCrop);
      }
      // Overdraw by the blur radius so edges don't fade to transparent.
      else ctx.drawImage(src, -6, -6, W + 12, H + 12);
      if (layers.length > 1) {
        const other = layers[1 - i]!;
        if (fadeRaf) {
          cancelAnimationFrame(fadeRaf);
          fadeRaf = 0;
        }
        // The new frame goes on top and fades in over the last; the last stays opaque underneath.
        target.style.zIndex = "1";
        other.style.zIndex = "0";
        if (painted === 0) {
          target.style.transition = "none";
          target.style.opacity = "1";
          other.style.transition = "none";
          other.style.opacity = "0";
        } else {
          other.style.transition = "none";
          other.style.opacity = "1";
          target.style.transition = "none";
          target.style.opacity = "0";
          // Trigger compositor opacity transition on the next frame without forcing layout or allocating WAAPI objects.
          fadeRaf = requestAnimationFrame(() => {
            fadeRaf = 0;
            target.style.transition = fadeTransition;
            target.style.opacity = "1";
          });
        }
        front = i;
      }
      painted++;
      mark.dataset.ready = "";
    };

    if (isMpv(media)) {
      let stopped = false;
      const snap = async (force = false) => {
        if (!force && media.paused && painted > 0) return;
        try {
          const url = await call<string>("mpv_snapshot");
          if (stopped) return;
          const img = new Image();
          img.onload = () => !stopped && paint(img, img.naturalWidth, img.naturalHeight);
          img.src = url;
        } catch {
          /* nothing decoded yet — the shade alone still reads fine */
        }
      };
      const onRefresh = () => void snap(true);
      media.addEventListener("seeked", onRefresh);
      media.addEventListener("play", onRefresh);
      void snap(true);
      const t = window.setInterval(() => void snap(false), SNAPSHOT_EVERY);
      return () => {
        stopped = true;
        if (fadeRaf) cancelAnimationFrame(fadeRaf);
        ro?.disconnect();
        media.removeEventListener("seeked", onRefresh);
        media.removeEventListener("play", onRefresh);
        window.clearInterval(t);
        delete mark.dataset.ready;
      };
    }

    const video = media as HTMLVideoElement;
    let drawn = false;
    const draw = () => {
      if (video.readyState < 2) return;
      try {
        paint(video, video.videoWidth, video.videoHeight);
        drawn = true;
      } catch {
        /* decoder not ready — try next frame */
      }
    };

    let last = 0;
    let handle = 0;
    let rafMode = true;
    let stopped = false;
    const hasRvfc = "requestVideoFrameCallback" in video;

    const schedule = () => {
      if (stopped || handle) return;
      // When paused with a frame already painted, sleep until play/seeked instead of polling idle rAFs.
      if (drawn && video.paused) return;
      if (hasRvfc && drawn) {
        rafMode = false;
        handle = video.requestVideoFrameCallback(loop);
      } else {
        rafMode = true;
        handle = requestAnimationFrame(loop);
      }
    };

    const loop = (now: number) => {
      handle = 0;
      if (stopped) return;
      if (!drawn || now - last >= 1000 / fps) {
        last = now;
        draw();
      }
      schedule();
    };

    const onEvent = () => {
      draw();
      schedule();
    };
    // A paused or ended video produces no frame callbacks, and may not have a
    // decoded frame yet when the overlay opens — so also paint when one lands.
    const events = ["loadeddata", "seeked", "canplay", "play"] as const;
    events.forEach((e) => video.addEventListener(e, onEvent));
    draw();
    schedule();
    return () => {
      stopped = true;
      if (fadeRaf) cancelAnimationFrame(fadeRaf);
      ro?.disconnect();
      events.forEach((e) => video.removeEventListener(e, onEvent));
      if (handle) {
        if (rafMode) cancelAnimationFrame(handle);
        else video.cancelVideoFrameCallback(handle);
      }
      delete mark.dataset.ready;
    };
  }, [media, crop, cropFilter, fade, width, height]);

  const cls = className ? `video-backdrop ${className}` : "video-backdrop";
  if (fade)
    return (
      <span ref={box} className={`${cls} video-backdrop-pair`} aria-hidden>
        <canvas ref={canvas} width={width} height={height} />
        <canvas ref={twin} width={width} height={height} />
      </span>
    );
  return <canvas ref={canvas} className={cls} width={width} height={height} aria-hidden />;
});

/**
 * Draw just the part of the frame that sits behind `el`, so a small frosted
 * panel shows what is really under it. The picture is placed as the player
 * places it (centred, whole, `contain`) inside the player, and `el`'s layout
 * position there picks the crop. Layout offsets, not bounding rects: they ignore
 * the panel's slide-in transform and any interface zoom.
 */
interface CropBox {
  player: HTMLElement;
  x: number;
  y: number;
  w: number;
  h: number;
  pw: number;
  ph: number;
}

function measureCrop(el: HTMLCanvasElement): CropBox | null {
  // A menu in a portal (the dock's More and Cast) isn't inside the player: placed by where both are on screen.
  const host = el.closest<HTMLElement>(".player");
  const player = host ?? document.querySelector<HTMLElement>(".player");
  if (!player) return null;
  let x = 0;
  let y = 0;
  let w = el.offsetWidth;
  let h = el.offsetHeight;
  if (host) {
    for (let n: HTMLElement | null = el; n && n !== player; n = n.offsetParent as HTMLElement | null) {
      x += n.offsetLeft;
      y += n.offsetTop;
    }
  } else {
    const p = player.getBoundingClientRect();
    const r = el.getBoundingClientRect();
    x = r.left - p.left;
    y = r.top - p.top;
    w = r.width;
    h = r.height;
  }
  if (!w || !h) return null;
  return { player, x, y, w, h, pw: player.offsetWidth, ph: player.offsetHeight };
}

function drawCrop(el: HTMLCanvasElement, ctx: CanvasRenderingContext2D, src: CanvasImageSource, srcW: number, srcH: number, box: CropBox) {
  if (!srcW || !srcH) return;
  const { player, x, y, w, h, pw, ph } = box;
  const fill = player.dataset.fill === "true";
  const scale = (fill ? Math.max : Math.min)(pw / srcW, ph / srcH);
  const ox = (pw - srcW * scale) / 2;
  const oy = (ph - srcH * scale) / 2;
  // Overdraw by a few blur radii (in the panel's own px) so the edges stay opaque.
  const k = el.width / w;
  const m = 28 / k;
  ctx.clearRect(0, 0, el.width, el.height);
  ctx.drawImage(
    src,
    (x - m - ox) / scale,
    (y - m - oy) / scale,
    (w + 2 * m) / scale,
    (h + 2 * m) / scale,
    -28,
    -28,
    el.width + 56,
    el.height + 56,
  );
}
