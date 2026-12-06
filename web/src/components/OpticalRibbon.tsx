import { createMemo, createSignal, For, Match, onCleanup, onMount, Show, Switch } from "solid-js";
import type {
  OpticalRibbonController,
  OpticalRibbonTone,
  OpticalRibbonVariant,
} from "../gl/opticalRibbon";
import {
  COOL_RIBBON_HALF_W,
  evalCoolRibbonY,
  evalWarmRibbonY,
  WARM_RIBBON_HALF_W,
} from "../gl/ribbonCurves";
import { getResolvedTheme, onThemeChange, prefersReducedMotion, type ResolvedTheme } from "../gl/tokens";

export type { OpticalRibbonTone, OpticalRibbonVariant };

export type OpticalRibbonProps = {
  variant: OpticalRibbonVariant;
  tone: OpticalRibbonTone;
  pixelSize?: number;
  dashes?: boolean;
  calm?: [number, number, number] | null;
  animate?: boolean;
  class?: string;
};

type TrajectoryCurve = {
  id: string;
  d: string;
  color: string;
  loops: string[];
};

/**
 * Sample a smooth SVG polyline/curve offset parallel to y(x) by `offsetNorm` of frame height,
 * plus 3–4 small hand-drawn open loop curls (Founders trajectory annotations).
 */
function buildParallelCurve(
  w: number,
  h: number,
  evalY: (x: number) => number,
  offsetNorm: number,
  loopStops: number[],
): { d: string; loops: string[] } {
  const steps = 28;
  const pts: [number, number][] = [];
  for (let i = 0; i <= steps; i++) {
    const t = i / steps;
    const x = -0.02 + t * 1.04;
    const yc = evalY(x);
    const dy = (evalY(x + 0.004) - evalY(x - 0.004)) / 0.008;
    // Unit normal in pixel space
    const nx = -dy * h;
    const ny = w;
    const len = Math.hypot(nx, ny) || 1;
    const px = x * w + (nx / len) * (offsetNorm * h);
    const py = yc * h + (ny / len) * (offsetNorm * h);
    pts.push([px, py]);
  }

  let d = `M ${pts[0][0].toFixed(1)} ${pts[0][1].toFixed(1)}`;
  for (let i = 1; i < pts.length; i++) {
    const prev = pts[i - 1];
    const curr = pts[i];
    const mx = ((prev[0] + curr[0]) * 0.5).toFixed(1);
    const my = ((prev[1] + curr[1]) * 0.5).toFixed(1);
    d += ` Q ${prev[0].toFixed(1)} ${prev[1].toFixed(1)} ${mx} ${my}`;
  }
  const last = pts[pts.length - 1];
  d += ` L ${last[0].toFixed(1)} ${last[1].toFixed(1)}`;

  // Small open hand-drawn Founders curls sitting along the trajectory
  const loops: string[] = [];
  for (let idx = 0; idx < loopStops.length; idx++) {
    const t = loopStops[idx];
    const fi = Math.min(pts.length - 2, Math.max(1, Math.round(t * steps)));
    const [cx, cy] = pts[fi];
    const [px0, py0] = pts[fi - 1];
    const [px1, py1] = pts[fi + 1];
    const ang = Math.atan2(py1 - py0, px1 - px0);
    const cos = Math.cos(ang);
    const sin = Math.sin(ang);
    const flip = idx % 2 === 0 ? 1 : -1;
    const rx = 7.5;
    const ry = 5.2 * flip;
    const rot = (x: number, y: number): [number, number] => [cx + x * cos - y * sin, cy + x * sin + y * cos];
    const [a0, a1] = rot(-rx, 0);
    const [c1x, c1y] = rot(-rx * 0.3, -ry * 1.9);
    const [c2x, c2y] = rot(rx * 1.15, -ry * 1.6);
    const [b0, b1] = rot(rx * 0.72, ry * 0.25);
    const [c3x, c3y] = rot(rx * 0.2, ry * 1.55);
    const [c4x, c4y] = rot(-rx * 0.85, ry * 0.9);
    const [e0, e1] = rot(-rx * 0.25, -ry * 0.35);
    loops.push(
      `M ${a0.toFixed(1)} ${a1.toFixed(1)} C ${c1x.toFixed(1)} ${c1y.toFixed(1)}, ${c2x.toFixed(1)} ${c2y.toFixed(1)}, ${b0.toFixed(1)} ${b1.toFixed(1)} C ${c3x.toFixed(1)} ${c3y.toFixed(1)}, ${c4x.toFixed(1)} ${c4y.toFixed(1)}, ${e0.toFixed(1)} ${e1.toFixed(1)}`,
    );
  }

  return { d, loops };
}

function buildVortexCurves(w: number, h: number, coolColor: string, warmColor: string): TrajectoryCurve[] {
  // Match shader convergence: landscape (0.68, 0.52) vs portrait (0.78, 0.80) per #27 S4
  const portrait = w < h;
  const cx = (portrait ? 0.78 : 0.68) * w;
  const cy = (portrait ? 0.8 : 0.52) * h;
  const startX = portrait ? 0.12 : 0.38;
  const spanX = portrait ? 0.9 : 0.64;
  const upper = (t: number): [number, number] => {
    const x = (startX + t * spanX) * w;
    const dx = (x - cx) / Math.max(w, 1);
    const y = cy - (0.025 + (portrait ? 0.24 : 0.44) * Math.abs(dx) + 0.22 * dx * dx) * h;
    return [x, y];
  };
  const lower = (t: number): [number, number] => {
    const x = (startX + t * spanX) * w;
    const dx = (x - cx) / Math.max(w, 1);
    const y = cy + (0.025 + (portrait ? 0.22 : 0.44) * Math.abs(dx) + 0.22 * dx * dx) * h;
    return [x, y];
  };

  const toPath = (fn: (t: number) => [number, number], loopTs: number[], id: string, color: string): TrajectoryCurve => {
    const steps = 28;
    const pts: [number, number][] = [];
    for (let i = 0; i <= steps; i++) pts.push(fn(i / steps));
    let d = `M ${pts[0][0].toFixed(1)} ${pts[0][1].toFixed(1)}`;
    for (let i = 1; i < pts.length; i++) {
      d += ` L ${pts[i][0].toFixed(1)} ${pts[i][1].toFixed(1)}`;
    }
    const loops: string[] = [];
    for (let idx = 0; idx < loopTs.length; idx++) {
      const fi = Math.min(pts.length - 2, Math.max(1, Math.round(loopTs[idx] * steps)));
      const [px, py] = pts[fi];
      const ang = Math.atan2(pts[fi + 1][1] - pts[fi - 1][1], pts[fi + 1][0] - pts[fi - 1][0]);
      const cos = Math.cos(ang);
      const sin = Math.sin(ang);
      const flip = idx % 2 === 0 ? 1 : -1;
      const rot = (x: number, y: number): [number, number] => [px + x * cos - y * sin, py + x * sin + y * cos];
      const [a0, a1] = rot(-7, 0);
      const [c1x, c1y] = rot(-2, -9 * flip);
      const [c2x, c2y] = rot(8, -7.5 * flip);
      const [b0, b1] = rot(5, 1.5 * flip);
      const [c3x, c3y] = rot(1, 7.5 * flip);
      const [c4x, c4y] = rot(-6, 4.5 * flip);
      const [e0, e1] = rot(-1.5, -1.5 * flip);
      loops.push(
        `M ${a0.toFixed(1)} ${a1.toFixed(1)} C ${c1x.toFixed(1)} ${c1y.toFixed(1)}, ${c2x.toFixed(1)} ${c2y.toFixed(1)}, ${b0.toFixed(1)} ${b1.toFixed(1)} C ${c3x.toFixed(1)} ${c3y.toFixed(1)}, ${c4x.toFixed(1)} ${c4y.toFixed(1)}, ${e0.toFixed(1)} ${e1.toFixed(1)}`,
      );
    }
    return { id, d, color, loops };
  };

  return [
    toPath(upper, [0.22, 0.48, 0.78], "vortex-upper", coolColor),
    toPath(lower, [0.28, 0.56, 0.84], "vortex-lower", warmColor),
  ];
}

/**
 * HEX / Founders-inspired coarse blue-noise stipple ribbons & vortex with
 * native-resolution sibling SVG dashed trajectories (§4.3).
 */
export function OpticalRibbon(props: OpticalRibbonProps) {
  let box!: HTMLDivElement;
  let canvas!: HTMLCanvasElement;
  let svgRef!: SVGSVGElement;

  const [theme, setTheme] = createSignal<ResolvedTheme>(getResolvedTheme());
  const [size, setSize] = createSignal<[number, number]>([1200, 600]);
  const [visible, setVisible] = createSignal(false);

  const showDashes = () => props.dashes !== false;

  const stillUrl = () => {
    if (props.tone === "panel") return `/fields/${props.variant}-dark.webp`;
    return `/fields/${props.variant}-${theme()}.webp`;
  };

  const dashColors = () => {
    if (props.tone === "panel") {
      return { warm: "#FFD048", cool: "#64E8FF" };
    }
    return {
      warm: "var(--or-dash-warm, #FFD048)",
      cool: "var(--or-dash-cool, #64E8FF)",
    };
  };

  const trajectories = createMemo<TrajectoryCurve[]>(() => {
    if (!showDashes()) return [];
    const [w, h] = size();
    if (w < 10 || h < 10) return [];
    const { warm, cool } = dashColors();
    if (props.variant === "vortex") {
      return buildVortexCurves(w, h, cool, warm);
    }
    // Ribbon trajectories sit parallel to each ribbon's centre line at +/- 0.35 of its width (§4.3)
    const warmOffset = WARM_RIBBON_HALF_W * 2 * 0.35;
    const coolOffset = COOL_RIBBON_HALF_W * 2 * 0.35;
    const wTop = buildParallelCurve(w, h, (x) => evalWarmRibbonY(x, 0), -warmOffset, [0.46, 0.72, 0.9]);
    const wBot = buildParallelCurve(w, h, (x) => evalWarmRibbonY(x, 0), warmOffset, [0.54, 0.82]);
    const cTop = buildParallelCurve(w, h, (x) => evalCoolRibbonY(x, 0), -coolOffset, [0.48, 0.76]);
    const cBot = buildParallelCurve(w, h, (x) => evalCoolRibbonY(x, 0), coolOffset, [0.6, 0.86]);
    return [
      { id: "warm-top", d: wTop.d, color: warm, loops: wTop.loops },
      { id: "warm-bot", d: wBot.d, color: warm, loops: wBot.loops },
      { id: "cool-top", d: cTop.d, color: cool, loops: cTop.loops },
      { id: "cool-bot", d: cBot.d, color: cool, loops: cBot.loops },
    ];
  });

  onMount(() => {
    setTheme(getResolvedTheme());
    const stopTheme = onThemeChange((next) => setTheme(next));

    let disposed = false;
    let isVis = false;
    let isNear = false;
    let booting = false;
    let controller: OpticalRibbonController | null = null;
    let dashAnims: Animation[] = [];

    const reduceMql = typeof window.matchMedia === "function" ? window.matchMedia("(prefers-reduced-motion: reduce)") : null;

    const syncDashAnims = () => {
      const shouldRun = isVis && props.animate !== false && !prefersReducedMotion() && !document.hidden;
      if (dashAnims.length === 0 && svgRef && showDashes()) {
        const paths = svgRef.querySelectorAll<SVGPathElement>("path[data-dash-line]");
        dashAnims = Array.from(paths).map((p) =>
          p.animate([{ strokeDashoffset: 0 }, { strokeDashoffset: -60 }], {
            duration: 24000,
            iterations: Infinity,
            easing: "linear",
          }),
        );
      }
      for (const a of dashAnims) {
        if (shouldRun) a.play();
        else a.pause();
      }
    };

    const ro = new ResizeObserver(() => {
      const w = Math.round(box.clientWidth);
      const h = Math.round(box.clientHeight);
      if (w > 0 && h > 0) setSize([w, h]);
    });
    ro.observe(box);

    const boot = () => {
      if (booting || controller || disposed) return;
      booting = true;
      void import("../gl/opticalRibbon").then(({ mountOpticalRibbon }) => {
        if (disposed) return;
        controller = mountOpticalRibbon({
          box,
          canvas,
          variant: props.variant,
          tone: props.tone,
          pixelSize: props.pixelSize,
          calm: props.calm,
          animate: props.animate,
          onFirstFrame: () => {
            canvas.dataset.ready = "";
          },
          onContextLost: () => {
            delete canvas.dataset.ready;
          },
        });
        if (controller) {
          controller.setActive(isNear || isVis);
          controller.setVisible(isVis);
        }
      });
    };

    const activeIo = new IntersectionObserver(
      ([entry]) => {
        isVis = entry.isIntersecting;
        setVisible(isVis);
        if (isVis && !controller) boot();
        controller?.setVisible(isVis);
        syncDashAnims();
      },
      { rootMargin: "200px 0px" },
    );

    const retainIo = new IntersectionObserver(
      ([entry]) => {
        isNear = entry.isIntersecting;
        controller?.setActive(isNear || isVis);
      },
      { rootMargin: "100% 0px" },
    );

    activeIo.observe(box);
    retainIo.observe(box);
    document.addEventListener("visibilitychange", syncDashAnims);
    reduceMql?.addEventListener("change", syncDashAnims);

    onCleanup(() => {
      disposed = true;
      stopTheme();
      ro.disconnect();
      activeIo.disconnect();
      retainIo.disconnect();
      document.removeEventListener("visibilitychange", syncDashAnims);
      reduceMql?.removeEventListener("change", syncDashAnims);
      for (const a of dashAnims) a.cancel();
      controller?.dispose();
    });
  });

  // Mask out dashes inside the calm copy zone via an SVG radial gradient mask so copy stays pristine
  const calmZone = () => {
    if (props.calm === null) return null;
    if (props.calm) return props.calm;
    return props.variant === "ribbon" ? ([0.25, 0.5, 0.32] as const) : ([0.24, 0.6, 0.3] as const);
  };
  const isPortraitVortex = () => props.variant === "vortex" && size()[0] < size()[1];
  const isPortraitRibbon = () => props.variant === "ribbon" && size()[0] / Math.max(size()[1], 1) < 0.95;
  const hasSvgMask = () => Boolean(calmZone() || isPortraitVortex() || isPortraitRibbon());
  const maskId = `or-calm-${Math.random().toString(36).slice(2, 8)}`;

  return (
    <div
      ref={box}
      aria-hidden="true"
      data-tone={props.tone}
      class={`pointer-events-none overflow-hidden select-none ${props.class ?? ""}`}
      style={{
        "background-color": props.tone === "panel" ? "#0A0710" : "var(--or-ground, #0A0710)",
        "background-image": `url("${stillUrl()}")`,
        "background-size": "cover",
        "background-position": "center",
      }}
    >
      <canvas
        ref={canvas}
        aria-hidden="true"
        class="pointer-events-none block size-full opacity-0 transition-opacity duration-600 ease-out data-[ready]:opacity-100"
      />
      <Show when={showDashes()}>
        <svg
          ref={svgRef}
          aria-hidden="true"
          viewBox={`0 0 ${size()[0]} ${size()[1]}`}
          class="pointer-events-none absolute inset-0 size-full"
          style={{ opacity: visible() ? 0.9 : 0.85 }}
        >
          <Show when={hasSvgMask()}>
            <defs>
              <Show when={calmZone()}>
                {(c) => (
                  <radialGradient id={`${maskId}-g`} cx={c()[0]} cy={c()[1]} r={c()[2]}>
                    <stop offset="0%" stop-color="#000000" />
                    <stop offset="62%" stop-color="#000000" />
                    <stop offset="100%" stop-color="#FFFFFF" />
                  </radialGradient>
                )}
              </Show>
              <linearGradient id={`${maskId}-p`} x1="0" y1="0" x2="0" y2="1">
                <stop offset="0%" stop-color="#000000" />
                <stop offset="66%" stop-color="#000000" />
                <stop offset="76%" stop-color="#FFFFFF" />
                <stop offset="100%" stop-color="#FFFFFF" />
              </linearGradient>
              <linearGradient id={`${maskId}-r`} x1="0" y1="0" x2="0" y2="1">
                <stop offset="0%" stop-color="#000000" />
                <stop offset="46%" stop-color="#000000" />
                <stop offset="64%" stop-color="#FFFFFF" />
                <stop offset="100%" stop-color="#FFFFFF" />
              </linearGradient>
              <mask id={maskId}>
                <Switch
                  fallback={
                    <>
                      <rect width="100%" height="100%" fill="#FFFFFF" />
                      <rect width="100%" height="100%" fill={`url(#${maskId}-g)`} />
                    </>
                  }
                >
                  <Match when={isPortraitVortex()}>
                    <rect width="100%" height="100%" fill={`url(#${maskId}-p)`} />
                  </Match>
                  <Match when={isPortraitRibbon()}>
                    <rect width="100%" height="100%" fill={`url(#${maskId}-r)`} />
                  </Match>
                </Switch>
              </mask>
            </defs>
          </Show>
          <g mask={hasSvgMask() ? `url(#${maskId})` : undefined}>
            <For each={trajectories()}>
              {(curve) => (
                <g fill="none" stroke={curve.color} stroke-width="1.25" stroke-linecap="round" stroke-opacity="0.9">
                  <path
                    data-dash-line=""
                    d={curve.d}
                    stroke-dasharray="6 9"
                    vector-effect="non-scaling-stroke"
                  />
                  <For each={curve.loops}>
                    {(loopD) => <path d={loopD} vector-effect="non-scaling-stroke" />}
                  </For>
                </g>
              )}
            </For>
          </g>
        </svg>
      </Show>
    </div>
  );
}
