import { onCleanup, onMount } from "solid-js";

/**
 * Fluted ("reeded") glass over a soft glow, drawn in WebGL.
 * WebGL is lazy-initialized only when the panel nears the viewport so offscreen panels
 * do not block initial mount or allocate GPU contexts until scrolled into view.
 */
export type FluteShape = "flutes" | "rings" | "star" | "rays";

type Props = {
  shape: FluteShape;
  /** Flutes per shorter side of the box; for rays, the number of wedges. */
  count: number;
  /** The pole, as a fraction of the box (x, y from the top left). */
  origin?: [number, number];
  /** Flutes per second the pattern travels outward (or around, for rays). */
  drift?: number;
  /** Lean the pattern toward the cursor (default true). */
  followPointer?: boolean;
  class?: string;
};

export function Flutes(props: Props) {
  let box!: HTMLDivElement;
  let canvas!: HTMLCanvasElement;

  onMount(() => {
    let disposed = false;
    let visible = false;
    let booting = false;
    let controller: { setVisible(v: boolean): void; dispose(): void } | null = null;

    const boot = () => {
      if (booting || controller || disposed) return;
      booting = true;
      void import("./flutesGl").then(({ mountFlutesGl }) => {
        if (disposed) return;
        controller = mountFlutesGl({
          box,
          canvas,
          shape: props.shape,
          count: props.count,
          origin: props.origin ?? [0.5, 0.5],
          drift: props.drift ?? 0,
          followPointer: props.followPointer !== false,
          isVisible: () => visible,
        });
      });
    };

    const seen = new IntersectionObserver(
      ([entry]) => {
        visible = entry.isIntersecting;
        if (visible && !controller) boot();
        controller?.setVisible(visible);
      },
      { rootMargin: "200px 0px" },
    );
    seen.observe(box);

    onCleanup(() => {
      disposed = true;
      seen.disconnect();
      controller?.dispose();
    });
  });

  return (
    <div ref={box} aria-hidden="true" class={`flutes ${props.class ?? ""}`}>
      <canvas ref={canvas} class="block size-full" />
    </div>
  );
}
