import { onCleanup, onMount } from "solid-js";
import { mountPixels, type PixelView } from "../lib/pixels";

/** Light in blue pixels, behind what stands in the same box. The pixels near the pointer are brighter. */
export function Pixels(props: PixelView & { class?: string }) {
  let box!: HTMLDivElement;
  let canvas!: HTMLCanvasElement;
  onMount(() => onCleanup(mountPixels(box, canvas, props)));
  return (
    <div ref={box} aria-hidden="true" class={`pixels ${props.class ?? ""}`}>
      <canvas ref={canvas} />
    </div>
  );
}
