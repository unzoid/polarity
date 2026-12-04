import { createSignal, onCleanup, onMount, Show, type JSX } from "solid-js";
import { squirclePath } from "../lib/squircle";

const supportsCornerShape =
  typeof CSS !== "undefined" && CSS.supports("corner-shape", "squircle");
const supportsPathClip =
  !supportsCornerShape && typeof CSS !== "undefined" && CSS.supports("clip-path", 'path("M0 0")');

type SizeHandler = (w: number, h: number) => void;
const handlers = new WeakMap<Element, SizeHandler>();
let sharedObserver: ResizeObserver | null = null;

function observeSize(el: Element, cb: SizeHandler) {
  if (!sharedObserver) {
    sharedObserver = new ResizeObserver((entries) => {
      for (const entry of entries) {
        const fn = handlers.get(entry.target);
        if (!fn) continue;
        const box = entry.borderBoxSize?.[0];
        const target = entry.target as HTMLElement;
        const w = box ? Math.round(box.inlineSize) : target.offsetWidth;
        const h = box ? Math.round(box.blockSize) : target.offsetHeight;
        fn(w, h);
      }
    });
  }
  handlers.set(el, cb);
  sharedObserver.observe(el);
  return () => {
    handlers.delete(el);
    sharedObserver?.unobserve(el);
  };
}

type Props = {
  radius: number;
  smoothing?: number;
  /** Hairline drawn along the smoothed edge (a CSS color). */
  edge?: string;
  class?: string;
  style?: JSX.CSSProperties;
  children: JSX.Element;
};

/**
 * A box clipped to a smoothed (squircle) outline.
 * Uses native CSS `corner-shape: squircle` where supported (zero JS/SVG overhead);
 * otherwise tracks size via one shared ResizeObserver with a 4-curve cubic Bézier clip-path.
 */
export function Smooth(props: Props) {
  let el!: HTMLDivElement;
  const [d, setD] = createSignal("");

  onMount(() => {
    if (!supportsPathClip) return;
    let lastW = -1;
    let lastH = -1;
    const stop = observeSize(el, (w, h) => {
      if (w === lastW && h === lastH) return;
      lastW = w;
      lastH = h;
      setD(squirclePath(w, h, props.radius, props.smoothing));
    });
    onCleanup(stop);
  });

  if (supportsCornerShape) {
    const cornerStyle = (): JSX.CSSProperties =>
      ({
        ...props.style,
        "border-radius": `${props.radius}px`,
        "corner-shape": "squircle",
      }) as JSX.CSSProperties;
    const edgeStyle = (): JSX.CSSProperties =>
      ({
        "border-radius": `${props.radius}px`,
        "corner-shape": "squircle",
        "box-shadow": `inset 0 0 0 1px ${props.edge}`,
      }) as JSX.CSSProperties;
    return (
      <div ref={el} class={`relative overflow-hidden ${props.class ?? ""}`} style={cornerStyle()}>
        {props.children}
        <Show when={props.edge}>
          <div aria-hidden="true" class="pointer-events-none absolute inset-0" style={edgeStyle()} />
        </Show>
      </div>
    );
  }

  return (
    <div
      ref={el}
      class={`relative overflow-hidden ${props.class ?? ""}`}
      style={{
        ...props.style,
        "border-radius": d() ? undefined : `${props.radius}px`,
        "clip-path": d() ? `path("${d()}")` : undefined,
      }}
    >
      {props.children}
      <Show when={props.edge}>
        <svg class="pointer-events-none absolute inset-0 size-full" aria-hidden="true">
          {/* Stroke is centered on the clip edge, so 2px renders as a 1px inner hairline. */}
          <Show
            when={d()}
            fallback={<rect width="100%" height="100%" rx={props.radius} fill="none" style={{ stroke: props.edge }} stroke-width="2" />}
          >
            <path d={d()} fill="none" style={{ stroke: props.edge }} stroke-width="2" />
          </Show>
        </svg>
      </Show>
    </div>
  );
}
