import { getGlEngine, type GlEngine, type GlSurface } from "./engine";

export type Size = { width: number; height: number; dpr: number };

export type Drawing = {
  /** Draws one frame. False while a picture is still on its way. */
  draw: (gl: WebGL2RenderingContext, engine: GlEngine, size: Size, seconds: number) => boolean;
  /** Fetches the pictures, because the box is close to the window of the browser. */
  load: (engine: GlEngine, redraw: () => void) => void;
  /** Lets them go again. */
  release: () => void;
};

const MAX_DPR = 2;

/**
 * Keeps a canvas as large as its box and drawn while the reader is near it. The canvas has `data-ready` once there is
 * something on it. Where WebGL 2 is missing nothing happens, and what lies under the canvas stays in view.
 */
export function drawOn(
  box: HTMLElement,
  canvas: HTMLCanvasElement,
  drawing: Drawing,
  { alpha = false, moves = false, scale = 1 } = {},
): () => void {
  const engine = getGlEngine();
  if (!engine.available || !engine.isWebGL2) return () => {};

  const size: Size = { width: 0, height: 0, dpr: 1 };
  let isNear = false;

  const surface: GlSurface = {
    canvas,
    alpha,
    requireWebGL2: true,
    width: 1,
    height: 1,
    visible: false,
    animate: moves,
    highFps: false,
    dirty: true,
    onFirstFrame: () => (canvas.dataset.ready = ""),
    onContextLost: () => delete canvas.dataset.ready,
    render: (gl, _, shared, seconds) => size.width > 0 && drawing.draw(gl as WebGL2RenderingContext, shared, size, seconds),
  };
  const redraw = () => isNear && engine.requestRender(surface);

  const measure = () => {
    const { clientWidth, clientHeight } = box;
    if (!clientWidth || !clientHeight) return;
    size.dpr = Math.min(window.devicePixelRatio || 1, MAX_DPR) * scale;
    size.width = surface.width = Math.round(clientWidth * size.dpr);
    size.height = surface.height = Math.round(clientHeight * size.dpr);
    redraw();
  };

  const come = () => {
    isNear = true;
    engine.register(surface);
    drawing.load(engine, redraw);
    measure();
  };
  const leave = () => {
    isNear = false;
    engine.unregister(surface);
    drawing.release();
    canvas.width = canvas.height = 0;
    delete canvas.dataset.ready;
  };

  const near = new IntersectionObserver(([{ isIntersecting }]) => isIntersecting !== isNear && (isIntersecting ? come() : leave()), { rootMargin: "75% 0px" });
  const inView = new IntersectionObserver(
    ([{ isIntersecting }]) => {
      surface.visible = isIntersecting;
      redraw();
    },
    { rootMargin: "25% 0px" },
  );
  const resized = new ResizeObserver(measure);
  near.observe(box);
  inView.observe(box);
  resized.observe(box);

  return () => {
    near.disconnect();
    inView.disconnect();
    resized.disconnect();
    if (isNear) leave();
  };
}

/** The places of the uniforms of a program, looked up once. */
const places = new WeakMap<WebGLProgram, Map<string, WebGLUniformLocation | null>>();
export function placeOf(gl: WebGL2RenderingContext, program: WebGLProgram, name: string) {
  let known = places.get(program);
  if (!known) places.set(program, (known = new Map()));
  if (!known.has(name)) known.set(name, gl.getUniformLocation(program, name));
  return known.get(name)!;
}

export function bind(gl: WebGL2RenderingContext, program: WebGLProgram, unit: number, name: string, texture: WebGLTexture) {
  gl.activeTexture(gl.TEXTURE0 + unit);
  gl.bindTexture(gl.TEXTURE_2D, texture);
  gl.uniform1i(placeOf(gl, program, name), unit);
}

/** Covers the box. `vAt` runs from 0 at the left and top to 1. */
export const COVER = `#version 300 es
in vec2 aPos;
out vec2 vAt;
void main() {
  gl_Position = vec4(aPos, 0.0, 1.0);
  vAt = vec2(aPos.x * 0.5 + 0.5, 0.5 - aPos.y * 0.5);
}`;
