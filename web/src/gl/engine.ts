import { BLUE_NOISE_SIZE, getBlueNoise64 } from "./blueNoise";
import { prefersReducedMotion } from "./tokens";

export { prefersReducedMotion };

/**
 * Shared single-context offscreen WebGL2 renderer (with WebGL1 fallback for 2D fields).
 *
 * Design guarantees (§4.0):
 * - Exactly ONE WebGL context for the entire site regardless of surface count.
 * - Each visible surface is a lightweight 2D `<canvas>` receiving GPU-accelerated `drawImage` blits.
 * - Single consolidated `requestAnimationFrame` loop:
 *   - 30 fps for animated fields (`DitherField`, `OpticalRibbon`)
 *   - 60 fps ONLY while an `OpticalStage` is actively animating a focus pull, theme cross-fade, or pointer spring
 *   - Immediately stops when 0 surfaces need redraws, when `document.hidden`, or under `prefers-reduced-motion: reduce`
 * - Skips WebGL entirely when `navigator.connection?.saveData` is true or `navigator.deviceMemory < 4`.
 * - Shared program cache, fullscreen-triangle VBO, blue-noise texture, and ref-counted image texture cache.
 * - Clean `webglcontextlost` / `webglcontextrestored` handling (surfaces fall back to stills / <img> during loss).
 */

export type GlContext = WebGL2RenderingContext | WebGLRenderingContext;

export type GlSurface = {
  /** Destination 2D `<canvas>` on screen. */
  canvas: HTMLCanvasElement;
  /** Whether this surface needs alpha transparency (OpticalStage = true; fields = false). */
  alpha: boolean;
  /** Whether this surface requires WebGL2 (OpticalStage = true; fields = false). */
  requireWebGL2?: boolean;
  /** Desired backing width/height in device pixels. */
  width: number;
  height: number;
  /** Currently intersecting viewport (within active observer margin). */
  visible: boolean;
  /** Surface requests continuous animation when visible and motion is allowed. */
  animate: boolean;
  /** True only while running a 60fps optical transition (focus pull / spring / crossfade). */
  highFps: boolean;
  /** Set true to force at least one draw (mount, resize, theme change, texture load). */
  dirty: boolean;
  /** Invoked inside the shared context with viewport set to (0, glH - h, w, h). Return true if frame drawn. */
  render: (gl: GlContext, isWebGL2: boolean, engine: GlEngine, timeSec: number, dtSec: number) => boolean;
  /** Called on first successful blit (lets component set `data-ready` for smooth fade-in). */
  onFirstFrame?: () => void;
  /** Called if the shared context is lost (lets component hide canvas & show fallback). */
  onContextLost?: () => void;
  /** Called after context is restored (component can mark dirty / re-acquire textures). */
  onContextRestored?: () => void;
};

type CachedTexture = {
  url: string;
  tex: WebGLTexture | null;
  ready: boolean;
  failed: boolean;
  width: number;
  height: number;
  refs: number;
  image: HTMLImageElement | null;
  waiters: Set<() => void>;
};

const FIELD_INTERVAL_MS = 1000 / 30;
const MAX_BACKBUFFER_DIM = 3840;

export function isWebGLAllowed(): boolean {
  if (typeof window === "undefined" || typeof document === "undefined") return false;
  const nav = navigator as Navigator & {
    connection?: { saveData?: boolean };
    deviceMemory?: number;
  };
  if (nav.connection?.saveData) return false;
  if (typeof nav.deviceMemory === "number" && nav.deviceMemory < 4) return false;
  return true;
}

class GlEngine {
  private offscreen: HTMLCanvasElement | null = null;
  private gl: GlContext | null = null;
  private webgl2 = false;
  private initialized = false;
  private lost = false;

  private quadVbo: WebGLBuffer | null = null;
  private blueNoiseTex: WebGLTexture | null = null;
  private programs = new Map<string, WebGLProgram>();
  private textures = new Map<string, CachedTexture>();
  private ctx2dCache = new WeakMap<HTMLCanvasElement, CanvasRenderingContext2D | null>();
  private drawnOnce = new WeakSet<GlSurface>();

  private surfaces = new Set<GlSurface>();
  private raf = 0;
  private lastTickMs = 0;
  private lastFieldDrawMs = 0;
  private elapsedSec = 0;
  private reduceMql: MediaQueryList | null = null;
  private maxAniso = 1;
  private anisoExt: EXT_texture_filter_anisotropic | null = null;

  get isWebGL2(): boolean {
    this.ensureInit();
    return this.webgl2;
  }

  get available(): boolean {
    this.ensureInit();
    return this.gl !== null && !this.lost;
  }

  private ensureInit(): boolean {
    if (this.initialized) return this.gl !== null && !this.lost;
    this.initialized = true;
    if (!isWebGLAllowed()) return false;

    const canvas = document.createElement("canvas");
    canvas.width = 2;
    canvas.height = 2;
    this.offscreen = canvas;

    const attrs: WebGLContextAttributes = {
      alpha: true,
      antialias: false,
      depth: false,
      stencil: false,
      premultipliedAlpha: true,
      preserveDrawingBuffer: false,
      powerPreference: "low-power",
    };

    const gl2 = canvas.getContext("webgl2", attrs);
    if (gl2) {
      this.gl = gl2;
      this.webgl2 = true;
    } else {
      const gl1 = canvas.getContext("webgl", attrs);
      if (gl1) {
        this.gl = gl1;
        this.webgl2 = false;
      }
    }

    if (!this.gl) return false;
    this.setupBaseResources();

    canvas.addEventListener("webglcontextlost", this.handleLost);
    canvas.addEventListener("webglcontextrestored", this.handleRestored);
    document.addEventListener("visibilitychange", this.handleVisibility);

    if (typeof window.matchMedia === "function") {
      this.reduceMql = window.matchMedia("(prefers-reduced-motion: reduce)");
      this.reduceMql.addEventListener("change", this.handleReduceChange);
    }

    return true;
  }

  private setupBaseResources() {
    const gl = this.gl;
    if (!gl) return;

    this.programs.clear();
    this.blueNoiseTex = null;

    // Single oversized fullscreen triangle: (-1,-1), (3,-1), (-1,3)
    const vbo = gl.createBuffer();
    gl.bindBuffer(gl.ARRAY_BUFFER, vbo);
    gl.bufferData(gl.ARRAY_BUFFER, new Float32Array([-1, -1, 3, -1, -1, 3]), gl.STATIC_DRAW);
    this.quadVbo = vbo;

    // Anisotropic filtering extension for oblique OpticalStage text crispness
    this.anisoExt =
      gl.getExtension("EXT_texture_filter_anisotropic") ||
      gl.getExtension("MOZ_EXT_texture_filter_anisotropic") ||
      gl.getExtension("WEBKIT_EXT_texture_filter_anisotropic");
    if (this.anisoExt) {
      this.maxAniso = Math.min(16, gl.getParameter(this.anisoExt.MAX_TEXTURE_MAX_ANISOTROPY_EXT) || 1);
    } else {
      this.maxAniso = 1;
    }

    // Standard derivatives in WebGL1 (for fwidth contours in DitherField)
    if (!this.webgl2) {
      gl.getExtension("OES_standard_derivatives");
    }

    gl.disable(gl.DEPTH_TEST);
    gl.disable(gl.BLEND);
    gl.enable(gl.SCISSOR_TEST);
  }

  private handleLost = (e: Event) => {
    e.preventDefault();
    this.lost = true;
    if (this.raf) {
      cancelAnimationFrame(this.raf);
      this.raf = 0;
    }
    this.lastTickMs = 0;
    for (const s of this.surfaces) {
      this.drawnOnce.delete(s);
      s.onContextLost?.();
    }
  };

  private handleRestored = () => {
    this.lost = false;
    this.setupBaseResources();
    // Re-upload cached ready textures
    for (const entry of this.textures.values()) {
      entry.tex = null;
      if (entry.ready && entry.image) {
        this.uploadImageToEntry(entry, entry.image);
      }
    }
    for (const s of this.surfaces) {
      s.dirty = true;
      s.onContextRestored?.();
    }
    this.schedule();
  };

  private handleVisibility = () => {
    if (document.hidden) {
      if (this.raf) {
        cancelAnimationFrame(this.raf);
        this.raf = 0;
      }
      this.lastTickMs = 0;
    } else {
      this.schedule();
    }
  };

  private handleReduceChange = () => {
    for (const s of this.surfaces) {
      if (s.visible) s.dirty = true;
    }
    this.schedule();
  };

  /** Compile and cache a shader program by key. */
  getProgram(key: string, vertSrc: string, fragSrc: string): WebGLProgram | null {
    const gl = this.gl;
    if (!gl || this.lost) return null;
    const cached = this.programs.get(key);
    if (cached) return cached;

    const program = gl.createProgram();
    if (!program) return null;

    const compiled: WebGLShader[] = [];
    for (const [type, src] of [
      [gl.VERTEX_SHADER, vertSrc],
      [gl.FRAGMENT_SHADER, fragSrc],
    ] as const) {
      const sh = gl.createShader(type);
      if (!sh) {
        for (const s of compiled) gl.deleteShader(s);
        gl.deleteProgram(program);
        return null;
      }
      gl.shaderSource(sh, src);
      gl.compileShader(sh);
      if (!gl.getShaderParameter(sh, gl.COMPILE_STATUS)) {
        console.warn(`[polarity-gl] shader "${key}" compile failed:`, gl.getShaderInfoLog(sh));
        gl.deleteShader(sh);
        for (const s of compiled) gl.deleteShader(s);
        gl.deleteProgram(program);
        return null;
      }
      gl.attachShader(program, sh);
      compiled.push(sh);
    }

    gl.linkProgram(program);
    for (const s of compiled) {
      gl.detachShader(program, s);
      gl.deleteShader(s);
    }
    if (!gl.getProgramParameter(program, gl.LINK_STATUS)) {
      console.warn(`[polarity-gl] program "${key}" link failed:`, gl.getProgramInfoLog(program));
      gl.deleteProgram(program);
      return null;
    }

    this.programs.set(key, program);
    return program;
  }

  /** Bind the shared fullscreen-triangle buffer to attribute index `loc` and draw. */
  drawFullscreenTriangle(program: WebGLProgram, attrName = "aPos") {
    const gl = this.gl;
    if (!gl || !this.quadVbo) return;
    gl.bindBuffer(gl.ARRAY_BUFFER, this.quadVbo);
    const loc = gl.getAttribLocation(program, attrName);
    if (loc < 0) return;
    gl.enableVertexAttribArray(loc);
    gl.vertexAttribPointer(loc, 2, gl.FLOAT, false, 0, 0);
    gl.drawArrays(gl.TRIANGLES, 0, 3);
  }

  /** Lazily upload and return the shared 64x64 tileable blue-noise texture. */
  getBlueNoiseTexture(): WebGLTexture | null {
    const gl = this.gl;
    if (!gl || this.lost) return null;
    if (this.blueNoiseTex) return this.blueNoiseTex;

    const tex = gl.createTexture();
    if (!tex) return null;
    const data = getBlueNoise64();
    gl.bindTexture(gl.TEXTURE_2D, tex);
    gl.pixelStorei(gl.UNPACK_ALIGNMENT, 1);

    if (this.webgl2) {
      const gl2 = gl as WebGL2RenderingContext;
      gl2.texImage2D(gl2.TEXTURE_2D, 0, gl2.R8, BLUE_NOISE_SIZE, BLUE_NOISE_SIZE, 0, gl2.RED, gl2.UNSIGNED_BYTE, data);
    } else {
      gl.texImage2D(gl.TEXTURE_2D, 0, gl.LUMINANCE, BLUE_NOISE_SIZE, BLUE_NOISE_SIZE, 0, gl.LUMINANCE, gl.UNSIGNED_BYTE, data);
    }

    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.REPEAT);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.REPEAT);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.NEAREST);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.NEAREST);
    gl.pixelStorei(gl.UNPACK_ALIGNMENT, 4);

    this.blueNoiseTex = tex;
    return tex;
  }

  /** Acquire a ref-counted, mipmapped, anisotropic WebGL texture for a screenshot URL. */
  acquireImageTexture(url: string, onReady: () => void): {
    getTexture: () => WebGLTexture | null;
    isReady: () => boolean;
    hasFailed: () => boolean;
    getSize: () => [number, number];
    release: () => void;
  } {
    this.ensureInit();
    let entry = this.textures.get(url);
    if (!entry) {
      entry = {
        url,
        tex: null,
        ready: false,
        failed: false,
        width: 0,
        height: 0,
        refs: 0,
        image: null,
        waiters: new Set(),
      };
      this.textures.set(url, entry);

      const img = new Image();
      img.decoding = "async";
      img.crossOrigin = "anonymous";
      const current = entry;
      img.onload = () => {
        current.image = img;
        current.width = img.naturalWidth;
        current.height = img.naturalHeight;
        current.ready = true;
        if (this.gl && !this.lost) {
          this.uploadImageToEntry(current, img);
        }
        for (const w of current.waiters) w();
        current.waiters.clear();
      };
      img.onerror = () => {
        current.failed = true;
        for (const w of current.waiters) w();
        current.waiters.clear();
      };
      img.src = url;
    }

    entry.refs++;
    if (entry.ready) {
      if (!entry.tex && entry.image && this.gl && !this.lost) {
        this.uploadImageToEntry(entry, entry.image);
      }
      queueMicrotask(onReady);
    } else if (!entry.failed) {
      entry.waiters.add(onReady);
    }

    let released = false;
    const captured = entry;
    return {
      getTexture: () => captured.tex,
      isReady: () => captured.ready && captured.tex !== null,
      hasFailed: () => captured.failed,
      getSize: () => [captured.width, captured.height],
      release: () => {
        if (released) return;
        released = true;
        captured.waiters.delete(onReady);
        captured.refs = Math.max(0, captured.refs - 1);
        // Keep ready textures warm in cache briefly for instant theme toggles;
        // only evict if cache grows large.
        if (this.textures.size > 14) {
          for (const [k, v] of this.textures) {
            if (v.refs === 0) {
              if (v.tex && this.gl && !this.lost) this.gl.deleteTexture(v.tex);
              this.textures.delete(k);
              if (this.textures.size <= 12) break;
            }
          }
        }
      },
    };
  }

  private uploadImageToEntry(entry: CachedTexture, img: HTMLImageElement) {
    const gl = this.gl;
    if (!gl || this.lost) return;
    if (entry.tex) gl.deleteTexture(entry.tex);
    const tex = gl.createTexture();
    if (!tex) return;

    gl.bindTexture(gl.TEXTURE_2D, tex);
    gl.pixelStorei(gl.UNPACK_FLIP_Y_WEBGL, 0);
    gl.pixelStorei(gl.UNPACK_PREMULTIPLY_ALPHA_WEBGL, 0);
    gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, gl.RGBA, gl.UNSIGNED_BYTE, img);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);

    if (this.webgl2) {
      gl.generateMipmap(gl.TEXTURE_2D);
      gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.LINEAR_MIPMAP_LINEAR);
    } else {
      // WebGL1 requires NPOT textures to use LINEAR
      const isPot = (v: number) => (v & (v - 1)) === 0;
      if (isPot(img.naturalWidth) && isPot(img.naturalHeight)) {
        gl.generateMipmap(gl.TEXTURE_2D);
        gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.LINEAR_MIPMAP_LINEAR);
      } else {
        gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.LINEAR);
      }
    }
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.LINEAR);

    if (this.anisoExt && this.maxAniso > 1) {
      gl.texParameterf(gl.TEXTURE_2D, this.anisoExt.TEXTURE_MAX_ANISOTROPY_EXT, this.maxAniso);
    }

    entry.tex = tex;
  }

  register(surface: GlSurface): boolean {
    if (!this.ensureInit()) return false;
    if (surface.requireWebGL2 && !this.webgl2) return false;
    this.surfaces.add(surface);
    this.schedule();
    return true;
  }

  unregister(surface: GlSurface) {
    this.surfaces.delete(surface);
    this.drawnOnce.delete(surface);
    if (this.surfaces.size === 0 && this.raf) {
      cancelAnimationFrame(this.raf);
      this.raf = 0;
      this.lastTickMs = 0;
    }
  }

  /** Request a redraw (and start RAF loop if needed). */
  requestRender(surface?: GlSurface) {
    if (surface) surface.dirty = true;
    this.schedule();
  }

  private get2dContext(surface: GlSurface): CanvasRenderingContext2D | null {
    if (this.ctx2dCache.has(surface.canvas)) {
      return this.ctx2dCache.get(surface.canvas) ?? null;
    }
    const ctx = surface.canvas.getContext("2d", { alpha: surface.alpha });
    this.ctx2dCache.set(surface.canvas, ctx);
    return ctx;
  }

  private ensureBackbufferSize(reqW: number, reqH: number) {
    if (!this.offscreen) return;
    const targetW = Math.min(MAX_BACKBUFFER_DIM, Math.max(this.offscreen.width, reqW));
    const targetH = Math.min(MAX_BACKBUFFER_DIM, Math.max(this.offscreen.height, reqH));
    if (this.offscreen.width !== targetW || this.offscreen.height !== targetH) {
      this.offscreen.width = targetW;
      this.offscreen.height = targetH;
    }
  }

  private renderSurface(surface: GlSurface, timeSec: number, dtSec: number) {
    const gl = this.gl;
    const offscreen = this.offscreen;
    if (!gl || !offscreen || this.lost) return;
    if (surface.requireWebGL2 && !this.webgl2) return;

    const w = Math.max(1, Math.min(MAX_BACKBUFFER_DIM, Math.round(surface.width)));
    const h = Math.max(1, Math.min(MAX_BACKBUFFER_DIM, Math.round(surface.height)));
    if (w < 1 || h < 1) return;

    this.ensureBackbufferSize(w, h);
    const glH = offscreen.height;

    // Render into the top-left [0..w, glH-h..glH] of the shared WebGL canvas
    // so `ctx2d.drawImage(offscreen, 0, 0, w, h, ...)` reads directly from (0, 0).
    gl.viewport(0, glH - h, w, h);
    gl.scissor(0, glH - h, w, h);
    if (surface.alpha) {
      gl.clearColor(0, 0, 0, 0);
      gl.clear(gl.COLOR_BUFFER_BIT);
    }

    const drew = surface.render(gl, this.webgl2, this, timeSec, dtSec);
    if (!drew) return;

    const dst = surface.canvas;
    if (dst.width !== w || dst.height !== h) {
      dst.width = w;
      dst.height = h;
    }
    const ctx2d = this.get2dContext(surface);
    if (!ctx2d) return;

    if (surface.alpha) {
      ctx2d.clearRect(0, 0, w, h);
    }
    ctx2d.drawImage(offscreen, 0, 0, w, h, 0, 0, w, h);
    surface.dirty = false;

    if (!this.drawnOnce.has(surface)) {
      this.drawnOnce.add(surface);
      surface.onFirstFrame?.();
    }
  }

  private needsLoop(): { anyWork: boolean; hasHighFps: boolean; hasAnimatedField: boolean } {
    const reduced = this.reduceMql?.matches ?? prefersReducedMotion();
    let anyDirty = false;
    let hasHighFps = false;
    let hasAnimatedField = false;

    for (const s of this.surfaces) {
      if (!s.visible) continue;
      if (s.dirty) anyDirty = true;
      if (!reduced) {
        if (s.highFps) hasHighFps = true;
        else if (s.animate) hasAnimatedField = true;
      }
    }
    return {
      anyWork: anyDirty || hasHighFps || hasAnimatedField,
      hasHighFps,
      hasAnimatedField,
    };
  }

  private schedule() {
    if (this.raf || this.lost || !this.gl || document.hidden) return;
    const { anyWork } = this.needsLoop();
    if (!anyWork) {
      this.lastTickMs = 0;
      return;
    }
    this.raf = requestAnimationFrame(this.tick);
  }

  private tick = (nowMs: number) => {
    this.raf = 0;
    if (this.lost || !this.gl || document.hidden) {
      this.lastTickMs = 0;
      return;
    }

    const reduced = this.reduceMql?.matches ?? prefersReducedMotion();
    const dtSec = this.lastTickMs ? Math.min(nowMs - this.lastTickMs, 50) / 1000 : 0;
    this.lastTickMs = nowMs;
    if (!reduced) {
      this.elapsedSec += dtSec;
    }

    const fieldDue = !this.lastFieldDrawMs || nowMs - this.lastFieldDrawMs >= FIELD_INTERVAL_MS - 1;
    let drewAnyField = false;

    for (const s of this.surfaces) {
      if (!s.visible) continue;
      if (reduced) {
        if (s.dirty) {
          this.renderSurface(s, 0, 0);
        }
        continue;
      }

      if (s.highFps) {
        this.renderSurface(s, this.elapsedSec, dtSec);
      } else if (s.dirty) {
        this.renderSurface(s, s.animate ? this.elapsedSec : 0, dtSec);
        if (s.animate) drewAnyField = true;
      } else if (s.animate && fieldDue) {
        this.renderSurface(s, this.elapsedSec, dtSec);
        drewAnyField = true;
      }
    }

    if (drewAnyField) {
      this.lastFieldDrawMs = nowMs;
    }

    const { anyWork } = this.needsLoop();
    if (anyWork) {
      this.raf = requestAnimationFrame(this.tick);
    } else {
      this.lastTickMs = 0;
    }
  };
}

let singleton: GlEngine | null = null;
export function getGlEngine(): GlEngine {
  if (!singleton) singleton = new GlEngine();
  return singleton;
}

export type { GlEngine };
