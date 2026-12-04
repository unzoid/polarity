import { useEffect, useRef } from "react";
import { prefersReducedMotion } from "../lib/ui";

const ORIGIN = [0.92, -0.02];
const GLOW = [0.86, 0];
const GLOW_SIZE = 0.62;
const STRENGTH = 0.32;
const UNDER = 0.04;
const REEDS = 6;
const DRIFT = 0.02;

const VERT = `attribute vec2 a; void main() { gl_Position = vec4(a, 0.0, 1.0); }`;
const FRAG = `
precision highp float;
uniform vec2 uRes, uPointer, uGlow;
uniform float uTime, uLight;
uniform vec3 uBg, uAccent;
const vec2 ORIGIN = vec2(${ORIGIN[0]}, ${ORIGIN[1]});
const float REEDS = ${REEDS.toFixed(1)};
float hash(vec2 p) { return fract(sin(dot(p, vec2(12.9898, 78.233))) * 43758.5453); }
float field(vec2 p) { vec2 a = abs(p) + 1e-4; return pow(pow(a.x, 0.55) + pow(a.y, 0.55), 1.0 / 0.55); }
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
  float f = field(p) * REEDS - uTime * ${DRIFT.toFixed(3)};
  float id = floor(f), t = fract(f);
  float e = 1.0 / m;
  vec2 g = vec2(field(p + vec2(e, 0.0)) - field(p - vec2(e, 0.0)), field(p + vec2(0.0, e)) - field(p - vec2(0.0, e))) / (2.0 * e);
  float slope = max(length(g), 1e-4);
  float w = 1.0 / (REEDS * slope);
  float lens = (0.5 - t) * w * 1.8 + (hash(vec2(id, 7.0)) - 0.5) * w * 0.5;
  vec4 sc = scene(o / m + p + (g / slope) * lens);
  vec3 col = sc.rgb;
  float edge = abs(t - 0.5) * 2.0;
  float lit = clamp(sc.w * 1.4, 0.0, 1.0);
  col *= 1.0 - mix(0.16, 0.045, uLight) * edge * edge * edge * edge * lit;
  vec3 lip = mix(uAccent * 1.4 + 0.15, vec3(1.0), uLight * 0.65);
  col = mix(col, lip, (1.0 - smoothstep(0.0, 0.05, t)) * 0.07 * lit);
  col += (hash(gl_FragCoord.xy) - 0.5) * mix(0.012, 0.006, uLight);
  gl_FragColor = vec4(col, 1.0);
}`;

function compile(gl: WebGLRenderingContext): WebGLProgram | null {
  const program = gl.createProgram();
  if (!program) return null;
  for (const [type, src] of [[gl.VERTEX_SHADER, VERT], [gl.FRAGMENT_SHADER, FRAG]] as const) {
    const shader = gl.createShader(type);
    if (!shader) return null;
    gl.shaderSource(shader, src);
    gl.compileShader(shader);
    if (!gl.getShaderParameter(shader, gl.COMPILE_STATUS)) { console.warn("FlutedGlow shader:", gl.getShaderInfoLog(shader)); return null; }
    gl.attachShader(program, shader);
  }
  gl.linkProgram(program);
  return gl.getProgramParameter(program, gl.LINK_STATUS) ? program : null;
}

/** Resolve a CSS colour token (including color-mix()) to [r, g, b] in 0–1 via a 1px canvas. */
export function tokenRgb(el: Element, name: string): [number, number, number] {
  const probe = document.createElement("span");
  probe.style.color = `var(${name})`;
  el.appendChild(probe);
  const color = getComputedStyle(probe).color;
  probe.remove();
  const ctx = document.createElement("canvas").getContext("2d", { willReadFrequently: true });
  if (!ctx) return [0, 0, 0];
  ctx.fillStyle = color;
  ctx.fillRect(0, 0, 1, 1);
  const [r, g, b] = ctx.getImageData(0, 0, 1, 1).data;
  return [r / 255, g / 255, b / 255];
}

export function FlutedGlow({ className, paused = false }: { className?: string; paused?: boolean }) {
  const box = useRef<HTMLDivElement>(null);
  const pausedRef = useRef(paused);
  const reschedule = useRef<(() => void) | null>(null);
  pausedRef.current = paused;

  useEffect(() => { reschedule.current?.(); }, [paused]);

  useEffect(() => {
    const el = box.current!;
    const canvas = document.createElement("canvas");
    const gl = canvas.getContext("webgl", { alpha: false, antialias: false, powerPreference: "low-power" });
    const program = gl && compile(gl);
    if (!gl || !program) return;
    el.appendChild(canvas);

    gl.useProgram(program);
    gl.bindBuffer(gl.ARRAY_BUFFER, gl.createBuffer());
    gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([-1, -1, 3, -1, -1, 3]), gl.STATIC_DRAW);
    const attr = gl.getAttribLocation(program, "a");
    gl.enableVertexAttribArray(attr);
    gl.vertexAttribPointer(attr, 2, gl.FLOAT, false, 0, 0);
    const [uRes, uTime, uPointer, uGlow, uBg, uAccent, uLight] = ["uRes", "uTime", "uPointer", "uGlow", "uBg", "uAccent", "uLight"].map((n) => gl.getUniformLocation(program, n));

    const readColors = () => {
      const bg = tokenRgb(el, "--bg");
      gl.uniform3fv(uBg, bg);
      gl.uniform3fv(uAccent, tokenRgb(el, "--accent"));
      gl.uniform1f(uLight, 0.2126 * bg[0] + 0.7152 * bg[1] + 0.0722 * bg[2] > 0.5 ? 1 : 0);
    };
    readColors();

    const reduce = matchMedia("(prefers-reduced-motion: reduce)");
    let time = 0, last = 0, raf = 0, lost = false;
    const pointer = [0, 0], target = [0, 0];

    const draw = () => {
      if (lost) return;
      const m = Math.min(canvas.width, canvas.height);
      gl.viewport(0, 0, canvas.width, canvas.height);
      gl.uniform2f(uRes, canvas.width, canvas.height);
      gl.uniform2f(uGlow, (GLOW[0] * canvas.width) / m, (GLOW[1] * canvas.height) / m);
      gl.uniform1f(uTime, time);
      gl.uniform2f(uPointer, pointer[0], pointer[1]);
      gl.drawArrays(gl.TRIANGLES, 0, 3);
      canvas.dataset.ready = "";
    };
    const frame = (now: number) => {
      raf = 0;
      time += Math.min(now - (last || now), 50) / 1000;
      last = now;
      pointer[0] += (target[0] - pointer[0]) * 0.04;
      pointer[1] += (target[1] - pointer[1]) * 0.04;
      draw();
      schedule();
    };
    const schedule = () => {
      if (prefersReducedMotion() || pausedRef.current) { if (raf) cancelAnimationFrame(raf); raf = 0; last = 0; return; }
      if (raf || lost || document.hidden) { if (!raf) last = 0; return; }
      raf = requestAnimationFrame(frame);
    };
    reschedule.current = schedule;

    let rect = el.getBoundingClientRect();
    const resize = new ResizeObserver(() => {
      const dpr = Math.min(devicePixelRatio || 1, 1.5);
      canvas.width = Math.max(1, Math.round(el.clientWidth * dpr));
      canvas.height = Math.max(1, Math.round(el.clientHeight * dpr));
      rect = el.getBoundingClientRect();
      if (!raf) draw();
    });
    resize.observe(el);
    schedule();

    const onPointer = (e: PointerEvent) => {
      if (e.pointerType !== "mouse" || pausedRef.current || !rect.width || !rect.height) return;
      target[0] = Math.max(-1, Math.min(1, ((e.clientX - rect.left) / rect.width) * 2 - 1));
      target[1] = Math.max(-1, Math.min(1, ((e.clientY - rect.top) / rect.height) * 2 - 1));
    };
    const themed = new MutationObserver(() => { readColors(); schedule(); if (!raf) draw(); });
    themed.observe(document.documentElement, { attributes: true, attributeFilter: ["style", "class", "data-scheme", "data-reduce-motion"] });
    const onLost = () => { lost = true; cancelAnimationFrame(raf); raf = 0; delete canvas.dataset.ready; };

    addEventListener("pointermove", onPointer, { passive: true });
    document.addEventListener("visibilitychange", schedule);
    reduce.addEventListener("change", schedule);
    canvas.addEventListener("webglcontextlost", onLost);
    return () => {
      reschedule.current = null;
      cancelAnimationFrame(raf);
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
}
