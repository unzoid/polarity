const BUCKETS = 24;
const MIN_VALUE = 0.2;
const MIN_SATURATION = 0.28;
const MIN_COLOURFUL = 0.18;
const EDGE_WEIGHT = 3;
const SATURATION = [0.14, 0.62] as const;
const LIGHTNESS = [0.1, 0.205] as const;
const NEUTRAL = { hue: 216, saturation: 0.06, lightness: [0.09, 0.165] as const } as const;

export type Rgb = [number, number, number];

const clamp = (n: number, lo: number, hi: number) => Math.min(hi, Math.max(lo, n));

function hue(r: number, g: number, b: number, max: number, min: number): number {
  const d = max - min;
  if (!d) return 0;
  return (((max === r ? ((g - b) / d) % 6 : max === g ? (b - r) / d + 2 : (r - g) / d + 4) * 60) + 360) % 360;
}

function toHsl(r: number, g: number, b: number): [number, number, number] {
  const max = Math.max(r, g, b);
  const min = Math.min(r, g, b);
  const l = (max + min) / 510;
  const d = (max - min) / 255;
  return [hue(r, g, b, max, min), clamp(d ? d / (1 - Math.abs(2 * l - 1)) : 0, 0, 1), l];
}

function fromHsl(h: number, s: number, l: number): Rgb {
  const c = (1 - Math.abs(2 * l - 1)) * s;
  const x = c * (1 - Math.abs(((h / 60) % 2) - 1));
  const m = l - c / 2;
  const [r, g, b] = h < 60 ? [c, x, 0] : h < 120 ? [x, c, 0] : h < 180 ? [0, c, x] : h < 240 ? [0, x, c] : h < 300 ? [x, 0, c] : [c, 0, x];
  return [Math.round((r + m) * 255), Math.round((g + m) * 255), Math.round((b + m) * 255)];
}

export function glowColor(px: ArrayLike<number>, width?: number): Rgb | null {
  const n = Math.floor(px.length / 4);
  const w = width && width > 0 ? width : n;
  const h = Math.max(1, Math.ceil(n / w));
  const weight = new Float64Array(BUCKETS);
  const sum = Array.from({ length: BUCKETS }, () => [0, 0, 0]);
  let colourful = 0, count = 0, lumSum = 0;

  for (let p = 0; p < n; p++) {
    const i = p * 4;
    if (px[i + 3] < 128) continue;
    const r = px[i], g = px[i + 1], b = px[i + 2];
    const x = w > 1 ? Math.abs(((p % w) / (w - 1)) * 2 - 1) : 0;
    const y = h > 1 ? Math.abs((Math.floor(p / w) / (h - 1)) * 2 - 1) : 0;
    const place = 1 + (EDGE_WEIGHT - 1) * Math.max(x, y);
    count += place;
    const max = Math.max(r, g, b);
    const min = Math.min(r, g, b);
    lumSum += ((max + min) / 510) * place;
    const s = max ? (max - min) / max : 0;
    if (max / 255 < MIN_VALUE || s < MIN_SATURATION) continue;
    colourful += place;
    const k = place * (0.5 + 0.5 * s);
    const bucket = Math.floor((hue(r, g, b, max, min) / 360) * BUCKETS) % BUCKETS;
    weight[bucket] += k;
    sum[bucket][0] += r * k;
    sum[bucket][1] += g * k;
    sum[bucket][2] += b * k;
  }
  if (!count) return null;
  if (colourful / count < MIN_COLOURFUL)
    return fromHsl(NEUTRAL.hue, NEUTRAL.saturation, clamp((lumSum / count) * 0.28, NEUTRAL.lightness[0], NEUTRAL.lightness[1]));

  let best = 0;
  for (let b = 1; b < BUCKETS; b++) if (weight[b] > weight[best]) best = b;
  const total = weight[best];
  const [h0, s0, l0] = toHsl(sum[best][0] / total, sum[best][1] / total, sum[best][2] / total);
  const share = Math.min(1, colourful / count / 0.45);
  return fromHsl(h0, clamp(s0 * (0.52 + 0.36 * share), SATURATION[0], SATURATION[1]), clamp(l0 * 0.42, LIGHTNESS[0], LIGHTNESS[1]));
}

export function glowSpotlight(base: Rgb): Rgb {
  const [h, s, l] = toHsl(base[0], base[1], base[2]);
  return fromHsl(h, s, clamp(l * 2.45, 0.2, h >= 35 && h <= 165 ? 0.31 : 0.38));
}

export function glowScrim(base: Rgb): Rgb {
  const [h, s, l] = toHsl(base[0], base[1], base[2]);
  return fromHsl(h, clamp(s * 0.85, 0, 0.5), clamp(l * 0.62, 0.04, 0.11));
}
