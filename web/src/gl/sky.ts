import type { GlEngine } from "./engine";
import { bind, COVER, drawOn, placeOf } from "./surface";
import { parseHexRgb } from "./tokens";

/** How bright each spot of a bank of clouds is, and in the alpha channel where there is cloud (docs/licensing.md). */
export const CLOUDS = "/fields/clouds.webp";

/** The sky from its deepest to its lightest, and then the clouds from their shade to where the sun is on them. */
export const TONES = {
  blue: ["#201CC9", "#3B3BEC", "#3F41E8", "#8FB2FF", "#FFFFFF"],
  night: ["#07070F", "#15124F", "#121048", "#3A39D8", "#B9D4FF"],
  ice: ["#5E9BFF", "#B4DBFF", "#6A9CFF", "#B9DEFF", "#FFFFFF"],
  dusk: ["#5250EC", "#9FA9FF", "#6462F2", "#B3BEFF", "#FFFFFF"],
  cream: ["#A9BCFF", "#FBF8EC", "#8FA6FF", "#E3E8FF", "#FFFCEE"],
} as const;
export type SkyTone = keyof typeof TONES;

export type SkyView = {
  tone: SkyTone;
  /** The spot of the photograph in the middle of the box, from 0 to 1. */
  x: number;
  y: number;
  /** How much of its height fits in the box. */
  zoom: number;
  /** How far out of focus. 0 is sharp, and each step halves the detail. */
  soft: number;
  /** Light that falls in from the top right corner. */
  light?: number;
  /** The text in front, which the clouds stay clear of. */
  words?: () => Element | undefined;
};

const SKY = `#version 300 es
precision highp float;
in vec2 vAt;
out vec4 color;
uniform sampler2D uClouds, uNoise;
uniform vec2 uSize;
uniform float uTime, uZoom, uSoft, uLight, uReach;
uniform vec2 uMiddle;
uniform vec4 uWords;     // left, top, right and bottom, from 0 to 1
uniform vec3 uTones[5];

// The clouds roll: each spot slides along for a while and then starts again, and two of these take turns.
const float LAP = 26.0;

vec2 flow(vec2 at) {
  return vec2(
    0.7 + 0.5 * sin(at.y * 7.0 + 1.3) + 0.35 * sin(at.x * 9.0 - at.y * 4.0),
    -0.45 + 0.6 * sin(at.x * 8.0 + 0.6) + 0.3 * sin(at.y * 11.0 + at.x * 5.0)
  );
}

// How bright it is, and how much cloud there is.
vec2 cloud(vec2 at) {
  // Beyond the sides the photograph goes on in a mirror.
  at.x = 1.0 - abs(mod(at.x, 2.0) - 1.0);
  float inside = smoothstep(0.0, 0.03, at.y) * (1.0 - smoothstep(0.97, 1.0, at.y));
  if (uSoft < 0.5) return textureLod(uClouds, at, uSoft).ra * vec2(1.0, inside);
  vec2 sum = vec2(0.0);
  vec2 step_ = exp2(uSoft) / vec2(textureSize(uClouds, 0));
  for (int i = 0; i < 12; i++) {
    float turn = float(i) * 2.39996;
    sum += textureLod(uClouds, at + vec2(cos(turn), sin(turn)) * sqrt((float(i) + 0.5) / 12.0) * step_, uSoft - 1.0).ra;
  }
  return sum / 12.0 * vec2(1.0, inside);
}

void main() {
  vec2 texels = vec2(textureSize(uClouds, 0));
  float shape = uSize.x / uSize.y * texels.y / texels.x;
  vec2 at = uMiddle + (vAt - 0.5) * vec2(shape, 1.0) * uZoom;

  vec2 slide = flow(at) * 0.032 * uZoom;
  float one = fract(uTime / LAP), two = fract(uTime / LAP + 0.5);
  vec2 seen = mix(cloud(at - slide * (one - 0.5)), cloud(at - slide * (two - 0.5)), abs(1.0 - 2.0 * one));

  // Broad shafts of light from the top right.
  float across = vAt.x * 0.82 + vAt.y * 0.57;
  float shaft = 0.5 + 0.28 * sin(across * 7.0 + 0.9 + uTime * 0.05) + 0.22 * sin(across * 15.0 - 1.7 - uTime * 0.035);
  float light = uLight * smoothstep(1.25, 0.0, distance(vAt, vec2(1.02, -0.08))) * (0.35 + 0.65 * shaft);

  // How far from the text, in parts of the way over which the clouds come up.
  vec2 off = max(max(uWords.xy - vAt, vAt - uWords.zw), 0.0) * uSize / uReach;
  float quiet = uWords.z > uWords.x ? smoothstep(0.0, 1.0, length(off)) : 1.0;
  vec3 sky = mix(uTones[0], uTones[1], clamp(vAt.y * 0.55 * quiet + light, 0.0, 1.0));
  float bright = clamp(seen.x * 1.06 + light * 0.3, 0.0, 1.0);
  vec3 lit = mix(mix(uTones[2], uTones[3], smoothstep(0.0, 0.62, bright)), uTones[4], smoothstep(0.5, 1.0, bright));
  vec3 all_ = mix(sky, lit, seen.y * quiet);

  float noise = texture(uNoise, gl_FragCoord.xy / 64.0).r - 0.5;
  color = vec4(all_ + noise * 0.012, 1.0);
}`;

export function mountSky(box: HTMLElement, canvas: HTMLCanvasElement, view: () => SkyView, scale: number) {
  let clouds: ReturnType<GlEngine["acquireImageTexture"]> | undefined;
  return drawOn(
    box,
    canvas,
    {
      load: (engine, redraw) => (clouds = engine.acquireImageTexture(CLOUDS, redraw)),
      release: () => {
        clouds?.release();
        clouds = undefined;
      },
      draw(gl, engine, { width, height, dpr }, seconds) {
        const [texture, noise, program] = [clouds?.getTexture(), engine.getBlueNoiseTexture(), engine.getProgram("sky", COVER, SKY)];
        if (!texture || !noise || !program) return false;
        const { tone, x, y, zoom, soft, light = 0, words } = view();
        const at = (name: string) => placeOf(gl, program, name);
        gl.useProgram(program);
        bind(gl, program, 0, "uClouds", texture);
        bind(gl, program, 1, "uNoise", noise);
        gl.uniform2f(at("uSize"), width, height);
        gl.uniform1f(at("uTime"), seconds + 6);
        gl.uniform2f(at("uMiddle"), x, y);
        gl.uniform1f(at("uZoom"), zoom);
        gl.uniform1f(at("uSoft"), soft);
        gl.uniform1f(at("uLight"), light);
        const [all, text] = [box.getBoundingClientRect(), words?.()?.getBoundingClientRect()];
        const reach = Math.min(Math.max(all.width * 0.1, 60), 150);
        if (text) {
          // A narrow strip beside the text stays free as well.
          const [left, right] = [(text.left - all.left) / all.width, (text.right - all.left) / all.width];
          const strip = (reach * 1.7) / all.width;
          gl.uniform4f(at("uWords"), left < strip ? -9 : left, (text.top - all.top) / all.height, right > 1 - strip ? 9 : right, (text.bottom - all.top) / all.height);
        } else gl.uniform4f(at("uWords"), 0, 0, 0, 0);
        gl.uniform1f(at("uReach"), reach * dpr);
        gl.uniform3fv(at("uTones"), TONES[tone].flatMap((color) => parseHexRgb(color, "#000000")));
        engine.drawFullscreenTriangle(program);
        return true;
      },
    },
    { moves: true, scale },
  );
}
