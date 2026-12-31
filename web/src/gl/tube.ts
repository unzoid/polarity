import type { GlEngine } from "./engine";
import { CLOUDS, TONES, type SkyTone } from "./sky";
import { bind, COVER, drawOn, placeOf } from "./surface";
import { parseHexRgb } from "./tokens";

type Point = [number, number];

/** One picture of the app. */
export type Pane = {
  picture: HTMLImageElement;
  /** Its corners in the box, in CSS pixels, from the top left on with the clock. */
  corners: () => Point[] | undefined;
  /** The radius of its corners, in parts of its width. */
  round: number;
  /** Where it goes over in the clouds behind it: the direction from its middle, and how far from there it starts. */
  fade?: [x: number, y: number, from: number];
  /** The colours of those clouds. */
  tone: SkyTone;
  /** How strong the shadow is, from 0 to 1. */
  shadow: number;
};

// A picture as it is, with a lit rim, a shadow and its light on what lies behind it. One side goes over in the clouds.
const TUBE = `#version 300 es
precision highp float;
in vec2 vAt;
out vec4 color;
uniform sampler2D uShot, uClouds, uNoise;
uniform mat3 uBack;      // from the box, in device pixels, to the picture from 0 to 1
uniform vec2 uSize;      // the box in device pixels
uniform vec2 uPane;      // the picture in CSS pixels, before it is turned
uniform float uRound, uShadow, uGrain;
uniform vec3 uFade, uMist, uSunny;

const float TURN = 6.2831853;
const vec3 LUMA = vec3(0.2126, 0.7152, 0.0722);

float edge(vec2 at, vec2 half_, float round_) {
  vec2 d = abs(at) - half_ + round_;
  return length(max(d, 0.0)) + min(max(d.x, d.y), 0.0) - round_;
}

vec2 spiral(int i, float n, float turned) {
  float turn = float(i) * 2.39996 + turned;
  return vec2(cos(turn), sin(turn)) * sqrt((float(i) + 0.5) / n);
}

vec4 over(vec4 top, vec4 under) { return top + under * (1.0 - top.a); }

void main() {
  vec2 pixel = vAt * uSize;
  vec3 back = uBack * vec3(pixel, 1.0);
  float noise = texture(uNoise, gl_FragCoord.xy / 64.0).r;
  float noise2 = texture(uNoise, (gl_FragCoord.yx + vec2(23.0, 41.0)) / 64.0).r;

  // Grain on what lies behind the picture.
  float speck = noise + noise2 - 1.0;
  color = vec4(vec3(step(0.0, speck)), 1.0) * abs(speck) * uGrain;
  if (back.z <= 0.0) return;

  vec2 at = back.xy / back.z * 2.0 - 1.0;
  vec2 here = at * uPane * 0.5;
  float away = edge(here, uPane * 0.5, uRound);
  float perPixel = max(length(vec2(dFdx(away), dFdy(away))), 1e-4);
  vec2 uv = at * 0.5 + 0.5;
  vec2 ux = dFdx(uv), uy = dFdy(uv);

  // A piece of the clouds in the size it has in the sky, for the edge along which the picture goes.
  vec2 drift = vec2(0.12, 0.4) + uv * vec2(0.62, 0.42);
  float puff = textureLod(uClouds, drift, 3.6).r - 0.5;
  float gone = uFade.z > 0.0 ? smoothstep(uFade.z, uFade.z + 0.85, dot(at, uFade.xy) + puff * 0.35) : 0.0;

  // The shadow, and the light of the picture on what lies behind it.
  float under = edge(here - vec2(0.0, uPane.x * 0.022), uPane * 0.5, uRound * 2.0);
  float dark = uShadow * (0.55 * exp(-max(under, 0.0) / (uPane.x * 0.04)) + 0.3 * exp(-max(away, 0.0) / (uPane.x * 0.008)));
  vec4 behind = vec4(vec3(0.04, 0.03, 0.34), 1.0) * dark;
  if (away > -2.0 * perPixel) {
    vec3 spill = vec3(0.0);
    for (int i = 0; i < 10; i++) spill += textureLod(uShot, clamp(uv + spiral(i, 10.0, 0.0) * 0.13, 0.02, 0.98), 6.0).rgb;
    spill /= 10.0;
    float strong = exp(-max(away, 0.0) / (uPane.x * 0.035)) * 0.5 * smoothstep(0.3, 0.85, dot(spill, LUMA));
    behind = over(vec4(min(spill * 1.25, 1.0), 1.0) * strong, behind);
  }
  color = over(behind * (1.0 - gone), color);

  float soft = 1.35 + gone * 22.0;
  float cover = clamp(0.5 - away / (perPixel * soft), 0.0, 1.0);
  if (cover <= 0.0) return;

  // The picture: sharp, and far out of focus where it goes away.
  vec2 shotSize = vec2(textureSize(uShot, 0));
  float blur = gone * gone * 13.0;
  // Sixteen samples in each pixel, a little closer to its middle, added up as light. One alone gives slanted letters steps.
  vec3 seen = vec3(0.0);
  float whole = 0.0;
  for (int i = 0; i < 16; i++) {
    vec2 off = (vec2(ivec2(i % 4, i / 4)) - 1.5) * 0.25;
    off = (off + vec2(off.y, -off.x) * 0.25) * 1.25;
    float weight = exp(-2.2 * dot(off, off));
    vec3 one = textureGrad(uShot, uv + ux * off.x + uy * off.y, ux * 0.3, uy * 0.3).rgb;
    seen += one * one * weight;
    whole += weight;
  }
  seen = sqrt(seen / whole);
  if (blur > 0.05) {
    vec3 sum = vec3(0.0);
    vec2 reach = blur / uPane;
    float lod = log2(max(blur * shotSize.x / uPane.x * 0.5, 1.0));
    for (int i = 0; i < 24; i++) sum += textureLod(uShot, uv + spiral(i, 24.0, noise * TURN) * reach, lod).rgb;
    seen = mix(seen, sum / 24.0, min(blur * 1.4, 1.0));
  }

  float rim = exp(away / 0.9) * (0.3 + 0.4 * clamp(-at.y - at.x * 0.4, 0.0, 1.0));
  seen = mix(seen, vec3(0.78, 0.89, 1.0), clamp(rim * (1.0 - gone), 0.0, 1.0));

  // Where it goes away there is mist in front of it.
  float sunny = smoothstep(0.35, 0.85, textureLod(uClouds, drift, 2.0).r);
  seen = mix(seen, mix(uMist, uSunny, sunny), smoothstep(0.0, 0.45, gone) * 0.92);
  float there = cover * (1.0 - smoothstep(0.25, 1.0, gone));
  color = over(vec4(clamp(seen, 0.0, 1.0), 1.0) * there, color);
}`;

/** The way back from the box to the picture, which lies in it with these corners. Column by column. */
export function wayBack([[x0, y0], [x1, y1], [x2, y2], [x3, y3]]: Point[]) {
  const [ax, ay, bx, by, sx, sy] = [x1 - x2, y1 - y2, x3 - x2, y3 - y2, x0 - x1 + x2 - x3, y0 - y1 + y2 - y3];
  const area = ax * by - bx * ay;
  const [g, h] = [(sx * by - bx * sy) / area, (ax * sy - sx * ay) / area];
  const [a, b, c] = [x1 - x0 + g * x1, x3 - x0 + h * x3, x0];
  const [d, e, f] = [y1 - y0 + g * y1, y3 - y0 + h * y3, y0];
  const size = a * (e - f * h) - b * (d - f * g) + c * (d * h - e * g);
  return [e - f * h, f * g - d, d * h - e * g, c * h - b, a - c * g, b * g - a * h, b * f - c * e, c * d - a * f, a * e - b * d].map((part) => part / size);
}

const distance = ([x, y]: Point, [X, Y]: Point) => Math.hypot(X - x, Y - y);

export function mountTube(box: HTMLElement, canvas: HTMLCanvasElement, panes: Pane[]) {
  type Texture = ReturnType<GlEngine["acquireImageTexture"]>;
  let clouds: Texture | undefined;
  const shots = new Map<Pane, { url: string; texture: Texture }>();
  let away = new AbortController();

  return drawOn(
    box,
    canvas,
    {
      load(engine, redraw) {
        clouds = engine.acquireImageTexture(CLOUDS, redraw);
        away = new AbortController();
        for (const pane of panes) {
          const { picture } = pane;
          const take = () => {
            const [old, url] = [shots.get(pane), picture.currentSrc];
            if (!url || old?.url === url) return;
            shots.set(pane, { url, texture: engine.acquireImageTexture(url, redraw) });
            old?.texture.release();
          };
          picture.addEventListener("load", take, { signal: away.signal });
          if (picture.complete) take();
        }
      },
      release() {
        away.abort();
        clouds?.release();
        for (const { texture } of shots.values()) texture.release();
        clouds = undefined;
        shots.clear();
      },
      draw(gl, engine, { width, height, dpr }) {
        const [sky, noise, program] = [clouds?.getTexture(), engine.getBlueNoiseTexture(), engine.getProgram("tube", COVER, TUBE)];
        const ready = panes.map((pane) => ({ pane, corners: pane.corners(), texture: shots.get(pane)?.texture.getTexture() }));
        if (!sky || !noise || !program || ready.some(({ corners, texture }) => !corners || !texture)) return false;
        const at = (name: string) => placeOf(gl, program, name);
        gl.useProgram(program);
        gl.enable(gl.BLEND);
        gl.blendFunc(gl.ONE, gl.ONE_MINUS_SRC_ALPHA);
        bind(gl, program, 1, "uClouds", sky);
        bind(gl, program, 2, "uNoise", noise);
        gl.uniform2f(at("uSize"), width, height);
        ready.forEach(({ pane, corners, texture }, i) => {
          const [a, b, c, d] = (corners as Point[]).map(([x, y]): Point => [x * dpr, y * dpr]);
          const [across, down] = [(distance(a, b) + distance(d, c)) / 2, (distance(a, d) + distance(b, c)) / 2];
          bind(gl, program, 0, "uShot", texture as WebGLTexture);
          gl.uniformMatrix3fv(at("uBack"), false, wayBack([a, b, c, d]));
          gl.uniform2f(at("uPane"), across / dpr, down / dpr);
          gl.uniform1f(at("uRound"), (pane.round * across) / dpr);
          gl.uniform1f(at("uShadow"), pane.shadow);
          gl.uniform1f(at("uGrain"), i ? 0 : 0.09);
          gl.uniform3f(at("uMist"), ...parseHexRgb(TONES[pane.tone][3], "#ffffff"));
          gl.uniform3f(at("uSunny"), ...parseHexRgb(TONES[pane.tone][4], "#ffffff"));
          gl.uniform3f(at("uFade"), ...(pane.fade ?? ([0, 0, 0] as const)));
          engine.drawFullscreenTriangle(program);
        });
        gl.disable(gl.BLEND);
        return true;
      },
    },
    { alpha: true },
  );
}
