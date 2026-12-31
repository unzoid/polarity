import { Show, type JSX } from "solid-js";
import { Stage, type StageProps } from "../Stage";
import { reveal } from "../../lib/reveal";

export type ShowcaseProps = Omit<StageProps, "class" | "sizes" | "isFirst"> & {
  id: string;
  title: string;
  body: JSX.Element;
  note?: JSX.Element;
  ground: "blue" | "night" | "ice" | "cream";
  layout: "wide" | "text-left" | "text-right";
};

/** The text keeps to 4 of the 12 columns of the page, and the frame goes on to the edge of the window. */
const SPLIT_VARS: JSX.CSSProperties = {
  "--sc-inner": "min(calc(100% - 4rem), 1136px)",
  "--sc-side": "max(2rem, calc((100% - 1136px) / 2))",
  "--sc-col": "calc((var(--sc-inner) - 22rem) / 12)",
  "--sc-text": "calc(4 * var(--sc-col) + 6rem)",
  "--sc-gap": "calc(var(--sc-col) + 4rem)",
};

export function Showcase(props: ShowcaseProps) {
  const isRight = () => props.layout === "text-right";
  const Frame = (own: { class: string; sizes: string }) => (
    <Stage
      shot={props.shot}
      pose={props.pose}
      small={props.small}
      lifted={props.lifted}
      sky={props.sky}
      fade={props.fade}
      sizes={own.sizes}
      class={`ground-${props.ground} relative rounded-[6px] ${own.class}`}
    />
  );
  const Note = (own: { class: string }) => (
    <Show when={props.note}>
      <p class={`text-caption text-ink-3 ${own.class}`}>{props.note}</p>
    </Show>
  );

  return (
    <section id={props.id} class="mt-[var(--space-section)] scroll-mt-24">
      <Show
        when={props.layout === "wide"}
        fallback={
          <div
            style={SPLIT_VARS}
            class={`lg:grid lg:items-center ${
              isRight()
                ? "lg:grid-cols-[12px_1fr_var(--sc-gap)_var(--sc-text)_var(--sc-side)]"
                : "lg:grid-cols-[var(--sc-side)_var(--sc-text)_var(--sc-gap)_1fr_12px]"
            }`}
          >
            <div
              class={`mx-auto max-w-[1200px] px-6 sm:px-8 lg:row-start-1 lg:mx-0 lg:max-w-none lg:px-0 ${
                isRight() ? "lg:col-start-4" : "lg:col-start-2"
              }`}
            >
              <div ref={reveal} class="reveal lg:max-w-[23rem]">
                <h2 class="text-headline text-head">{props.title}</h2>
                <p class="text-lede mt-5 max-w-[36rem] text-ink-2 lg:max-w-none">{props.body}</p>
                <Note class="mt-5" />
              </div>
            </div>
            <div
              class={`mt-8 px-2 sm:px-3 lg:row-start-1 lg:mt-0 lg:px-0 ${isRight() ? "lg:col-start-2" : "lg:col-start-4"}`}
            >
              <Frame sizes="(min-width: 1024px) 1600px, 120vw" class="aspect-[4/3] lg:aspect-auto lg:h-[clamp(520px,42vw,680px)]" />
            </div>
          </div>
        }
      >
        <div ref={reveal} class="reveal mx-auto max-w-[1200px] px-6 sm:px-8">
          <div class="grid grid-cols-1 gap-x-8 gap-y-5 lg:grid-cols-12 lg:items-end">
            <h2 class="text-headline text-head lg:col-span-5">{props.title}</h2>
            <p class="text-lede text-ink-2 lg:col-span-6 lg:col-start-7">{props.body}</p>
          </div>
          <Note class="mt-3" />
        </div>
        <div class="mt-10 px-2 sm:px-3">
          <Frame
            sizes="(min-width: 1024px) 1600px, 120vw"
            class="mx-auto aspect-[16/11] max-w-[1600px] sm:aspect-[16/10] lg:aspect-[16/9] lg:max-h-[820px]"
          />
        </div>
      </Show>
    </section>
  );
}
