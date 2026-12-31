/**
 * Shapes of light in blue pixels. The canvas has one pixel for each of the squares, so a whole page of them is as much
 * work as a small picture.
 */
const SHAPES = {
  /** Ribbons that twist past the point `at`, close together there and wide open at the sides. */
  ribbon: `
    float unit = max(uSize.x * 0.42, 260.0);
    vec2 p = (at - uAt * uSize) / unit;
    float open = 0.1 + 0.52 * abs(p.x), light = 0.0;
    for (int i = 0; i < 3; i++) {
      float turn = p.x * 1.9 + float(i) * 2.1 + uTime * 0.09;
      float from = open * sin(turn), to = open * sin(turn + 0.95 + 0.25 * sin(uTime * 0.07 + float(i)));
      float part = (p.y - from) / (to - from);
      if (part > 0.0 && part < 1.0) light = max(light, (0.12 + 2.8 * pow(part, 2.2)) * smoothstep(1.0, 0.96, part));
    }
    return light;`,
  /** Sheets that lie over each other, each with a bright edge. */
  folds: `
    vec2 p = at / 520.0;
    float sheet = 2.7 * (p.y + 0.16 * sin(p.x * 1.7 + uTime * 0.11) + 0.09 * sin(p.x * 3.1 - uTime * 0.08 + 1.0) + 0.09 * p.x) - uTime * 0.03;
    float part = fract(sheet);
    return (0.1 + 3.1 * pow(part, 2.3)) * smoothstep(1.0, 0.95, part) * (0.62 + 0.38 * sin(p.x * 1.5 + floor(sheet) * 2.1 + 0.6));`,
  /** A striped ball. `at` is its middle, and the stripes come out of there: to the sides, or up and down in a tall box. */
  ball: `
    vec2 p = at - uAt * uSize, size = uSize;
    if (size.y > size.x) { p = p.yx; size = size.yx; }
    p /= size.y * 0.66;
    float across = abs(p.x) / (sqrt(max(0.0, 1.0 - p.y * p.y * 0.74)) * max(1.0, size.x / size.y * 0.7));
    if (across > 1.0) return 0.0;
    float part = fract(asin(across) * 2.3 - uTime * 0.035);
    return (3.0 * pow(1.0 - part, 2.6)) * smoothstep(0.0, 0.03, part) * smoothstep(1.0, 0.97, across) * smoothstep(0.4, 0.56, across) * (1.0 - 0.45 * across);`,
  /** A tunnel that narrows to the point `at` and opens on both sides of it. */
  tunnel: `
    vec2 p = abs(at - uAt * uSize) / 480.0 * vec2(0.58, 1.0);
    float side = sign(at.x - uAt.x * uSize.x), away = length(p);
    float wall = 0.018 + 0.24 * p.x + 0.14 * p.x * p.x;
    float inside = smoothstep(wall - 0.025, wall + 0.085, p.y);
    float edge = exp(-pow((p.y - wall) / 0.024, 2.0)) * smoothstep(0.02, 0.2, away);
    float tiles = sin(atan(side * p.x, p.y + 0.035) * 4.6 + sin(uTime * 0.07) * 0.12) * sin(log(p.y + 0.038) * 3.8 - uTime * 0.09);
    return 1.3 * (smoothstep(-0.18, 0.28, tiles) * inside * (0.95 + 0.85 * smoothstep(0.05, 0.42, p.y)) + edge * 1.35 + exp(-away * away * 38.0) * 1.65);`,
} as const;

export interface PixelView {
  shape: keyof typeof SHAPES;
  /** Where it is, in parts of the width and height. */
  at?: [x: number, y: number];
  /** Over how many CSS pixels it comes up from the top, and goes again at the bottom. */
  fade?: [top: number, bottom: number];
  /** What is different where the box is narrower than 640 pixels. */
  narrow?: Pick<PixelView, "at" | "fade">;
  /** What stands in front of it and has to stay readable. */
  words?: () => Element | undefined;
}

/** The side of a square in CSS pixels, and the time between two pictures in milliseconds. */
const SQUARE = 3;
const PAUSE = 40;

const COVER = `#version 300 es
void main() { gl_Position = vec4(vec2(gl_VertexID & 1, gl_VertexID >> 1) * 4.0 - 1.0, 0.0, 1.0); }`;

const paint = (shape: PixelView["shape"]) => `#version 300 es
precision highp float;
out vec4 color;
uniform vec2 uSize, uAt, uFade, uPointer;
uniform float uSquare, uRows, uTime, uIsDark, uNear;
uniform vec4 uWords;

float shape(vec2 at) {${SHAPES[shape]}
}

float hash(vec2 at) {
  vec3 p = fract(at.xyx * 0.1031);
  p += dot(p, p.yzx + 33.33);
  return fract((p.x + p.y) * p.z);
}

// How bright it has to be before this square changes: an even pattern of 8 by 8, a little shaken up.
float limit(vec2 square) {
  ivec2 at = ivec2(square) & 7;
  int value = 0, x = at.x ^ at.y;
  for (int i = 0; i < 3; i++) value |= ((x >> (2 - i)) & 1) << (2 * i + 1) | ((at.y >> (2 - i)) & 1) << (2 * i);
  return mix((float(value) + 0.5) / 64.0, hash(square), 0.25);
}

void main() {
  vec2 square = vec2(gl_FragCoord.x - 0.5, uRows - gl_FragCoord.y - 0.5), at = (square + 0.5) * uSquare;
  float light = shape(at);
  light *= 1.0 + uNear * exp(-dot(at - uPointer, at - uPointer) / 22000.0);
  if (uWords.z > uWords.x) {
    vec2 room = (uWords.zw - uWords.xy) * 0.5 + 28.0;
    vec2 off = abs(at - (uWords.xy + uWords.zw) * 0.5) / room;
    // How round this room is and where the full light starts. On a phone the words leave little space for it.
    vec2 edge = uSize.x < 640.0 ? vec2(8.0, 1.14) : vec2(4.0, 1.5);
    light *= smoothstep(0.92, edge.y, pow(pow(off.x, edge.x) + pow(off.y, edge.x), 1.0 / edge.x));
  }
  light *= smoothstep(uFade.x * 0.4, uFade.x + 0.01, at.y) * smoothstep(0.0, uFade.y + 0.01, uSize.y - at.y);
  // Without the last bit of light, which would only be a few loose squares.
  light = light * 1.1 - 0.1;
  // The blues of the buttons and links, from the ground up.
  vec3 low = uIsDark > 0.5 ? vec3(0.0, 0.443, 0.89) : vec3(0.63, 0.82, 1.0);
  vec3 middle = vec3(0.161, 0.592, 1.0);
  vec3 high = uIsDark > 0.5 ? vec3(0.86, 0.94, 1.0) : vec3(0.0, 0.443, 0.89);
  float level = floor(clamp(light, 0.0, 2.999)) + step(limit(square), fract(clamp(light, 0.0, 2.999)));
  color = level < 0.5 ? vec4(0.0) : vec4(level < 1.5 ? low : level < 2.5 ? middle : high, 1.0);
}`;

const UNIFORMS = ["uSize", "uAt", "uFade", "uPointer", "uSquare", "uRows", "uTime", "uIsDark", "uNear", "uWords"] as const;

function start(gl: WebGL2RenderingContext, shape: PixelView["shape"]) {
  const program = gl.createProgram();
  for (const [kind, text] of [[gl.VERTEX_SHADER, COVER], [gl.FRAGMENT_SHADER, paint(shape)]] as const) {
    const shader = gl.createShader(kind)!;
    gl.shaderSource(shader, text);
    gl.compileShader(shader);
    gl.attachShader(program, shader);
  }
  gl.linkProgram(program);
  if (!gl.getProgramParameter(program, gl.LINK_STATUS)) {
    if (!gl.isContextLost()) console.error(gl.getProgramInfoLog(program), ...(gl.getAttachedShaders(program) ?? []).map((shader) => gl.getShaderInfoLog(shader)));
    return undefined;
  }
  gl.useProgram(program);
  return Object.fromEntries(UNIFORMS.map((name) => [name, gl.getUniformLocation(program, name)])) as Record<(typeof UNIFORMS)[number], WebGLUniformLocation | null>;
}

/** Draws while the box is in view. With reduced motion it stands still. Without WebGL the canvas stays empty. */
export function mountPixels(box: HTMLElement, canvas: HTMLCanvasElement, view: PixelView) {
  const gl = canvas.getContext("webgl2", { antialias: false, depth: false, powerPreference: "low-power" });
  let places = gl ? start(gl, view.shape) : undefined;
  if (!gl || !places) return () => {};
  const calm = matchMedia("(prefers-reduced-motion: reduce)");
  let frame = 0;
  let isSeen = false;
  let last = 0;
  let time = 12;
  /** Where the light of the pointer is, where it goes, and how strong it is. */
  const pointer = { x: 0, y: 0, toX: 0, toY: 0, near: 0, toNear: 0 };

  const draw = (now: number) => {
    frame = 0;
    if (last && now - last < PAUSE) return next();
    const seconds = last ? Math.min(0.1, (now - last) / 1000) : 0;
    last = now;
    const all = box.getBoundingClientRect();
    if (!places || !all.width) return;
    // Whole pixels of the screen, or some squares would be wider than others.
    const square = Math.max(1, Math.round(SQUARE * devicePixelRatio)) / devicePixelRatio;
    const [columns, rows] = [Math.ceil(all.width / square), Math.ceil(all.height / square)];
    if (canvas.width !== columns || canvas.height !== rows) {
      Object.assign(canvas, { width: columns, height: rows });
      Object.assign(canvas.style, { width: `${columns * square}px`, height: `${rows * square}px` });
    }
    if (!calm.matches) {
      time += seconds;
      const step = 1 - Math.exp(-seconds * 9);
      pointer.x += (pointer.toX - pointer.x) * step;
      pointer.y += (pointer.toY - pointer.y) * step;
      pointer.near += (pointer.toNear - pointer.near) * step;
    }
    gl.viewport(0, 0, columns, rows);
    gl.uniform2f(places.uSize, all.width, all.height);
    const { at = [0.5, 0.5], fade = [0, 0] } = all.width < 640 ? { ...view, ...view.narrow } : view;
    gl.uniform2f(places.uAt, ...at);
    gl.uniform2f(places.uFade, ...fade);
    gl.uniform2f(places.uPointer, pointer.x, pointer.y);
    gl.uniform1f(places.uNear, pointer.near);
    gl.uniform1f(places.uSquare, square);
    gl.uniform1f(places.uRows, rows);
    gl.uniform1f(places.uTime, time);
    gl.uniform1f(places.uIsDark, getComputedStyle(canvas).colorScheme === "dark" ? 1 : 0);
    const words = view.words?.()?.getBoundingClientRect();
    if (words) gl.uniform4f(places.uWords, words.left - all.left, words.top - all.top, words.right - all.left, words.bottom - all.top);
    else gl.uniform4f(places.uWords, 0, 0, 0, 0);
    gl.drawArrays(gl.TRIANGLES, 0, 3);
    if (isSeen && !calm.matches) next();
  };
  const next = () => {
    frame ||= requestAnimationFrame(draw);
  };
  /** Something else than the time changed. */
  const again = () => {
    last = 0;
    next();
  };
  const seen = new IntersectionObserver(([entry]) => {
    isSeen = entry.isIntersecting;
    if (isSeen) again();
  });
  seen.observe(box);
  const size = new ResizeObserver(again);
  size.observe(box);
  const onMove = (event: PointerEvent) => {
    if (!isSeen || event.pointerType === "touch") return;
    const all = box.getBoundingClientRect();
    pointer.toX = event.clientX - all.left;
    pointer.toY = event.clientY - all.top;
    pointer.toNear = pointer.toX > 0 && pointer.toY > 0 && pointer.toX < all.width && pointer.toY < all.height ? 1 : 0;
    // It comes up where the pointer is, not from the last place.
    if (pointer.near < 0.02) Object.assign(pointer, { x: pointer.toX, y: pointer.toY });
  };
  const onLost = (event: Event) => {
    event.preventDefault();
    places = undefined;
  };
  const onBack = () => {
    places = start(gl, view.shape);
    again();
  };
  // The theme can change while the page is open.
  const theme = new MutationObserver(again);
  theme.observe(document.documentElement, { attributeFilter: ["data-theme"] });
  const scheme = matchMedia("(prefers-color-scheme: dark)");
  scheme.addEventListener("change", again);
  calm.addEventListener("change", again);
  addEventListener("pointermove", onMove, { passive: true });
  canvas.addEventListener("webglcontextlost", onLost);
  canvas.addEventListener("webglcontextrestored", onBack);
  return () => {
    cancelAnimationFrame(frame);
    seen.disconnect();
    size.disconnect();
    theme.disconnect();
    scheme.removeEventListener("change", again);
    calm.removeEventListener("change", again);
    removeEventListener("pointermove", onMove);
    canvas.removeEventListener("webglcontextlost", onLost);
    canvas.removeEventListener("webglcontextrestored", onBack);
    gl.getExtension("WEBGL_lose_context")?.loseContext();
  };
}
