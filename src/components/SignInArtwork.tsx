import { useEffect, useRef } from "react";
import { tokenRgb } from "./FlutedGlow";

const BAYER_8 = [
  0, 32, 8, 40, 2, 34, 10, 42, 48, 16, 56, 24, 50, 18, 58, 26,
  12, 44, 4, 36, 14, 46, 6, 38, 60, 28, 52, 20, 62, 30, 54, 22,
  3, 35, 11, 43, 1, 33, 9, 41, 51, 19, 59, 27, 49, 17, 57, 25,
  15, 47, 7, 39, 13, 45, 5, 37, 63, 31, 55, 23, 61, 29, 53, 21,
];
const CELL = 2;
type Rgb = [number, number, number];
const clamp01 = (v: number) => (v < 0 ? 0 : v > 1 ? 1 : v);

function hueShift([r, g, b]: Rgb, rad: number): Rgb {
  const k = 0.57735027;
  const c = Math.cos(rad);
  const s = Math.sin(rad);
  const dot = k * (r + g + b);
  return [
    clamp01(r * c + (k * b - k * g) * s + k * dot * (1 - c)),
    clamp01(g * c + (k * r - k * b) * s + k * dot * (1 - c)),
    clamp01(b * c + (k * g - k * r) * s + k * dot * (1 - c)),
  ];
}

function vivid([r, g, b]: Rgb, sat: number): Rgb {
  const l = 0.2126 * r + 0.7152 * g + 0.0722 * b;
  return [clamp01(l + (r - l) * sat), clamp01(l + (g - l) * sat), clamp01(l + (b - l) * sat)];
}

function paletteFor(accent: Rgb): [Rgb, Rgb, Rgb] {
  const cLift = vivid(hueShift(accent, 0.24), 1.1);
  return [
    vivid(hueShift(accent, -0.14), 1.15),
    vivid(accent, 1.12),
    [clamp01(cLift[0] + (1 - cLift[0]) * 0.16), clamp01(cLift[1] + (1 - cLift[1]) * 0.12), clamp01(cLift[2] + (1 - cLift[2]) * 0.18)],
  ];
}

const toCssRgb = ([r, g, b]: Rgb) => `rgb(${Math.round(r * 255)} ${Math.round(g * 255)} ${Math.round(b * 255)})`;

function paintDither(canvas: HTMLCanvasElement, w: number, h: number, bg: Rgb, [cDeep, cMain, cSoft]: [Rgb, Rgb, Rgb]) {
  const ctx = canvas.getContext("2d");
  if (!ctx) return;
  canvas.width = w;
  canvas.height = h;
  const peak = 0.2126 * bg[0] + 0.7152 * bg[1] + 0.0722 * bg[2] > 0.5 ? 0.2 : 0.32;
  const levels = 3;
  const img = ctx.createImageData(w, h);
  const out = img.data;
  const [bgR, bgG, bgB] = [bg[0] * 255, bg[1] * 255, bg[2] * 255];

  for (let y = 0, idx = 0; y < h; y++) {
    const ny = h > 1 ? y / (h - 1) : 0;
    const rowOff = (y & 7) << 3;
    for (let x = 0; x < w; x++, idx += 4) {
      const nx = w > 1 ? x / (w - 1) : 0;
      const arch = 0.2 + 0.14 * Math.pow(Math.abs(nx - 0.5) * 2, 1.65) + 0.025 * Math.sin(nx * 4.8 + 0.65) + 0.014 * Math.cos(nx * 8.5 - 0.4);
      const tTop = ny < arch ? 1 - ny / arch : 0;
      const raw = tTop > 0 ? tTop * tTop * (1.15 - 0.15 * tTop) : 0;
      let amt = 0;
      if (raw > 0) {
        const scaled = clamp01(raw) * levels;
        const base = Math.floor(scaled);
        amt = ((base + (scaled - base > (BAYER_8[rowOff + (x & 7)] + 0.5) / 64 ? 1 : 0)) / levels) * peak;
      }
      if (amt <= 0) {
        out[idx] = bgR;
        out[idx + 1] = bgG;
        out[idx + 2] = bgB;
      } else {
        const huePos = clamp01(nx * 0.82 + ny * 0.22 + 0.08 * Math.sin(nx * 4.2 - ny * 2.5));
        const [a, b, t] = huePos < 0.5 ? [cDeep, cMain, huePos * 2] : [cMain, cSoft, (huePos - 0.5) * 2];
        out[idx] = bgR + ((a[0] + (b[0] - a[0]) * t) * 255 - bgR) * amt;
        out[idx + 1] = bgG + ((a[1] + (b[1] - a[1]) * t) * 255 - bgG) * amt;
        out[idx + 2] = bgB + ((a[2] + (b[2] - a[2]) * t) * 255 - bgB) * amt;
      }
      out[idx + 3] = 255;
    }
  }
  ctx.putImageData(img, 0, 0);
  canvas.dataset.ready = "";
}

export function SignInArtwork({ className }: { className?: string }) {
  const box = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const el = box.current!;
    const canvas = document.createElement("canvas");
    el.appendChild(canvas);
    let bg: Rgb = [0, 0, 0];
    let palette: [Rgb, Rgb, Rgb] = paletteFor([0.37, 0.36, 0.9]);
    const shell = el.closest<HTMLElement>(".account-shell");

    const readColors = () => {
      bg = tokenRgb(el, "--bg");
      palette = paletteFor(tokenRgb(el, "--accent"));
      if (shell) palette.forEach((c, i) => shell.style.setProperty(`--si-grad-${i + 1}`, toCssRgb(c)));
    };
    const draw = () => paintDither(canvas, Math.max(1, Math.ceil(el.clientWidth / CELL)), Math.max(1, Math.ceil(el.clientHeight / CELL)), bg, palette);
    readColors();
    draw();

    const resize = new ResizeObserver(draw);
    resize.observe(el);
    const themed = new MutationObserver(() => {
      readColors();
      draw();
    });
    themed.observe(document.documentElement, { attributes: true, attributeFilter: ["style", "class", "data-scheme"] });
    return () => {
      resize.disconnect();
      themed.disconnect();
      canvas.remove();
    };
  }, []);
  return <div ref={box} className={className} aria-hidden />;
}
