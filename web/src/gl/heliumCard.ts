import { BLUE_NOISE_SIZE } from "./blueNoise";
import { getGlEngine, type GlContext, type GlEngine, type GlSurface } from "./engine";
import { getResolvedTheme, onThemeChange, parseHexRgb, type ResolvedTheme } from "./tokens";
import type { CardShot } from "../data/shots";

export type HeliumColorway =
  | "lagoon"
  | "sunset"
  | "daybreak"
  | "iris"
  | "aurora"
  | "ember"
  | "twilight"
  | "prism";

export type HeliumVeilSide = "bottom-left" | "bottom-right" | "top-right";

export type HeliumPoleSpec = {
  /** Position in card UV [0..1], y measured from top. */
  x: number;
  y: number;
  /** Gaussian sigma in normalized UV units. */
  sigma: number;
};

export type HeliumPaletteTheme = {
  base: string;
  poles: readonly [string, string, string, string];
  shaft: string;
};

export type HeliumColorwaySpec = {
  light: HeliumPaletteTheme;
  dark: HeliumPaletteTheme;
  layout: readonly [HeliumPoleSpec, HeliumPoleSpec, HeliumPoleSpec, HeliumPoleSpec];
  phase: readonly [number, number];
};

/**
 * 8 distinct Polarity delta-palette harmonies (in OKLab space), tuned for both
 * Dark and Light themes with Helium-inspired sculptural diagonal light shafts:
 * - Dark: vivid jewel-luminous Polarity spectrum + luminous highlight shaft
 * - Light: airy sunlit Polarity spectrum with crisp chromatic presence on #F8F8F7
 */
export const HELIUM_COLORWAYS: Record<HeliumColorway, HeliumColorwaySpec> = {
  // profiles: cyan #64E8FF + periwinkle #7EA6FF + luminous ice-cyan highlight shaft
  lagoon: {
    light: {
      base: "#B4E8FF",
      poles: ["#4EE2FF", "#6C98FF", "#88EEFF", "#547EFF"],
      shaft: "#ECFBFD",
    },
    dark: {
      base: "#2454BE",
      poles: ["#3ED8FF", "#6E98FF", "#64E8FF", "#2D47C8"],
      shaft: "#D4F8FF",
    },
    layout: [
      { x: 0.14, y: 0.14, sigma: 0.56 },
      { x: 0.86, y: 0.84, sigma: 0.56 },
      { x: 0.16, y: 0.88, sigma: 0.54 },
      { x: 0.86, y: 0.16, sigma: 0.52 },
    ],
    phase: [0.45, 1.35],
  },

  // playlists: amber #FF9A3C + rose #F66B8B + violet #B06BFF + warm sunlit highlight shaft
  sunset: {
    light: {
      base: "#FFD6CA",
      poles: ["#FF9A3C", "#F66B8B", "#B06BFF", "#FFBA52"],
      shaft: "#FFF4E4",
    },
    dark: {
      base: "#9E3C72",
      poles: ["#FF922E", "#F65A82", "#A45BFF", "#E05B46"],
      shaft: "#FFE5C4",
    },
    layout: [
      { x: 0.14, y: 0.16, sigma: 0.54 },
      { x: 0.84, y: 0.84, sigma: 0.56 },
      { x: 0.18, y: 0.88, sigma: 0.54 },
      { x: 0.86, y: 0.16, sigma: 0.54 },
    ],
    phase: [1.95, 0.55],
  },

  // timeline: cyan #64E8FF + periwinkle #7EA6FF + warm gold #FFD048 shaft
  daybreak: {
    light: {
      base: "#CBEAFF",
      poles: ["#52E2FF", "#749EFF", "#FFD048", "#FFAE3D"],
      shaft: "#FFF5C6",
    },
    dark: {
      base: "#2E64C8",
      poles: ["#4CE0FF", "#6E98FF", "#FFD048", "#F5A62E"],
      shaft: "#FFEFB0",
    },
    layout: [
      { x: 0.14, y: 0.84, sigma: 0.58 },
      { x: 0.22, y: 0.18, sigma: 0.52 },
      { x: 0.88, y: 0.14, sigma: 0.56 },
      { x: 0.86, y: 0.84, sigma: 0.50 },
    ],
    phase: [0.85, 2.1],
  },

  // traktSimkl: periwinkle #7EA6FF + violet #B06BFF + rose #F66B8B + lilac light shaft
  iris: {
    light: {
      base: "#D8CEFA",
      poles: ["#769EFF", "#AA62FF", "#F66B8B", "#8884FF"],
      shaft: "#F3ECFF",
    },
    dark: {
      base: "#5B3DC4",
      poles: ["#729BFF", "#A85BFF", "#F25A86", "#465EE4"],
      shaft: "#E8DBFF",
    },
    layout: [
      { x: 0.12, y: 0.20, sigma: 0.54 },
      { x: 0.86, y: 0.20, sigma: 0.54 },
      { x: 0.84, y: 0.86, sigma: 0.56 },
      { x: 0.16, y: 0.86, sigma: 0.52 },
    ],
    phase: [1.55, 0.8],
  },

  // anilistMal: cyan #64E8FF + violet #B06BFF + rose #F66B8B + pale cyan shaft
  aurora: {
    light: {
      base: "#CCE8FA",
      poles: ["#56E4FF", "#AC68FF", "#F66B8B", "#7AD4FF"],
      shaft: "#EBFCFF",
    },
    dark: {
      base: "#4849C2",
      poles: ["#56E4FF", "#A85EFF", "#F25C88", "#3B7EEB"],
      shaft: "#D4FAFF",
    },
    layout: [
      { x: 0.14, y: 0.14, sigma: 0.56 },
      { x: 0.86, y: 0.18, sigma: 0.54 },
      { x: 0.84, y: 0.86, sigma: 0.54 },
      { x: 0.16, y: 0.88, sigma: 0.56 },
    ],
    phase: [2.35, 1.1],
  },

  // skip: rose #F66B8B + amber #FF9A3C + gold #FFD048 + peach highlight shaft
  ember: {
    light: {
      base: "#FCD5CA",
      poles: ["#F66488", "#FF9636", "#FFD048", "#FF7F6B"],
      shaft: "#FFF1E2",
    },
    dark: {
      base: "#B84258",
      poles: ["#F65A82", "#FF9230", "#FFC93C", "#D63F6B"],
      shaft: "#FFE4CA",
    },
    layout: [
      { x: 0.14, y: 0.18, sigma: 0.54 },
      { x: 0.84, y: 0.86, sigma: 0.56 },
      { x: 0.86, y: 0.16, sigma: 0.54 },
      { x: 0.18, y: 0.86, sigma: 0.50 },
    ],
    phase: [2.85, 1.65],
  },

  // order: indigo-periwinkle #5E84FF + violet #B06BFF + cyan #64E8FF
  twilight: {
    light: {
      base: "#CDD9FA",
      poles: ["#587FFF", "#AA64FF", "#5AE4FF", "#7B94FF"],
      shaft: "#EDF3FF",
    },
    dark: {
      base: "#3348C2",
      poles: ["#5A7EFF", "#A25BFF", "#52DCFF", "#3444CC"],
      shaft: "#D9E6FF",
    },
    layout: [
      { x: 0.12, y: 0.16, sigma: 0.56 },
      { x: 0.86, y: 0.84, sigma: 0.56 },
      { x: 0.86, y: 0.16, sigma: 0.54 },
      { x: 0.16, y: 0.88, sigma: 0.54 },
    ],
    phase: [0.65, 2.4],
  },

  // palette: full delta sweep cyan -> violet -> rose -> gold
  prism: {
    light: {
      base: "#D8D6F8",
      poles: ["#52E2FF", "#A862FF", "#F66488", "#FFCC44"],
      shaft: "#F6F1FF",
    },
    dark: {
      base: "#5448C4",
      poles: ["#4CE0FF", "#A45BFF", "#F45A84", "#FFC93B"],
      shaft: "#EFE6FF",
    },
    layout: [
      { x: 0.12, y: 0.14, sigma: 0.52 },
      { x: 0.18, y: 0.88, sigma: 0.54 },
      { x: 0.88, y: 0.18, sigma: 0.52 },
      { x: 0.88, y: 0.88, sigma: 0.52 },
    ],
    phase: [1.15, 2.75],
  },
};

const MAX_DPR = 2;

function srgbToLinearScalar(c: number): number {
  return c <= 0.04045 ? c / 12.92 : Math.pow((c + 0.055) / 1.055, 2.4);
}

function srgbToOklab(rgb: [number, number, number]): [number, number, number] {
  const r = srgbToLinearScalar(rgb[0]);
  const g = srgbToLinearScalar(rgb[1]);
  const b = srgbToLinearScalar(rgb[2]);
  const l = Math.cbrt(Math.max(0, 0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b));
  const m = Math.cbrt(Math.max(0, 0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b));
  const s = Math.cbrt(Math.max(0, 0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b));
  return [
    0.2104542553 * l + 0.793617785 * m - 0.0040720468 * s,
    1.9779984951 * l - 2.428592205 * m + 0.4505937099 * s,
    0.0259040371 * l + 0.7827717662 * m - 0.808675766 * s,
  ];
}

const VERT_300 = `#version 300 es
in vec2 aPos;
out vec2 vUv;
void main() {
  gl_Position = vec4(aPos, 0.0, 1.0);
  vUv = vec2(aPos.x * 0.5 + 0.5, 0.5 - aPos.y * 0.5);
}`;

const FRAG_300 = `#version 300 es
precision highp float;

in vec2 vUv;
out vec4 fragColor;

uniform vec2 uRes;          // tile backing size in device px
uniform float uDpr;         // effective device px per CSS px
uniform float uDark;        // 1.0 dark, 0.0 light
uniform vec2 uShotSize;     // native screenshot dimensions (px)

uniform vec3 uBaseLab;      // colorway base in OKLab
uniform vec3 uShaftLab;     // diagonal luminous light-shaft color in OKLab
uniform vec3 uPoleLab[4];   // 4 OKLab poles
uniform vec3 uPolePos[4];   // (uv.x, uv.y, sigma)
uniform vec2 uPhase;        // organic curl phase

uniform int uVeilMode;      // 0 = bottom-left, 1 = bottom-right, 2 = top-right
uniform vec2 uVeilRange;    // (start, end) of diagonal ramp
uniform float uVeilSlope;   // diagonal tilt slope in shot UV space

uniform sampler2D uShotTex;
uniform sampler2D uBlueNoise;

const float GOLDEN_ANGLE = 2.39996323;
const int BLUR_TAPS = 32;

vec3 srgbToLinear(vec3 c) {
  c = max(c, vec3(0.0));
  vec3 lo = c / 12.92;
  vec3 hi = pow((c + 0.055) / 1.055, vec3(2.4));
  return mix(lo, hi, step(vec3(0.04045), c));
}

vec3 linearToSrgb(vec3 c) {
  c = max(c, vec3(0.0));
  vec3 lo = c * 12.92;
  vec3 hi = 1.055 * pow(max(c, vec3(1e-7)), vec3(1.0 / 2.4)) - 0.055;
  return clamp(mix(lo, hi, step(vec3(0.0031308), c)), 0.0, 1.0);
}

vec3 oklabToSrgb(vec3 lab) {
  float l_ = lab.x + 0.3963377774 * lab.y + 0.2158037573 * lab.z;
  float m_ = lab.x - 0.1055613458 * lab.y - 0.0638541728 * lab.z;
  float s_ = lab.x - 0.0894841775 * lab.y - 1.2914855480 * lab.z;
  float l = l_ * l_ * l_;
  float m = m_ * m_ * m_;
  float s = s_ * s_ * s_;
  vec3 lin = max(vec3(
     4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s,
    -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s,
    -0.0041960863 * l - 0.7034186147 * m + 1.7076147010 * s
  ), vec3(0.0));
  return linearToSrgb(lin);
}

float ign(vec2 p) {
  return fract(52.9829189 * fract(dot(p, vec2(0.06711056, 0.00583715))));
}

float hash12(vec2 p) {
  vec3 p3 = fract(vec3(p.xyx) * 0.1031);
  p3 += dot(p3, p3.yzx + 33.33);
  return fract((p3.x + p3.y) * p3.z);
}

// Crisp, tile-free monochrome crystalline paper/film grain in [-1, 1]
float fineFilmGrain(vec2 px) {
  vec2 p = floor(px);
  vec2 bnUv = (mod(p, ${BLUE_NOISE_SIZE.toFixed(1)}) + 0.5) / ${BLUE_NOISE_SIZE.toFixed(1)};
  float b1 = texture(uBlueNoise, bnUv).r;
  float b2 = texture(uBlueNoise, fract(bnUv + vec2(0.371, 0.619))).r;
  float h1 = hash12(p + vec2(17.13, 31.71));
  float h2 = hash12(p + vec2(73.41, 11.29));
  // Sharp uniform+triangular mix gives unmistakable tactile mineral grain without clumping
  float tri = 0.40 * (b1 - b2) + 0.60 * (h1 - h2);
  float uni = (h1 - 0.5) * 2.0;
  return clamp(0.68 * tri + 0.32 * uni, -1.0, 1.0);
}

// Analytic signed distance to rounded rectangle centered at origin with half-size b & radius r
float sdRoundedBox(vec2 p, vec2 b, float r) {
  vec2 q = abs(p) - b + vec2(r);
  return length(max(q, 0.0)) + min(max(q.x, q.y), 0.0) - r;
}

void main() {
  // Viewport-offset-independent device & CSS coordinates (top-left origin)
  vec2 devPx = vUv * uRes;
  float safeDpr = max(uDpr, 1.0);
  vec2 sizeCss = uRes / safeDpr;
  vec2 cssPx = devPx / safeDpr;
  float aspect = sizeCss.x / max(sizeCss.y, 1.0);

  // --------------------------------------------------------------------------
  // 1. Rich luminous Polarity-spectrum OKLab backdrop + sculptural light shafts
  // --------------------------------------------------------------------------
  vec2 warp = vec2(
    sin(vUv.y * 2.9 + uPhase.x) * 0.075 + cos((vUv.x + vUv.y) * 2.2 + uPhase.y) * 0.045,
    cos(vUv.x * 2.7 + uPhase.y) * 0.075 + sin((vUv.x - vUv.y) * 2.3 + uPhase.x) * 0.045
  );
  vec2 q = vUv + warp;
  vec2 aspScale = vec2(mix(1.0, clamp(aspect, 0.8, 1.6), 0.28), 1.0);

  float baseW = mix(0.18, 0.22, uDark);
  vec3 labSum = uBaseLab * baseW;
  float wSum = baseW;
  for (int i = 0; i < 4; i++) {
    vec2 d = (q - uPolePos[i].xy) * aspScale;
    float sig = uPolePos[i].z;
    float w = exp(-dot(d, d) / (2.0 * sig * sig));
    labSum += uPoleLab[i] * w;
    wSum += w;
  }
  vec3 bgLab = labSum / max(wSum, 1e-5);
  // Preserve vivid Polarity chroma across wide OKLab blends (zero muddy grey midpoint)
  bgLab.yz *= mix(1.10, 1.14, uDark);

  // Sculptural Helium diagonal luminous light shafts sweeping across the tile
  vec2 sUv = vUv;
  if (uVeilMode == 1) {
    sUv.x = 1.0 - sUv.x;
  } else if (uVeilMode == 2) {
    sUv = vec2(1.0 - sUv.x, 1.0 - sUv.y);
  }
  // Upper-corner sunlit highlight + sweeping diagonal beam + veiled-corner luminous wash
  float upperCorner = exp(-dot(sUv * vec2(1.25, 1.55), sUv * vec2(1.25, 1.55)) * 2.8);
  float beamAxis = sUv.x * 0.54 - sUv.y * 0.84;
  float diagBeam = exp(-pow((beamAxis + 0.24) * 2.55, 2.0)) * smoothstep(1.05, 0.0, sUv.x * 0.65 + sUv.y * 0.25);
  float veilGlow = exp(-dot((sUv - vec2(0.12, 0.96)) * vec2(0.85, 1.35), (sUv - vec2(0.12, 0.96)) * vec2(0.85, 1.35)) * 1.9);

  float shaftStrength = clamp(upperCorner * 0.64 + diagBeam * 0.44 + veilGlow * 0.40, 0.0, 1.0);
  bgLab = mix(bgLab, uShaftLab, shaftStrength * mix(0.46, 0.40, uDark));

  // Rich chromatic depth in the shadowed opposite corner so the luminous shaft pops like Helium
  float shadowCorner = exp(-dot((sUv - vec2(0.95, 0.16)) * vec2(0.95, 1.15), (sUv - vec2(0.95, 0.16)) * vec2(0.95, 1.15)) * 1.65);
  bgLab.x = clamp(
    bgLab.x + mix(0.025, 0.055, uDark) * shaftStrength - mix(0.06, 0.105, uDark) * shadowCorner,
    mix(0.52, 0.26, uDark),
    mix(0.97, 0.92, uDark)
  );

  // Continuous backdrop color used BOTH outside the screenshot AND as the exact veil mist color
  // (zero sdf-gated halo; the veiled UI edge dissolves seamlessly into this exact color!)
  vec3 bgCol = oklabToSrgb(bgLab);

  // --------------------------------------------------------------------------
  // 2. Centered Polarity UI screenshot geometry (aspect-preserving inset ~6% x 6.8%)
  // --------------------------------------------------------------------------
  const float PAD_X = 0.06;
  const float PAD_Y = 0.068;
  vec2 availCss = sizeCss * vec2(1.0 - 2.0 * PAD_X, 1.0 - 2.0 * PAD_Y);
  float shotAspect = uShotSize.x / max(uShotSize.y, 1.0);
  vec2 shotCss;
  if (availCss.x / max(availCss.y, 1.0) > shotAspect) {
    shotCss.y = availCss.y;
    shotCss.x = shotCss.y * shotAspect;
  } else {
    shotCss.x = availCss.x;
    shotCss.y = shotCss.x / max(shotAspect, 0.1);
  }

  vec2 shotHalf = shotCss * 0.5;
  vec2 shotCenter = sizeCss * 0.5;
  vec2 pShot = cssPx - shotCenter;
  vec2 shotUv = (cssPx - (shotCenter - shotHalf)) / max(shotCss, vec2(1.0));
  float cornerCss = min(12.0, min(shotCss.x, shotCss.y) * 0.08);

  float sdf = sdRoundedBox(pShot, shotHalf, cornerCss);
  // Uniform control flow derivative for crisp anti-aliased edge
  float sdfFw = max(fwidth(sdf), 0.75 / safeDpr);

  // --------------------------------------------------------------------------
  // 3. Helium continuous diagonal progressive ramp t in [0..1]
  // --------------------------------------------------------------------------
  float rampCoord;
  if (uVeilMode == 0) {
    // bottom-left
    rampCoord = shotUv.y + uVeilSlope * (1.0 - shotUv.x);
  } else if (uVeilMode == 1) {
    // bottom-right
    rampCoord = shotUv.y + uVeilSlope * shotUv.x;
  } else {
    // top-right (keeps bottom timeline seek bar & preview 100% razor-sharp)
    rampCoord = (1.0 - shotUv.y) + uVeilSlope * shotUv.x;
  }
  float t = smoothstep(uVeilRange.x, uVeilRange.y, rampCoord);
  float t2 = t * t;

  // Soft elevated drop shadow beneath the crisp un-veiled portion of the UI screenshot
  vec2 pShadow = pShot - vec2(0.0, 9.0);
  float shadowSdf = sdRoundedBox(pShadow, shotHalf - vec2(1.0), cornerCss);
  float shadowFalloff = exp(-max(shadowSdf, 0.0) * 0.068) * smoothstep(26.0, -3.0, shadowSdf);
  float shadowFade = 1.0 - smoothstep(0.04, 0.55, t);
  float shadowAmt = shadowFalloff * shadowFade * mix(0.20, 0.34, uDark);
  vec3 shadowTint = mix(vec3(0.11, 0.08, 0.20), vec3(0.03, 0.03, 0.08), uDark);
  vec3 bgShadowed = mix(bgCol, shadowTint, shadowAmt);

  // --------------------------------------------------------------------------
  // 4. Screenshot sampling: 100% razor-sharp single tap where t == 0,
  //    continuous 32-tap IGN-rotated golden-angle Vogel spiral blur 0 -> 11.5px
  // --------------------------------------------------------------------------
  // Soften the screenshot boundary symmetrically where t > 0 so the edge stays
  // 100% geometrically straight (zero pinching) while dissolving invisibly into bgCol
  float edgeSoft = mix(sdfFw, 11.0, pow(t, 1.55));
  float shotAlpha = 1.0 - smoothstep(-edgeSoft * 0.5, edgeSoft * 0.5, sdf);

  vec3 col = bgShadowed;
  if (shotAlpha > 0.001) {
    vec2 clampedUv = clamp(shotUv, vec2(0.001), vec2(0.999));
    vec3 shotSrgb;

    if (t <= 0.001) {
      // Hero focal area (~70%): exact crisp single tap, zero blur
      shotSrgb = texture(uShotTex, clampedUv, -0.25).rgb;
    } else {
      float blurCss = t2 * 11.5;
      vec2 blurUv = vec2(blurCss / max(shotCss.x, 1.0), blurCss / max(shotCss.y, 1.0));
      float texelRadius = blurCss * (uShotSize.x / max(shotCss.x, 1.0));
      float sampleLod = clamp(log2(max(texelRadius * 0.26, 1.0)), 0.0, 3.5);

      float rot = ign(devPx) * 6.2831853;
      float cRot = cos(rot);
      float sRot = sin(rot);
      mat2 spin = mat2(cRot, -sRot, sRot, cRot);

      vec3 accLin = vec3(0.0);
      float accW = 0.0;
      for (int i = 0; i < BLUR_TAPS; i++) {
        float fi = float(i);
        float rNorm = sqrt((fi + 0.5) / float(BLUR_TAPS));
        float th = fi * GOLDEN_ANGLE;
        vec2 disc = spin * (vec2(cos(th), sin(th)) * rNorm);
        vec2 tapUv = clamp(shotUv + disc * blurUv, vec2(0.001), vec2(0.999));
        // Smooth Gaussian-weighted Vogel disc prevents ring echoes on sharp UI text
        float w = exp(-1.65 * rNorm * rNorm);
        accLin += srgbToLinear(textureLod(uShotTex, tapUv, sampleLod).rgb) * w;
        accW += w;
      }
      shotSrgb = linearToSrgb(accLin / max(accW, 1e-4));
    }

    // Thin crisp luminous inner glass border (1px at 0.18 alpha), dissolving cleanly into veil
    float rimWidth = max(1.0, 0.9 / safeDpr);
    float rimMask = (1.0 - smoothstep(0.0, rimWidth, abs(sdf + 0.55))) * (1.0 - smoothstep(0.0, 0.45, t));
    vec3 rimCol = mix(vec3(1.0), bgCol, 0.22);
    shotSrgb = mix(shotSrgb, rimCol, rimMask * 0.18);

    // Translucent luminous Polarity mist veil sampled directly from the continuous backdrop
    // (matches bgCol seamlessly so the UI melts straight into the grained backdrop!)
    float veilAlpha = pow(t, 1.5) * 0.60;
    vec3 shotVeiled = mix(shotSrgb, bgCol, veilAlpha);

    col = mix(bgShadowed, shotVeiled, shotAlpha);
  }

  // --------------------------------------------------------------------------
  // 5. Tactile fine crystalline film grain across backdrop & diagonal veil
  //    (0.0 over the razor-sharp 70% focal UI so text/icons stay 100% pristine!)
  // --------------------------------------------------------------------------
  float veilGrainMask = pow(t, 1.12);
  float grainMask = clamp((1.0 - shotAlpha) + shotAlpha * veilGrainMask, 0.0, 1.0);
  if (grainMask > 0.001) {
    // Tactile ~1px crystalline mineral/film grain (consistent pitch across 1x & 2x Retina)
    float gFine = fineFilmGrain(cssPx * 1.15);
    float gMicro = fineFilmGrain(devPx + vec2(31.7, 13.9));
    float g = mix(gMicro, 0.72 * gFine + 0.28 * gMicro, step(1.35, safeDpr));
    float grainAmp = 0.044 * (1.0 + 0.20 * shaftStrength + 0.16 * t);
    col = clamp(col + vec3(g * grainAmp * grainMask), 0.0, 1.0);
  } else {
    // Imperceptible 0.5-LSB anti-banding dither on sharp UI
    col = clamp(col + (ign(devPx) - 0.5) / 255.0, 0.0, 1.0);
  }

  fragColor = vec4(col, 1.0);
}`;

type HeliumUniforms = {
  uRes: WebGLUniformLocation | null;
  uDpr: WebGLUniformLocation | null;
  uDark: WebGLUniformLocation | null;
  uShotSize: WebGLUniformLocation | null;
  uBaseLab: WebGLUniformLocation | null;
  uShaftLab: WebGLUniformLocation | null;
  uPoleLab: WebGLUniformLocation | null;
  uPolePos: WebGLUniformLocation | null;
  uPhase: WebGLUniformLocation | null;
  uVeilMode: WebGLUniformLocation | null;
  uVeilRange: WebGLUniformLocation | null;
  uVeilSlope: WebGLUniformLocation | null;
  uShotTex: WebGLUniformLocation | null;
  uBlueNoise: WebGLUniformLocation | null;
};

const uniformCache = new WeakMap<WebGLProgram, HeliumUniforms>();

function getUniforms(gl: WebGL2RenderingContext, prog: WebGLProgram): HeliumUniforms {
  let u = uniformCache.get(prog);
  if (u) return u;
  const loc = (n: string) => gl.getUniformLocation(prog, n);
  const arr = (n: string) => gl.getUniformLocation(prog, `${n}[0]`) ?? gl.getUniformLocation(prog, n);
  u = {
    uRes: loc("uRes"),
    uDpr: loc("uDpr"),
    uDark: loc("uDark"),
    uShotSize: loc("uShotSize"),
    uBaseLab: loc("uBaseLab"),
    uShaftLab: loc("uShaftLab"),
    uPoleLab: arr("uPoleLab"),
    uPolePos: arr("uPolePos"),
    uPhase: loc("uPhase"),
    uVeilMode: loc("uVeilMode"),
    uVeilRange: loc("uVeilRange"),
    uVeilSlope: loc("uVeilSlope"),
    uShotTex: loc("uShotTex"),
    uBlueNoise: loc("uBlueNoise"),
  };
  uniformCache.set(prog, u);
  return u;
}

type PackedHeliumColors = {
  baseLab: Float32Array;
  shaftLab: Float32Array;
  poleLab: Float32Array;
  polePos: Float32Array;
  phase: readonly [number, number];
};

function packHeliumColors(colorway: HeliumColorway, theme: ResolvedTheme): PackedHeliumColors {
  const spec = HELIUM_COLORWAYS[colorway] ?? HELIUM_COLORWAYS.lagoon;
  const pal = spec[theme];
  const baseLab = new Float32Array(srgbToOklab(parseHexRgb(pal.base, pal.base)));
  const shaftLab = new Float32Array(srgbToOklab(parseHexRgb(pal.shaft, pal.shaft)));

  const poleLab = new Float32Array(12);
  const polePos = new Float32Array(12);
  for (let i = 0; i < 4; i++) {
    const pos = spec.layout[i];
    polePos[i * 3] = pos.x;
    polePos[i * 3 + 1] = pos.y;
    polePos[i * 3 + 2] = pos.sigma;

    const hex = pal.poles[i];
    const lab = srgbToOklab(parseHexRgb(hex, hex));
    poleLab[i * 3] = lab[0];
    poleLab[i * 3 + 1] = lab[1];
    poleLab[i * 3 + 2] = lab[2];
  }

  return { baseLab, shaftLab, poleLab, polePos, phase: spec.phase };
}

function resolveVeilParams(veilSide: HeliumVeilSide, veilStart?: number): {
  mode: number;
  range: [number, number];
  slope: number;
} {
  if (veilSide === "top-right") {
    const start = veilStart ?? 0.99;
    return { mode: 2, range: [start, start + 0.48], slope: 0.46 };
  }
  const start = veilStart ?? 0.84;
  return {
    mode: veilSide === "bottom-right" ? 1 : 0,
    range: [start, start + 0.46],
    slope: 0.30,
  };
}

export type HeliumCardMountOptions = {
  box: HTMLElement;
  canvas: HTMLCanvasElement;
  shot: CardShot;
  colorway: HeliumColorway;
  veilSide: HeliumVeilSide;
  /** Optional custom start offset for the diagonal progressive-blur ramp. */
  veilStart?: number;
  onFirstFrame?: () => void;
  onContextLost?: () => void;
};

export type HeliumCardController = {
  setVisible: (visible: boolean) => void;
  setActive: (active: boolean) => void;
  dispose: () => void;
};

/**
 * Mounts a static, render-once WebGL2 Helium progressive-blur feature card onto
 * the shared `GlEngine` (0 idle GPU cost: renders only on load, theme toggle,
 * resize, or context restore).
 */
export function mountHeliumCard(opts: HeliumCardMountOptions): HeliumCardController | null {
  const engine = getGlEngine();
  if (!engine.available || !engine.isWebGL2) return null;

  let theme: ResolvedTheme = getResolvedTheme();
  let dpr = Math.min(window.devicePixelRatio || 1, MAX_DPR);
  let effectiveDpr = dpr;
  let colors = packHeliumColors(opts.colorway, theme);
  const veil = resolveVeilParams(opts.veilSide, opts.veilStart);

  let registered = false;
  let disposed = false;

  const acquireForTheme = (targetTheme: ResolvedTheme, onReady: () => void) => {
    const primaryUrl = targetTheme === "dark" ? opts.shot.dark : opts.shot.light;
    const fallbackUrl = targetTheme === "dark" ? opts.shot.light : opts.shot.dark;
    let handle = engine.acquireImageTexture(primaryUrl, () => {
      if (disposed) return;
      if (handle.hasFailed() && fallbackUrl && fallbackUrl !== primaryUrl) {
        const prev = handle;
        handle = engine.acquireImageTexture(fallbackUrl, onReady);
        prev.release();
        return;
      }
      onReady();
    });
    return {
      url: primaryUrl,
      getTexture: () => handle.getTexture(),
      isReady: () => handle.isReady(),
      getSize: () => handle.getSize(),
      release: () => handle.release(),
    };
  };

  let activeTex = acquireForTheme(theme, () => {
    if (disposed) return;
    surface.dirty = true;
    if (registered && surface.visible) engine.requestRender(surface);
  });
  let pendingTex: ReturnType<typeof acquireForTheme> | null = null;

  const syncLayout = (): boolean => {
    dpr = Math.min(window.devicePixelRatio || 1, MAX_DPR);
    const boxRect = opts.box.getBoundingClientRect();
    const cssW = boxRect.width > 0 ? boxRect.width : opts.box.clientWidth;
    const cssH = boxRect.height > 0 ? boxRect.height : opts.box.clientHeight;
    const w = Math.max(1, Math.round(cssW * dpr));
    const h = Math.max(1, Math.round(cssH * dpr));

    let changed = false;
    if (surface.width !== w || surface.height !== h) {
      surface.width = w;
      surface.height = h;
      changed = true;
    }
    effectiveDpr = cssH > 0 ? h / cssH : dpr;
    if (changed) surface.dirty = true;
    return changed;
  };

  const surface: GlSurface = {
    canvas: opts.canvas,
    alpha: false,
    requireWebGL2: true,
    width: 1,
    height: 1,
    visible: false,
    animate: false, // Static render-once (0 idle GPU cost)
    highFps: false,
    dirty: true,
    onFirstFrame: opts.onFirstFrame,
    onContextLost: opts.onContextLost,
    onContextRestored: () => {
      theme = getResolvedTheme();
      colors = packHeliumColors(opts.colorway, theme);
      syncLayout();
      surface.dirty = true;
    },
    render(glBase: GlContext, isWebGL2: boolean, eng: GlEngine): boolean {
      if (!isWebGL2) return false;
      const gl = glBase as WebGL2RenderingContext;

      // Swap in pending theme texture as soon as it is uploaded
      if (pendingTex && pendingTex.isReady()) {
        activeTex.release();
        activeTex = pendingTex;
        pendingTex = null;
      }

      const shotTex = activeTex.getTexture();
      if (!shotTex) return false;

      const prog = eng.getProgram("helium-card:v3", VERT_300, FRAG_300);
      if (!prog) return false;
      const bnTex = eng.getBlueNoiseTexture();
      if (!bnTex) return false;

      gl.useProgram(prog);
      const u = getUniforms(gl, prog);

      gl.activeTexture(gl.TEXTURE0);
      gl.bindTexture(gl.TEXTURE_2D, shotTex);
      if (u.uShotTex) gl.uniform1i(u.uShotTex, 0);

      gl.activeTexture(gl.TEXTURE1);
      gl.bindTexture(gl.TEXTURE_2D, bnTex);
      if (u.uBlueNoise) gl.uniform1i(u.uBlueNoise, 1);

      const [natW, natH] = activeTex.getSize();
      const shotW = natW > 0 ? natW : opts.shot.width;
      const shotH = natH > 0 ? natH : opts.shot.height;

      if (u.uRes) gl.uniform2f(u.uRes, surface.width, surface.height);
      if (u.uDpr) gl.uniform1f(u.uDpr, effectiveDpr);
      if (u.uDark) gl.uniform1f(u.uDark, theme === "dark" ? 1.0 : 0.0);
      if (u.uShotSize) gl.uniform2f(u.uShotSize, shotW, shotH);

      if (u.uBaseLab) gl.uniform3fv(u.uBaseLab, colors.baseLab);
      if (u.uShaftLab) gl.uniform3fv(u.uShaftLab, colors.shaftLab);
      if (u.uPoleLab) gl.uniform3fv(u.uPoleLab, colors.poleLab);
      if (u.uPolePos) gl.uniform3fv(u.uPolePos, colors.polePos);
      if (u.uPhase) gl.uniform2f(u.uPhase, colors.phase[0], colors.phase[1]);

      if (u.uVeilMode) gl.uniform1i(u.uVeilMode, veil.mode);
      if (u.uVeilRange) gl.uniform2f(u.uVeilRange, veil.range[0], veil.range[1]);
      if (u.uVeilSlope) gl.uniform1f(u.uVeilSlope, veil.slope);

      eng.drawFullscreenTriangle(prog, "aPos");

      gl.activeTexture(gl.TEXTURE1);
      gl.bindTexture(gl.TEXTURE_2D, null);
      gl.activeTexture(gl.TEXTURE0);
      gl.bindTexture(gl.TEXTURE_2D, null);

      return true;
    },
  };

  const onLayoutChange = () => {
    if (disposed) return;
    if (syncLayout() && registered && surface.visible) {
      engine.requestRender(surface);
    }
  };

  const boxRo = new ResizeObserver(onLayoutChange);
  boxRo.observe(opts.box);
  syncLayout();

  window.addEventListener("resize", onLayoutChange, { passive: true });

  const settleRaf = requestAnimationFrame(() => {
    onLayoutChange();
  });

  const stopTheme = onThemeChange((nextTheme) => {
    if (disposed || nextTheme === theme) return;
    theme = nextTheme;
    colors = packHeliumColors(opts.colorway, theme);

    const nextUrl = theme === "dark" ? opts.shot.dark : opts.shot.light;
    if (nextUrl === activeTex.url) {
      surface.dirty = true;
      if (registered && surface.visible) engine.requestRender(surface);
      return;
    }

    if (pendingTex) {
      pendingTex.release();
      pendingTex = null;
    }
    pendingTex = acquireForTheme(theme, () => {
      if (disposed) return;
      surface.dirty = true;
      if (registered && surface.visible) engine.requestRender(surface);
    });
    // Repaint backdrop immediately with new palette while incoming shot decodes
    surface.dirty = true;
    if (registered && surface.visible) engine.requestRender(surface);
  });

  const registerIfNeeded = () => {
    if (registered || disposed) return;
    if (engine.register(surface)) {
      registered = true;
    }
  };

  const releaseBacking = () => {
    if (registered) {
      engine.unregister(surface);
      registered = false;
    }
    opts.canvas.width = 0;
    opts.canvas.height = 0;
    delete opts.canvas.dataset.ready;
    surface.dirty = true;
  };

  return {
    setVisible(visible: boolean) {
      if (disposed) return;
      surface.visible = visible;
      if (visible) {
        registerIfNeeded();
        syncLayout();
        surface.dirty = true;
        engine.requestRender(surface);
      }
    },
    setActive(active: boolean) {
      if (disposed) return;
      if (active) {
        registerIfNeeded();
      } else if (!surface.visible) {
        releaseBacking();
      }
    },
    dispose() {
      if (disposed) return;
      disposed = true;
      cancelAnimationFrame(settleRaf);
      stopTheme();
      window.removeEventListener("resize", onLayoutChange);
      boxRo.disconnect();
      if (registered) {
        engine.unregister(surface);
        registered = false;
      }
      activeTex.release();
      pendingTex?.release();
      pendingTex = null;
    },
  };
}
