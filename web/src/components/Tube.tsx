import { onCleanup, onMount } from "solid-js";
import type { Pane } from "../gl/tube";

/** Draws the pictures of a frame in place of the plain ones under it, with their light, their shadow and the clouds in front. */
export function Tube(props: { panes: () => Pane[] }) {
  let canvas!: HTMLCanvasElement;
  onMount(() => {
    let isGone = false;
    let stop: (() => void) | undefined;
    void import("../gl/tube").then(({ mountTube }) => {
      if (!isGone) stop = mountTube(canvas.parentElement as HTMLElement, canvas, props.panes());
    });
    onCleanup(() => {
      isGone = true;
      stop?.();
    });
  });
  return <canvas ref={canvas} aria-hidden="true" class="drawn pointer-events-none absolute inset-0 size-full" />;
}
