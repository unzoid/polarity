import { memo, useEffect, useRef } from "react";
import { call } from "../../lib/platform";
import { bindMediaEvents } from "../shared/player/playerUi";
import { isMpv, type MediaLike } from "./mpvMedia";

const W = 160, H = 90, CROP_W = 64, CROP_H = 256, FPS = 6, FADE_FPS = 5, SNAPSHOT_EVERY = 1500;
const VIDEO_EVENTS = ["loadeddata", "seeked", "canplay", "play"] as const;

export const VideoBackdrop = memo(function VideoBackdrop({
  media, className, crop = false, cropSize = [CROP_W, CROP_H], cropFilter = "blur(8px) saturate(140%)", fade = false,
}: {
  media: MediaLike | null; className?: string; crop?: boolean; cropSize?: readonly [number, number]; cropFilter?: string; fade?: boolean;
}) {
  const canvas = useRef<HTMLCanvasElement>(null), twin = useRef<HTMLCanvasElement>(null), box = useRef<HTMLSpanElement>(null);
  const width = crop ? cropSize[0] : W, height = crop ? cropSize[1] : H;

  useEffect(() => {
    const el = canvas.current, layers = fade && twin.current ? [el, twin.current] : [el];
    const ctxs = layers.map((c) => c?.getContext("2d") ?? null);
    if (!media || !el || ctxs.some((c) => !c)) return;
    if (!isMpv(media) && !(media instanceof HTMLVideoElement)) return;
    for (const c of ctxs) c!.filter = crop ? cropFilter : "blur(2px)";
    const mark = box.current ?? el;
    // Faded frames are blended into the last over the interval between paints using compositor opacity transitions.
    const fps = fade ? FADE_FPS : FPS;
    const every = isMpv(media) ? SNAPSHOT_EVERY : 1000 / fps;
    const fadeTransition = `opacity ${Math.round(every)}ms linear`;
    let front = 0, painted = 0, fadeRaf = 0, cachedCrop: CropBox | null = null;
    const ro = typeof ResizeObserver !== "undefined" ? new ResizeObserver(() => { cachedCrop = null; }) : null;
    if (crop && ro) {
      ro.observe(mark);
      const playerEl = el.closest<HTMLElement>(".player") ?? document.querySelector<HTMLElement>(".player");
      if (playerEl) ro.observe(playerEl);
    }

    const paint = (src: CanvasImageSource, srcW: number, srcH: number) => {
      const i = layers.length > 1 && painted > 0 ? 1 - front : front, target = layers[i]!, ctx = ctxs[i]!;
      if (crop) { if (!cachedCrop) cachedCrop = measureCrop(target); if (cachedCrop) drawCrop(target, ctx, src, srcW, srcH, cachedCrop); }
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
      painted++; mark.dataset.ready = "";
    };

    if (isMpv(media)) {
      let stopped = false;
      let inFlight = false;
      let seeking = false;
      let seekTimer = 0;
      const snap = async (force = false) => {
        if (stopped || inFlight || (seeking && painted > 0)) return;
        if (!force && media.paused && painted > 0) return;
        inFlight = true;
        try {
          const url = await call<string>("mpv_snapshot");
          if (stopped) return;
          const img = new Image();
          img.onload = () => !stopped && paint(img, img.naturalWidth, img.naturalHeight);
          img.src = url;
        } catch {
        } finally {
          inFlight = false;
        }
      };
      const scheduleAfterSeek = () => {
        seeking = false;
        window.clearTimeout(seekTimer);
        seekTimer = window.setTimeout(() => void snap(true), 180);
      };
      const onSeeking = () => {
        seeking = true;
        window.clearTimeout(seekTimer);
      };
      const onPlay = () => void snap(true);
      media.addEventListener("seeking", onSeeking);
      media.addEventListener("seeked", scheduleAfterSeek);
      media.addEventListener("playing", scheduleAfterSeek);
      media.addEventListener("play", onPlay);
      void snap(true);
      const t = window.setInterval(() => void snap(false), SNAPSHOT_EVERY);
      return () => {
        stopped = true;
        window.clearTimeout(seekTimer);
        if (fadeRaf) cancelAnimationFrame(fadeRaf);
        ro?.disconnect();
        media.removeEventListener("seeking", onSeeking);
        media.removeEventListener("seeked", scheduleAfterSeek);
        media.removeEventListener("playing", scheduleAfterSeek);
        media.removeEventListener("play", onPlay);
        window.clearInterval(t);
        delete mark.dataset.ready;
      };
    }

    if (!(media instanceof HTMLVideoElement)) return;
    const video = media;
    let drawn = false, last = 0, handle = 0, rafMode = true, stopped = false;
    const draw = () => { if (video.readyState >= 2) { try { paint(video, video.videoWidth, video.videoHeight); drawn = true; } catch {} } };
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

    const onEvent = () => { draw(); schedule(); };
    const off = bindMediaEvents(video, VIDEO_EVENTS, onEvent);
    draw();
    schedule();
    return () => {
      stopped = true;
      if (fadeRaf) cancelAnimationFrame(fadeRaf);
      ro?.disconnect();
      off();
      if (handle) {
        if (rafMode) cancelAnimationFrame(handle);
        else video.cancelVideoFrameCallback(handle);
      }
      delete mark.dataset.ready;
    };
  }, [media, crop, cropFilter, fade, width, height]);

  const cls = className ? `video-backdrop ${className}` : "video-backdrop";
  return fade ? (
    <span ref={box} className={`${cls} video-backdrop-pair`} aria-hidden>
      <canvas ref={canvas} width={width} height={height} /><canvas ref={twin} width={width} height={height} />
    </span>
  ) : <canvas ref={canvas} className={cls} width={width} height={height} aria-hidden />;
});

interface CropBox { player: HTMLElement; x: number; y: number; w: number; h: number; pw: number; ph: number; }

function measureCrop(el: HTMLCanvasElement): CropBox | null {
  const host = el.closest<HTMLElement>(".player"), player = host ?? document.querySelector<HTMLElement>(".player");
  if (!player) return null;
  let x = 0, y = 0, w = el.offsetWidth, h = el.offsetHeight;
  if (host) for (let n: HTMLElement | null = el; n && n !== player; n = n.offsetParent as HTMLElement | null) { x += n.offsetLeft; y += n.offsetTop; }
  else { const p = player.getBoundingClientRect(), r = el.getBoundingClientRect(); x = r.left - p.left; y = r.top - p.top; w = r.width; h = r.height; }
  return w && h ? { player, x, y, w, h, pw: player.offsetWidth, ph: player.offsetHeight } : null;
}

function drawCrop(el: HTMLCanvasElement, ctx: CanvasRenderingContext2D, src: CanvasImageSource, srcW: number, srcH: number, box: CropBox) {
  if (!srcW || !srcH) return;
  const { player, x, y, w, h, pw, ph } = box;
  const scale = (player.dataset.fill === "true" ? Math.max : Math.min)(pw / srcW, ph / srcH);
  const ox = (pw - srcW * scale) / 2, oy = (ph - srcH * scale) / 2, m = 28 / (el.width / w);
  ctx.clearRect(0, 0, el.width, el.height);
  ctx.drawImage(src, (x - m - ox) / scale, (y - m - oy) / scale, (w + 2 * m) / scale, (h + 2 * m) / scale, -28, -28, el.width + 56, el.height + 56);
}
