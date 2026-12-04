import { useEffect, useRef } from "react";
import { call } from "../../lib/platform";
import { bindMediaEvents } from "../shared/player/playerUi";
import { isMpv, type MediaLike } from "./mpvMedia";

const W = 160, H = 90, CROP_W = 64, CROP_H = 256, FPS = 12, SNAPSHOT_EVERY = 1500;
const VIDEO_EVENTS = ["loadeddata", "seeked", "canplay"] as const;

export function VideoBackdrop({
  media, className, crop = false, cropSize = [CROP_W, CROP_H], cropFilter = "blur(8px) saturate(140%)", fade = false,
}: {
  media: MediaLike | null; className?: string; crop?: boolean; cropSize?: readonly [number, number]; cropFilter?: string; fade?: boolean;
}) {
  const canvas = useRef<HTMLCanvasElement>(null), twin = useRef<HTMLCanvasElement>(null), box = useRef<HTMLSpanElement>(null);

  useEffect(() => {
    const el = canvas.current, layers = fade && twin.current ? [el, twin.current] : [el];
    const ctxs = layers.map((c) => c?.getContext("2d") ?? null);
    if (!media || !el || ctxs.some((c) => !c)) return;
    for (const c of ctxs) c!.filter = crop ? cropFilter : "blur(2px)";
    const mark = box.current ?? el, every = isMpv(media) ? SNAPSHOT_EVERY : 1000 / FPS;
    let front = 0, painted = 0, cachedCrop: CropBox | null = null;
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
        target.style.zIndex = "1"; layers[1 - i]!.style.zIndex = "0";
        if (painted > 0) target.animate([{ opacity: 0 }, { opacity: 1 }], { duration: every, easing: "linear" });
        front = i;
      }
      painted++; mark.dataset.ready = "";
    };

    if (isMpv(media)) {
      let stopped = false;
      const snap = async () => {
        try {
          const img = new Image();
          img.onload = () => !stopped && paint(img, img.naturalWidth, img.naturalHeight);
          img.src = await call<string>("mpv_snapshot");
        } catch {}
      };
      void snap();
      const t = window.setInterval(snap, SNAPSHOT_EVERY);
      return () => { stopped = true; ro?.disconnect(); window.clearInterval(t); delete mark.dataset.ready; };
    }

    const video = media as HTMLVideoElement;
    let drawn = false, last = 0, handle = 0, rafMode = true, stopped = false;
    const draw = () => { if (video.readyState >= 2) { try { paint(video, video.videoWidth, video.videoHeight); drawn = true; } catch {} } };
    const off = bindMediaEvents(video, VIDEO_EVENTS, draw);
    draw();
    const hasRvfc = "requestVideoFrameCallback" in video;
    const loop = (now: number) => {
      if (stopped) return;
      if (!drawn || now - last >= 1000 / FPS) { last = now; draw(); }
      handle = hasRvfc && drawn ? video.requestVideoFrameCallback(loop) : requestAnimationFrame(loop);
      rafMode = !(hasRvfc && drawn);
    };
    handle = requestAnimationFrame(loop);
    return () => {
      stopped = true; ro?.disconnect(); off();
      if (rafMode) cancelAnimationFrame(handle); else video.cancelVideoFrameCallback(handle);
      delete mark.dataset.ready;
    };
  }, [media, crop, cropFilter, fade]);

  const width = crop ? cropSize[0] : W, height = crop ? cropSize[1] : H, cls = className ? `video-backdrop ${className}` : "video-backdrop";
  return fade ? (
    <span ref={box} className={`${cls} video-backdrop-pair`} aria-hidden>
      <canvas ref={canvas} width={width} height={height} /><canvas ref={twin} width={width} height={height} />
    </span>
  ) : <canvas ref={canvas} className={cls} width={width} height={height} aria-hidden />;
}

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
