import { Show, type JSX } from "solid-js";
import { HorizonField, type HorizonPoles } from "../HorizonField";
import { OpticalStage, type Shot } from "../OpticalStage";
import { Smooth } from "../Smooth";
import { reveal } from "../../lib/reveal";

export type ShowcaseProps = {
  id: string;
  secondaryId?: string;
  title: string;
  body: JSX.Element;
  note?: JSX.Element;
  shot: Shot;
  poles?: HorizonPoles;
  layout: "wide" | "text-left" | "text-right";
};

function Caption(props: { note?: JSX.Element; class?: string }) {
  return (
    <Show when={props.note}>
      <p class={`text-caption text-[var(--ink-3)] ${props.class ?? ""}`}>{props.note}</p>
    </Show>
  );
}

/**
 * Alignment variables for desktop split rows (`>= 1024px`):
 * keeps the text column locked to 4 of 12 columns of the 1200px container
 * while the stage frame bleeds from column 6 (or to column 7) out to a 12px outer gutter.
 */
const SPLIT_VARS: JSX.CSSProperties = {
  "--sc-inner": "min(calc(100% - 4rem), 1136px)",
  "--sc-side": "max(2rem, calc((100% - 1136px) / 2))",
  "--sc-col": "calc((var(--sc-inner) - 22rem) / 12)",
  "--sc-text": "calc(4 * var(--sc-col) + 6rem)",
  "--sc-gap": "calc(var(--sc-col) + 4rem)",
};

export function Showcase(props: ShowcaseProps) {
  if (props.layout === "wide") {
    return (
      <section id={props.id} class="cv-auto mt-[var(--space-section)] scroll-mt-24">
        <Show when={props.secondaryId}>
          {(sid) => <span id={sid()} class="block scroll-mt-24" aria-hidden="true" />}
        </Show>

        <div ref={reveal} class="reveal mx-auto max-w-[1200px] px-6 sm:px-8">
          <div class="grid grid-cols-1 gap-x-6 gap-y-4 lg:grid-cols-12 lg:items-end lg:gap-x-8">
            <h2 class="text-headline text-[var(--ink)] lg:col-span-5">{props.title}</h2>
            <p class="text-lede text-[var(--ink-2)] lg:col-span-6 lg:col-start-7">{props.body}</p>
          </div>
        </div>

        <div class="mt-10 px-2 sm:px-3">
          <Smooth
            radius={28}
            class="mx-auto aspect-[4/3] max-w-[1600px] bg-[var(--canvas-2)] sm:aspect-[16/10] lg:aspect-[16/9] lg:max-h-[820px]"
          >
            <Show when={props.shot.surface === "transparent" && props.poles}>
              {(poles) => <HorizonField variant="stage" poles={poles()} class="absolute inset-0" />}
            </Show>
            <OpticalStage
              shot={props.shot}
              sizes="(min-width: 1024px) min(1458px, 98vw), 98vw"
              class="relative size-full"
            />
          </Smooth>
        </div>

        <Caption note={props.note} class="mx-auto mt-3 max-w-[1200px] px-6 sm:px-8" />
      </section>
    );
  }

  const textRight = props.layout === "text-right";

  return (
    <section id={props.id} class="cv-auto mt-[var(--space-section)] scroll-mt-24">
      <Show when={props.secondaryId}>
        {(sid) => <span id={sid()} class="block scroll-mt-24" aria-hidden="true" />}
      </Show>

      <div
        style={SPLIT_VARS}
        class={`lg:grid lg:items-center ${
          textRight
            ? "lg:grid-cols-[12px_1fr_var(--sc-gap)_var(--sc-text)_var(--sc-side)]"
            : "lg:grid-cols-[var(--sc-side)_var(--sc-text)_var(--sc-gap)_1fr_12px]"
        }`}
      >
        <div
          class={`mx-auto max-w-[1200px] px-6 sm:px-8 lg:mx-0 lg:max-w-none lg:px-0 ${
            textRight ? "lg:col-start-4 lg:row-start-1" : "lg:col-start-2 lg:row-start-1"
          }`}
        >
          <div ref={reveal} class="reveal lg:max-w-[22rem]">
            <h2 class="text-headline text-[var(--ink)]">{props.title}</h2>
            <p class="text-lede mt-4 max-w-[36rem] text-[var(--ink-2)] lg:max-w-none">{props.body}</p>
            <Caption note={props.note} class="mt-5 hidden lg:block" />
          </div>
        </div>

        <div
          class={`mt-6 px-2 sm:px-3 lg:mt-0 lg:px-0 ${
            textRight ? "lg:col-start-2 lg:row-start-1" : "lg:col-start-4 lg:row-start-1"
          }`}
        >
          <Smooth
            radius={28}
            class="aspect-[4/3] bg-[var(--canvas-2)] lg:aspect-auto lg:h-[clamp(520px,42vw,680px)]"
          >
            <Show when={props.shot.surface === "transparent" && props.poles}>
              {(poles) => <HorizonField variant="stage" poles={poles()} class="absolute inset-0" />}
            </Show>
            <OpticalStage
              shot={props.shot}
              sizes="(min-width: 1024px) min(1030px, 56vw), 98vw"
              class="relative size-full"
            />
          </Smooth>
        </div>

        <Caption
          note={props.note}
          class="mx-auto mt-3 max-w-[1200px] px-6 sm:px-8 lg:hidden"
        />
      </div>
    </section>
  );
}
