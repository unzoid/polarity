import { createSignal, onCleanup, onMount } from "solid-js";

/** Every ray of a ring starts between two of the ring before it, further out, so that they stay equally close. */
const RINGS = [
  { count: 120, first: 0, from: 1 },
  { count: 120, first: 0.5, from: 1.5 },
  { count: 240, first: 0.25, from: 2.3 },
];

/** Lines that leave a rectangle on all sides, which stays free for what stands in it. */
export function Rays(props: { hole: () => Element | undefined; class?: string }) {
  let frame!: SVGSVGElement;
  const [rays, setRays] = createSignal("");

  onMount(() => {
    const draw = () => {
      const [all, hole] = [frame.getBoundingClientRect(), props.hole()?.getBoundingClientRect()];
      if (!hole || !all.width) return;
      const [x, y] = [hole.left - all.left + hole.width / 2, hole.top - all.top + hole.height / 2];
      const [w, h] = [hole.width / 2, hole.height / 2];
      const far = Math.hypot(all.width, all.height);
      let path = "";
      for (const { count, first, from } of RINGS) {
        for (let i = 0; i < count; i++) {
          const angle = ((i + first) / count) * 2 * Math.PI;
          const [dx, dy] = [Math.cos(angle), Math.sin(angle)];
          const edge = Math.min(w / Math.abs(dx), h / Math.abs(dy)) * from;
          if (edge < far) path += `M${(x + dx * edge).toFixed(1)} ${(y + dy * edge).toFixed(1)}L${(x + dx * far).toFixed(1)} ${(y + dy * far).toFixed(1)}`;
        }
      }
      setRays(path);
    };
    const size = new ResizeObserver(draw);
    size.observe(frame);
    const hole = props.hole();
    if (hole) size.observe(hole);
    onCleanup(() => size.disconnect());
  });

  return (
    <svg ref={frame} aria-hidden="true" class={`pointer-events-none w-full ${props.class ?? ""}`}>
      <path d={rays()} fill="none" stroke="currentColor" />
    </svg>
  );
}
