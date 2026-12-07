import { createMemo, createSignal, onCleanup, onMount } from "solid-js";
import type { OpticalStageController, Shot } from "../gl/opticalStage";
import { presetToCss, type StagePresetName } from "../gl/presets";
import { getResolvedTheme, onThemeChange, type ResolvedTheme } from "../gl/tokens";

export type { Shot, StagePresetName };

export type OpticalStageProps = {
  shot: Shot;
  preset: StagePresetName;
  focus: [number, number];
  focusBand?: number;
  class?: string;
};

/**
 * Superlogical Rex-inspired WebGL2 3D Optical Macro Stage (§4.4).
 *
 * - Always renders the genuine Polarity screenshot `<img>` immediately in DOM
 *   (zero CLS, instant Hero LCP, full alt text & SEO) transformed with `presetToCss`
 *   to match the WebGL camera geometry identically.
 * - Cross-fades smoothly into the WebGL2 depth-of-field / micro-optics canvas
 *   over 400 ms once the first frame is ready; falls back seamlessly if WebGL2
 *   is unavailable, Save-Data is active, deviceMemory < 4, or context is lost.
 */
export function OpticalStage(props: OpticalStageProps) {
  let box!: HTMLDivElement;
  let canvas!: HTMLCanvasElement;

  const [theme, setTheme] = createSignal<ResolvedTheme>(getResolvedTheme());
  const [glReady, setGlReady] = createSignal(false);
  const [boxSize, setBoxSize] = createSignal<[number, number]>([1200, 750]);
  const [vw, setVw] = createSignal<number>(typeof window !== "undefined" ? window.innerWidth : 1440);

  const isHero = () => props.preset === "hero";

  const activeSmSrc = () => (theme() === "dark" ? props.shot.darkSm : props.shot.lightSm);
  const activeLgSrc = () => (theme() === "dark" ? props.shot.dark : props.shot.light);

  const fallbackGeom = createMemo(() => {
    const [w, h] = boxSize();
    return presetToCss(props.preset, {
      focus: props.focus,
      viewportWidth: vw(),
      stageWidth: w,
      stageHeight: h,
      shotWidth: props.shot.width,
      shotHeight: props.shot.height,
    });
  });

  onMount(() => {
    setTheme(getResolvedTheme());
    setVw(window.innerWidth || 1440);
    if (box.clientWidth > 0 && box.clientHeight > 0) {
      setBoxSize([box.clientWidth, box.clientHeight]);
    }

    const stopTheme = onThemeChange((next) => setTheme(next));

    let disposed = false;
    let isVis = false;
    let isNear = false;
    let pulled = false;
    let booting = false;
    let controller: OpticalStageController | null = null;

    const ro = new ResizeObserver(() => {
      const w = Math.round(box.clientWidth);
      const h = Math.round(box.clientHeight);
      if (w > 0 && h > 0) setBoxSize([w, h]);
    });
    ro.observe(box);

    const onResize = () => setVw(window.innerWidth || 1440);
    window.addEventListener("resize", onResize, { passive: true });

    const boot = () => {
      if (booting || controller || disposed) return;
      booting = true;
      void import("../gl/opticalStage").then(({ mountOpticalStage }) => {
        if (disposed) return;
        controller = mountOpticalStage({
          box,
          canvas,
          shot: props.shot,
          preset: props.preset,
          focus: props.focus,
          focusBand: props.focusBand,
          onFirstFrame: () => {
            canvas.dataset.ready = "";
            setGlReady(true);
          },
          onContextLost: () => {
            delete canvas.dataset.ready;
            setGlReady(false);
          },
        });
        if (controller) {
          controller.setActive(isNear || isVis);
          controller.setVisible(isVis);
          if (pulled) controller.triggerFocusPull();
        }
      });
    };

    const activeIo = new IntersectionObserver(
      ([entry]) => {
        isVis = entry.isIntersecting;
        if (isVis && !controller) boot();
        controller?.setVisible(isVis);
      },
      { rootMargin: "200px 0px" },
    );

    const retainIo = new IntersectionObserver(
      ([entry]) => {
        isNear = entry.isIntersecting;
        controller?.setActive(isNear || isVis);
        if (!isNear) setGlReady(false);
      },
      { rootMargin: "100% 0px" },
    );

    // Focus pull triggers once when >= 35% of the stage enters the viewport (§4.4)
    const pullIo = new IntersectionObserver(
      ([entry]) => {
        if (!entry.isIntersecting || pulled) return;
        pulled = true;
        controller?.triggerFocusPull();
        pullIo.disconnect();
      },
      { threshold: 0.35 },
    );

    activeIo.observe(box);
    retainIo.observe(box);
    pullIo.observe(box);

    onCleanup(() => {
      disposed = true;
      stopTheme();
      ro.disconnect();
      window.removeEventListener("resize", onResize);
      activeIo.disconnect();
      retainIo.disconnect();
      pullIo.disconnect();
      controller?.dispose();
    });
  });

  const posClass = () => (/(?:^|\s)(?:absolute|fixed|sticky)\b/.test(props.class ?? "") ? "" : "relative");

  return (
    <div
      ref={box}
      class={`${posClass()} overflow-hidden ${props.class ?? ""}`}
      style={fallbackGeom().containerStyle}
    >
      {/* Real Polarity screenshot <img>: instant LCP, zero CLS, exact matched CSS 3D fallback. */}
      <div
        class="pointer-events-none absolute inset-0 flex items-center justify-center transition-opacity duration-400 ease-out"
        style={{ opacity: glReady() ? 0 : 1 }}
      >
        <picture class="contents">
          <source
            type="image/webp"
            srcset={`${activeSmSrc()} 1x, ${activeLgSrc()} 2x`}
          />
          <img
            src={activeSmSrc()}
            srcset={`${activeSmSrc()} 1x, ${activeLgSrc()} 2x`}
            width={props.shot.width}
            height={props.shot.height}
            alt={props.shot.alt}
            loading={isHero() ? "eager" : "lazy"}
            decoding={isHero() ? "sync" : "async"}
            fetchpriority={isHero() ? "high" : undefined}
            class="block max-w-none rounded-[12px] select-none"
            style={{
              ...fallbackGeom().planeStyle,
              "box-shadow": "var(--shadow-shot, 0 0 0 1px rgb(23 17 31 / 0.12), 0 24px 48px -20px rgb(42 22 64 / 0.28))",
            }}
          />
        </picture>
      </div>

      {/* WebGL2 transparent optical lens overlay (premultiplied alpha over DitherField). */}
      <canvas
        ref={canvas}
        aria-hidden="true"
        class="pointer-events-none absolute inset-0 block size-full opacity-0 transition-opacity duration-400 ease-out data-[ready]:opacity-100"
      />
    </div>
  );
}
