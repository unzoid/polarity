import { createEffect, createSignal, For, onCleanup, Show, untrack, type JSX } from "solid-js";
import type { StageShot } from "../data/shots";
import { resolvedTheme, type ResolvedTheme } from "../lib/theme";

export type { StageShot as Shot };

export type OpticalStageProps = {
  shot: StageShot;
  /** Eagerly load with high fetch priority (Hero LCP). */
  priority?: boolean;
  /** Responsive `sizes` attribute paired with the 1200w / 2400w `srcset`. */
  sizes?: string;
  class?: string;
};

const CROSSFADE_MS = 240;

function urlsFor(shot: StageShot, theme: ResolvedTheme) {
  return {
    sm: theme === "dark" ? shot.darkSm : shot.lightSm,
    lg: theme === "dark" ? shot.dark : shot.light,
  };
}

function prefersReducedMotion(): boolean {
  return typeof window !== "undefined" && typeof window.matchMedia === "function"
    ? window.matchMedia("(prefers-reduced-motion: reduce)").matches
    : false;
}

/**
 * Responsive pre-rendered optical stage (`1200w` / `2400w` WebP).
 *
 * - Single-fetch initial mount: renders only the active theme's `<picture>` so
 *   Hero LCP is immediate with zero runtime WebGL or double-download overhead.
 * - Theme toggle crossfade: keeps the outgoing frame beneath while the incoming
 *   theme decodes, then crossfades smoothly over 240 ms (`motion-reduce:duration-0`).
 * - Supports both `"transparent"` cutouts over `HorizonField` (with theme-aware
 *   `drop-shadow`) and `"opaque"` studio cyclorama showcases (`object-cover`).
 */
export function OpticalStage(props: OpticalStageProps) {
  const [currentTheme, setCurrentTheme] = createSignal<ResolvedTheme>(resolvedTheme());
  const [outgoingTheme, setOutgoingTheme] = createSignal<ResolvedTheme | null>(null);
  const [fadingIn, setFadingIn] = createSignal(false);

  let fadeSeq = 0;
  let raf1 = 0;
  let raf2 = 0;
  let clearTimer: ReturnType<typeof setTimeout> | undefined;
  let fallbackTimer: ReturnType<typeof setTimeout> | undefined;

  const clearTimers = () => {
    if (raf1) cancelAnimationFrame(raf1);
    if (raf2) cancelAnimationFrame(raf2);
    raf1 = 0;
    raf2 = 0;
    if (clearTimer !== undefined) clearTimeout(clearTimer);
    if (fallbackTimer !== undefined) clearTimeout(fallbackTimer);
    clearTimer = undefined;
    fallbackTimer = undefined;
  };

  const revealIncoming = (seq: number) => {
    if (seq !== fadeSeq || !fadingIn()) return;
    if (fallbackTimer !== undefined) {
      clearTimeout(fallbackTimer);
      fallbackTimer = undefined;
    }
    raf1 = requestAnimationFrame(() => {
      raf1 = 0;
      if (seq !== fadeSeq) return;
      raf2 = requestAnimationFrame(() => {
        raf2 = 0;
        if (seq !== fadeSeq) return;
        setFadingIn(false);
        clearTimer = setTimeout(() => {
          clearTimer = undefined;
          if (seq === fadeSeq) setOutgoingTheme(null);
        }, CROSSFADE_MS + 40);
      });
    });
  };

  createEffect(() => {
    const next = resolvedTheme();
    const prev = untrack(currentTheme);
    if (next === prev) return;
    clearTimers();
    fadeSeq++;

    const prevUrls = urlsFor(props.shot, prev);
    const nextUrls = urlsFor(props.shot, next);
    if ((prevUrls.lg === nextUrls.lg && prevUrls.sm === nextUrls.sm) || prefersReducedMotion()) {
      setCurrentTheme(next);
      setOutgoingTheme(null);
      setFadingIn(false);
      return;
    }

    const seq = fadeSeq;
    setOutgoingTheme(prev);
    setFadingIn(true);
    setCurrentTheme(next);

    // Never leave the incoming frame hidden if network stalls or lazy image is offscreen.
    fallbackTimer = setTimeout(() => revealIncoming(seq), 800);
  });

  onCleanup(() => {
    fadeSeq++;
    clearTimers();
  });

  const isTransparent = () => props.shot.surface === "transparent";
  const posClass = () => (/(?:^|\s)(?:absolute|fixed|sticky)\b/.test(props.class ?? "") ? "" : "relative");

  const containerStyle = (): JSX.CSSProperties | undefined => {
    if (isTransparent()) return undefined;
    const ground =
      currentTheme() === "dark"
        ? (props.shot.groundDark ?? "var(--canvas-2)")
        : (props.shot.groundLight ?? "var(--canvas-2)");
    return { "background-color": ground };
  };

  const imgStyle = (): JSX.CSSProperties => {
    if (isTransparent()) {
      return {
        filter: "var(--stage-drop-shadow)",
        ...(props.shot.objectPosition ? { "object-position": props.shot.objectPosition } : {}),
      };
    }
    return {
      "object-position": props.shot.objectPosition ?? "50% 50%",
    };
  };

  const imgClass = () =>
    `block size-full select-none ${isTransparent() ? "object-contain" : "object-cover"}`;

  const renderPicture = (theme: ResolvedTheme, opts: { decorative?: boolean; onReady?: () => void }) => {
    const { sm, lg } = urlsFor(props.shot, theme);
    const srcset = `${sm} 1200w, ${lg} 2400w`;
    return (
      <picture class="contents">
        <source type="image/webp" srcset={srcset} sizes={props.sizes} />
        <img
          ref={(el) => {
            if (opts.onReady) {
              queueMicrotask(() => {
                if (el.complete && el.naturalWidth > 0) opts.onReady?.();
              });
            }
          }}
          src={sm}
          srcset={srcset}
          sizes={props.sizes}
          width={props.shot.width}
          height={props.shot.height}
          alt={opts.decorative ? "" : props.shot.alt}
          aria-hidden={opts.decorative ? "true" : undefined}
          loading={props.priority ? "eager" : "lazy"}
          decoding={props.priority ? "sync" : "async"}
          fetchpriority={props.priority ? "high" : undefined}
          draggable={false}
          onLoad={opts.onReady}
          onError={opts.onReady}
          class={imgClass()}
          style={imgStyle()}
        />
      </picture>
    );
  };

  return (
    <div
      class={`${posClass()} ${isTransparent() ? "overflow-visible" : "overflow-hidden"} ${props.class ?? ""}`}
      style={containerStyle()}
    >
      <Show when={outgoingTheme()}>
        {(prev) => (
          <div
            aria-hidden="true"
            class="pointer-events-none absolute inset-0 z-0 transition-opacity duration-[240ms] ease-[var(--ease-out)] motion-reduce:duration-0"
            style={{ opacity: isTransparent() && !fadingIn() ? 0 : 1 }}
          >
            {renderPicture(prev(), { decorative: true })}
          </div>
        )}
      </Show>

      <For each={[currentTheme()]}>
        {(theme) => {
          const seq = fadeSeq;
          const isTransitioning = () => outgoingTheme() !== null;
          return (
            <div
              class={`relative z-[1] size-full ${
                isTransitioning()
                  ? "transition-opacity duration-[240ms] ease-[var(--ease-out)] motion-reduce:duration-0"
                  : ""
              }`}
              style={{ opacity: isTransitioning() && fadingIn() ? 0 : 1 }}
            >
              {renderPicture(theme, {
                onReady: isTransitioning() ? () => revealIncoming(seq) : undefined,
              })}
            </div>
          );
        }}
      </For>
    </div>
  );
}
