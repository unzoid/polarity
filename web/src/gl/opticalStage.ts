import { getGlEngine, prefersReducedMotion, type GlContext, type GlEngine, type GlSurface } from "./engine";
import {
  computeFocusTarget,
  computePlaneSize,
  perspectiveDistance,
  resolveStagePreset,
  type StagePresetName,
} from "./presets";
import { getResolvedTheme, onThemeChange, readColorToken, type ResolvedTheme } from "./tokens";

export type Shot = {
  id: string;
  light: string;
  dark: string;
  lightSm: string;
  darkSm: string;
  width: number;
  height: number;
  alt: string;
  credit?: string;
};

/** Exact cubic-bezier(0.23, 1, 0.32, 1) (--ease-out) evaluator for the 1100 ms focus pull. */
function easeOutStrong(t: number): number {
  if (t <= 0) return 0;
  if (t >= 1) return 1;
  let u = t;
  for (let i = 0; i < 6; i++) {
    const inv = 1 - u;
    const x = 3 * inv * inv * u * 0.23 + 3 * inv * u * u * 0.32 + u * u * u;
    const dx = 3 * inv * inv * 0.23 + 6 * inv * u * (0.32 - 0.23) + 3 * u * u * (1 - 0.32);
    if (Math.abs(dx) < 1e-6) break;
    u = Math.max(0, Math.min(1, u - (x - t) / dx));
  }
  const inv = 1 - u;
  return 3 * inv * inv * u + 3 * inv * u * u + u * u * u;
}

/**
 * Build CSS-matched orthonormal rotation matrix R = Rz(roll) * Rx(pitch) * Ry(yaw)
 * in CSS 3D coordinates (+X right, +Y down, +Z toward viewer).
 * Returns columns [axisU, axisV, axisN].
 */
function buildRotationColumns(
  yawDeg: number,
  pitchDeg: number,
  rollDeg: number,
): { u: [number, number, number]; v: [number, number, number]; n: [number, number, number] } {
  const rad = Math.PI / 180;
  const a = pitchDeg * rad;
  const b = yawDeg * rad;
  const c = rollDeg * rad;

  const ca = Math.cos(a), sa = Math.sin(a);
  const cb = Math.cos(b), sb = Math.sin(b);
  const cc = Math.cos(c), sc = Math.sin(c);

  // Rx(a) * Ry(b)
  const r00 = cb;
  const r01 = 0;
  const r02 = sb;
  const r10 = sa * sb;
  const r11 = ca;
  const r12 = -sa * cb;
  const r20 = -ca * sb;
  const r21 = sa;
  const r22 = ca * cb;

  // R = Rz(c) * (Rx(a) * Ry(b))
  const m00 = cc * r00 - sc * r10;
  const m01 = cc * r01 - sc * r11;
  const m02 = cc * r02 - sc * r12;

  const m10 = sc * r00 + cc * r10;
  const m11 = sc * r01 + cc * r11;
  const m12 = sc * r02 + cc * r12;

  const m20 = r20;
  const m21 = r21;
  const m22 = r22;

  return {
    u: [m00, m10, m20],
    v: [m01, m11, m21],
    n: [m02, m12, m22],
  };
}

// ============================================================================
// Multi-Pass Linear-Light Optical Pipeline (Superlogical Rex architecture)
//
// Pass 1 (sceneFbo, full res, RGBA16F):
//   Analytic 3D ray-plane projection, sRGB -> linear decode, sharp mip-biased
//   screenshot sampling, exact analytical box-filtered RGB subpixel triad mask
//   (Gap 0.055, Rows 0.07..0.93, Glass glow 0.06, energy-conserving gain ~3.5x,
//   Detail AA fade), Gaussian Light Pool, Fresnel glass sheen, top-left rim.
//
// Pass 2 (dofFbo, full res, RGBA16F):
//   Real linear-light Depth of Field gathering Pass 1 via a 64-tap golden-angle
//   Vogel spiral with per-pixel IGN rotation, mipmapped lens-MTF softening,
//   luminance-weighted highlight discs, and subtle lateral CA at large CoC.
//   Sharp focal band takes an exact 1:1 texel fetch (zero subpixel softening).
//
// Pass 3 (bloomFboA / bloomFboB, 1/4 res, RGBA16F):
//   4-tap downsample + per-channel soft-knee bright extraction in linear light,
//   followed by 3 progressive iterations of separable 9-tap Gaussian blur (H+V).
//
// Pass 4 (target backbuffer):
//   Combines DOF + per-channel bloom in linear light, applies gentle C2 filmic
//   tanh shoulder + soft optical vignette + exact linear -> sRGB + 0.5-LSB
//   de-banding dither (zero visible grain/noise), composited over soft down-right
//   projected drop shadow with premultiplied transparent alpha.
// ============================================================================

const VERT_300 = `#version 300 es
in vec2 aPos;
void main() { gl_Position = vec4(aPos, 0.0, 1.0); }`;

const COMMON_GLSL = `
vec3 srgbToLinear(vec3 c) {
  c = max(c, vec3(0.0));
  vec3 lo = c / 12.92;
  vec3 hi = pow((c + 0.055) / 1.055, vec3(2.4));
  return mix(lo, hi, step(vec3(0.04045), c));
}

vec3 linearToSrgb(vec3 c) {
  c = max(c, vec3(0.0));
  vec3 lo = c * 12.92;
  vec3 hi = 1.055 * pow(c, vec3(1.0 / 2.4)) - 0.055;
  return mix(lo, hi, step(vec3(0.0031308), c));
}

float ign(vec2 p) {
  return fract(52.9829189 * fract(dot(p, vec2(0.06711056, 0.00583715))));
}

// Signed distance in plane-local CSS px to rounded rectangle [0..1] x [0..1]
float sdRoundedPlane(vec2 uv, vec2 planeCss, float radius) {
  vec2 p = (uv - 0.5) * planeCss;
  vec2 b = planeCss * 0.5 - vec2(radius);
  vec2 q = abs(p) - b;
  return length(max(q, 0.0)) + min(max(q.x, q.y), 0.0) - radius;
}

struct PlaneHit {
  float valid;
  vec2 uv;
  vec3 pHit;
  vec3 rd;
  float sdf;
  float cocCss;
};

PlaneHit projectToPlane(
  vec2 s,
  vec2 planeCss,
  vec2 targetCss,
  vec2 focusUv,
  float cameraDist,
  float zoom,
  float focusBand,
  float maxCocCss,
  float cocMul,
  float tiltDeg,
  float cornerCss,
  vec3 axisU,
  vec3 axisV,
  vec3 axisN
) {
  PlaneHit h;
  vec3 ro = vec3(0.0, 0.0, cameraDist);
  vec3 rd = vec3(s.x, s.y, -cameraDist);
  vec3 p0 = vec3(targetCss.x, targetCss.y, 0.0);

  float denom = dot(rd, axisN);
  float validRay = step(denom, -1e-4);
  float t = validRay > 0.5 ? dot(p0 - ro, axisN) / min(denom, -1e-4) : 1.0;
  validRay *= step(0.05, t);

  vec3 pHit = ro + t * rd;
  vec3 dP = pHit - p0;
  float invZoom = 1.0 / max(zoom, 1e-4);
  float lx = dot(dP, axisU) * invZoom;
  float ly = dot(dP, axisV) * invZoom;
  vec2 uv = focusUv + vec2(lx / planeCss.x, ly / planeCss.y);

  float sdf = sdRoundedPlane(uv, planeCss, cornerCss);

  float shotAspect = planeCss.x / max(planeCss.y, 1.0);
  float zMetric = abs(pHit.z) / max(planeCss.x, 1.0);
  vec2 pPlane = (uv - focusUv) * vec2(1.0, 1.0 / shotAspect);
  float macroRadial = length(pPlane) * 0.56 * (1.0 - smoothstep(10.0, 26.0, tiltDeg));
  float defocusDist = max(zMetric, macroRadial);

  float cocRange = mix(0.32, 0.26, step(1.4, zoom));
  float cocNorm = smoothstep(focusBand, focusBand + cocRange, defocusDist);
  float cocCss = cocNorm * maxCocCss * cocMul;

  h.valid = validRay;
  h.uv = uv;
  h.pHit = pHit;
  h.rd = rd;
  h.sdf = sdf;
  h.cocCss = cocCss;
  return h;
}
`;

// PASS 1: Linear-light display emission + analytical RGB subpixel triad mask + glass optics
const PASS1_FRAG = `#version 300 es
precision highp float;

out vec4 fragColor;

uniform vec2 uSize;          // (w, h) in device px
uniform float uDpr;
uniform vec2 uStageCss;
uniform vec2 uPlaneCss;
uniform vec2 uTargetCss;
uniform vec2 uFocus;
uniform float uCameraDist;
uniform float uZoom;
uniform float uFocusBand;
uniform float uMaxCocCss;
uniform float uCocMul;
uniform float uTiltDeg;
uniform float uCornerCss;

uniform vec3 uAxisU;
uniform vec3 uAxisV;
uniform vec3 uAxisN;

uniform sampler2D uTexA;
uniform sampler2D uTexB;
uniform float uTexMix;

uniform vec2 uDisplayRes;    // virtual display pixel grid (square cells)
uniform float uSubLight;     // subpixel mask blend in light theme
uniform float uSubDark;      // subpixel mask blend in dark theme
uniform float uIsDark;
uniform vec3 uRimCol;
uniform float uHdrEncode;    // 1.0 on RGBA16F, 0.25 on RGBA8 fallback
${COMMON_GLSL}

// Exact analytical box-filtered average of a unit-period pulse [a, b] over width w.
// Guarantees 100% energy conservation and zero moire at any 3D tilt angle or DPR.
float periodicPulseAA(float x, float a, float b, float w) {
  float d = b - a;
  float s0 = x - 0.5 * w - a;
  float s1 = x + 0.5 * w - a;
  float i0 = floor(s0) * d + min(fract(s0), d);
  float i1 = floor(s1) * d + min(fract(s1), d);
  return (i1 - i0) / max(w, 1e-4);
}

vec3 sampleShotLinear(vec2 uv) {
  // Sharp -0.35 mip bias matches photo-2.jpg ("Twin frame -> Mip bias: -0.35")
  vec3 a = srgbToLinear(texture(uTexA, uv, -0.35).rgb);
  if (uTexMix <= 0.001) return a;
  vec3 b = srgbToLinear(texture(uTexB, uv, -0.35).rgb);
  return mix(a, b, uTexMix);
}

void main() {
  vec2 px = vec2(gl_FragCoord.x, uSize.y - gl_FragCoord.y); // top-left device px
  vec2 css = px / max(uDpr, 0.5);
  vec2 s = css - uStageCss * 0.5;

  PlaneHit hit = projectToPlane(
    s, uPlaneCss, uTargetCss, uFocus, uCameraDist, uZoom,
    uFocusBand, uMaxCocCss, uCocMul, uTiltDeg, uCornerCss,
    uAxisU, uAxisV, uAxisN
  );

  // Compute all screen-space derivatives in uniform control flow
  float sdfFw = max(fwidth(hit.sdf), 0.35);
  vec2 pxCoord = hit.uv * uDisplayRes;
  float fwX = max(length(vec2(dFdx(pxCoord.x), dFdy(pxCoord.x))), 1e-4);
  float fwY = max(length(vec2(dFdx(pxCoord.y), dFdy(pxCoord.y))), 1e-4);

  if (hit.valid < 0.5) {
    fragColor = vec4(0.0);
    return;
  }

  float planeAlpha = 1.0 - smoothstep(-sdfFw * 0.5, sdfFw * 0.5, hit.sdf);
  if (planeAlpha <= 0.001) {
    fragColor = vec4(0.0);
    return;
  }

  vec2 cUv = clamp(hit.uv, 0.0, 1.0);
  vec3 colLin = sampleShotLinear(cUv);

  // --- Physical RGB Subpixel Triad Mask (photo-2.jpg & design-spec-v3 §C) ---
  // Stripes: R . G . B, Gap: 0.055 (half-gap 0.0275), Rows: 0.11 .. 0.89,
  // Glass glow: 0.06, exact energy-conserving gain = 1 / fill.
  // Tighter wY (0.72x) preserves crisp 2D horizontal black-matrix rows alongside vertical RGB stripes.
  float wX = clamp(fwX * 0.94, 0.01, 1.0);
  float wY = clamp(fwY * 0.72, 0.01, 1.0);

  float rCov = periodicPulseAA(pxCoord.x, 0.02750, 0.30583, wX);
  float gCov = periodicPulseAA(pxCoord.x, 0.36083, 0.63917, wX);
  float bCov = periodicPulseAA(pxCoord.x, 0.69417, 0.97250, wX);
  float rowCov = periodicPulseAA(pxCoord.y, 0.10, 0.90, wY);

  const float GLASS_GLOW = 0.06;
  const float STRIPE_FILL = 0.2783333 * 0.80;
  const float TOTAL_FILL = GLASS_GLOW + (1.0 - GLASS_GLOW) * STRIPE_FILL;
  const float MASK_GAIN = 1.0 / TOTAL_FILL;

  vec3 rectMask = (vec3(GLASS_GLOW) + (1.0 - GLASS_GLOW) * vec3(rCov, gCov, bCov) * rowCov) * MASK_GAIN;

  // Band-limited 1st-harmonic triad + row mask (zero 2nd/3rd harmonics -> mathematically Moire-free
  // at 1x DPR when cell pitch is ~3.1-3.4 device px on tilted planes; exact spatial mean = 1.0).
  float hRow = 1.0 - 0.30 * cos(6.2831853 * pxCoord.y);
  vec3 hRgb = vec3(
    1.0 + 0.88 * cos(6.2831853 * (pxCoord.x - 0.1666667)),
    1.0 + 0.88 * cos(6.2831853 * (pxCoord.x - 0.5000000)),
    1.0 + 0.88 * cos(6.2831853 * (pxCoord.x - 0.8333333))
  );
  vec3 harmMask = hRgb * hRow;

  float maxFw = max(fwX, fwY);
  // Smoothly crossfade from sharp rectangular phosphor bars (2x Retina) to pure 1st-harmonic (1x DPR)
  float harmBlend = smoothstep(0.21, 0.29, maxFw);
  vec3 subMask = mix(rectMask, harmMask, harmBlend);

  // Lift dark-mode panel black floor subtly (L* ~ 8) so the black matrix reads on dark UI
  vec3 baseLin = colLin + vec3(0.0042) * uIsDark;

  // Anti-aliasing Detail node: fades smoothly before cells drop under ~2.5 device px (zero moire at DPR 1)
  // Also gently attenuates 1x harmonic depth (~0.62x) so 1x reads as refined screen weave, never stripes
  float detailFac = 1.0 - smoothstep(0.34, 0.45, maxFw);
  float dpr1Atten = mix(1.0, 0.62, harmBlend);
  // Start melting RGB stripes right as optical defocus begins (zero intermediate checkerboard Moire!)
  float cocFade = 1.0 - smoothstep(0.35, 2.20, hit.cocCss);

  // Luminance-aware modulation ceiling so pure light-mode whites keep >=97% mean luminance
  // and <=12% modulation (matching Rex light UI), dark UI chrome keeps rich OLED cells,
  // and sunlit midtone video frames in dark mode stay effortlessly photographic
  float lumaLin = dot(baseLin, vec3(0.2126, 0.7152, 0.0722));
  float lightMod = mix(uSubLight, uSubLight * 0.54, smoothstep(0.35, 0.90, lumaLin));
  float darkMod = mix(uSubDark, uSubDark * 0.56, smoothstep(0.14, 0.58, lumaLin));
  float subMix = detailFac * dpr1Atten * cocFade * mix(lightMod, darkMod, uIsDark);

  vec3 screenLin = mix(baseLin, baseLin * subMask, subMix);

  // --- Glass Optics (photo-2.jpg: Light Pool + Fresnel Sheen + Rim) ---
  float shotAspect = uPlaneCss.y / max(uPlaneCss.x, 1.0);
  vec2 poolD = (hit.uv - vec2(0.32, 0.34)) * vec2(1.0, shotAspect);
  float poolG = exp(-dot(poolD, poolD) / (2.0 * 0.46 * 0.46));
  float lightPool = mix(mix(0.95, 0.85, uIsDark), mix(1.04, 1.08, uIsDark), poolG);
  screenLin *= lightPool;

  // Fresnel sheen as the display glass turns edge-on: pow(1 - N.V, 4), sheen ~0.010-0.022
  vec3 viewDir = normalize(-hit.rd);
  float ndotv = clamp(dot(uAxisN, viewDir), 0.0, 1.0);
  float fresnel = pow(1.0 - ndotv, 4.0);
  screenLin += vec3(0.92, 0.96, 1.0) * fresnel * mix(0.010, 0.020, uIsDark) * lightPool;

  // Subtle top-left glass edge catch-light rim (rendered before DOF so blurred edges soften naturally)
  float rimW = clamp(1.25 / max(uDpr, 1.0), 0.6, 1.25);
  float rimBand = 1.0 - smoothstep(0.0, max(sdfFw, rimW) * 1.15, abs(hit.sdf + rimW * 0.5));
  float topLeft = clamp(
    (1.0 - smoothstep(0.0, 0.018, hit.uv.y)) + (1.0 - smoothstep(0.0, 0.014, hit.uv.x)),
    0.0,
    1.0
  );
  screenLin += srgbToLinear(uRimCol) * rimBand * topLeft * mix(0.025, 0.055, uIsDark);

  fragColor = vec4(screenLin * planeAlpha * uHdrEncode, planeAlpha);
}`;

// PASS 2: Real linear-light Depth of Field (64-tap golden-angle Vogel spiral gathering Pass 1)
const PASS2_FRAG = `#version 300 es
precision highp float;

out vec4 fragColor;

uniform vec2 uSize;
uniform float uDpr;
uniform vec2 uStageCss;
uniform vec2 uPlaneCss;
uniform vec2 uTargetCss;
uniform vec2 uFocus;
uniform float uCameraDist;
uniform float uZoom;
uniform float uFocusBand;
uniform float uMaxCocCss;
uniform float uCocMul;
uniform float uTiltDeg;
uniform float uCornerCss;

uniform vec3 uAxisU;
uniform vec3 uAxisV;
uniform vec3 uAxisN;

uniform sampler2D uSceneTex;
uniform float uHasSceneMip;
uniform float uIsDark;
uniform float uHdrEncode;
${COMMON_GLSL}

const float GOLDEN_ANGLE = 2.39996323;
const int DOF_TAPS = 64;

void main() {
  vec2 px = vec2(gl_FragCoord.x, uSize.y - gl_FragCoord.y);
  vec2 css = px / max(uDpr, 0.5);
  vec2 s = css - uStageCss * 0.5;

  PlaneHit hit = projectToPlane(
    s, uPlaneCss, uTargetCss, uFocus, uCameraDist, uZoom,
    uFocusBand, uMaxCocCss, uCocMul, uTiltDeg, uCornerCss,
    uAxisU, uAxisV, uAxisN
  );

  if (hit.valid < 0.5) {
    fragColor = vec4(0.0);
    return;
  }

  // Razor-sharp focus band: exact 1:1 fetch preserves every crisp RGB subpixel triad!
  if (hit.cocCss < 0.35) {
    fragColor = texelFetch(uSceneTex, ivec2(gl_FragCoord.xy), 0);
    return;
  }

  // Quick skip far outside blurred plane reach
  if (hit.sdf > hit.cocCss * 1.45 + 6.0) {
    fragColor = vec4(0.0);
    return;
  }

  float cocDevPx = hit.cocCss * uDpr;
  vec2 invSize = 1.0 / max(uSize, vec2(1.0));
  vec2 minUv = 0.5 * invSize;
  vec2 maxUv = 1.0 - minUv;

  // Match mip LOD to inter-tap ring spacing so intermediate & wide bokeh stay 100% silky
  float sampleLod = uHasSceneMip > 0.5 ? clamp(log2(max(cocDevPx * 0.24, 1.0)), 0.0, 4.5) : 0.0;

  // Per-pixel IGN rotational jitter eliminates concentric spiral banding
  float rot = ign(gl_FragCoord.xy) * 6.2831853;
  float cRot = cos(rot);
  float sRot = sin(rot);
  mat2 spin = mat2(cRot, -sRot, sRot, cRot);

  // Subtle lateral chromatic dispersion ONLY at large CoC (> 4 CSS px)
  float dispDevPx = hit.cocCss > 4.0 ? min(0.65, (hit.cocCss - 4.0) * 0.055) * uDpr : 0.0;
  vec2 radDirGl = length(s) > 1.0 ? normalize(vec2(s.x, -s.y)) : vec2(1.0, 0.0);
  vec2 dispUv = radDirGl * dispDevPx * invSize;

  float invHdr = 1.0 / max(uHdrEncode, 1e-4);
  float hiBoost = mix(0.55, 2.2, uIsDark);

  vec3 accRgb = vec3(0.0);
  float accA = 0.0;
  float accW = 0.0;

  for (int i = 0; i < DOF_TAPS; i++) {
    float fi = float(i);
    float r = sqrt((fi + 0.5) / float(DOF_TAPS)) * cocDevPx;
    float th = fi * GOLDEN_ANGLE;
    vec2 discPx = spin * (vec2(cos(th), sin(th)) * r);
    vec2 tapUv = clamp((gl_FragCoord.xy + discPx) * invSize, minUv, maxUv);

    vec4 tap;
    if (dispDevPx > 0.03) {
      vec4 tapG = textureLod(uSceneTex, tapUv, sampleLod);
      float tapR = textureLod(uSceneTex, clamp(tapUv + dispUv, minUv, maxUv), sampleLod).r;
      float tapB = textureLod(uSceneTex, clamp(tapUv - dispUv, minUv, maxUv), sampleLod).b;
      tap = vec4(tapR, tapG.g, tapB, tapG.a);
    } else {
      tap = textureLod(uSceneTex, tapUv, sampleLod);
    }

    vec3 linPremul = tap.rgb * invHdr;
    float luma = dot(linPremul, vec3(0.2126, 0.7152, 0.0722));
    // Luminance-weighted bokeh highlights in linear light (creamy highlight discs)
    float w = 1.0 + smoothstep(0.45, 1.5, luma) * hiBoost;

    accRgb += linPremul * w;
    accA += tap.a * w;
    accW += mix(1.0, w, tap.a);
  }

  float invW = 1.0 / max(accW, 1e-4);
  fragColor = vec4((accRgb * invW) * uHdrEncode, clamp(accA * invW, 0.0, 1.0));
}`;

// PASS 3a: Quarter-res downsample + per-channel linear soft-knee bright extraction
const PASS3_EXTRACT_FRAG = `#version 300 es
precision highp float;

out vec4 fragColor;

uniform sampler2D uDofTex;
uniform vec2 uBloomSize;
uniform vec2 uFullTexel;
uniform float uIsDark;
uniform float uHdrEncode;

vec3 softKnee(vec3 x, float thresh, float knee) {
  vec3 rq = clamp(x - (thresh - knee), vec3(0.0), vec3(2.0 * knee));
  rq = (rq * rq) / max(4.0 * knee, 1e-4);
  return max(x - thresh, rq);
}

void main() {
  vec2 uv = gl_FragCoord.xy / max(uBloomSize, vec2(1.0));
  vec2 minUv = 0.5 * uFullTexel;
  vec2 maxUv = 1.0 - minUv;

  // 4-tap box downsample integrates subpixel triads cleanly into smooth linear color
  vec2 o = uFullTexel;
  vec3 c0 = texture(uDofTex, clamp(uv + vec2(-o.x, -o.y), minUv, maxUv)).rgb;
  vec3 c1 = texture(uDofTex, clamp(uv + vec2( o.x, -o.y), minUv, maxUv)).rgb;
  vec3 c2 = texture(uDofTex, clamp(uv + vec2(-o.x,  o.y), minUv, maxUv)).rgb;
  vec3 c3 = texture(uDofTex, clamp(uv + vec2( o.x,  o.y), minUv, maxUv)).rgb;

  vec3 lin = (c0 + c1 + c2 + c3) * (0.25 / max(uHdrEncode, 1e-4));

  // Per-channel soft-knee extraction:
  // - Dark mode: crisp 8-16px glow favoring saturated UI accents (violet/gold/aurora) while
  //   keeping flat solid-white pills tight & clean (no 40px milky fog halo)
  // - Light mode: chroma x luminance gated so ONLY saturated accents bloom (white never bleeds into text!)
  float maxC = max(lin.r, max(lin.g, lin.b));
  float minC = min(lin.r, min(lin.g, lin.b));
  float chroma = maxC - minC;
  vec3 extracted;
  if (uIsDark > 0.5) {
    float sat = smoothstep(0.08, 0.42, chroma);
    float darkThresh = mix(0.62, 0.34, sat);
    float darkWeight = mix(0.38, 1.05, sat);
    extracted = softKnee(lin, darkThresh, 0.22) * darkWeight;
  } else {
    float chromaGate = smoothstep(0.10, 0.36, chroma);
    extracted = softKnee(lin, 0.22, 0.16) * chromaGate;
  }
  extracted = min(extracted, vec3(2.4));

  fragColor = vec4(extracted * uHdrEncode, 1.0);
}`;

// PASS 3b: Separable 9-tap (5 hardware-bilinear fetches) Gaussian blur at 1/4 res
const PASS3_BLUR_FRAG = `#version 300 es
precision highp float;

out vec4 fragColor;

uniform sampler2D uSrcTex;
uniform vec2 uBloomSize;
uniform vec2 uDir; // (spread / bw, 0) or (0, spread / bh)

void main() {
  vec2 invSize = 1.0 / max(uBloomSize, vec2(1.0));
  vec2 uv = gl_FragCoord.xy * invSize;
  vec2 minUv = 0.5 * invSize;
  vec2 maxUv = 1.0 - minUv;

  vec3 sum = texture(uSrcTex, clamp(uv, minUv, maxUv)).rgb * 0.22702703;
  vec2 o1 = uDir * 1.38461538;
  vec2 o2 = uDir * 3.23076923;
  sum += texture(uSrcTex, clamp(uv + o1, minUv, maxUv)).rgb * 0.31621622;
  sum += texture(uSrcTex, clamp(uv - o1, minUv, maxUv)).rgb * 0.31621622;
  sum += texture(uSrcTex, clamp(uv + o2, minUv, maxUv)).rgb * 0.07027027;
  sum += texture(uSrcTex, clamp(uv - o2, minUv, maxUv)).rgb * 0.07027027;

  fragColor = vec4(sum, 1.0);
}`;

// PASS 4: Final linear-light bloom combine + filmic shoulder + vignette + sRGB + shadow composite
const PASS4_FRAG = `#version 300 es
precision highp float;

out vec4 fragColor;

uniform vec4 uViewport;      // (vx, vy, w, h) in device px
uniform float uDpr;
uniform vec2 uStageCss;
uniform vec2 uPlaneCss;
uniform vec2 uTargetCss;
uniform vec2 uFocus;
uniform float uCameraDist;
uniform float uZoom;
uniform float uFocusBand;
uniform float uMaxCocCss;
uniform float uCocMul;
uniform float uTiltDeg;
uniform float uCornerCss;

uniform vec3 uAxisU;
uniform vec3 uAxisV;
uniform vec3 uAxisN;

uniform sampler2D uDofTex;
uniform sampler2D uBloomTex;
uniform float uIsDark;
uniform vec3 uShadowCol;
uniform float uHdrEncode;
${COMMON_GLSL}

// C2-smooth filmic tanh highlight shoulder above knee:
// Exact identity for x <= knee (faithful UI midtones/shadows),
// gracefully compresses HDR subpixel peaks & bloom into [knee .. 1.0).
vec3 filmicShoulder(vec3 x, float knee) {
  vec3 t = max(x - knee, vec3(0.0)) / max(1.0 - knee, 1e-4);
  vec3 e2 = exp(-2.0 * t);
  vec3 th = (1.0 - e2) / (1.0 + e2);
  return mix(x, knee + (1.0 - knee) * th, step(vec3(knee), x));
}

void main() {
  vec2 localPx = gl_FragCoord.xy - uViewport.xy;
  vec2 stageUv = localPx / max(uViewport.zw, vec2(1.0));
  vec2 px = vec2(localPx.x, uViewport.w - localPx.y);
  vec2 css = px / max(uDpr, 0.5);
  vec2 s = css - uStageCss * 0.5;

  PlaneHit hit = projectToPlane(
    s, uPlaneCss, uTargetCss, uFocus, uCameraDist, uZoom,
    uFocusBand, uMaxCocCss, uCocMul, uTiltDeg, uCornerCss,
    uAxisU, uAxisV, uAxisN
  );

  float invHdr = 1.0 / max(uHdrEncode, 1e-4);
  vec4 dof = texelFetch(uDofTex, ivec2(localPx), 0);
  vec3 bloomLin = texture(uBloomTex, stageUv).rgb * invHdr;

  float planeAlpha = clamp(dof.a, 0.0, 1.0);
  vec3 planeSrgb = vec3(0.0);

  if (planeAlpha > 1e-4) {
    vec3 planeLin = (dof.rgb * invHdr) / planeAlpha;

    // Combine quarter-res per-channel linear bloom (tight crisp OLED glow in dark, chroma-gated <=0.13 in light)
    float bloomAmt = mix(0.13, 0.28, uIsDark);
    planeLin += bloomLin * bloomAmt;

    // Gentle exposure + stage-local linear optical vignette (keeps light whites >= 97% luminous)
    float exposure = mix(1.06, 1.07, uIsDark);
    vec2 vigP = (css / max(uStageCss, vec2(1.0)) - 0.5) * 2.0;
    float vig = 1.0 - mix(0.05, 0.14, uIsDark) * clamp(dot(vigP, vigP) * 0.55, 0.0, 1.0);
    planeLin *= exposure * vig;

    // Filmic shoulder (knee 0.74 dark / 0.84 light) + exact linear -> sRGB
    float knee = mix(0.84, 0.74, uIsDark);
    planeSrgb = linearToSrgb(filmicShoulder(planeLin, knee));

    // Strictly imperceptible 0.5-LSB anti-banding dither (ZERO visible grain/noise)
    planeSrgb = clamp(planeSrgb + (ign(gl_FragCoord.xy) - 0.5) / 255.0, 0.0, 1.0);
  }

  // Soft projected shadow strictly down-right (light from upper-left, zero bleed above top edge)
  float shadowAlpha = 0.0;
  if (hit.valid > 0.5) {
    vec2 shadowUv = hit.uv - vec2(22.0 / uPlaneCss.x, 38.0 / uPlaneCss.y);
    float shadowSdf = sdRoundedPlane(shadowUv, uPlaneCss, uCornerCss) + 8.0;
    float shadowRadius = 48.0 / max(uZoom, 0.5);
    float shadowMask = 1.0 - smoothstep(-shadowRadius * 0.1, shadowRadius, shadowSdf);
    shadowMask *= shadowMask;
    float downRightGate = smoothstep(-0.002, 0.035, hit.uv.y) * smoothstep(-0.002, 0.025, hit.uv.x);
    shadowAlpha = shadowMask * downRightGate * mix(0.20, 0.54, uIsDark);
  }

  // Subtle dark-mode emissive screen glow extending organically just outside the bezel
  vec4 glowPremul = vec4(0.0);
  if (uIsDark > 0.5) {
    vec2 borderPx = min(css, uStageCss - css);
    float edgeSafe = smoothstep(0.0, 20.0, min(borderPx.x, borderPx.y));
    vec3 extLin = bloomLin * (0.15 * edgeSafe);
    vec3 extSrgb = linearToSrgb(filmicShoulder(extLin, 0.74));
    float extA = clamp(max(extSrgb.r, max(extSrgb.g, extSrgb.b)) * 0.55, 0.0, 0.34);
    glowPremul = vec4(extSrgb * extA, extA);
  }

  // Premultiplied alpha composite: plane OVER emissive glow OVER projected shadow
  vec4 planePremul = vec4(planeSrgb * planeAlpha, planeAlpha);
  vec4 shadowPremul = vec4(uShadowCol * shadowAlpha, shadowAlpha);
  vec4 under = glowPremul + shadowPremul * (1.0 - glowPremul.a);
  fragColor = planePremul + under * (1.0 - planePremul.a);
}`;

// ============================================================================
// Shared WebGL2 FBO Pool (single pooled set across all OpticalStage instances)
// ============================================================================

type FboTarget = {
  fbo: WebGLFramebuffer;
  tex: WebGLTexture;
  w: number;
  h: number;
};

type OpticalFboPool = {
  gl: WebGL2RenderingContext;
  isFloat: boolean;
  sceneMipSupported: boolean;
  scene: FboTarget | null;
  dof: FboTarget | null;
  bloomA: FboTarget | null;
  bloomB: FboTarget | null;
};

let sharedPool: OpticalFboPool | null = null;
let mountedStageCount = 0;

const uniformCache = new WeakMap<WebGLProgram, Map<string, WebGLUniformLocation | null>>();
function getUniform(gl: WebGL2RenderingContext, prog: WebGLProgram, name: string): WebGLUniformLocation | null {
  let map = uniformCache.get(prog);
  if (!map) {
    map = new Map();
    uniformCache.set(prog, map);
  }
  if (map.has(name)) return map.get(name)!;
  const loc = gl.getUniformLocation(prog, name);
  map.set(name, loc);
  return loc;
}

function deleteTarget(gl: WebGL2RenderingContext, t: FboTarget | null) {
  if (!t) return;
  gl.deleteFramebuffer(t.fbo);
  gl.deleteTexture(t.tex);
}

function disposeSharedPool() {
  if (!sharedPool) return;
  const { gl, scene, dof, bloomA, bloomB } = sharedPool;
  if (!gl.isContextLost()) {
    deleteTarget(gl, scene);
    deleteTarget(gl, dof);
    deleteTarget(gl, bloomA);
    deleteTarget(gl, bloomB);
  }
  sharedPool = null;
}

function createTarget(
  gl: WebGL2RenderingContext,
  w: number,
  h: number,
  isFloat: boolean,
  withMips: boolean,
): FboTarget | null {
  const tex = gl.createTexture();
  const fbo = gl.createFramebuffer();
  if (!tex || !fbo) {
    if (tex) gl.deleteTexture(tex);
    if (fbo) gl.deleteFramebuffer(fbo);
    return null;
  }

  gl.bindTexture(gl.TEXTURE_2D, tex);
  gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
  gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
  gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.LINEAR);
  gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, withMips ? gl.LINEAR_MIPMAP_LINEAR : gl.LINEAR);

  if (isFloat) {
    gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA16F, w, h, 0, gl.RGBA, gl.HALF_FLOAT, null);
  } else {
    gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA8, w, h, 0, gl.RGBA, gl.UNSIGNED_BYTE, null);
  }

  gl.bindFramebuffer(gl.FRAMEBUFFER, fbo);
  gl.framebufferTexture2D(gl.FRAMEBUFFER, gl.COLOR_ATTACHMENT0, gl.TEXTURE_2D, tex, 0);
  const status = gl.checkFramebufferStatus(gl.FRAMEBUFFER);
  gl.bindFramebuffer(gl.FRAMEBUFFER, null);
  gl.bindTexture(gl.TEXTURE_2D, null);

  if (status !== gl.FRAMEBUFFER_COMPLETE) {
    gl.deleteFramebuffer(fbo);
    gl.deleteTexture(tex);
    return null;
  }

  return { fbo, tex, w, h };
}

function ensurePool(gl: WebGL2RenderingContext, w: number, h: number): OpticalFboPool | null {
  if (sharedPool && sharedPool.gl !== gl) {
    disposeSharedPool();
  }

  if (!sharedPool) {
    // Request half-float render target support (automatic RGBA8 fallback if absent)
    const hasFloat =
      gl.getExtension("EXT_color_buffer_float") !== null ||
      gl.getExtension("EXT_color_buffer_half_float") !== null;
    sharedPool = {
      gl,
      isFloat: hasFloat,
      sceneMipSupported: true,
      scene: null,
      dof: null,
      bloomA: null,
      bloomB: null,
    };
  }

  const bw = Math.max(1, Math.ceil(w / 4));
  const bh = Math.max(1, Math.ceil(h / 4));

  const allocateAll = (useFloat: boolean): boolean => {
    const p = sharedPool!;
    deleteTarget(gl, p.scene);
    deleteTarget(gl, p.dof);
    deleteTarget(gl, p.bloomA);
    deleteTarget(gl, p.bloomB);
    p.scene = p.dof = p.bloomA = p.bloomB = null;

    const scene = createTarget(gl, w, h, useFloat, p.sceneMipSupported);
    const dof = scene ? createTarget(gl, w, h, useFloat, false) : null;
    const bloomA = dof ? createTarget(gl, bw, bh, useFloat, false) : null;
    const bloomB = bloomA ? createTarget(gl, bw, bh, useFloat, false) : null;

    if (!scene || !dof || !bloomA || !bloomB) {
      deleteTarget(gl, scene);
      deleteTarget(gl, dof);
      deleteTarget(gl, bloomA);
      deleteTarget(gl, bloomB);
      return false;
    }

    // Verify generateMipmap on sceneTex once cleanly
    if (p.sceneMipSupported) {
      while (gl.getError() !== gl.NO_ERROR) {
        // drain prior errors
      }
      gl.bindTexture(gl.TEXTURE_2D, scene.tex);
      gl.generateMipmap(gl.TEXTURE_2D);
      const err = gl.getError();
      if (err !== gl.NO_ERROR) {
        p.sceneMipSupported = false;
        gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.LINEAR);
      }
      gl.bindTexture(gl.TEXTURE_2D, null);
    }

    p.scene = scene;
    p.dof = dof;
    p.bloomA = bloomA;
    p.bloomB = bloomB;
    p.isFloat = useFloat;
    return true;
  };

  const p = sharedPool;
  const needFull = !p.scene || !p.dof || p.scene.w !== w || p.scene.h !== h;
  const needBloom = !p.bloomA || !p.bloomB || p.bloomA.w !== bw || p.bloomA.h !== bh;

  if (needFull || needBloom) {
    if (!allocateAll(p.isFloat)) {
      if (p.isFloat && allocateAll(false)) {
        return p;
      }
      return null;
    }
  }

  return p;
}

/**
 * Calibrate virtual display pixel cell density (square cells on plane UV) so that:
 * - In the focal plane, 1 display cell (R.G.B triad + horizontal row gap) stays
 *   strictly above Nyquist (>= 3.25 device px at 1x, ~5.4-6.5 device px at 2x Retina)
 *   for unmistakable crisp phosphor stripes with ZERO moire.
 */
function computeDisplayRes(
  preset: StagePresetName,
  planeW: number,
  planeH: number,
  zoom: number,
  dpr: number,
): [number, number] {
  const effectiveW = Math.max(1, planeW * zoom);
  // Target cell pitch in CSS px: fine ~1.95-2.35 CSS px at 2x Retina (~3.9-4.7 dev px)
  // so 12px UI text spans ~6 cells tall like Rex; floored to >=3.15 dev px at 1x DPR
  // where the band-limited 1st-harmonic mask runs strictly below Nyquist with zero Moire.
  const baseCellCss =
    preset === "flat" ? 1.95 : preset === "hero" ? 2.1 : 2.35;
  const minCellDevPx = preset === "flat" || preset === "hero" ? 3.15 : 3.25;
  let cellCss = Math.max(baseCellCss, minCellDevPx / Math.max(dpr, 1));
  // On compact mobile widths at >=2x DPR, keep enough cells for small UI readability
  if (effectiveW < 520 && dpr >= 1.75) {
    cellCss = Math.min(cellCss, Math.max(minCellDevPx / dpr, effectiveW / 210));
  }
  const cellsX = Math.max(64, effectiveW / cellCss);
  const cellsY = cellsX * (planeH / Math.max(planeW, 1));
  return [cellsX, cellsY];
}

export type OpticalStageMountOptions = {
  box: HTMLElement;
  canvas: HTMLCanvasElement;
  shot: Shot;
  preset: StagePresetName;
  focus: [number, number];
  focusBand?: number;
  onFirstFrame?: () => void;
  onContextLost?: () => void;
};

export type OpticalStageController = {
  setVisible: (visible: boolean) => void;
  setActive: (active: boolean) => void;
  triggerFocusPull: () => void;
  dispose: () => void;
};

export function mountOpticalStage(opts: OpticalStageMountOptions): OpticalStageController | null {
  const engine = getGlEngine();
  if (!engine.available || !engine.isWebGL2) return null;

  mountedStageCount++;
  let disposed = false;
  let registered = false;
  let theme: ResolvedTheme = getResolvedTheme();
  let shadowCol = readColorToken(getComputedStyle(opts.box), "--os-shadow", theme === "dark" ? "#000000" : "#2A1640");
  let rimCol = readColorToken(getComputedStyle(opts.box), "--os-rim", "#FFFFFF");

  let stageW = Math.max(1, opts.box.clientWidth);
  let stageH = Math.max(1, opts.box.clientHeight);
  let dpr = 1;

  // Texture state (A = current, B = incoming theme during 240ms crossfade).
  // If a light variant fails to load (e.g. dark-only app screen), automatically fall back to dark.
  const acquireWithFallback = (preferredTheme: ResolvedTheme, onReady: () => void) => {
    const primaryUrl = preferredTheme === "dark" ? opts.shot.dark : opts.shot.light;
    const fallbackUrl = preferredTheme === "dark" ? opts.shot.light : opts.shot.dark;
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
      getTexture: () => handle.getTexture(),
      isReady: () => handle.isReady(),
      hasFailed: () => handle.hasFailed(),
      getSize: () => handle.getSize(),
      release: () => handle.release(),
    };
  };

  let texA = acquireWithFallback(theme, () => {
    if (disposed) return;
    surface.dirty = true;
    maybeStartPull();
    if (registered && surface.visible) engine.requestRender(surface);
  });
  let texB: ReturnType<typeof acquireWithFallback> | null = null;
  let texMix = 0;
  let crossfading = false;
  let crossfadeElapsed = 0;
  const CROSSFADE_DUR = 0.24;

  // Focus pull state (§4.4: once, when >=35% visible and texture decoded)
  const PULL_DUR = 1.1;
  let pullWanted = false;
  let pullStarted = false;
  let pullDone = prefersReducedMotion();
  let pullElapsed = 0;

  // Critically damped pointer spring (k = 120, c = 2*sqrt(120))
  const SPRING_K = 120;
  const SPRING_C = 2 * Math.sqrt(SPRING_K);
  const finePointer =
    typeof window.matchMedia === "function" &&
    window.matchMedia("(hover: hover) and (pointer: fine)").matches;

  let yawCur = 0, yawVel = 0, yawTarget = 0;
  let pitchCur = 0, pitchVel = 0, pitchTarget = 0;
  let pointerRect: DOMRect | null = null;
  let rectDirty = true;

  const syncSize = () => {
    stageW = Math.max(1, opts.box.clientWidth);
    stageH = Math.max(1, opts.box.clientHeight);
    // DPR cap (§4.0): min(dpr, 2) while canvas <= 1600 CSS px wide, else 1.5
    const maxDpr = stageW <= 1600 ? 2 : 1.5;
    dpr = Math.min(window.devicePixelRatio || 1, maxDpr);
    const w = Math.max(1, Math.round(stageW * dpr));
    const h = Math.max(1, Math.round(stageH * dpr));
    if (surface.width !== w || surface.height !== h) {
      surface.width = w;
      surface.height = h;
      surface.dirty = true;
    }
    rectDirty = true;
  };

  const isSpringActive = () =>
    Math.abs(yawTarget - yawCur) > 1e-3 ||
    Math.abs(yawVel) > 1e-3 ||
    Math.abs(pitchTarget - pitchCur) > 1e-3 ||
    Math.abs(pitchVel) > 1e-3;

  const updateHighFpsFlag = () => {
    const reduced = prefersReducedMotion();
    const pulling = pullStarted && !pullDone && !reduced;
    const springing = !reduced && isSpringActive();
    surface.highFps = pulling || springing || crossfading;
  };

  const maybeStartPull = () => {
    if (pullDone || pullStarted || !pullWanted) return;
    if (!texA.isReady()) return;
    if (prefersReducedMotion()) {
      pullDone = true;
      surface.dirty = true;
      return;
    }
    pullStarted = true;
    pullElapsed = 0;
    surface.highFps = true;
    surface.dirty = true;
    if (registered && surface.visible) engine.requestRender(surface);
  };

  const bindCommonPlaneUniforms = (
    gl: WebGL2RenderingContext,
    prog: WebGLProgram,
    planeW: number,
    planeH: number,
    targetX: number,
    targetY: number,
    camDist: number,
    zoom: number,
    focusBand: number,
    maxCocCss: number,
    cocMul: number,
    tiltDeg: number,
    cornerCss: number,
    cols: { u: [number, number, number]; v: [number, number, number]; n: [number, number, number] },
  ) => {
    gl.uniform1f(getUniform(gl, prog, "uDpr"), dpr);
    gl.uniform2f(getUniform(gl, prog, "uStageCss"), stageW, stageH);
    gl.uniform2f(getUniform(gl, prog, "uPlaneCss"), planeW, planeH);
    gl.uniform2f(getUniform(gl, prog, "uTargetCss"), targetX, targetY);
    gl.uniform2f(getUniform(gl, prog, "uFocus"), opts.focus[0], opts.focus[1]);
    gl.uniform1f(getUniform(gl, prog, "uCameraDist"), camDist);
    gl.uniform1f(getUniform(gl, prog, "uZoom"), zoom);
    gl.uniform1f(getUniform(gl, prog, "uFocusBand"), focusBand);
    gl.uniform1f(getUniform(gl, prog, "uMaxCocCss"), maxCocCss);
    gl.uniform1f(getUniform(gl, prog, "uCocMul"), cocMul);
    gl.uniform1f(getUniform(gl, prog, "uTiltDeg"), tiltDeg);
    gl.uniform1f(getUniform(gl, prog, "uCornerCss"), cornerCss);
    gl.uniform3fv(getUniform(gl, prog, "uAxisU"), cols.u);
    gl.uniform3fv(getUniform(gl, prog, "uAxisV"), cols.v);
    gl.uniform3fv(getUniform(gl, prog, "uAxisN"), cols.n);
  };

  const surface: GlSurface = {
    canvas: opts.canvas,
    alpha: true,
    requireWebGL2: true,
    width: 1,
    height: 1,
    visible: false,
    animate: false, // Idle stages burn 0 GPU (§4.0)
    highFps: false,
    dirty: true,
    onFirstFrame: opts.onFirstFrame,
    onContextLost: () => {
      sharedPool = null;
      opts.onContextLost?.();
    },
    onContextRestored: () => {
      sharedPool = null;
      const style = getComputedStyle(opts.box);
      shadowCol = readColorToken(style, "--os-shadow", theme === "dark" ? "#000000" : "#2A1640");
      rimCol = readColorToken(style, "--os-rim", "#FFFFFF");
      surface.dirty = true;
    },
    render(glBase: GlContext, isWebGL2: boolean, eng: GlEngine, _timeSec: number, dtSec: number): boolean {
      if (!isWebGL2) return false;
      const gl = glBase as WebGL2RenderingContext;
      const glTexA = texA.getTexture();
      if (!glTexA) return false;

      const progScene = eng.getProgram("optical-stage:v3:scene", VERT_300, PASS1_FRAG);
      const progDof = eng.getProgram("optical-stage:v3:dof", VERT_300, PASS2_FRAG);
      const progExtract = eng.getProgram("optical-stage:v3:extract", VERT_300, PASS3_EXTRACT_FRAG);
      const progBlur = eng.getProgram("optical-stage:v3:blur", VERT_300, PASS3_BLUR_FRAG);
      const progFinal = eng.getProgram("optical-stage:v3:final", VERT_300, PASS4_FRAG);
      if (!progScene || !progDof || !progExtract || !progBlur || !progFinal) return false;

      const vp = gl.getParameter(gl.VIEWPORT) as Int32Array;
      const vpX = vp[0], vpY = vp[1], vpW = vp[2], vpH = vp[3];
      if (vpW < 1 || vpH < 1) return false;

      const pool = ensurePool(gl, vpW, vpH);
      if (!pool || !pool.scene || !pool.dof || !pool.bloomA || !pool.bloomB) return false;

      const reduced = prefersReducedMotion();

      // Advance focus pull
      let cocMul = 1.0;
      let pullPitchAdd = 0.0;
      if (reduced) {
        pullDone = true;
      } else if (pullStarted && !pullDone) {
        pullElapsed = Math.min(PULL_DUR, pullElapsed + dtSec);
        const eased = easeOutStrong(pullElapsed / PULL_DUR);
        cocMul = 1.9 - 0.9 * eased;
        pullPitchAdd = 5.0 * (1.0 - eased);
        if (pullElapsed >= PULL_DUR) {
          pullDone = true;
          cocMul = 1.0;
          pullPitchAdd = 0.0;
        }
      } else if (!pullDone) {
        cocMul = 1.9;
        pullPitchAdd = 5.0;
      }

      // Advance critically damped pointer spring
      if (!reduced && isSpringActive()) {
        const dt = Math.min(dtSec, 0.05);
        const steps = dt > 0.018 ? 2 : 1;
        const h = dt / steps;
        for (let i = 0; i < steps; i++) {
          const ay = SPRING_K * (yawTarget - yawCur) - SPRING_C * yawVel;
          yawVel += ay * h;
          yawCur += yawVel * h;
          const ap = SPRING_K * (pitchTarget - pitchCur) - SPRING_C * pitchVel;
          pitchVel += ap * h;
          pitchCur += pitchVel * h;
        }
        if (!isSpringActive()) {
          yawCur = yawTarget;
          yawVel = 0;
          pitchCur = pitchTarget;
          pitchVel = 0;
        }
      }

      // Advance 240 ms theme texture crossfade
      let glTexB: WebGLTexture | null = null;
      if (crossfading && texB && texB.isReady()) {
        glTexB = texB.getTexture();
        crossfadeElapsed = Math.min(CROSSFADE_DUR, crossfadeElapsed + Math.max(dtSec, 0.016));
        texMix = reduced ? 1.0 : easeOutStrong(crossfadeElapsed / CROSSFADE_DUR);
        if (crossfadeElapsed >= CROSSFADE_DUR || reduced) {
          texA.release();
          texA = texB;
          texB = null;
          texMix = 0;
          crossfading = false;
          glTexB = null;
        }
      }

      updateHighFpsFlag();

      const vw = window.innerWidth || 1440;
      const cfg = resolveStagePreset(opts.preset, vw);
      const yaw = cfg.yaw + (reduced ? 0 : yawCur);
      const pitch = cfg.pitch + pullPitchAdd + (reduced ? 0 : pitchCur);
      const roll = cfg.roll;

      const camDist = perspectiveDistance(stageH, cfg.fov);
      const { planeW, planeH } = computePlaneSize(stageW, stageH, opts.shot.width, opts.shot.height, opts.preset);
      const { targetX, targetY } = computeFocusTarget(opts.preset, cfg, opts.focus, stageW, stageH, planeW, planeH);
      const cols = buildRotationColumns(yaw, pitch, roll);

      const cocScale = Math.min(1.15, Math.max(0.55, vw / 1440));
      const maxCocCss = cfg.maxCoc * cocScale;
      const focusBand = opts.focusBand ?? cfg.focusBand;
      const tiltDeg = Math.hypot(yaw, pitch);
      const cornerCss = Math.max(4, (12 * planeW) / 1200);
      const [dispX, dispY] = computeDisplayRes(opts.preset, planeW, planeH, cfg.zoom, dpr);

      const isDarkVal = theme === "dark" ? 1.0 : 0.0;
      const hdrEncode = pool.isFloat ? 1.0 : 0.25;
      const bw = pool.bloomA.w;
      const bh = pool.bloomA.h;

      // Clear sampler bindings before binding FBOs to guarantee zero WebGL feedback warnings
      gl.activeTexture(gl.TEXTURE1);
      gl.bindTexture(gl.TEXTURE_2D, null);
      gl.activeTexture(gl.TEXTURE0);
      gl.bindTexture(gl.TEXTURE_2D, null);

      // ------------------------------------------------------------------
      // PASS 1 — Linear-Light Display Surface + RGB Subpixel Mask + Glass
      // ------------------------------------------------------------------
      gl.bindFramebuffer(gl.FRAMEBUFFER, pool.scene.fbo);
      gl.viewport(0, 0, vpW, vpH);
      gl.scissor(0, 0, vpW, vpH);
      gl.useProgram(progScene);

      gl.activeTexture(gl.TEXTURE0);
      gl.bindTexture(gl.TEXTURE_2D, texA.getTexture());
      gl.uniform1i(getUniform(gl, progScene, "uTexA"), 0);

      gl.activeTexture(gl.TEXTURE1);
      gl.bindTexture(gl.TEXTURE_2D, glTexB ?? texA.getTexture());
      gl.uniform1i(getUniform(gl, progScene, "uTexB"), 1);
      gl.uniform1f(getUniform(gl, progScene, "uTexMix"), glTexB ? texMix : 0.0);

      gl.uniform2f(getUniform(gl, progScene, "uSize"), vpW, vpH);
      bindCommonPlaneUniforms(
        gl, progScene, planeW, planeH, targetX, targetY, camDist, cfg.zoom,
        focusBand, maxCocCss, cocMul, tiltDeg, cornerCss, cols,
      );
      gl.uniform2f(getUniform(gl, progScene, "uDisplayRes"), dispX, dispY);
      // Calibrated to Rex targets (§C): delicate light UI weave (reduced 30% on wide flat Search)
      // and jewel-like dark triads
      const presetSubScale = opts.preset === "flat" ? 0.72 : 1.0;
      gl.uniform1f(getUniform(gl, progScene, "uSubLight"), 0.36 * presetSubScale);
      gl.uniform1f(getUniform(gl, progScene, "uSubDark"), 0.72 * (opts.preset === "flat" ? 0.85 : 1.0));
      gl.uniform1f(getUniform(gl, progScene, "uIsDark"), isDarkVal);
      gl.uniform3fv(getUniform(gl, progScene, "uRimCol"), rimCol);
      gl.uniform1f(getUniform(gl, progScene, "uHdrEncode"), hdrEncode);

      eng.drawFullscreenTriangle(progScene, "aPos");

      // Generate mipmaps on sceneTex for smooth, speckle-free wide optical bokeh
      if (pool.sceneMipSupported) {
        gl.activeTexture(gl.TEXTURE0);
        gl.bindTexture(gl.TEXTURE_2D, pool.scene.tex);
        gl.generateMipmap(gl.TEXTURE_2D);
        gl.bindTexture(gl.TEXTURE_2D, null);
      }

      // ------------------------------------------------------------------
      // PASS 2 — Real Linear-Light Depth of Field (64-tap Vogel spiral)
      // ------------------------------------------------------------------
      gl.bindFramebuffer(gl.FRAMEBUFFER, pool.dof.fbo);
      gl.viewport(0, 0, vpW, vpH);
      gl.scissor(0, 0, vpW, vpH);
      gl.useProgram(progDof);

      gl.activeTexture(gl.TEXTURE0);
      gl.bindTexture(gl.TEXTURE_2D, pool.scene.tex);
      gl.uniform1i(getUniform(gl, progDof, "uSceneTex"), 0);
      gl.uniform1f(getUniform(gl, progDof, "uHasSceneMip"), pool.sceneMipSupported ? 1.0 : 0.0);

      gl.uniform2f(getUniform(gl, progDof, "uSize"), vpW, vpH);
      bindCommonPlaneUniforms(
        gl, progDof, planeW, planeH, targetX, targetY, camDist, cfg.zoom,
        focusBand, maxCocCss, cocMul, tiltDeg, cornerCss, cols,
      );
      gl.uniform1f(getUniform(gl, progDof, "uIsDark"), isDarkVal);
      gl.uniform1f(getUniform(gl, progDof, "uHdrEncode"), hdrEncode);

      eng.drawFullscreenTriangle(progDof, "aPos");

      // ------------------------------------------------------------------
      // PASS 3a — Quarter-Res Downsample + Per-Channel Bright Extraction
      // ------------------------------------------------------------------
      gl.bindFramebuffer(gl.FRAMEBUFFER, pool.bloomA.fbo);
      gl.viewport(0, 0, bw, bh);
      gl.scissor(0, 0, bw, bh);
      gl.useProgram(progExtract);

      gl.activeTexture(gl.TEXTURE0);
      gl.bindTexture(gl.TEXTURE_2D, pool.dof.tex);
      gl.uniform1i(getUniform(gl, progExtract, "uDofTex"), 0);
      gl.uniform2f(getUniform(gl, progExtract, "uBloomSize"), bw, bh);
      gl.uniform2f(getUniform(gl, progExtract, "uFullTexel"), 1.0 / vpW, 1.0 / vpH);
      gl.uniform1f(getUniform(gl, progExtract, "uIsDark"), isDarkVal);
      gl.uniform1f(getUniform(gl, progExtract, "uHdrEncode"), hdrEncode);

      eng.drawFullscreenTriangle(progExtract, "aPos");

      // ------------------------------------------------------------------
      // PASS 3b..3g — 3x Progressive Separable Gaussian Blur (1/4 res)
      // ------------------------------------------------------------------
      gl.useProgram(progBlur);
      gl.uniform1i(getUniform(gl, progBlur, "uSrcTex"), 0);
      gl.uniform2f(getUniform(gl, progBlur, "uBloomSize"), bw, bh);
      const uDirLoc = getUniform(gl, progBlur, "uDir");

      const spreads = [0.75, 1.35, 2.15];
      for (let i = 0; i < spreads.length; i++) {
        const spread = spreads[i];
        // Horizontal: bloomA -> bloomB
        gl.bindTexture(gl.TEXTURE_2D, null);
        gl.bindFramebuffer(gl.FRAMEBUFFER, pool.bloomB.fbo);
        gl.activeTexture(gl.TEXTURE0);
        gl.bindTexture(gl.TEXTURE_2D, pool.bloomA.tex);
        gl.uniform2f(uDirLoc, spread / bw, 0.0);
        eng.drawFullscreenTriangle(progBlur, "aPos");

        // Vertical: bloomB -> bloomA
        gl.bindTexture(gl.TEXTURE_2D, null);
        gl.bindFramebuffer(gl.FRAMEBUFFER, pool.bloomA.fbo);
        gl.activeTexture(gl.TEXTURE0);
        gl.bindTexture(gl.TEXTURE_2D, pool.bloomB.tex);
        gl.uniform2f(uDirLoc, 0.0, spread / bh);
        eng.drawFullscreenTriangle(progBlur, "aPos");
      }

      // ------------------------------------------------------------------
      // PASS 4 — Final Filmic Grade + Shadow Composite -> Target Backbuffer
      // ------------------------------------------------------------------
      gl.bindFramebuffer(gl.FRAMEBUFFER, null);
      gl.viewport(vpX, vpY, vpW, vpH);
      gl.scissor(vpX, vpY, vpW, vpH);
      gl.clearColor(0, 0, 0, 0);
      gl.clear(gl.COLOR_BUFFER_BIT);
      gl.useProgram(progFinal);

      gl.activeTexture(gl.TEXTURE0);
      gl.bindTexture(gl.TEXTURE_2D, pool.dof.tex);
      gl.uniform1i(getUniform(gl, progFinal, "uDofTex"), 0);

      gl.activeTexture(gl.TEXTURE1);
      gl.bindTexture(gl.TEXTURE_2D, pool.bloomA.tex);
      gl.uniform1i(getUniform(gl, progFinal, "uBloomTex"), 1);

      gl.uniform4f(getUniform(gl, progFinal, "uViewport"), vpX, vpY, vpW, vpH);
      bindCommonPlaneUniforms(
        gl, progFinal, planeW, planeH, targetX, targetY, camDist, cfg.zoom,
        focusBand, maxCocCss, cocMul, tiltDeg, cornerCss, cols,
      );
      gl.uniform1f(getUniform(gl, progFinal, "uIsDark"), isDarkVal);
      gl.uniform3fv(getUniform(gl, progFinal, "uShadowCol"), shadowCol);
      gl.uniform1f(getUniform(gl, progFinal, "uHdrEncode"), hdrEncode);

      eng.drawFullscreenTriangle(progFinal, "aPos");

      // Cleanly unbind FBO textures so subsequent surfaces never trigger feedback warnings
      gl.activeTexture(gl.TEXTURE1);
      gl.bindTexture(gl.TEXTURE_2D, null);
      gl.activeTexture(gl.TEXTURE0);
      gl.bindTexture(gl.TEXTURE_2D, null);

      return true;
    },
  };

  syncSize();

  const ro = new ResizeObserver(() => {
    if (disposed) return;
    syncSize();
    if (registered && surface.visible) engine.requestRender(surface);
  });
  ro.observe(opts.box);

  const onWindowResize = () => {
    if (disposed) return;
    syncSize();
    if (registered && surface.visible) engine.requestRender(surface);
  };
  window.addEventListener("resize", onWindowResize, { passive: true });

  const onScroll = () => {
    rectDirty = true;
  };
  const onPointerMove = (e: PointerEvent) => {
    if (!finePointer || !surface.visible || prefersReducedMotion() || e.pointerType !== "mouse") return;
    if (rectDirty || !pointerRect) {
      pointerRect = opts.box.getBoundingClientRect();
      rectDirty = false;
    }
    if (pointerRect.width < 1 || pointerRect.height < 1) return;
    const nx = Math.max(-1, Math.min(1, ((e.clientX - pointerRect.left) / pointerRect.width) * 2 - 1));
    const ny = Math.max(-1, Math.min(1, ((e.clientY - pointerRect.top) / pointerRect.height) * 2 - 1));
    yawTarget = nx * 1.5;
    pitchTarget = -ny * 1.0;
    updateHighFpsFlag();
    if (registered) engine.requestRender(surface);
  };
  const onPointerLeave = () => {
    if (!finePointer) return;
    yawTarget = 0;
    pitchTarget = 0;
    updateHighFpsFlag();
    if (registered && surface.visible) engine.requestRender(surface);
  };

  if (finePointer) {
    opts.box.addEventListener("pointermove", onPointerMove, { passive: true });
    opts.box.addEventListener("pointerleave", onPointerLeave, { passive: true });
    window.addEventListener("scroll", onScroll, { passive: true });
  }

  const stopTheme = onThemeChange((nextTheme) => {
    if (disposed || nextTheme === theme) return;
    theme = nextTheme;
    requestAnimationFrame(() => {
      if (disposed) return;
      const style = getComputedStyle(opts.box);
      shadowCol = readColorToken(style, "--os-shadow", theme === "dark" ? "#000000" : "#2A1640");
      rimCol = readColorToken(style, "--os-rim", "#FFFFFF");
    });

    const nextUrl = nextTheme === "dark" ? opts.shot.dark : opts.shot.light;
    const curUrl = nextTheme === "dark" ? opts.shot.light : opts.shot.dark;
    if (nextUrl === curUrl) {
      surface.dirty = true;
      if (registered && surface.visible) engine.requestRender(surface);
      return;
    }

    if (texB) {
      texB.release();
      texB = null;
    }
    texB = acquireWithFallback(nextTheme, () => {
      if (disposed || !texB || !texB.isReady()) return;
      crossfading = true;
      crossfadeElapsed = 0;
      texMix = 0;
      updateHighFpsFlag();
      if (registered && surface.visible) engine.requestRender(surface);
    });
  });

  const attach = () => {
    if (registered || disposed) return;
    syncSize();
    registered = engine.register(surface);
  };

  const detach = () => {
    if (!registered) return;
    registered = false;
    surface.visible = false;
    surface.highFps = false;
    engine.unregister(surface);
    opts.canvas.width = 0;
    opts.canvas.height = 0;
    delete opts.canvas.dataset.ready;
  };

  return {
    setActive(active: boolean) {
      if (disposed) return;
      if (active) attach();
      else detach();
    },
    setVisible(visible: boolean) {
      if (disposed) return;
      if (visible && !registered) attach();
      surface.visible = visible;
      if (visible && registered) {
        rectDirty = true;
        surface.dirty = true;
        updateHighFpsFlag();
        engine.requestRender(surface);
      }
    },
    triggerFocusPull() {
      if (disposed) return;
      pullWanted = true;
      maybeStartPull();
    },
    dispose() {
      if (disposed) return;
      disposed = true;
      ro.disconnect();
      window.removeEventListener("resize", onWindowResize);
      if (finePointer) {
        opts.box.removeEventListener("pointermove", onPointerMove);
        opts.box.removeEventListener("pointerleave", onPointerLeave);
        window.removeEventListener("scroll", onScroll);
      }
      stopTheme();
      detach();
      texA.release();
      texB?.release();
      mountedStageCount = Math.max(0, mountedStageCount - 1);
      if (mountedStageCount === 0) {
        disposeSharedPool();
      }
    },
  };
}
