import type { Part } from "../data/shots";
import type { Pane } from "../gl/tube";
import { Sky, type SkyProps } from "./Sky";
import { Tube } from "./Tube";

/** A close view of a part of the app, whole and straight, in front of clouds. One of its corners goes over in them. */
export function Framed(props: { part: Part; sky: SkyProps; fade?: Pane["fade"] }) {
  let picture!: HTMLImageElement;
  const pane = (): Pane => ({
    picture,
    corners: () => {
      const { offsetLeft: x, offsetTop: y, offsetWidth: width, offsetHeight: height } = picture;
      return [[x, y], [x + width, y], [x + width, y + height], [x, y + height]];
    },
    round: 0.028,
    shadow: 0.7,
    fade: props.fade,
    tone: props.sky.tone,
  });
  return (
    <div class={`ground-${props.sky.tone} relative grid aspect-[16/10] place-items-center overflow-hidden rounded-[6px]`}>
      <Sky {...props.sky} />
      <img
        ref={picture}
        src={`/shots/${props.part.name}.avif`}
        width={props.part.width}
        height={props.part.height}
        alt={props.part.alt}
        loading="lazy"
        decoding="async"
        class="plain relative h-auto w-[83%] rounded-[2.8%/4.7%]"
      />
      <Tube panes={() => [pane()]} />
    </div>
  );
}
