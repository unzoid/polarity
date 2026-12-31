import { createSignal, onCleanup, onMount, Show, type JSX } from "solid-js";
import type { Part, Shot } from "../data/shots";
import type { Pane } from "../gl/tube";
import { Sky, type SkyProps } from "./Sky";
import { Tube } from "./Tube";

type Point = [number, number];

/** Where the window lies in its frame, in percent of the frame, and how it is turned. */
type Length = number | `max(${string})`;
export type Pose = { left: Length; top: number; width: Length; turn: string };

export type StageProps = {
  shot: Shot;
  pose: Pose;
  /** The same below 1024 pixels. */
  small?: Pose;
  /** A part of the app that hangs in front of the window: where it is (left, top, width) in percent, and how far in front. */
  lifted?: { part: Part; left: number; top: number; width: number; by: number };
  sizes: string;
  /** The clouds behind the window. */
  sky: SkyProps;
  /** The frame lies on those clouds already. */
  isOnSky?: boolean;
  /** Where the window goes over in the clouds: the direction from its middle, and how far from there it starts. */
  fade?: Pane["fade"];
  /** The first picture of the page, with text over the left half of the frame, where the lines leave room for it. */
  isFirst?: boolean;
  class?: string;
};

const CORNERS: Point[] = [[0, 0], [100, 0], [100, 100], [0, 100]];

/** The line through two points: far beyond the second, and as far before the first as it says. */
function through([x, y]: Point, [X, Y]: Point, before = 9999) {
  const length = Math.hypot(X - x, Y - y) || 1;
  const [dx, dy] = [(X - x) / length, (Y - y) / length];
  return `M${(x - dx * before).toFixed(1)} ${(y - dy * before).toFixed(1)}L${(x + dx * 9999).toFixed(1)} ${(y + dy * 9999).toFixed(1)}`;
}

const length = (of: Length) => (typeof of === "number" ? `${of}%` : of);
const placed = (name: string, pose: Pose) => ({
  [`--${name}-left`]: length(pose.left),
  [`--${name}-top`]: `${pose.top}%`,
  [`--${name}-width`]: length(pose.width),
  [`--${name}-turn`]: pose.turn,
});

function Corners(props: { of: (corners: HTMLElement[]) => void }) {
  const all: HTMLElement[] = [];
  onMount(() => props.of(all));
  return <>{CORNERS.map(([x, y]) => <i ref={(el) => all.push(el)} class="absolute size-0" style={{ left: `${x}%`, top: `${y}%` }} />)}</>;
}

/**
 * A window of the app, tilted, with the lines it is constructed from: its four edges, drawn on to the edge of the frame.
 */
export function Stage(props: StageProps) {
  let frame!: HTMLDivElement;
  let picture!: HTMLImageElement;
  let part: HTMLImageElement | undefined;
  let window_: HTMLElement[] = [];
  let lifted: HTMLElement[] = [];
  const [art, setArt] = createSignal({ solid: "", dashed: "", nodes: [] as Point[], circle: [0, 0] as Point, round: 0 });

  const within = (corners: HTMLElement[]) => {
    const { left, top } = frame.getBoundingClientRect();
    return corners.map((corner): Point => {
      const { x, y } = corner.getBoundingClientRect();
      return [x - left - frame.clientLeft, y - top - frame.clientTop];
    });
  };
  const panes = (): Pane[] => [
    { picture, corners: () => within(window_), round: 0.012, shadow: 0.9, fade: props.fade, tone: props.sky.tone },
    ...(part ? [{ picture: part, corners: () => within(lifted), round: 0.11, shadow: 0.8, tone: props.sky.tone }] : []),
  ];

  onMount(() => {
    const draw = () => {
      if (!frame.clientWidth) return;
      const [a, b, c, d] = within(window_);
      const before = props.isFirst ? 90 : undefined;
      setArt({
        solid: through(a, b, before) + through(a, d, before),
        dashed: through(d, c) + through(b, c),
        nodes: [a, b, c, d],
        circle: props.isFirst ? d : a,
        round: Math.hypot(d[0] - a[0], d[1] - a[1]) * 0.22,
      });
    };
    const size = new ResizeObserver(draw);
    size.observe(frame);
    onCleanup(() => size.disconnect());
  });

  const source = (width: 1440 | 2880) => `/shots/${props.shot.name}-${width}.avif`;
  const style = (): JSX.CSSProperties => ({
    ...placed("small", props.small ?? props.pose),
    ...placed("wide", props.pose),
    "aspect-ratio": `${props.shot.width} / ${props.shot.height}`,
  });

  return (
    <div ref={frame} class={`stage overflow-hidden ${props.class ?? "relative"}`}>
      <Show when={!props.isOnSky}>
        <Sky {...props.sky} />
      </Show>
      <svg aria-hidden="true" class="absolute inset-0 size-full" fill="none" stroke="currentColor">
        <path d={art().solid} stroke-opacity="0.55" />
        <path d={art().dashed} stroke-opacity="0.55" stroke-dasharray="7 6" />
        <circle cx={art().circle[0]} cy={art().circle[1]} r={art().round} stroke-opacity="0.55" />
      </svg>
      <div class="stage-window absolute [transform-style:preserve-3d]" style={style()}>
        <img
          ref={picture}
          src={source(1440)}
          srcset={`${source(1440)} 1440w, ${source(2880)} 2880w`}
          sizes={props.sizes}
          width={props.shot.width}
          height={props.shot.height}
          alt={props.shot.alt}
          loading={props.isFirst ? "eager" : "lazy"}
          fetchpriority={props.isFirst ? "high" : undefined}
          decoding="async"
          draggable={false}
          class="plain block size-full rounded-[0.5%] select-none"
        />
        <Corners of={(all) => (window_ = all)} />
        <Show when={props.lifted}>
          {(own) => (
            <div
              class="absolute"
              style={{
                left: `${own().left}%`,
                top: `${own().top}%`,
                width: `${own().width}%`,
                transform: `translateZ(${own().by}px)`,
              }}
            >
              <img
                ref={(el) => (part = el)}
                src={`/shots/${own().part.name}.avif`}
                width={own().part.width}
                height={own().part.height}
                alt={own().part.alt}
                loading="lazy"
                decoding="async"
                draggable={false}
                class="plain block h-auto w-full rounded-[10.5%/9.3%] select-none"
              />
              <Corners of={(all) => (lifted = all)} />
            </div>
          )}
        </Show>
      </div>
      <Tube panes={panes} />
      <svg aria-hidden="true" class="pointer-events-none absolute inset-0 size-full" fill="currentColor">
        {art().nodes.map(([x, y]) => (
          <circle cx={x} cy={y} r="4.5" />
        ))}
      </svg>
    </div>
  );
}
