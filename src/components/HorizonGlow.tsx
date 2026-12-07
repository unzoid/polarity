import { memo, useEffect, useRef } from "react";
import { prefersReducedMotion } from "../lib/ui";

type Ramp = readonly (readonly [at: number, hex: string])[];
/**
 * Light along the horizon, by how strong it is. Faint light goes plum and violet and only the hot core
 * reaches rose, amber and gold, so the brand spectrum (web/src/styles.css --spec-*, --plum-shadow) never
 * dims into brown or teal over the dark ground.
 */
const DARK: Ramp = [[0.2, "#24123F"], [0.4, "#531F87"], [0.58, "#9A55EC"], [0.74, "#F66B8B"], [0.88, "#FF9A3C"], [1, "#FFD48A"]];
const LIGHT: Ramp = [[0.2, "#EEE7FB"], [0.4, "#E7DDFC"], [0.58, "#CDB4FB"], [0.74, "#F9A9BE"], [0.88, "#FFC08A"], [1, "#FFDF8E"]];
const SKY = "#7EA6FF";
/** Target ~25fps for the slow ambient drift; smooth up to 60fps while the pointer is settling. */
const IDLE_FRAME_MS = 40;
/** Every frame at 60Hz, every other one on 120–144Hz displays. */
const POINTER_FRAME_MS = 12;
/** Fraction of CSS pixels rendered. The field has no fine detail, so the browser's upscale is invisible. */
const RES = 0.5;
/** Most pixels drawn per frame (about 1280×720), so very large windows render at a lower fraction. */
const MAX_PIXELS = 921_600;

const glsl = (hex: string) => {
  const n = parseInt(hex.slice(1), 16);
  return `vec3(${[(n >> 16) & 255, (n >> 8) & 255, n & 255].map((c) => (c / 255).toFixed(4)).join(", ")})`;
};

const VERT = `attribute vec2 a; void main() { gl_Position = vec4(a, 0.0, 1.0); }`;
const FRAG = `
precision highp float;
uniform vec2 uRes, uPointer;
uniform float uTime, uLight;
uniform vec3 uBg;
float hash(vec2 p) { return fract(sin(dot(p, vec2(12.9898, 78.233))) * 43758.5453); }
float noise(vec2 p) {
  vec2 i = floor(p), f = fract(p);
  f = f * f * (3.0 - 2.0 * f);
  return mix(mix(hash(i), hash(i + vec2(1.0, 0.0)), f.x), mix(hash(i + vec2(0.0, 1.0)), hash(i + vec2(1.0, 1.0)), f.x), f.y);
}
float fbm(vec2 p) {
  float v = 0.0, a = 0.5;
  for (int i = 0; i < 4; i++) { v += a * noise(p); p = p * 2.03 + 17.0; a *= 0.5; }
  return v;
}
${(["DARK", "LIGHT"] as const).map((name) => {
  const ramp = name === "DARK" ? DARK : LIGHT;
  return `vec3 ramp${name}(float i) {
  if (i < ${ramp[0][0].toFixed(2)}) return mix(uBg, ${glsl(ramp[0][1])}, i / ${ramp[0][0].toFixed(2)});
${ramp.slice(1).map(([at, hex], k) => `  if (i < ${at.toFixed(2)}) return mix(${glsl(ramp[k][1])}, ${glsl(hex)}, (i - ${ramp[k][0].toFixed(2)}) / ${(at - ramp[k][0]).toFixed(2)});`).join("\n")}
  return ${glsl(ramp[ramp.length - 1][1])};
}`;
}).join("\n")}
void main() {
  vec2 uv = vec2(gl_FragCoord.x, uRes.y - gl_FragCoord.y) / uRes;
  float aspect = uRes.x / uRes.y;
  vec2 p = vec2(uv.x * aspect, uv.y) + uPointer * vec2(0.02, 0.012);
  float t = uTime;

  // A low horizon that breathes, bent by slow cloud-scale noise.
  float warp = fbm(vec2(p.x * 0.8 + t * 0.012, t * 0.02)) - 0.5;
  float horizon = 0.92 + 0.03 * sin(p.x * 1.4 + t * 0.05) + warp * 0.14;
  float d = uv.y - horizon;

  // Brightest on the horizon line, rising softly into the sky and settling below it.
  float glow = d < 0.0 ? exp(d / 0.175) : mix(1.0, 0.8, smoothstep(0.0, 0.2, d));
  // The heat varies along the horizon, so some stretches burn gold and others only reach rose.
  glow *= 0.46 + 0.5 * fbm(vec2(p.x * 1.1 - t * 0.008, 3.0));
  // Out-of-focus cloud banks drift through the light above the horizon.
  float cloud = smoothstep(0.4, 0.8, fbm(vec2(p.x * 1.4 - t * 0.01, p.y * 3.4 + t * 0.006)));
  glow *= 1.0 - 0.4 * cloud * smoothstep(-0.5, -0.04, d) * (1.0 - smoothstep(-0.04, 0.04, d));
  glow = clamp(glow, 0.0, 1.0);

  vec3 col = mix(rampDARK(glow), rampLIGHT(glow), uLight);

  // A faint cool haze high on the right gives the sky some depth.
  vec2 h = vec2(uv.x - 0.88, uv.y + 0.1) * vec2(aspect * 0.8, 1.0);
  col = mix(col, mix(${glsl(SKY)}, vec3(1.0), uLight * 0.5), exp(-dot(h, h) / 0.2) * mix(0.09, 0.16, uLight));

  col += (hash(gl_FragCoord.xy) - 0.5) * mix(0.016, 0.008, uLight);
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
    if (!gl.getShaderParameter(shader, gl.COMPILE_STATUS)) { console.warn("HorizonGlow shader:", gl.getShaderInfoLog(shader)); return null; }
    gl.attachShader(program, shader);
  }
  gl.linkProgram(program);
  return gl.getProgramParameter(program, gl.LINK_STATUS) ? program : null;
}

let colorCtx: CanvasRenderingContext2D | null = null;

/** Resolve a CSS colour token (including color-mix()) to [r, g, b] in 0–1 via a shared 1px canvas. */
function tokenRgb(el: Element, name: string): [number, number, number] {
  let color = getComputedStyle(el).getPropertyValue(name).trim();
  if (!color || color.includes("var(") || color.includes("color-mix(")) {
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

/** The account screens' backdrop: an out-of-focus horizon in the brand spectrum, over --bg. */
export const HorizonGlow = memo(function HorizonGlow({ className, paused = false }: { className?: string; paused?: boolean }) {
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
    const [uRes, uTime, uPointer, uBg, uLight] = ["uRes", "uTime", "uPointer", "uBg", "uLight"].map((n) => gl.getUniformLocation(program, n));

    const readColors = () => {
      const bg = tokenRgb(el, "--bg");
      gl.uniform3fv(uBg, bg);
      gl.uniform1f(uLight, 0.2126 * bg[0] + 0.7152 * bg[1] + 0.0722 * bg[2] > 0.5 ? 1 : 0);
    };
    readColors();

    const reduce = matchMedia("(prefers-reduced-motion: reduce)");
    // Start mid-drift so the first frame (and the reduced-motion still) isn't the noise field's origin.
    let time = 40, last = 0, lastDraw = 0, raf = 0, lost = false;
    const pointer = [0, 0], target = [0, 0];

    const draw = () => {
      if (lost) return;
      gl.viewport(0, 0, canvas.width, canvas.height);
      gl.uniform2f(uRes, canvas.width, canvas.height);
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
      if (now - lastDraw >= (pointerMoving ? POINTER_FRAME_MS : IDLE_FRAME_MS)) {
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
      if (prefersReducedMotion() || pausedRef.current) { if (raf) cancelAnimationFrame(raf); raf = 0; last = 0; return; }
      if (raf || lost || document.hidden) { if (!raf) last = 0; return; }
      raf = requestAnimationFrame(frame);
    };
    reschedule.current = schedule;

    let rect = el.getBoundingClientRect();
    // Resizing the canvas clears it, so draw in the same callback. ResizeObserver runs before paint,
    // so no frame ever shows the cleared buffer.
    const applyResize = () => {
      const cw = el.clientWidth;
      const ch = el.clientHeight;
      const res = Math.min(RES, Math.sqrt(MAX_PIXELS / Math.max(1, cw * ch)));
      const w = Math.max(1, Math.round(cw * res));
      const h = Math.max(1, Math.round(ch * res));
      rect = el.getBoundingClientRect();
      if (canvas.width === w && canvas.height === h) return;
      canvas.width = w;
      canvas.height = h;
      draw();
    };
    applyResize();
    const resize = new ResizeObserver(applyResize);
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
});
