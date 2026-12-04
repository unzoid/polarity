export type LogoLook = "as-is" | "silhouette" | "silhouette-dark" | "halo-light" | "halo-dark";
export type LogoScheme = "dark" | "light";
export interface Ink { lum: number[]; weight: number[]; single: boolean; median: number }
export interface LogoShape { width: number; height: number; clear: number | null }
export type LogoSpot = { x0: number; y0: number; x1: number; y1: number; scrim: number; onPage?: boolean };

export const LOGO_CONTRAST = 3;
export const LOGO_ASPECT = 1.2;
export const LOGO_CLEAR = 0.25;
const LEGIBLE_SHARE = 0.4, SINGLE_SHARE = 0.85, BAND = 0.15, COLOURFUL = 0.1, SCRIM = 10, LIGHT_SCRIM = 244;

const SRGB_LINEAR = Float64Array.from({ length: 256 }, (_, c) => {
  const v = c / 255;
  return v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4;
});

export const luminance = (r: number, g: number, b: number) =>
  0.2126 * SRGB_LINEAR[r & 255] + 0.7152 * SRGB_LINEAR[g & 255] + 0.0722 * SRGB_LINEAR[b & 255];
export const contrast = (a: number, b: number) => (Math.max(a, b) + 0.05) / (Math.min(a, b) + 0.05);

function histMedian(hist: Float64Array, total: number) {
  const half = total / 2;
  for (let i = 0, seen = 0; i < 256; i++) if ((seen += hist[i]) >= half) return i / 255;
  return 1;
}

export function measureInk(px: ArrayLike<number>): Ink | null {
  const lum: number[] = [], weight: number[] = [];
  const lumHist = new Float64Array(256), lightHist = new Float64Array(256);
  let total = 0, colourful = 0;
  for (let i = 0; i < px.length; i += 4) {
    const rawA = px[i + 3];
    if (rawA < 128) continue;
    const a = rawA / 255, r = px[i], g = px[i + 1], b = px[i + 2];
    const l = 0.2126 * SRGB_LINEAR[r] + 0.7152 * SRGB_LINEAR[g] + 0.0722 * SRGB_LINEAR[b];
    const li = (0.2126 * r + 0.7152 * g + 0.0722 * b) / 255;
    lum.push(l); weight.push(a);
    lumHist[Math.min(255, (l * 255 + 0.5) | 0)] += a;
    lightHist[Math.min(255, (li * 255 + 0.5) | 0)] += a;
    total += a;
    if (Math.max(r, g, b) - Math.min(r, g, b) > 63.75) colourful += a;
  }
  if (total === 0) return null;
  const median = histMedian(lumHist, total), mid = histMedian(lightHist, total);
  const loBin = Math.max(0, Math.floor((mid - BAND) * 255)), hiBin = Math.min(255, Math.ceil((mid + BAND) * 255));
  let near = 0;
  for (let bin = loBin; bin <= hiBin; bin++) near += lightHist[bin];
  return { lum, weight, median, single: near / total >= SINGLE_SHARE && colourful / total <= COLOURFUL };
}

export const LOGO_SPOTS = {
  hero: { x0: 0.03, y0: 0.45, x1: 0.4, y1: 0.8, scrim: 0.5 },
  detail: { x0: 0.03, y0: 0.4, x1: 0.4, y1: 0.75, scrim: 0.7, onPage: true },
  "detail-dark": { x0: 0.03, y0: 0.4, x1: 0.4, y1: 0.75, scrim: 0.7 },
  "tv-stage": { x0: 0.03, y0: 0.5, x1: 0.35, y1: 0.85, scrim: 0.8 },
  "tv-detail": { x0: 0, y0: 0.25, x1: 0.35, y1: 0.6, scrim: 0.9 },
  "tv-panel": { x0: 0, y0: 0.25, x1: 0.35, y1: 0.6, scrim: 0.9 },
} as const;

export const currentLogoScheme = (): LogoScheme =>
  typeof document !== "undefined" && document.documentElement.dataset.scheme === "light" ? "light" : "dark";
export const scrimLevel = (spot: Pick<LogoSpot, "onPage">, scheme: LogoScheme = currentLogoScheme()) =>
  spot.onPage && scheme === "light" ? LIGHT_SCRIM : SCRIM;
export const DARK_PAGE = luminance(SCRIM, SCRIM, SCRIM);
export const LIGHT_PAGE = luminance(LIGHT_SCRIM, LIGHT_SCRIM, LIGHT_SCRIM);
export const pageLuminance = (spot?: Pick<LogoSpot, "onPage">, scheme: LogoScheme = currentLogoScheme()) =>
  spot?.onPage && scheme === "light" ? LIGHT_PAGE : DARK_PAGE;

export function backdropLuminance(px: ArrayLike<number>, scrim: number, level = SCRIM) {
  let sum = 0, n = 0;
  const over = (c: number) => c * (1 - scrim) + level * scrim;
  for (let i = 0; i < px.length; i += 4) { sum += luminance(over(px[i]), over(px[i + 1]), over(px[i + 2])); n++; }
  return n ? sum / n : DARK_PAGE;
}

export function legibleShare(ink: Ink, behind: number) {
  let ok = 0, total = 0;
  for (let i = 0; i < ink.lum.length; i++) {
    total += ink.weight[i];
    if (contrast(ink.lum[i], behind) >= LOGO_CONTRAST) ok += ink.weight[i];
  }
  return total ? ok / total : 0;
}

export const readsOn = (ink: Ink, behind: number) => legibleShare(ink, behind) >= LEGIBLE_SHARE;

export function logoLook(ink: Ink, behind: number, lightPage = false): LogoLook {
  if (readsOn(ink, behind)) return "as-is";
  if (ink.single && contrast(1, behind) >= LOGO_CONTRAST) return "silhouette";
  if (lightPage && ink.single && contrast(DARK_PAGE, behind) >= LOGO_CONTRAST) return "silhouette-dark";
  return contrast(ink.median, 0) > contrast(ink.median, 1) ? "halo-dark" : "halo-light";
}

export function pickLogo(inks: (Ink | null)[], behind: number, lightPage = false): { index: number; look: LogoLook } | null {
  const readable = inks.findIndex((ink) => ink && readsOn(ink, behind));
  if (readable >= 0) return { index: readable, look: "as-is" };
  const first = inks.findIndex((ink) => ink);
  return first < 0 ? null : { index: first, look: logoLook(inks[first]!, behind, lightPage) };
}

export const logoShaped = (shape: LogoShape): boolean =>
  shape.width >= LOGO_ASPECT * shape.height && (shape.clear === null || shape.clear >= LOGO_CLEAR);

export function clearShare(px: ArrayLike<number>): number {
  let clear = 0;
  for (let i = 3; i < px.length; i += 4) if (px[i] < 128) clear++;
  return px.length ? clear / (px.length / 4) : 0;
}

export function chooseLogo(
  candidates: string[], inks: (Ink | null)[], behind: number | null, shapes: (LogoShape | null)[] = [], lightPage = false,
): { src: string; look: LogoLook } | "unsure" | "none" {
  const kept = candidates.map((_, i) => i).filter((i) => !shapes[i] || logoShaped(shapes[i]));
  if (!kept.length) return "none";
  const picked = pickLogo(kept.map((i) => inks[i] ?? null), behind ?? (lightPage ? LIGHT_PAGE : DARK_PAGE), lightPage);
  if (picked) return { src: candidates[kept[picked.index]], look: picked.look };
  return behind === null ? "unsure" : { src: candidates[kept[0]], look: "as-is" };
}
