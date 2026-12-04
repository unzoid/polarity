import type { FluteShape } from "./Flutes";

const TOKENS = ["--flute-top", "--flute-bottom", "--flute-glow", "--flute-light"] as const;
const MAX_DPR = 0.85;
// Slow ambient drift needs at most ~30fps; avoids 120/240Hz GPU burn on high-refresh displays.
const FRAME_INTERVAL_MS = 32;

const VERT = `attribute vec2 a; void main() { gl_Position = vec4(a, 0.0, 1.0); }`;

function buildFragment(shape: FluteShape): string {
  const shapeDefine =
    shape === "flutes"
      ? "#define SHAPE_FLUTES"
      : shape === "rings"
        ? "#define SHAPE_RINGS"
        : shape === "star"
          ? "#define SHAPE_STAR"
          : "#define SHAPE_RAYS";

  return `${shapeDefine}
precision highp float;
uniform vec2 uRes;
uniform float uTime, uCount, uDrift, uGrain;
uniform vec2 uOrigin, uPointer;
uniform vec3 uTop, uBottom, uGlow, uLight;

float hash(vec2 p) { return fract(sin(dot(p, vec2(12.9898, 78.233))) * 43758.5453); }

vec3 scene(vec2 s, vec2 k) {
  vec3 c = mix(uTop, uBottom, smoothstep(-0.1, 1.1, s.y));
  vec2 a = uOrigin + vec2(0.05 * sin(uTime * 0.13), 0.06 * cos(uTime * 0.11)) + uPointer * 0.04;
  vec2 b = vec2(1.0 - uOrigin.x, 1.05) + vec2(0.08 * cos(uTime * 0.09), -0.05 * sin(uTime * 0.1));
  vec2 da = (s - a) * k, db = (s - b) * k;
  float ga = exp(-dot(da, da) * 3.0);
  float gb = exp(-dot(db, db) * 2.2);
  c = mix(c, uGlow, ga * 0.85);
  c = mix(c, uLight, ga * ga * 0.35);
  c = mix(c, uGlow, gb * 0.45);
  return c;
}

void main() {
  float m = min(uRes.x, uRes.y);
  vec2 k = uRes / m;
  vec2 frag = vec2(gl_FragCoord.x, uRes.y - gl_FragCoord.y);
  vec2 o = uOrigin * uRes + uPointer * m * 0.03;
  vec2 p = (frag - o) / m;
  float r = length(p) + 1e-4;

  vec2 dir = vec2(1.0, 0.0);
  float w = 1.0 / uCount;
  float fade = 1.0;
  float fld;

#ifdef SHAPE_FLUTES
  fld = p.x;
#elif defined(SHAPE_RINGS)
  fld = r;
  dir = p / r;
#elif defined(SHAPE_STAR)
  // Exact analytical superellipse field & gradient (3 pow() calls instead of 15).
  vec2 ab = abs(p) + 1e-4;
  vec2 ap = pow(ab, vec2(0.55));
  float s = ap.x + ap.y;
  fld = pow(s, 1.0 / 0.55);
  vec2 g = (fld / s) * sign(p) * (ap / ab);
  float slope = max(length(g), 1e-4);
  dir = g / slope;
  w = 1.0 / (uCount * slope);
#else
  fld = atan(p.y, p.x) / 6.2831853;
  dir = vec2(-p.y, p.x) / r;
  w = r * 6.2831853 / uCount;
  fade = smoothstep(0.02, 0.22, r);
#endif

  float f = fld * uCount - uTime * uDrift;
  float id = floor(f), t = fract(f);

  float lens = (0.5 - t) * w * 1.8 + (hash(vec2(id, 7.0)) - 0.5) * w * 0.5;
  vec2 q = p + dir * lens * fade;
  vec3 col = scene((o / m + q) / k, k);

  float edge = abs(t - 0.5) * 2.0;
  col *= 1.0 - 0.12 * edge * edge * edge * fade;
  col = mix(col, uLight, (1.0 - smoothstep(0.0, 0.06, t)) * 0.08 * fade);
  col += (hash(gl_FragCoord.xy) - 0.5) * uGrain;
  gl_FragColor = vec4(col, 1.0);
}`;
}

function compile(gl: WebGLRenderingContext, shape: FluteShape): WebGLProgram | null {
  const program = gl.createProgram();
  if (!program) return null;
  const shaders: WebGLShader[] = [];
  for (const [type, src] of [
    [gl.VERTEX_SHADER, VERT],
    [gl.FRAGMENT_SHADER, buildFragment(shape)],
  ] as const) {
    const shader = gl.createShader(type);
    if (!shader) {
      shaders.forEach((s) => gl.deleteShader(s));
      gl.deleteProgram(program);
      return null;
    }
    gl.shaderSource(shader, src);
    gl.compileShader(shader);
    if (!gl.getShaderParameter(shader, gl.COMPILE_STATUS)) {
      console.warn("Flutes shader:", gl.getShaderInfoLog(shader));
      gl.deleteShader(shader);
      shaders.forEach((s) => gl.deleteShader(s));
      gl.deleteProgram(program);
      return null;
    }
    gl.attachShader(program, shader);
    shaders.push(shader);
  }
  gl.linkProgram(program);
  // Shaders can be deleted once linked into the program.
  for (const s of shaders) {
    gl.detachShader(program, s);
    gl.deleteShader(s);
  }
  if (!gl.getProgramParameter(program, gl.LINK_STATUS)) {
    gl.deleteProgram(program);
    return null;
  }
  return program;
}

/** "#rrggbb" → [r, g, b] in 0–1. The --flute-* tokens are plain hex. */
function rgb(hex: string): [number, number, number] {
  const n = parseInt(hex.trim().replace("#", ""), 16) || 0;
  return [((n >> 16) & 255) / 255, ((n >> 8) & 255) / 255, (n & 255) / 255];
}

export type FlutesGlOptions = {
  box: HTMLDivElement;
  canvas: HTMLCanvasElement;
  shape: FluteShape;
  count: number;
  origin: [number, number];
  drift: number;
  followPointer: boolean;
  isVisible: () => boolean;
};

export function mountFlutesGl(opts: FlutesGlOptions): { setVisible(v: boolean): void; dispose(): void } | null {
  const { box, canvas, shape, count, origin, drift, followPointer } = opts;
  const gl = canvas.getContext("webgl", { alpha: false, antialias: false, powerPreference: "low-power" });
  if (!gl) return null;

  let program: WebGLProgram | null = null;
  let uRes: WebGLUniformLocation | null = null;
  let uTime: WebGLUniformLocation | null = null;
  let uPointer: WebGLUniformLocation | null = null;
  let uGrain: WebGLUniformLocation | null = null;
  let uColors: (WebGLUniformLocation | null)[] = [];
  let ready = false;
  let visible = opts.isVisible();
  let time = 0;
  let lastTick = 0;
  let lastDraw = 0;
  let raf = 0;
  let disposed = false;
  const pointer = [0, 0];
  const target = [0, 0];

  // Cached layout rect avoids synchronous getBoundingClientRect() inside pointermove.
  let rect: DOMRect | null = null;
  let rectDirty = true;
  let pendingClientX = 0;
  let pendingClientY = 0;
  let hasPointer = false;

  const readColors = () => {
    if (!program) return;
    const style = getComputedStyle(box);
    TOKENS.forEach((name, i) => gl.uniform3fv(uColors[i], rgb(style.getPropertyValue(name))));
    gl.uniform1f(uGrain, parseFloat(style.getPropertyValue("--flute-grain")) || 0);
  };

  const syncSize = () => {
    const dpr = Math.min(devicePixelRatio || 1, MAX_DPR);
    const w = Math.max(1, Math.round(box.clientWidth * dpr));
    const h = Math.max(1, Math.round(box.clientHeight * dpr));
    if (canvas.width !== w || canvas.height !== h) {
      canvas.width = w;
      canvas.height = h;
    }
    if (program) {
      gl.viewport(0, 0, canvas.width, canvas.height);
      gl.uniform2f(uRes, canvas.width, canvas.height);
    }
    rectDirty = true;
  };

  const initPipeline = (): boolean => {
    program = compile(gl, shape);
    if (!program) return false;
    gl.useProgram(program);
    gl.bindBuffer(gl.ARRAY_BUFFER, gl.createBuffer());
    gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([-1, -1, 3, -1, -1, 3]), gl.STATIC_DRAW);
    const attr = gl.getAttribLocation(program, "a");
    gl.enableVertexAttribArray(attr);
    gl.vertexAttribPointer(attr, 2, gl.FLOAT, false, 0, 0);

    const u = (name: string) => gl.getUniformLocation(program!, name);
    uRes = u("uRes");
    uTime = u("uTime");
    uPointer = u("uPointer");
    uGrain = u("uGrain");
    uColors = [u("uTop"), u("uBottom"), u("uGlow"), u("uLight")];

    gl.uniform1f(u("uCount"), count);
    gl.uniform1f(u("uDrift"), drift);
    gl.uniform2f(u("uOrigin"), origin[0], origin[1]);
    readColors();
    syncSize();
    return true;
  };

  if (!initPipeline()) return null;

  const reduce = matchMedia("(prefers-reduced-motion: reduce)");
  const scheme = matchMedia("(prefers-color-scheme: dark)");

  const draw = () => {
    if (!program || gl.isContextLost()) return;
    gl.uniform1f(uTime, time);
    gl.uniform2f(uPointer, pointer[0], pointer[1]);
    gl.drawArrays(gl.TRIANGLES, 0, 3);
    if (!ready) {
      ready = true;
      canvas.dataset.ready = "";
    }
  };

  const updatePointerTarget = () => {
    if (!hasPointer) return;
    if (rectDirty || !rect) {
      rect = box.getBoundingClientRect();
      rectDirty = false;
    }
    if (rect.width > 0 && rect.height > 0) {
      target[0] = Math.max(-1, Math.min(1, ((pendingClientX - rect.left) / rect.width) * 2 - 1));
      target[1] = Math.max(-1, Math.min(1, ((pendingClientY - rect.top) / rect.height) * 2 - 1));
    }
  };

  const frame = (now: number) => {
    raf = 0;
    if (disposed || !visible || reduce.matches || document.hidden) {
      lastTick = 0;
      return;
    }
    if (lastDraw && now - lastDraw < FRAME_INTERVAL_MS) {
      raf = requestAnimationFrame(frame);
      return;
    }
    const dt = Math.min(now - (lastTick || now), 50) / 1000;
    lastTick = now;
    lastDraw = now;
    time += dt;

    updatePointerTarget();
    // Frame-rate-independent smoothing (~0.04 per 60Hz frame).
    const lerp = 1 - Math.exp(-dt * 2.45);
    pointer[0] += (target[0] - pointer[0]) * lerp;
    pointer[1] += (target[1] - pointer[1]) * lerp;

    draw();
    schedule();
  };

  const schedule = () => {
    if (disposed || raf || !visible || reduce.matches || document.hidden) {
      if (!raf) lastTick = 0;
      return;
    }
    raf = requestAnimationFrame(frame);
  };

  const redraw = () => {
    if (!raf && visible) draw();
  };

  const resize = new ResizeObserver(() => {
    syncSize();
    redraw();
  });
  resize.observe(box);

  const onScroll = () => {
    rectDirty = true;
  };
  const onPointer = (e: PointerEvent) => {
    if (!visible || e.pointerType !== "mouse") return;
    pendingClientX = e.clientX;
    pendingClientY = e.clientY;
    hasPointer = true;
  };
  const onScheme = () => {
    readColors();
    redraw();
  };
  const onLost = (e: Event) => {
    e.preventDefault();
    cancelAnimationFrame(raf);
    raf = 0;
    ready = false;
    delete canvas.dataset.ready;
  };
  const onRestored = () => {
    if (disposed) return;
    if (initPipeline()) {
      redraw();
      schedule();
    }
  };

  if (followPointer) {
    addEventListener("pointermove", onPointer, { passive: true });
    addEventListener("scroll", onScroll, { passive: true });
  }
  document.addEventListener("visibilitychange", schedule);
  scheme.addEventListener("change", onScheme);
  reduce.addEventListener("change", schedule);
  canvas.addEventListener("webglcontextlost", onLost);
  canvas.addEventListener("webglcontextrestored", onRestored);

  if (visible) {
    draw();
    schedule();
  }

  return {
    setVisible(v: boolean) {
      visible = v;
      if (v) {
        rectDirty = true;
        if (!ready) draw();
        schedule();
      } else if (raf) {
        cancelAnimationFrame(raf);
        raf = 0;
        lastTick = 0;
      }
    },
    dispose() {
      disposed = true;
      cancelAnimationFrame(raf);
      resize.disconnect();
      if (followPointer) {
        removeEventListener("pointermove", onPointer);
        removeEventListener("scroll", onScroll);
      }
      document.removeEventListener("visibilitychange", schedule);
      scheme.removeEventListener("change", onScheme);
      reduce.removeEventListener("change", schedule);
      canvas.removeEventListener("webglcontextlost", onLost);
      canvas.removeEventListener("webglcontextrestored", onRestored);
      gl.getExtension("WEBGL_lose_context")?.loseContext();
    },
  };
}
