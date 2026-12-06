import type { Appearance, GlassScene, GlassSurfaceHandle, MaterialKind, RadiusSpec, Spring, SurfaceOptions, TintAmount } from "@glass-sdk/liquid-glass";
import { useEffect, useLayoutEffect, useRef, type RefObject } from "react";

/**
 * Whether Liquid Glass (`@glass-sdk/liquid-glass`) should be drawn here: WebGL2 a worker can draw with, on a real GPU.
 *
 * Where WebGL falls back to software (SwiftShader, llvmpipe, Windows' Basic Render driver: a VM, Remote Desktop, a
 * blocklisted driver), every frame of glass takes the renderer about 100 ms and the page's own frames stall behind
 * it for seconds, so the glass is left out and the surfaces keep their CSS look. `failIfMajorPerformanceCaveat` isn't
 * enough on its own: Chromium grants it to SwiftShader. Asked once, then remembered.
 */
let usable: boolean | undefined;

const SOFTWARE = /swiftshader|llvmpipe|softpipe|software|basic render|mesa offscreen|swrast/i;

export function glassUsable(): boolean {
  if (usable !== undefined) return usable;
  usable = false;
  if (typeof WebGL2RenderingContext === "undefined" || typeof OffscreenCanvas === "undefined" || typeof Worker === "undefined") return usable;
  try {
    const gl = document.createElement("canvas").getContext("webgl2", { failIfMajorPerformanceCaveat: true });
    if (!gl) return usable;
    const info = gl.getExtension("WEBGL_debug_renderer_info");
    const renderer = String(gl.getParameter(info ? info.UNMASKED_RENDERER_WEBGL : gl.RENDERER) ?? "");
    usable = !SOFTWARE.test(renderer);
    gl.getExtension("WEBGL_lose_context")?.loseContext();
  } catch {
    usable = false;
  }
  return usable;
}


type GlassSdk = typeof import("@glass-sdk/liquid-glass");
type Springs = Pick<GlassSdk, "createSpring" | "springTo" | "springSet" | "stepSpring">;
type GlassModule = Pick<GlassSdk, "createGlassScene"> & Partial<Springs>;
let loadGlass = (): Promise<GlassModule> => import("@glass-sdk/liquid-glass");

/**
 * Tests only: happy-dom has no WebGL2 or workers, so this stands in a fake renderer and reports glass as usable.
 * Returns the function that puts the real ones back.
 */
export function fakeGlassForTests(load: () => Promise<GlassModule>): () => void {
  const was = { loadGlass, usable };
  loadGlass = load;
  usable = true;
  return () => ({ loadGlass, usable } = was);
}

let warmed = false;
/** Starts loading the renderer before it's needed (a hover over the button that opens glass), once. */
export function preloadGlass() {
  if (warmed || !glassUsable()) return;
  warmed = true;
  loadGlass().catch(() => (warmed = false));
}

/** For a renderer (a test's) that doesn't ship the springs: eases towards the target at the spring's response. */
const easedSprings: Springs = {
  createSpring: (value = 0) => ({ value, velocity: 0, target: value, params: null, active: false }),
  springTo: (s, target, params) => Object.assign(s, { target, params, active: true }),
  springSet: (s, value) => void Object.assign(s, { value, target: value, velocity: 0, active: false }),
  stepSpring: (s, dt) => {
    s.value += (s.target - s.value) * (1 - Math.exp((-dt * 2 * Math.PI) / (s.params?.response ?? 0.25)));
    if (Math.abs(s.target - s.value) < 1e-4) Object.assign(s, { value: s.target, velocity: 0, active: false });
    return s.active;
  },
};

export type ElementGlassOptions = {
  active: boolean;
  appearance: Appearance;
  radius?: RadiusSpec;
  material?: MaterialKind;
  tintAmount?: TintAmount;
  tint?: string | null;
  floating?: boolean;
  adaptive?: boolean;
  specular?: boolean;
  /** The element whose content the glass refracts. Read once, when the scene is made. Default: `document.body`. */
  root?: () => HTMLElement | null;
};

/** The page colour behind the glass, so a black `.dk-main` never shows through in light mode. */
function pageBackdrop(): string | undefined {
  const bg = getComputedStyle(document.documentElement).getPropertyValue("--bg").trim() || getComputedStyle(document.body).backgroundColor;
  return bg && bg !== "transparent" && bg !== "rgba(0, 0, 0, 0)" ? bg : undefined;
}

function surfaceOptions({ radius, material, tint, floating, adaptive, specular }: Omit<ElementGlassOptions, "active">): SurfaceOptions {
  const all = { radius, material, tint, floating, adaptive, specular };
  return Object.fromEntries(Object.entries(all).filter(([, v]) => v !== undefined));
}

/** A live scene's theme and surface options follow `options` in place. */
function useLiveOptions(options: Omit<ElementGlassOptions, "active">, scene: () => GlassScene | null, surface: () => GlassSurfaceHandle | null) {
  const { appearance, tintAmount, radius, material, tint, floating, adaptive, specular } = options;
  useEffect(() => {
    scene()?.configure({ appearance, backdrop: pageBackdrop(), ...(tintAmount !== undefined ? { tintAmount } : {}) });
  }, [appearance, tintAmount]);

  const radiusKey = typeof radius === "object" ? radius.join() : radius;
  useEffect(() => {
    surface()?.update(surfaceOptions({ appearance, radius, material, tint, floating, adaptive, specular }));
  }, [radiusKey, material, tint, floating, adaptive, specular]);
}

/**
 * Draws `ref`'s element as a Liquid Glass surface while `active` and the GPU can take it (`glassUsable`), marking it
 * `data-glass`. A theme change reconfigures the live scene and an option change updates the live surface; turning
 * `active` off, or unmounting, removes both.
 */
export function useElementGlass(ref: RefObject<HTMLElement | null>, options: ElementGlassOptions) {
  const latest = useRef(options);
  latest.current = options;
  const scene = useRef<GlassScene | null>(null);
  const surface = useRef<GlassSurfaceHandle | null>(null);
  const on = options.active && glassUsable();

  useEffect(() => {
    const el = ref.current;
    if (!on || !el) return;
    let gone = false;
    loadGlass()
      .then(({ createGlassScene }) => {
        if (gone) return;
        const o = latest.current;
        const made = createGlassScene({
          root: o.root?.() ?? document.body,
          appearance: o.appearance,
          backdrop: pageBackdrop(),
          ...(o.tintAmount !== undefined ? { tintAmount: o.tintAmount } : {}),
        });
        scene.current = made;
        surface.current = made.addSurface(el, surfaceOptions(o));
        el.dataset.glass = "";
      })
      .catch(() => {});
    return () => {
      gone = true;
      delete el.dataset.glass;
      surface.current?.remove();
      scene.current?.destroy();
      surface.current = null;
      scene.current = null;
    };
  }, [ref, on]);

  useLiveOptions(options, () => scene.current, () => surface.current);
}

/** Where an expanding glass body is at one moment, in its element's px: a capsule anchored to the right edge. */
export type GlassFrame = { progress: number; x: number; width: number; fullWidth: number };

export type ExpandingGlassOptions = Omit<ElementGlassOptions, "active"> & {
  open: boolean;
  /** Glass is left out while true (a screen over it): torn down at once, nothing drawn. */
  suspended?: boolean;
  /** The capsule's width when closed, px. Default: its height (a circle). */
  closedWidth?: () => number;
  /** Every frame of the morph. Write only compositor styles here (clip-path, transform, opacity). */
  onFrame?: (frame: GlassFrame) => void;
  /** The glass is gone: put back whatever `onFrame` wrote. */
  onReset?: () => void;
};

const OPEN_SPRING = { dampingRatio: 0.94, response: 0.3 };
const CLOSE_SPRING = { dampingRatio: 0.96, response: 0.24 };

type Expanding = { el: HTMLElement; scene: GlassScene; surface: GlassSurfaceHandle; spring: Spring; springs: Springs; stop: () => void; ro?: ResizeObserver };

/**
 * Liquid Glass for a box that opens from a capsule at its right edge to its full width and back (a search field
 * growing out of its button). The element keeps one size, so the renderer's canvas is sized once; the glass body is
 * a shape inside it that a spring widens, and `onFrame` lets the content follow in step. While opening it's marked
 * `data-glass-pending` (the CSS fill should go, so it never flashes before the first frame), then `data-glass`.
 * Closing runs the spring back to the capsule before the scene goes, and reopening mid-close turns the same spring
 * round. Nothing runs while closed.
 */
export function useExpandingGlass(ref: RefObject<HTMLElement | null>, options: ExpandingGlassOptions) {
  const latest = useRef(options);
  latest.current = options;
  const live = useRef<Expanding | null>(null);
  const generation = useRef(0);
  const wasOpen = useRef(options.open);
  const enabled = !options.suspended && glassUsable();

  const frame = (el: HTMLElement, surface: GlassSurfaceHandle | null, progress: number): GlassFrame & { height: number } => {
    const fullWidth = el.offsetWidth || surface?.size.width || 0;
    const height = el.offsetHeight || surface?.size.height || 0;
    const closed = Math.min(fullWidth, Math.max(height, latest.current.closedWidth?.() ?? height));
    const width = closed + (fullWidth - closed) * progress;
    return { progress, x: fullWidth - width, width, fullWidth, height };
  };

  const paint = (el: HTMLElement, surface: GlassSurfaceHandle, progress: number) => {
    const f = frame(el, surface, progress);
    const r = f.height / 2;
    surface.setShapes([{
      role: "body",
      rect: { x: f.x, y: 0, width: f.width, height: f.height },
      radii: [r, r, r, r],
      smoothing: 1, lift: 0, magnify: 1, merge: 0, tint: null, light: 0,
      alpha: progress <= 0.002 ? 0 : Math.min(1, progress * 2.4),
    }]);
    latest.current.onFrame?.({ progress, x: f.x, width: f.width, fullWidth: f.fullWidth });
  };

  const teardown = (el: HTMLElement | null) => {
    generation.current++;
    const l = live.current;
    live.current = null;
    if (l) {
      l.ro?.disconnect();
      l.stop();
      l.surface.remove();
      l.scene.destroy();
    }
    const e = l?.el ?? el;
    if (e) {
      delete e.dataset.glass;
      delete e.dataset.glassPending;
    }
    latest.current.onReset?.();
  };

  const start = (el: HTMLElement, from: number) => {
    const gen = ++generation.current;
    el.dataset.glassPending = "";
    latest.current.onFrame?.(frame(el, null, from));
    loadGlass()
      .then((m) => {
        if (gen !== generation.current) return;
        const o = latest.current;
        const target = o.open ? 1 : 0;
        if (from === 0 && target === 0) return teardown(el);
        const springs = m.createSpring && m.springTo && m.springSet && m.stepSpring ? (m as Springs) : easedSprings;
        const scene = m.createGlassScene({
          root: o.root?.() ?? document.body,
          appearance: o.appearance,
          backdrop: pageBackdrop(),
          ...(o.tintAmount !== undefined ? { tintAmount: o.tintAmount } : {}),
        });
        const surface = scene.addSurface(el, surfaceOptions(o));
        const spring = springs.createSpring(from);
        if (target !== from) springs.springTo(spring, target, target ? OPEN_SPRING : CLOSE_SPRING);
        paint(el, surface, spring.value);
        el.dataset.glass = "";
        delete el.dataset.glassPending;
        const l: Expanding = { el, scene, surface, spring, springs, stop: () => {} };
        live.current = l;
        if (typeof ResizeObserver !== "undefined") {
          const ro = new ResizeObserver(() => {
            if (live.current !== l) return;
            paint(el, surface, spring.value);
            scene.requestFrame();
          });
          ro.observe(el);
          l.ro = ro;
        }
        let firstTick = true;
        l.stop = scene.animate((_now, dt) => {
          const step = firstTick ? Math.min(1 / 60, Math.max(0, dt)) : Math.min(0.05, Math.max(0, dt));
          firstTick = false;
          if (scene.reducedMotion) springs.springSet(spring, spring.target);
          const moving = springs.stepSpring(spring, step);
          paint(el, surface, spring.value);
          if (!moving && spring.target === 0) {
            teardown(el);
            return false;
          }
          return moving;
        });
      })
      .catch(() => {
        if (gen === generation.current) teardown(el);
      });
  };

  useLayoutEffect(() => {
    const el = ref.current;
    const opening = !wasOpen.current;
    wasOpen.current = options.open;
    if (!enabled || !el) return teardown(el);
    const l = live.current;
    if (l) {
      const target = options.open ? 1 : 0;
      if (l.spring.target === target) return;
      l.springs.springTo(l.spring, target, target ? OPEN_SPRING : CLOSE_SPRING);
      l.scene.requestFrame();
    } else if (options.open && el.dataset.glassPending === undefined) {
      start(el, opening ? 0 : 1);
    }
  }, [ref, options.open, enabled]);

  useLayoutEffect(() => () => teardown(ref.current), [ref]);

  useLiveOptions(options, () => live.current?.scene ?? null, () => live.current?.surface ?? null);
}
