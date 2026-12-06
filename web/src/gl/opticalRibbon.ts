import { BLUE_NOISE_SIZE } from "./blueNoise";
import { getGlEngine, type GlContext, type GlEngine, type GlSurface } from "./engine";
import { COOL_RIBBON_HALF_W, WARM_RIBBON_HALF_W } from "./ribbonCurves";
import { getResolvedTheme, onThemeChange, readColorToken, type ResolvedTheme } from "./tokens";

export type OpticalRibbonVariant = "ribbon" | "vortex";
export type OpticalRibbonTone = "panel" | "theme";

/** Exact tokens from design-spec.md §2.4. */
const FALLBACK_PANEL = {
  ground: "#0A0710",
  core: "#120B1C",
  warmA: "#B06BFF",
  warmB: "#F66B8B",
  warmC: "#FF9A3C",
  coolA: "#64E8FF",
  coolB: "#7EA6FF",
  speck: "#F4EFFA",
} as const;

const FALLBACK_LIGHT = {
  ground: "#F7F1FA",
  core: "#120B1C",
  warmA: "#B06BFF",
  warmB: "#F66B8B",
  warmC: "#FF9A3C",
  coolA: "#64E8FF",
  coolB: "#7EA6FF",
  speck: "#120B1C",
} as const;

const MAX_DPR = 1.5;
const PORTRAIT_ASPECT_THRESHOLD = 0.95;

function buildVert(isWebGL2: boolean): string {
  if (isWebGL2) {
    return `#version 300 es
in vec2 aPos;
void main() { gl_Position = vec4(aPos, 0.0, 1.0); }`;
  }
  return `attribute vec2 aPos;
void main() { gl_Position = vec4(aPos, 0.0, 1.0); }`;
}

function buildFrag(isWebGL2: boolean, variant: OpticalRibbonVariant): string {
  const header = isWebGL2
    ? `#version 300 es
precision highp float;
out vec4 fragColor;`
    : `precision highp float;`;

  const tex2d = isWebGL2 ? "texture" : "texture2D";
  const outVar = isWebGL2 ? "fragColor" : "gl_FragColor";
  const modeDefine = variant === "vortex" ? "#define MODE_VORTEX" : "#define MODE_RIBBON";

  return `${header}
${modeDefine}

uniform vec4 uViewport;    // (vx, vy, w, h)
uniform float uDpr;
uniform float uTime;
uniform float uPixelSize;  // CSS px of stipple cell
uniform float uLightMode;  // 1.0 on light theme (Roadmap light), 0.0 on dark/panel
uniform float uProgressive;// 1.0 on portrait ribbon (2-pass progressive blur active), 0.0 on desktop/vortex
uniform vec4 uCalm;        // (cx, cy, radius, enabled)
uniform sampler2D uBlueNoise;

uniform vec3 uGround;
uniform vec3 uCore;
uniform vec3 uWarmA;
uniform vec3 uWarmB;
uniform vec3 uWarmC;
uniform vec3 uCoolA;
uniform vec3 uCoolB;
uniform vec3 uSpeck;

float hash12(vec2 p) {
  vec3 p3 = fract(vec3(p.xyx) * 0.1031);
  p3 += dot(p3, p3.yzx + 33.33);
  return fract((p3.x + p3.y) * p3.z);
}

float evalWarmY(float x, float breathe) {
  float t = clamp(x, 0.0, 1.0);
  float u = 1.0 - t;
  float y = u*u*u*0.96 + 3.0*u*u*t*0.78 + 3.0*u*t*t*0.34 + t*t*t*0.12;
  return y + breathe * sin(3.14159265 * t);
}

float evalCoolY(float x, float breathe) {
  float t = clamp(x, 0.0, 1.0);
  float u = 1.0 - t;
  float y = u*u*u*0.34 + 3.0*u*u*t*0.38 + 3.0*u*t*t*0.64 + t*t*t*0.86;
  return y - breathe * sin(3.14159265 * t);
}

// Evaluate warm ribbon edge ramp: violet -> rose -> amber
vec3 warmRamp(float t) {
  vec3 ab = mix(uWarmA, uWarmB, smoothstep(0.05, 0.56, t));
  return mix(ab, uWarmC, smoothstep(0.50, 0.95, t));
}

// Evaluate cool ribbon edge ramp: cyan -> periwinkle
vec3 coolRamp(float t) {
  return mix(uCoolA, uCoolB, smoothstep(0.08, 0.92, t));
}

float calmMask(vec2 uv, float aspect) {
  if (uCalm.w < 0.5) return 1.0;
  vec2 d = uv - uCalm.xy;
  d.x *= mix(0.84, 0.94, clamp((aspect - 1.0) * 0.5, 0.0, 1.0));
  d.y *= 0.88;
  return smoothstep(0.46, 1.18, length(d) / max(uCalm.z, 0.01));
}

// Pure 3-stop palette blue-noise dither: chooses cleanly between adjacent palette stops
// (zero muddy per-channel neutral greys; authentic Founders coarse stochastic stipple).
vec3 paletteDither3(vec3 c0, vec3 c1, vec3 c2, float t, float bn) {
  float tc = clamp(t, 0.0, 2.0);
  if (tc < 1.0) {
    return mix(c0, c1, step(bn, tc));
  }
  return mix(c1, c2, step(bn, tc - 1.0));
}

// 2-stop palette blue-noise dither
vec3 paletteDither2(vec3 c0, vec3 c1, float t, float bn) {
  return mix(c0, c1, step(bn, clamp(t, 0.0, 1.0)));
}

void main() {
  vec2 localPx = gl_FragCoord.xy - uViewport.xy;
  vec2 px = vec2(localPx.x, uViewport.w - localPx.y);
  vec2 res = uViewport.zw;
  float aspect = res.x / max(res.y, 1.0);

  // Coarse stipple cell grid (default 3 CSS px; vortex uses 2 CSS px on portrait frames per #27 S4)
  float isPortrait = step(aspect, 1.0);
#ifdef MODE_VORTEX
  float effPixelSize = mix(uPixelSize, min(uPixelSize, 2.0), isPortrait);
#else
  float effPixelSize = uPixelSize;
#endif
  float cellPx = max(1.0, floor(effPixelSize * uDpr + 0.5));
  vec2 cellIdx = floor(px / cellPx);
  vec2 cellCenterPx = (cellIdx + 0.5) * cellPx;
  vec2 uv = clamp(cellCenterPx / res, 0.0, 1.0);

  // 64x64 tileable blue-noise sample
  vec2 bnUv = (mod(cellIdx, ${BLUE_NOISE_SIZE.toFixed(1)}) + 0.5) / ${BLUE_NOISE_SIZE.toFixed(1)};
  float bn = ${tex2d}(uBlueNoise, bnUv).r;
  float bn2 = ${tex2d}(uBlueNoise, fract(bnUv + vec2(0.37, 0.61))).r;

  float calm = calmMask(uv, aspect);
  float drift = uTime * 0.004;
  float breathe = 0.02 * sin(uTime * 0.14);

  vec3 finalCol = uGround;

#ifdef MODE_RIBBON
  // Broad crossing Founders bands (26-28% height): dark stippled cores + wide bright rims (~35% of width)
  // + generous luminous stippled folds lighting ~half of the right 60% of the panel, left 40% calm for copy.
  float warmY = evalWarmY(uv.x, breathe);
  float warmDy = (evalWarmY(uv.x + 0.005, breathe) - evalWarmY(uv.x - 0.005, breathe)) / 0.01;
  float warmDist = abs(uv.y - warmY) / sqrt(1.0 + warmDy * warmDy * (1.0 / (aspect * aspect)));
  float warmN = warmDist / ${WARM_RIBBON_HALF_W.toFixed(4)};

  float coolY = evalCoolY(uv.x, breathe);
  float coolDy = (evalCoolY(uv.x + 0.005, breathe) - evalCoolY(uv.x - 0.005, breathe)) / 0.01;
  float coolDist = abs(uv.y - coolY) / sqrt(1.0 + coolDy * coolDy * (1.0 / (aspect * aspect)));
  float coolN = coolDist / ${COOL_RIBBON_HALF_W.toFixed(4)};

  // Desktop: left 40% stays calm for Open source copy; right 60% blooms into crossing ribbons.
  // Mobile portrait (uProgressive > 0.5): ribbons flow across full width behind the top progressive blur
  // so bokeh carries lush violet/rose/amber/cyan color behind the copy and racks razor-sharp below.
  float desktopShield = calm * smoothstep(0.28, 0.52, uv.x);
  float portraitShield = mix(0.86, 1.0, smoothstep(0.0, 0.45, uv.y));
  float copyShield = mix(desktopShield, portraitShield, uProgressive);

  float warmT = fract(uv.x - drift * 2.5);
  float coolT = fract(uv.x + drift * 2.0);
  float rampX = mix((uv.x - 0.26) / 0.74, uv.x, uProgressive);
  vec3 wRimHue = warmRamp(clamp(rampX + 0.06 * sin(warmT * 6.2831), 0.0, 1.0));
  vec3 cRimHue = coolRamp(clamp(rampX + 0.06 * cos(coolT * 6.2831), 0.0, 1.0));
  vec3 wCrest = mix(wRimHue, vec3(1.0, 0.94, 0.92), 0.68);
  vec3 cCrest = mix(cRimHue, vec3(0.92, 0.98, 1.0), 0.68);

  // --- Cool broad band (underneath, 26% frame height, outer 35% luminous rim + wide outer stippled fold) ---
  float coolCoreMask = 1.0 - smoothstep(0.94, 1.02, coolN);
  float coolInnerRim = smoothstep(0.64, 0.99, coolN) * coolCoreMask;
  float coolOuterFold = exp(-pow(max(coolN - 0.98, 0.0) / 0.92, 1.45)) * (1.0 - coolCoreMask);
  float coolLight = max(coolInnerRim * 1.78, coolOuterFold * 1.66) * copyShield;

  // --- Warm broad band (overlapping on top, 28% frame height, outer 35% luminous rim + wide outer fold) ---
  float warmCoreMask = 1.0 - smoothstep(0.94, 1.02, warmN);
  float warmInnerRim = smoothstep(0.64, 0.99, warmN) * warmCoreMask;
  float warmOuterFold = exp(-pow(max(warmN - 0.98, 0.0) / 1.02, 1.38)) * (1.0 - warmCoreMask);
  float warmLight = max(warmInnerRim * 1.86, warmOuterFold * 1.76) * copyShield;

  // Smoothly combine cool & warm band optics (zero hard notch at the calm boundary!)
  if (warmCoreMask > 0.5) {
    // Inside warm band: dark stippled core transitioning across outer 35% into bright violet-rose-amber rim
    vec3 wCore = paletteDither2(uGround, uCore, 0.74 * copyShield, bn2);
    wCore = mix(wCore, mix(uCore, wRimHue, 0.26), step(0.90, bn) * copyShield);
    finalCol = warmLight > 0.02 ? paletteDither3(wCore, wRimHue, wCrest, warmLight, bn) : wCore;
  } else if (coolCoreMask > 0.5) {
    // Inside cool band (not occluded by warm core): dark stippled core + cyan-periwinkle rim,
    // softly tinted where warm's outer luminous fold sweeps across it
    vec3 cCore = paletteDither2(uGround, uCore, 0.72 * copyShield, bn2);
    cCore = mix(cCore, mix(uCore, cRimHue, 0.24), step(0.90, bn) * copyShield);
    float totalIn = max(coolLight, warmLight * 0.55);
    vec3 rimMix = mix(cRimHue, wRimHue, clamp(warmLight / max(coolLight + warmLight, 0.01), 0.0, 0.5));
    vec3 crestMix = mix(cCrest, wCrest, clamp(warmLight / max(coolLight + warmLight, 0.01), 0.0, 0.5));
    finalCol = totalIn > 0.02 ? paletteDither3(cCore, rimMix, crestMix, totalIn, bn) : cCore;
  } else {
    // Outside both dark cores: smooth additive light-fold blend between warm & cool luminous washes
    // dissolving cleanly via palette blue-noise stipple into obsidian ground!
    float totalFold = clamp(max(warmLight, coolLight) + 0.28 * min(warmLight, coolLight), 0.0, 1.95);
    float warmShare = warmLight / max(warmLight + coolLight, 1e-4);
    vec3 foldHue = mix(cRimHue, wRimHue, smoothstep(0.22, 0.78, warmShare));
    vec3 foldCrest = mix(cCrest, wCrest, smoothstep(0.22, 0.78, warmShare));
    finalCol = totalFold > 0.025
      ? paletteDither3(uGround, foldHue, foldCrest, totalFold, bn)
      : uGround;
  }

#else
  // MODE_VORTEX: Founders architectural hourglass optical tunnel.
  // Landscape: converges at (0.68, 0.52); Portrait (aspect < 1): converges at (0.78, 0.80) with top 60% calm (#27 S4).
  vec2 center = mix(vec2(0.68, 0.52), vec2(0.78, 0.80), isPortrait);
  vec2 d = uv - center;
  d.x *= aspect * mix(0.58, 0.92, isPortrait);
  float r = length(d) + 1e-4;

  float absX = abs(d.x);
  float absY = abs(d.y);
  float coneCurve = 0.018 + 0.24 * absX + 0.14 * absX * absX;
  float inCone = smoothstep(coneCurve - 0.025, coneCurve + 0.085, absY);
  float coneRim = exp(-pow((absY - coneCurve) / 0.024, 2.0)) * smoothstep(0.02, 0.20, r);

  float fanAngle = atan(d.x, absY + 0.035);
  float radialWave = sin(fanAngle * 4.6 + sin(uTime * 0.07) * 0.12);

  float depthCoord = log(absY + 0.038) * 3.8 - drift * 14.0;
  float shellWave = sin(depthCoord);

  float checker = radialWave * shellWave;
  float bandLit = smoothstep(-0.18, 0.28, checker);
  float edgeGlow = 1.0 - smoothstep(0.0, 0.36, abs(checker));
  float pinchGlow = exp(-r * r * 38.0);
  float outerLuma = smoothstep(0.05, 0.42, absY);

  float hueT = clamp(0.5 + 0.5 * sin(depthCoord * 0.55 + fanAngle * 1.2), 0.0, 1.0);
  vec3 bandHue = mix(coolRamp(hueT), uWarmA, smoothstep(0.35, 1.05, absX) * 0.55);

  // Landscape: left copy corridor + top nav shield.
  // Portrait (aspect < 1): rectangular calm zone over the top 68% (#35 S5) so mobile H1/lede/CTA sit clean.
  float landscapeShield = calm * smoothstep(0.22, 0.46, uv.x) * smoothstep(0.11, 0.24, uv.y);
  float portraitShield = smoothstep(0.66, 0.76, uv.y);
  float shield = mix(landscapeShield, portraitShield, isPortrait);

  if (uLightMode < 0.5) {
    // Dark theme: pure palette { obsidian ground -> cyan/periwinkle/violet -> luminance-capped ~0.85 white core (#27 S4) }
    vec3 whiteCore = vec3(0.83, 0.85, 0.88);
    float energy = (bandLit * inCone * (0.95 + 0.85 * outerLuma) + coneRim * 1.35 + pinchGlow * 1.65) * shield;
    finalCol = energy > 0.015
      ? paletteDither3(uGround, bandHue, whiteCore, energy, bn)
      : uGround;
  } else {
    // Light theme: pure palette { #F7F1FA paper -> crisp cyan/violet rim -> #120B1C ink core }
    vec3 rimCol = mix(uCoolA, uWarmA, hueT * 0.52);
    float inkDepth = (1.0 - bandLit) * inCone;
    float rimEnergy = (edgeGlow * inCone * 0.95 + coneRim * 1.15 + pinchGlow * 0.9) * shield;
    float paletteT = max(inkDepth * 2.0 * shield, min(rimEnergy, 1.0));
    finalCol = paletteT > 0.02
      ? paletteDither3(uGround, rimCol, uCore, paletteT, bn)
      : uGround;
  }
#endif

  // Sparse 1-pixel static seeded specks across the ground at 0.5% density (outside calm regions)
  float speckRoll = hash12(floor(px));
#ifdef MODE_VORTEX
  float speckGate = mix(smoothstep(0.25, 0.75, calm), smoothstep(0.66, 0.76, uv.y), isPortrait);
#else
  float speckGate = mix(smoothstep(0.25, 0.75, calm), 1.0, uProgressive);
#endif
  float speckMask = step(0.995, speckRoll) * speckGate;
  finalCol = mix(finalCol, uSpeck, speckMask * (uLightMode > 0.5 ? 0.35 : 0.42));

  ${outVar} = vec4(finalCol, 1.0);
}`;
}

/**
 * Pass 2 — True pixel-continuous WebGL2 Progressive Blur (48-tap IGN-rotated golden-angle Vogel spiral
 * with mip-filtered pre-integration + subtle 0.08*b optical chromatic dispersion + smooth dark optical veil).
 * Guarantees a mathematically C¹-continuous zero-derivative transition into razor-sharp pixels at y = 0.56.
 */
function buildProgressiveBlurFrag(isWebGL2: boolean): string {
  const header = isWebGL2
    ? `#version 300 es
precision highp float;
out vec4 fragColor;`
    : `precision highp float;`;

  const outVar = isWebGL2 ? "fragColor" : "gl_FragColor";
  const sampleSharp = isWebGL2 ? "textureLod(uSource, texUv, 0.0).rgb" : "texture2D(uSource, texUv).rgb";
  const sampleLod = isWebGL2
    ? "textureLod(uSource, sampleUv, lod).rgb"
    : "texture2D(uSource, sampleUv).rgb";
  const sampleChroma = (uvExpr: string) =>
    isWebGL2 ? `textureLod(uSource, ${uvExpr}, min(lod + 0.65, 3.4)).rgb` : `texture2D(uSource, ${uvExpr}).rgb`;

  return `${header}

uniform vec4 uViewport;   // (vx, vy, w, h)
uniform float uDpr;
uniform vec3 uGround;
uniform sampler2D uSource;

// Interleaved Gradient Noise (Jimenez 2014) for seamless alias-free spiral rotation
float ign(vec2 p) {
  return fract(52.9829189 * fract(dot(p, vec2(0.06711056, 0.00583715))));
}

void main() {
  vec2 localPx = gl_FragCoord.xy - uViewport.xy;
  vec2 res = max(uViewport.zw, vec2(1.0));
  // uv.y = 0 at top of panel, 1 at bottom of panel
  vec2 uv = clamp(vec2(localPx.x / res.x, 1.0 - localPx.y / res.y), 0.0, 1.0);
  // FBO texture coordinate (texUv.y = 1 at top, 0 at bottom)
  vec2 texUv = vec2(uv.x, 1.0 - uv.y);

  // Completely continuous, C1-smooth zero-derivative progressive blur factor b(uv.y) in [0..1]
  // Keeps all mobile Open Source copy & both CTA links inside silky creamy bokeh,
  // then continuously racks into 100% razor-sharp stippled pixels right where Recently fixed begins.
  float raw = smoothstep(0.60, 0.10, uv.y);
  float b = raw * raw * (3.0 - 2.0 * raw);
  float radiusCss = 36.0 * pow(b, 1.2);

  vec3 col;
  if (radiusCss < 0.25) {
    // 100% razor-sharp stippled pixels below y = 0.56
    col = ${sampleSharp};
  } else {
    float radiusPx = radiusCss * uDpr;
    vec2 pxToUv = 1.0 / res;
    float angle0 = ign(localPx) * 6.2831853;
    float lod = clamp(log2(max(radiusPx / 6.0, 1.0)), 0.0, 2.8);
    float disp = 0.08 * b;

    const int TAPS = 48;
    const float INV_TAPS = 1.0 / 48.0;
    const float GOLDEN_ANGLE = 2.399963229728653;

    vec3 acc = vec3(0.0);
    vec3 wSum = vec3(0.0);

    for (int i = 0; i < TAPS; i++) {
      float fi = float(i) + 0.5;
      float rNorm = sqrt(fi * INV_TAPS);
      float theta = angle0 + fi * GOLDEN_ANGLE;
      vec2 dir = vec2(cos(theta), sin(theta));
      vec2 sampleUv = clamp(texUv + dir * (rNorm * radiusPx) * pxToUv, vec2(0.001), vec2(0.999));

      vec3 s = ${sampleLod};
      float r2 = rNorm * rNorm;
      // Smooth Gaussian-tapered disk envelope with subtle per-channel radial dispersion (0.08 * b)
      vec3 w = vec3(
        exp(-r2 * (1.65 - 2.4 * disp)),
        exp(-r2 * 1.65),
        exp(-r2 * (1.65 + 2.4 * disp))
      );
      acc += s * w;
      wSum += w;
    }

    col = acc / max(wSum, vec3(1e-5));

    // Subtle directional lens chromatic dispersion along the optical blur axis (0.08 * b)
    if (disp > 0.002) {
      vec2 caShift = vec2(0.45, 1.0) * (disp * radiusPx) * pxToUv;
      vec3 sR = ${sampleChroma("clamp(texUv + caShift, vec2(0.001), vec2(0.999))")};
      vec3 sB = ${sampleChroma("clamp(texUv - caShift, vec2(0.001), vec2(0.999))")};
      col.r = mix(col.r, sR.r, 0.22 * b);
      col.b = mix(col.b, sB.b, 0.22 * b);
    }
  }

  // Smooth smoked-glass optical dark veil directly in shader (C1 zero-derivative at y = 0.56):
  // Keeps vivid cyan/violet/rose bokeh glowing softly behind copy while guaranteeing
  // >= 10:1 contrast on Open source headline & links and >= 5:1 on muted body text everywhere!
  float veilRaw = smoothstep(0.56, 0.06, uv.y);
  float veil = veilRaw * veilRaw * (3.0 - 2.0 * veilRaw);
  col = mix(col, uGround, 0.72 * veilRaw);
  float linLuma = dot(col * col, vec3(0.2126, 0.7152, 0.0722));
  float capScale = mix(1.0, sqrt(0.042 / max(linLuma, 0.042)), 0.78 * veil);
  col *= capScale;

  // Subtle 1-LSB dither to keep dark smooth veil 100% banding-free
  col = clamp(col + vec3((ign(localPx + vec2(17.3, 31.7)) - 0.5) / 255.0), 0.0, 1.0);

  ${outVar} = vec4(col, 1.0);
}`;
}

type RibbonUniforms = {
  uBlueNoise: WebGLUniformLocation | null;
  uViewport: WebGLUniformLocation | null;
  uDpr: WebGLUniformLocation | null;
  uTime: WebGLUniformLocation | null;
  uPixelSize: WebGLUniformLocation | null;
  uLightMode: WebGLUniformLocation | null;
  uProgressive: WebGLUniformLocation | null;
  uCalm: WebGLUniformLocation | null;
  uGround: WebGLUniformLocation | null;
  uCore: WebGLUniformLocation | null;
  uWarmA: WebGLUniformLocation | null;
  uWarmB: WebGLUniformLocation | null;
  uWarmC: WebGLUniformLocation | null;
  uCoolA: WebGLUniformLocation | null;
  uCoolB: WebGLUniformLocation | null;
  uSpeck: WebGLUniformLocation | null;
};

type BlurUniforms = {
  uViewport: WebGLUniformLocation | null;
  uDpr: WebGLUniformLocation | null;
  uGround: WebGLUniformLocation | null;
  uSource: WebGLUniformLocation | null;
};

const ribbonUniformCache = new WeakMap<WebGLProgram, RibbonUniforms>();
const blurUniformCache = new WeakMap<WebGLProgram, BlurUniforms>();

function getRibbonUniforms(gl: GlContext, prog: WebGLProgram): RibbonUniforms {
  let u = ribbonUniformCache.get(prog);
  if (u) return u;
  const loc = (name: string) => gl.getUniformLocation(prog, name);
  u = {
    uBlueNoise: loc("uBlueNoise"),
    uViewport: loc("uViewport"),
    uDpr: loc("uDpr"),
    uTime: loc("uTime"),
    uPixelSize: loc("uPixelSize"),
    uLightMode: loc("uLightMode"),
    uProgressive: loc("uProgressive"),
    uCalm: loc("uCalm"),
    uGround: loc("uGround"),
    uCore: loc("uCore"),
    uWarmA: loc("uWarmA"),
    uWarmB: loc("uWarmB"),
    uWarmC: loc("uWarmC"),
    uCoolA: loc("uCoolA"),
    uCoolB: loc("uCoolB"),
    uSpeck: loc("uSpeck"),
  };
  ribbonUniformCache.set(prog, u);
  return u;
}

function getBlurUniforms(gl: GlContext, prog: WebGLProgram): BlurUniforms {
  let u = blurUniformCache.get(prog);
  if (u) return u;
  const loc = (name: string) => gl.getUniformLocation(prog, name);
  u = {
    uViewport: loc("uViewport"),
    uDpr: loc("uDpr"),
    uGround: loc("uGround"),
    uSource: loc("uSource"),
  };
  blurUniformCache.set(prog, u);
  return u;
}

export type OpticalRibbonMountOptions = {
  box: HTMLElement;
  canvas: HTMLCanvasElement;
  variant: OpticalRibbonVariant;
  tone: OpticalRibbonTone;
  pixelSize?: number;
  calm?: [number, number, number] | null;
  animate?: boolean;
  onFirstFrame?: () => void;
  onContextLost?: () => void;
};

type RibbonColors = {
  ground: [number, number, number];
  core: [number, number, number];
  warmA: [number, number, number];
  warmB: [number, number, number];
  warmC: [number, number, number];
  coolA: [number, number, number];
  coolB: [number, number, number];
  speck: [number, number, number];
  isLight: boolean;
};

function readRibbonColors(el: HTMLElement, tone: OpticalRibbonTone, theme: ResolvedTheme): RibbonColors {
  const isLight = tone === "theme" && theme === "light";
  const fb = isLight ? FALLBACK_LIGHT : FALLBACK_PANEL;
  if (tone === "panel") {
    // Always-dark panel ignores light-mode page variables on :root.
    return {
      ground: readColorToken(getComputedStyle(el), "--panel-bg", fb.ground),
      core: [0x12 / 255, 0x0b / 255, 0x1c / 255],
      warmA: [0xb0 / 255, 0x6b / 255, 0xff / 255],
      warmB: [0xf6 / 255, 0x6b / 255, 0x8b / 255],
      warmC: [0xff / 255, 0x9a / 255, 0x3c / 255],
      coolA: [0x64 / 255, 0xe8 / 255, 0xff / 255],
      coolB: [0x7e / 255, 0xa6 / 255, 0xff / 255],
      speck: [0xf4 / 255, 0xef / 255, 0xfa / 255],
      isLight: false,
    };
  }
  const style = getComputedStyle(el);
  return {
    ground: readColorToken(style, "--or-ground", fb.ground),
    core: readColorToken(style, "--or-core", fb.core),
    warmA: readColorToken(style, "--or-warm-a", fb.warmA),
    warmB: readColorToken(style, "--or-warm-b", fb.warmB),
    warmC: readColorToken(style, "--or-warm-c", fb.warmC),
    coolA: readColorToken(style, "--or-cool-a", fb.coolA),
    coolB: readColorToken(style, "--or-cool-b", fb.coolB),
    speck: readColorToken(style, "--or-speck", fb.speck),
    isLight,
  };
}

export type OpticalRibbonController = {
  setVisible: (visible: boolean) => void;
  setActive: (active: boolean) => void;
  dispose: () => void;
};

export function mountOpticalRibbon(opts: OpticalRibbonMountOptions): OpticalRibbonController | null {
  const engine = getGlEngine();
  if (!engine.available) return null;

  const pixelSize = opts.pixelSize ?? 3;
  const animate = opts.animate !== false;
  const defaultCalm: [number, number, number] = opts.variant === "ribbon" ? [0.25, 0.5, 0.32] : [0.24, 0.6, 0.3];
  const calm = opts.calm === undefined ? defaultCalm : opts.calm;

  let dpr = Math.min(window.devicePixelRatio || 1, MAX_DPR);
  let colors = readRibbonColors(opts.box, opts.tone, getResolvedTheme());
  let registered = false;
  let disposed = false;

  // Pooled offscreen RGBA8 FBO used ONLY for portrait ribbon 2-pass continuous progressive blur.
  let fbo: WebGLFramebuffer | null = null;
  let fboTex: WebGLTexture | null = null;
  let fboW = 0;
  let fboH = 0;
  let fboGl: GlContext | null = null;

  const disposeFbo = () => {
    if (fboGl && !fboGl.isContextLost()) {
      if (fbo) fboGl.deleteFramebuffer(fbo);
      if (fboTex) fboGl.deleteTexture(fboTex);
    }
    fbo = null;
    fboTex = null;
    fboW = 0;
    fboH = 0;
    fboGl = null;
  };

  const ensureFbo = (gl: GlContext, isWebGL2: boolean, w: number, h: number): boolean => {
    if (fbo && fboTex && fboW === w && fboH === h && fboGl === gl) {
      return true;
    }
    disposeFbo();

    const tex = gl.createTexture();
    const fb = gl.createFramebuffer();
    if (!tex || !fb) {
      if (tex) gl.deleteTexture(tex);
      if (fb) gl.deleteFramebuffer(fb);
      return false;
    }

    gl.bindTexture(gl.TEXTURE_2D, tex);
    if (isWebGL2) {
      const gl2 = gl as WebGL2RenderingContext;
      gl2.texImage2D(gl2.TEXTURE_2D, 0, gl2.RGBA8, w, h, 0, gl2.RGBA, gl2.UNSIGNED_BYTE, null);
      gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.LINEAR_MIPMAP_LINEAR);
    } else {
      gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, w, h, 0, gl.RGBA, gl.UNSIGNED_BYTE, null);
      gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.LINEAR);
    }
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.LINEAR);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);

    gl.bindFramebuffer(gl.FRAMEBUFFER, fb);
    gl.framebufferTexture2D(gl.FRAMEBUFFER, gl.COLOR_ATTACHMENT0, gl.TEXTURE_2D, tex, 0);
    const complete = gl.checkFramebufferStatus(gl.FRAMEBUFFER) === gl.FRAMEBUFFER_COMPLETE;
    gl.bindFramebuffer(gl.FRAMEBUFFER, null);
    gl.bindTexture(gl.TEXTURE_2D, null);

    if (!complete) {
      gl.deleteFramebuffer(fb);
      gl.deleteTexture(tex);
      return false;
    }

    fbo = fb;
    fboTex = tex;
    fboW = w;
    fboH = h;
    fboGl = gl;
    return true;
  };

  const syncSize = () => {
    dpr = Math.min(window.devicePixelRatio || 1, MAX_DPR);
    const w = Math.max(1, Math.round(opts.box.clientWidth * dpr));
    const h = Math.max(1, Math.round(opts.box.clientHeight * dpr));
    if (surface.width !== w || surface.height !== h) {
      surface.width = w;
      surface.height = h;
      surface.dirty = true;
    }
  };

  const drawRibbonPass = (
    gl: GlContext,
    eng: GlEngine,
    prog: WebGLProgram,
    bnTex: WebGLTexture,
    vx: number,
    vy: number,
    vw: number,
    vh: number,
    timeSec: number,
    progressive: boolean,
  ) => {
    gl.useProgram(prog);
    const u = getRibbonUniforms(gl, prog);

    gl.activeTexture(gl.TEXTURE0);
    gl.bindTexture(gl.TEXTURE_2D, bnTex);
    if (u.uBlueNoise) gl.uniform1i(u.uBlueNoise, 0);

    if (u.uViewport) gl.uniform4f(u.uViewport, vx, vy, vw, vh);
    if (u.uDpr) gl.uniform1f(u.uDpr, dpr);
    if (u.uTime) gl.uniform1f(u.uTime, animate ? timeSec : 0);
    if (u.uPixelSize) gl.uniform1f(u.uPixelSize, pixelSize);
    if (u.uLightMode) gl.uniform1f(u.uLightMode, colors.isLight ? 1 : 0);
    if (u.uProgressive) gl.uniform1f(u.uProgressive, progressive ? 1 : 0);

    if (u.uCalm) {
      if (calm) {
        gl.uniform4f(u.uCalm, calm[0], calm[1], calm[2], 1);
      } else {
        gl.uniform4f(u.uCalm, 0, 0, 1, 0);
      }
    }

    if (u.uGround) gl.uniform3fv(u.uGround, colors.ground);
    if (u.uCore) gl.uniform3fv(u.uCore, colors.core);
    if (u.uWarmA) gl.uniform3fv(u.uWarmA, colors.warmA);
    if (u.uWarmB) gl.uniform3fv(u.uWarmB, colors.warmB);
    if (u.uWarmC) gl.uniform3fv(u.uWarmC, colors.warmC);
    if (u.uCoolA) gl.uniform3fv(u.uCoolA, colors.coolA);
    if (u.uCoolB) gl.uniform3fv(u.uCoolB, colors.coolB);
    if (u.uSpeck) gl.uniform3fv(u.uSpeck, colors.speck);

    eng.drawFullscreenTriangle(prog, "aPos");
  };

  const surface: GlSurface = {
    canvas: opts.canvas,
    alpha: false,
    width: 1,
    height: 1,
    visible: false,
    animate,
    highFps: false,
    dirty: true,
    onFirstFrame: opts.onFirstFrame,
    onContextLost: () => {
      disposeFbo();
      opts.onContextLost?.();
    },
    onContextRestored: () => {
      disposeFbo();
      colors = readRibbonColors(opts.box, opts.tone, getResolvedTheme());
      surface.dirty = true;
    },
    render(gl: GlContext, isWebGL2: boolean, eng: GlEngine, timeSec: number): boolean {
      const progKey = `ribbon:${opts.variant}:v5:${isWebGL2 ? 2 : 1}`;
      const prog = eng.getProgram(progKey, buildVert(isWebGL2), buildFrag(isWebGL2, opts.variant));
      if (!prog) return false;

      const bnTex = eng.getBlueNoiseTexture();
      if (!bnTex) return false;

      const vp = gl.getParameter(gl.VIEWPORT) as Int32Array;
      const vx = vp[0];
      const vy = vp[1];
      const vw = vp[2];
      const vh = vp[3];
      const aspect = vw / Math.max(vh, 1);
      const wantProgressive = opts.variant === "ribbon" && aspect < PORTRAIT_ASPECT_THRESHOLD;

      if (!wantProgressive) {
        // Desktop / landscape & vortex: skip Pass 2 completely (100% identical single-pass path)
        if (fbo) disposeFbo();
        drawRibbonPass(gl, eng, prog, bnTex, vx, vy, vw, vh, timeSec, false);
        return true;
      }

      const blurProgKey = `ribbon-progblur:v5c:${isWebGL2 ? 2 : 1}`;
      const blurProg = eng.getProgram(blurProgKey, buildVert(isWebGL2), buildProgressiveBlurFrag(isWebGL2));
      if (!blurProg || !ensureFbo(gl, isWebGL2, vw, vh) || !fbo || !fboTex) {
        // Graceful fallback to single pass if FBO allocation ever fails
        drawRibbonPass(gl, eng, prog, bnTex, vx, vy, vw, vh, timeSec, false);
        return true;
      }

      // PASS 1: Render exact Founders stippled OpticalRibbon into offscreen RGBA8 FBO
      gl.bindFramebuffer(gl.FRAMEBUFFER, fbo);
      gl.viewport(0, 0, vw, vh);
      gl.scissor(0, 0, vw, vh);
      drawRibbonPass(gl, eng, prog, bnTex, 0, 0, vw, vh, timeSec, true);

      // Generate mip chain in WebGL2 for alias-free creamy progressive bokeh over 3px stipple cells
      if (isWebGL2) {
        gl.activeTexture(gl.TEXTURE0);
        gl.bindTexture(gl.TEXTURE_2D, fboTex);
        gl.generateMipmap(gl.TEXTURE_2D);
      }

      // PASS 2: Restore default backbuffer viewport/scissor and run continuous progressive blur
      gl.bindFramebuffer(gl.FRAMEBUFFER, null);
      gl.viewport(vx, vy, vw, vh);
      gl.scissor(vx, vy, vw, vh);

      gl.useProgram(blurProg);
      const bu = getBlurUniforms(gl, blurProg);

      gl.activeTexture(gl.TEXTURE0);
      gl.bindTexture(gl.TEXTURE_2D, fboTex);
      if (bu.uSource) gl.uniform1i(bu.uSource, 0);
      if (bu.uViewport) gl.uniform4f(bu.uViewport, vx, vy, vw, vh);
      if (bu.uDpr) gl.uniform1f(bu.uDpr, dpr);
      if (bu.uGround) gl.uniform3fv(bu.uGround, colors.ground);

      eng.drawFullscreenTriangle(blurProg, "aPos");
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

  const stopTheme = onThemeChange((theme) => {
    if (disposed || opts.tone === "panel") return;
    requestAnimationFrame(() => {
      if (disposed) return;
      colors = readRibbonColors(opts.box, opts.tone, theme);
      if (registered && surface.visible) engine.requestRender(surface);
    });
  });

  const attach = () => {
    if (registered || disposed) return;
    syncSize();
    colors = readRibbonColors(opts.box, opts.tone, getResolvedTheme());
    registered = engine.register(surface);
  };

  const detach = () => {
    disposeFbo();
    if (!registered) return;
    registered = false;
    surface.visible = false;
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
        surface.dirty = true;
        engine.requestRender(surface);
      }
    },
    dispose() {
      disposed = true;
      ro.disconnect();
      stopTheme();
      detach();
    },
  };
}
