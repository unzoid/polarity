import { memo, useEffect, useRef } from "react";
import { prefersReducedMotion } from "../lib/ui";

/**
 * The account screens' backdrop: the accent glow seen through fluted glass, its reeds concentric copies
 * of the logo's four-point star around the top-right corner (as on the website). Drawn in WebGL; the
 * reeds drift outward slowly and the pattern leans a little toward the cursor.
 *
 * The scene behind the glass is --bg with an --accent glow, so the reeds only show where there's light
 * to bend and the rest of the window stays plain. Without WebGL (or once the context is lost) the box's
 * CSS gradient shows instead. Reduced motion draws one still frame.
 */

// The pole of the star, its glow (fractions of the box), the glow's radius (fractions of the shorter side).
const ORIGIN = [0.92, -0.02];
const GLOW = [0.86, 0];
const GLOW_SIZE = 0.62;
const STRENGTH = 0.32; // how much accent the glow carries at its brightest
const UNDER = 0.04; // a softer glow, low and opposite
const REEDS = 6; // per shorter side
const DRIFT = 0.02; // reeds per second, outward
/** Target ~25fps for the slow ambient drift; smooth up to 60fps while the pointer is settling. */
const IDLE_FRAME_MS = 40;

const VERT = `attribute vec2 a; void main() { gl_Position = vec4(a, 0.0, 1.0); }`;

const FRAG = `
precision highp float;
uniform vec2 uRes, uPointer, uGlow;
uniform float uTime, uLight;
uniform vec3 uBg, uAccent;

const vec2 ORIGIN = vec2(${ORIGIN[0]}, ${ORIGIN[1]});
const float REEDS = ${REEDS.toFixed(1)};

float hash(vec2 p) { return fract(sin(dot(p, vec2(12.9898, 78.233))) * 43758.5453); }

// Behind the glass: --bg and the accent glow (drifting a little). .w is how lit the point is, so the
// reeds' shading stays inside the light.
vec4 scene(vec2 s) {
  vec2 a = uGlow + vec2(0.03 * sin(uTime * 0.13), 0.035 * cos(uTime * 0.11)) + uPointer * 0.03;
  vec2 b = vec2(uRes.x / min(uRes.x, uRes.y) - uGlow.x, 1.1);
  float ga = exp(-dot(s - a, s - a) / ${(GLOW_SIZE * GLOW_SIZE).toFixed(4)});
  float gb = exp(-dot(s - b, s - b) / 0.5);
  return vec4(mix(uBg, uAccent, ga * ${STRENGTH.toFixed(3)} + gb * ${UNDER.toFixed(3)}), ga);
}

void main() {
  float m = min(uRes.x, uRes.y);
  vec2 frag = vec2(gl_FragCoord.x, uRes.y - gl_FragCoord.y);
  vec2 o = ORIGIN * uRes + uPointer * m * 0.025;
  vec2 p = (frag - o) / m;

  // Analytical superellipse field & gradient (3 pow() calls instead of 15 from finite differences).
  vec2 a = abs(p) + 1e-4;
  vec2 ap = pow(a, vec2(0.55));
  float s = ap.x + ap.y;
  float fieldVal = pow(s, 1.0 / 0.55);
  vec2 g = (fieldVal / s) * (ap / a) * sign(p);

  float f = fieldVal * REEDS - uTime * ${DRIFT.toFixed(3)};
  float id = floor(f), t = fract(f);

  // Each reed is a small lens across the star's contour: it shifts and mirrors the glow behind it.
  float slope = max(length(g), 1e-4);
  float w = 1.0 / (REEDS * slope);
  float lens = (0.5 - t) * w * 1.8 + (hash(vec2(id, 7.0)) - 0.5) * w * 0.5;
  vec4 sc = scene(o / m + p + (g / slope) * lens);
  vec3 col = sc.rgb;

  // Darkened edges and a lit leading lip, scaled by the light (softened on pale light-mode pages so reeds never look sooty).
  float edge = abs(t - 0.5) * 2.0;
  float lit = clamp(sc.w * 1.4, 0.0, 1.0);
  float edgeDark = mix(0.16, 0.045, uLight);
  col *= 1.0 - edgeDark * edge * edge * edge * lit;
  vec3 lip = mix(uAccent * 1.4 + 0.15, vec3(1.0), uLight * 0.65);
  col = mix(col, lip, (1.0 - smoothstep(0.0, 0.05, t)) * 0.07 * lit);
  col += (hash(gl_FragCoord.xy) - 0.5) * mix(0.012, 0.006, uLight);
  gl_FragColor = vec4(col, 1.0);
}`;

function compile(gl: WebGLRenderingContext): WebGLProgram | null {
  const program = gl.createProgram();
  if (!program) return null;
  for (const [type, src] of [
    [gl.VERTEX_SHADER, VERT],
    [gl.FRAGMENT_SHADER, FRAG],
  ] as const) {
    const shader = gl.createShader(type);
    if (!shader) return null;
    gl.shaderSource(shader, src);
    gl.compileShader(shader);
    if (!gl.getShaderParameter(shader, gl.COMPILE_STATUS)) {
      console.warn("FlutedGlow shader:", gl.getShaderInfoLog(shader));
      return null;
    }
    gl.attachShader(program, shader);
  }
  gl.linkProgram(program);
  return gl.getProgramParameter(program, gl.LINK_STATUS) ? program : null;
}

let colorCtx: CanvasRenderingContext2D | null = null;

/** A colour token as [r, g, b] in 0–1, reusing a single 1×1 canvas and avoiding DOM probes when possible. */
function tokenRgb(el: Element, name: string): [number, number, number] {
  let color = getComputedStyle(el).getPropertyValue(name).trim();
  if (!color || color.includes("var(")) {
    const probe = document.createElement("span");
    probe.style.color = `var(${name})`;
    el.appendChild(probe);
    color = getComputedStyle(probe).color;
    probe.remove();
  }
  if (!colorCtx) {
    const c = document.createElement("canvas");
    c.width = 1;
    c.height = 1;
    colorCtx = c.getContext("2d", { willReadFrequently: true });
  }
  if (!colorCtx) return [0, 0, 0];
  colorCtx.clearRect(0, 0, 1, 1);
  colorCtx.fillStyle = color;
  colorCtx.fillRect(0, 0, 1, 1);
  const [r, g, b] = colorCtx.getImageData(0, 0, 1, 1).data;
  return [r / 255, g / 255, b / 255];
}

export const FlutedGlow = memo(function FlutedGlow({ className, paused = false }: { className?: string; paused?: boolean }) {
  const box = useRef<HTMLDivElement>(null);
  const pausedRef = useRef(paused);
  const reschedule = useRef<(() => void) | null>(null);
  pausedRef.current = paused;

  useEffect(() => {
    reschedule.current?.();
  }, [paused]);

  useEffect(() => {
    const el = box.current!;
    // Made here rather than rendered, so a remount (StrictMode) gets a fresh context, not the lost one.
    const canvas = document.createElement("canvas");
    const gl = canvas.getContext("webgl", { alpha: false, antialias: false, powerPreference: "low-power" });
    const program = gl && compile(gl);
    if (!gl || !program) return; // the CSS gradient stays
    el.appendChild(canvas);

    gl.useProgram(program);
    gl.bindBuffer(gl.ARRAY_BUFFER, gl.createBuffer());
    gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([-1, -1, 3, -1, -1, 3]), gl.STATIC_DRAW);
    const attr = gl.getAttribLocation(program, "a");
    gl.enableVertexAttribArray(attr);
    gl.vertexAttribPointer(attr, 2, gl.FLOAT, false, 0, 0);
    const [uRes, uTime, uPointer, uGlow, uBg, uAccent, uLight] = ["uRes", "uTime", "uPointer", "uGlow", "uBg", "uAccent", "uLight"].map((n) =>
      gl.getUniformLocation(program, n),
    );

    const readColors = () => {
      const bg = tokenRgb(el, "--bg");
      gl.uniform3fv(uBg, bg);
      gl.uniform3fv(uAccent, tokenRgb(el, "--accent"));
      const isLight = 0.2126 * bg[0] + 0.7152 * bg[1] + 0.0722 * bg[2] > 0.5 ? 1 : 0;
      gl.uniform1f(uLight, isLight);
    };
    readColors();

    const reduce = matchMedia("(prefers-reduced-motion: reduce)");
    let time = 0;
    let last = 0;
    let lastDraw = 0;
    let raf = 0;
    let lost = false;
    const pointer = [0, 0];
    const target = [0, 0];

    const draw = () => {
      if (lost) return;
      const m = Math.min(canvas.width, canvas.height);
      gl.viewport(0, 0, canvas.width, canvas.height);
      gl.uniform2f(uRes, canvas.width, canvas.height);
      // The glow is placed in shorter-side units, so it stays round in any window shape.
      gl.uniform2f(uGlow, (GLOW[0] * canvas.width) / m, (GLOW[1] * canvas.height) / m);
      gl.uniform1f(uTime, time);
      gl.uniform2f(uPointer, pointer[0], pointer[1]);
      gl.drawArrays(gl.TRIANGLES, 0, 3);
      canvas.dataset.ready = "";
    };
    const frame = (now: number) => {
      raf = 0;
      const dx = target[0] - pointer[0];
      const dy = target[1] - pointer[1];
      const pointerMoving = Math.abs(dx) > 0.002 || Math.abs(dy) > 0.002;
      if (pointerMoving || now - lastDraw >= IDLE_FRAME_MS) {
        // Clamp the step so time doesn't jump after the window was hidden.
        time += Math.min(now - (last || now), 100) / 1000;
        last = now;
        lastDraw = now;
        pointer[0] += dx * 0.08;
        pointer[1] += dy * 0.08;
        draw();
      }
      schedule();
    };
    const schedule = () => {
      if (prefersReducedMotion() || pausedRef.current) {
        if (raf) {
          cancelAnimationFrame(raf);
          raf = 0;
        }
        last = 0;
        return;
      }
      if (raf || lost || document.hidden) {
        if (!raf) last = 0;
        return;
      }
      raf = requestAnimationFrame(frame);
    };
    reschedule.current = schedule;

    let rect = el.getBoundingClientRect();
    let resizeRaf = 0;
    const applyResize = () => {
      resizeRaf = 0;
      // 1x CSS pixels is indistinguishable for soft fluted reeds and cuts fragment shader pixels >2x on HiDPI.
      const w = Math.max(1, Math.round(el.clientWidth));
      const h = Math.max(1, Math.round(el.clientHeight));
      rect = el.getBoundingClientRect();
      if (canvas.width === w && canvas.height === h) return;
      canvas.width = w;
      canvas.height = h;
      if (!raf) draw();
    };
    applyResize();
    const resize = new ResizeObserver(() => {
      if (!resizeRaf) resizeRaf = requestAnimationFrame(applyResize);
    });
    resize.observe(el);
    schedule();

    const onPointer = (e: PointerEvent) => {
      if (e.pointerType !== "mouse" || pausedRef.current || !rect.width || !rect.height) return;
      target[0] = Math.max(-1, Math.min(1, ((e.clientX - rect.left) / rect.width) * 2 - 1));
      target[1] = Math.max(-1, Math.min(1, ((e.clientY - rect.top) / rect.height) * 2 - 1));
    };
    // A theme or motion-preference change re-reads colours and pauses/resumes the rAF loop.
    const themed = new MutationObserver(() => {
      readColors();
      schedule();
      if (!raf) draw();
    });
    themed.observe(document.documentElement, {
      attributes: true,
      attributeFilter: ["style", "class", "data-scheme", "data-reduce-motion"],
    });
    const onLost = () => {
      lost = true;
      cancelAnimationFrame(raf);
      raf = 0;
      delete canvas.dataset.ready;
    };

    addEventListener("pointermove", onPointer, { passive: true });
    document.addEventListener("visibilitychange", schedule);
    reduce.addEventListener("change", schedule);
    canvas.addEventListener("webglcontextlost", onLost);

    return () => {
      reschedule.current = null;
      cancelAnimationFrame(raf);
      if (resizeRaf) cancelAnimationFrame(resizeRaf);
      resize.disconnect();
      themed.disconnect();
      removeEventListener("pointermove", onPointer);
      document.removeEventListener("visibilitychange", schedule);
      reduce.removeEventListener("change", schedule);
      canvas.removeEventListener("webglcontextlost", onLost);
      gl.getExtension("WEBGL_lose_context")?.loseContext();
      canvas.remove();
    };
  }, []);

  return <div ref={box} className={className} aria-hidden />;
});
