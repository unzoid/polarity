import { onCleanup, onMount } from "solid-js";
import type { SkyView } from "../gl/sky";

export type SkyProps = SkyView & {
  /** Pixels drawn for each pixel of the screen. Soft clouds need few. */
  detail?: number;
};

/** Clouds behind something, in the colours of the site, slowly rolling. Without WebGL the ground under them stays. */
export function Sky(props: SkyProps) {
  let box!: HTMLDivElement;
  let canvas!: HTMLCanvasElement;
  onMount(() => {
    let isGone = false;
    let stop: (() => void) | undefined;
    void import("../gl/sky").then(({ mountSky }) => {
      if (!isGone) stop = mountSky(box, canvas, () => props, props.detail ?? 0.35);
    });
    onCleanup(() => {
      isGone = true;
      stop?.();
    });
  });
  return (
    <div ref={box} aria-hidden="true" class="pointer-events-none absolute inset-0">
      <canvas ref={canvas} class="drawn size-full" />
    </div>
  );
}
