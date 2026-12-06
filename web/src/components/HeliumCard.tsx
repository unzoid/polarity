import { createSignal, onCleanup, onMount, type JSX } from "solid-js";
import type { CardShot } from "../data/shots";
import type { HeliumCardController, HeliumColorway, HeliumVeilSide } from "../gl/heliumCard";
import { getResolvedTheme, onThemeChange, type ResolvedTheme } from "../gl/tokens";

export type { HeliumColorway, HeliumVeilSide };

type FallbackPalette = {
  light: { base: string; c0: string; c1: string; c2: string; shaft: string };
  dark: { base: string; c0: string; c1: string; c2: string; shaft: string };
};

/** Pure inline CSS fallback palettes mirroring HELIUM_COLORWAYS (zero eager WebGL bundle). */
const FALLBACK_PALETTES: Record<HeliumColorway, FallbackPalette> = {
  lagoon: {
    light: { base: "#BEEAFF", c0: "#5EE4FF", c1: "#7EA6FF", c2: "#92EEFF", shaft: "#EEFBFD" },
    dark: { base: "#2B5EC4", c0: "#42D8FA", c1: "#7EA6FF", c2: "#3C5AD8", shaft: "#D4F8FF" },
  },
  sunset: {
    light: { base: "#FFE0D4", c0: "#FF9A3C", c1: "#F66B8B", c2: "#B06BFF", shaft: "#FFF4E5" },
    dark: { base: "#A84A7A", c0: "#FF9A3C", c1: "#F66B8B", c2: "#B06BFF", shaft: "#FFE5C2" },
  },
  daybreak: {
    light: { base: "#D4EEFA", c0: "#64E8FF", c1: "#7EA6FF", c2: "#FFD048", shaft: "#FFF6D1" },
    dark: { base: "#3F6BC4", c0: "#52DFFC", c1: "#7EA6FF", c2: "#FFD048", shaft: "#FFF0B8" },
  },
  iris: {
    light: { base: "#E0D7FA", c0: "#7EA6FF", c1: "#B06BFF", c2: "#F66B8B", shaft: "#F4EEFF" },
    dark: { base: "#6547C8", c0: "#7EA6FF", c1: "#B06BFF", c2: "#F66B8B", shaft: "#E9DDFF" },
  },
  aurora: {
    light: { base: "#D6ECFA", c0: "#64E8FF", c1: "#B06BFF", c2: "#F66B8B", shaft: "#ECFDFF" },
    dark: { base: "#5354C4", c0: "#64E8FF", c1: "#B06BFF", c2: "#F66B8B", shaft: "#D4FAFF" },
  },
  ember: {
    light: { base: "#FCDFD6", c0: "#F66B8B", c1: "#FF9A3C", c2: "#FFD048", shaft: "#FFF2E6" },
    dark: { base: "#BD4E5C", c0: "#F66B8B", c1: "#FF9A3C", c2: "#FFD048", shaft: "#FFE4CE" },
  },
  twilight: {
    light: { base: "#D7E1FA", c0: "#5E84FF", c1: "#B06BFF", c2: "#64E8FF", shaft: "#EEF4FF" },
    dark: { base: "#3B52C6", c0: "#5E84FF", c1: "#B06BFF", c2: "#64E8FF", shaft: "#DAE6FF" },
  },
  prism: {
    light: { base: "#E2E2F5", c0: "#64E8FF", c1: "#B06BFF", c2: "#FFD048", shaft: "#F7F3FF" },
    dark: { base: "#6355BE", c0: "#64E8FF", c1: "#B06BFF", c2: "#FFD048", shaft: "#EFE8FF" },
  },
};

export type HeliumCardProps = {
  shot: CardShot;
  colorway: HeliumColorway;
  veilSide?: HeliumVeilSide;
  veilStart?: number;
  class?: string;
};

/**
 * Borderless Helium-inspired progressive-blur feature card in Polarity's delta palette.
 * - Renders an instant pure-CSS Polarity gradient + real `<img>` at the exact same
 *   inset & radius for zero-CLS LCP, SEO alt text, and non-WebGL / Save-Data fallback.
 * - Upgrades to a static render-once WebGL2 shader on the shared `GlEngine` (0 idle GPU cost).
 */
export function HeliumCard(props: HeliumCardProps) {
  let box!: HTMLDivElement;
  let canvas!: HTMLCanvasElement;

  const [theme, setTheme] = createSignal<ResolvedTheme>(getResolvedTheme());
  const [glReady, setGlReady] = createSignal(false);

  const veilSide = (): HeliumVeilSide => props.veilSide ?? "bottom-left";
  const activeSrc = () => (theme() === "dark" ? props.shot.dark : props.shot.light);

  const fallbackBgStyle = (): JSX.CSSProperties => {
    const spec = FALLBACK_PALETTES[props.colorway] ?? FALLBACK_PALETTES.lagoon;
    const pal = spec[theme()];
    const side = veilSide();
    const shaftCorner = side === "bottom-right" ? "92% 10%" : side === "top-right" ? "90% 14%" : "10% 10%";
    const veilCorner = side === "bottom-right" ? "92% 94%" : side === "top-right" ? "92% 10%" : "10% 94%";
    return {
      "background-color": pal.base,
      "background-image": [
        `radial-gradient(64% 64% at ${shaftCorner}, ${pal.shaft}, transparent 70%)`,
        `radial-gradient(76% 74% at ${veilCorner}, ${pal.c0}, transparent 76%)`,
        `radial-gradient(74% 72% at 16% 24%, ${pal.c1}, transparent 78%)`,
        `radial-gradient(74% 72% at 84% 78%, ${pal.c2}, transparent 78%)`,
      ].join(", "),
    };
  };

  const hoverSheenStyle = (): JSX.CSSProperties => {
    const side = veilSide();
    const deg = side === "bottom-right" ? "232deg" : side === "top-right" ? "215deg" : "128deg";
    return {
      background: `linear-gradient(${deg}, rgb(255 255 255 / 0.14) 0%, rgb(255 255 255 / 0.04) 28%, transparent 56%)`,
    };
  };

  onMount(() => {
    setTheme(getResolvedTheme());
    const stopTheme = onThemeChange((next) => setTheme(next));

    let disposed = false;
    let visible = false;
    let near = false;
    let booting = false;
    let controller: HeliumCardController | null = null;

    const boot = () => {
      if (booting || controller || disposed) return;
      booting = true;
      void import("../gl/heliumCard").then(({ mountHeliumCard }) => {
        if (disposed) return;
        controller = mountHeliumCard({
          box,
          canvas,
          shot: props.shot,
          colorway: props.colorway,
          veilSide: veilSide(),
          veilStart: props.veilStart,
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
          controller.setActive(near || visible);
          controller.setVisible(visible);
        }
      });
    };

    const activeIo = new IntersectionObserver(
      ([entry]) => {
        visible = entry.isIntersecting;
        if (visible && !controller) boot();
        controller?.setVisible(visible);
      },
      { rootMargin: "260px 0px" },
    );

    const retainIo = new IntersectionObserver(
      ([entry]) => {
        near = entry.isIntersecting;
        controller?.setActive(near || visible);
        if (!near && !visible) setGlReady(false);
      },
      { rootMargin: "160% 0px" },
    );

    activeIo.observe(box);
    retainIo.observe(box);

    onCleanup(() => {
      disposed = true;
      stopTheme();
      activeIo.disconnect();
      retainIo.disconnect();
      controller?.dispose();
      controller = null;
    });
  });

  return (
    <div
      ref={box}
      class={`relative isolate overflow-hidden select-none ${props.class ?? "size-full"}`}
      style={fallbackBgStyle()}
    >
      {/* Real Polarity UI screenshot: instant LCP, SEO alt text, zero-WebGL fallback at exact inset. */}
      <div
        class="pointer-events-none absolute inset-x-[6%] inset-y-[6.8%] z-[1] flex items-center justify-center transition-opacity duration-300 ease-out motion-reduce:transition-none"
        style={{ opacity: glReady() ? 0 : 1 }}
      >
        <img
          src={activeSrc()}
          alt={props.shot.alt}
          width={props.shot.width}
          height={props.shot.height}
          loading="lazy"
          decoding="async"
          class="max-h-full max-w-full rounded-[12px] object-contain shadow-[0_14px_34px_-12px_rgb(10_8_24_/_0.42)] ring-1 ring-inset ring-white/20"
        />
      </div>

      {/* Static render-once WebGL2 Helium progressive-blur & crystalline grain canvas. */}
      <canvas
        ref={canvas}
        aria-hidden="true"
        class="pointer-events-none absolute inset-0 z-[2] block size-full opacity-0 transition-opacity duration-300 ease-out motion-reduce:transition-none data-[ready]:opacity-100"
      />

      {/* Subtle diagonal glass sheen on fine-pointer desktop hover (0 GPU redraw cost). */}
      <div
        aria-hidden="true"
        class="pointer-events-none absolute inset-0 z-[3] opacity-0 transition-opacity duration-300 ease-[var(--ease-out)] motion-reduce:transition-none [@media(hover:hover)_and_(pointer:fine)]:group-hover:opacity-100"
        style={hoverSheenStyle()}
      />
    </div>
  );
}
